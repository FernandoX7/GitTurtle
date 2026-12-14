use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// In a half tile of a display about 1,000 px wide, History's 176 px
/// column still holds Latest, Previous and Older, and each still acts.
/// The count beside the scope name is drawn whole or not at all, and the
/// name at least as wide as its first character and ellipsis or not at
/// all, so neither shows a clipped or lone ellipsis.
#[gpui::test]
async fn narrow_history_keeps_paging_in_the_column(cx: &mut TestAppContext) {
    // Empty, as a GPUI test's seeds share the thread and its caches: the
    // status lines counted after Older were kept by the first seed.
    forget_status_text();
    STATUS_PARTS.with_borrow_mut(|cache| *cache = Measured::new());
    let (_fixture, app, cx) =
        history_window_from(cx, &history_script(history_paging::PAGE_SIZE + 20, 1)).await;
    // Which of the count and the name each width has room for: at 493
    // the name yields to the whole count, at 514 it truncates beside it,
    // and in the 176 px column of a 461 px window both yield.
    for (width, height, shown) in [
        (493., 526., [true, false]),
        (514., 526., [true, true]),
        (461., 490., [false, false]),
    ] {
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
            assert_eq!(control.size.height, appearance::ui_size(28.), "{selector}");
        }
        let label = cx.debug_bounds("history-scope-label").unwrap();
        let count = SCOPE_COUNT
            .with(|cache| cache.borrow().as_ref().map(|(_, _, width)| *width))
            .expect("the count's measured width");
        let least_name = SCOPE_NAME
            .with(|cache| cache.borrow().as_ref().map(|(_, _, width)| *width))
            .expect("the name's measured minimum");
        for ((selector, least), shown) in [
            ("history-scope-count", count),
            ("history-scope-name", least_name),
        ]
        .into_iter()
        .zip(shown)
        {
            let text = cx.debug_bounds(selector);
            assert_eq!(text.is_some(), shown, "{selector} at {width} in {label:?}");
            if let Some(text) = text {
                assert!(
                    text.size.width >= least && text.right() <= label.right(),
                    "{selector} at {width}: {text:?}, at least {least:?} in {label:?}"
                );
            }
        }
    }
    // A steady render lays out no text to decide the toolbar.
    let layouts = || LINE_LAYOUTS.with(std::cell::Cell::get);
    let before = layouts();
    app.update(cx, |_, cx| cx.notify());
    draw(cx);
    assert_eq!(layouts(), before, "text laid out again by a steady render");
    let paging = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            (
                app.history_paging.offset,
                app.visible.len(),
                app.history_paging.next_offset,
            )
        })
    };
    let click = |cx: &mut VisualTestContext, selector| {
        let control = cx.debug_bounds(selector).unwrap();
        cx.simulate_click(control.center(), Modifiers::default());
    };
    let page = history_paging::PAGE_SIZE;
    // Older continues the captured history into the bounded window.
    click(cx, "load-more");
    settle(&app, cx).await;
    assert_eq!(paging(cx), (0, page + 20, None), "after Older");
    // Only the new count is laid out, and the status line's new text,
    // once, for the whole parts the status bar keeps of it
    // (`status_part_widths`), and "Reading older history…", which has
    // no parts, once, for whether its line ends in an ellipsis and so
    // shows its tooltip (`StatusLaidOut`); the new text drops a part,
    // which decides that without a layout.
    assert_eq!(layouts(), before + 3, "after Older");
    // Latest reads current history again and shows its newest rows.
    click(cx, "history-newest");
    settle(&app, cx).await;
    assert_eq!(paging(cx), (0, page, Some(page)), "after Latest");
    // Previous reads the preceding page of a window evicted past its
    // first page.
    app.update(cx, |app, cx| {
        app.history_paging.offset = page;
        cx.notify();
    });
    draw(cx);
    click(cx, "history-previous");
    settle(&app, cx).await;
    assert_eq!(paging(cx), (0, page, Some(page)), "after Previous");
}

/// As History widens, its scope toolbar shows beside the branch icon
/// nothing, then the whole count, then the count and the name, then the
/// labelled row, in that order and never back. A drawn count is whole and
/// a drawn name at least its first character and ellipsis wide, so
/// neither shows a clipped or lone ellipsis. With this fixture in the test
/// font the count fits from a 192 px column, the name beside it from
/// 214 px and the labelled row from 428 px, which the rail layout reaches
/// in a 752 px window and, on this path of resizes, the layout beside
/// navigation in an 888 px one; each band is sampled every 4 px, and
/// every width where it changes.
#[gpui::test]
async fn scope_toolbar_grows_in_order_as_history_widens(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 1)).await;
    let measured = |cache: &'static std::thread::LocalKey<TextWidth>| {
        cache
            .with(|cache| cache.borrow().as_ref().map(|(_, _, width)| *width))
            .expect("the width the toolbar measured")
    };
    // The recorded History width at `width`, and what its toolbar draws
    // there: 0 nothing beside the icon, 1 the count, 2 the count and the
    // name, 3 the labelled row.
    let observe = |cx: &mut VisualTestContext, width: u32| {
        cx.simulate_resize(size(px(width as f32), px(526.)));
        draw(cx);
        let column = app.read_with(cx, |app, _| app.history_width);
        let at = format!("at {width} (History {column} px)");
        let label = cx.debug_bounds("history-scope-label");
        let inside = |text: Bounds<Pixels>| label.is_none_or(|label| text.right() <= label.right());
        let count = cx.debug_bounds("history-scope-count");
        if let Some(count) = count {
            let whole = measured(&SCOPE_COUNT);
            assert!(
                count.size.width >= whole && inside(count),
                "count cut {at}: {count:?}, whole {whole:?}, in {label:?}"
            );
        }
        let name = cx.debug_bounds("history-scope-name");
        if let Some(name) = name {
            let least = measured(&SCOPE_NAME);
            assert!(
                name.size.width >= least && inside(name),
                "name narrower than its first character and ellipsis {at}: {name:?}, \
                 at least {least:?}, in {label:?}"
            );
        }
        let state = match (label.is_some(), count.is_some(), name.is_some()) {
            (false, true, true) => 3,
            (true, false, false) => 0,
            (true, true, false) => 1,
            (true, true, true) => 2,
            (true, false, true) => panic!("the name without the count {at}"),
            (false, ..) => panic!("the labelled row without its name or count {at}"),
        };
        (column, state, width)
    };
    // Each band, reached from the one before, and the states it crosses.
    let mut seen = Vec::new();
    for (first, last, crosses) in [
        (461, 521, &[0, 1, 2][..]),
        (724, 772, &[2, 3]),
        (864, 912, &[2, 3]),
    ] {
        let mut band = Vec::new();
        let mut previous: Option<(u32, u8)> = None;
        for width in (first..=last).step_by(4) {
            let observed = observe(cx, width);
            band.push(observed);
            if let Some((before, state)) = previous
                && state != observed.1
            {
                band.extend((before + 1..width).map(|between| observe(cx, between)));
            }
            previous = Some((width, observed.1));
        }
        let states: std::collections::BTreeSet<u8> = band.iter().map(|seen| seen.1).collect();
        assert_eq!(
            states,
            crosses.iter().copied().collect(),
            "{first}–{last} crosses its breakpoints: {band:?}"
        );
        seen.extend(band);
    }
    // The toolbar decides from the recorded width, so its states grow
    // with it.
    seen.sort_by(|a, b| a.0.total_cmp(&b.0));
    for pair in seen.windows(2) {
        assert!(
            pair[0].1 <= pair[1].1,
            "the toolbar gave way as History widened: {pair:?}"
        );
    }
    // Another scope's name is laid out once, whole and cut, and a steady
    // render lays out nothing.
    let layouts = || LINE_LAYOUTS.with(std::cell::Cell::get);
    let before = layouts();
    app.update(cx, |app, cx| {
        let name = "feature/narrow";
        app.scope = Some((
            name.into(),
            crate::worker::Scope::Branch {
                name: name.into(),
                remote: false,
            },
        ));
        cx.notify();
    });
    draw(cx);
    assert_eq!(layouts(), before + 2, "another scope's name");
    app.update(cx, |_, cx| cx.notify());
    draw(cx);
    assert_eq!(
        layouts(),
        before + 2,
        "text laid out again by a steady render"
    );
}

/// History's scope toolbar formats its count and its scope's name only
/// when they change: frames at rest format neither, where every frame
/// formatted the count and copied the name twice. A page further down
/// and another scope each format their text once, in the frame that
/// draws it, which the toolbar lays out and draws; a scope shown lately,
/// All history again, finds its name kept.
#[gpui::test]
async fn the_scope_toolbar_formats_its_count_and_name_only_when_they_change(
    cx: &mut TestAppContext,
) {
    // From the empty caches a process starts with: a test's seeds run on
    // one thread, which keeps the texts an earlier seed formatted.
    SCOPE_COUNT_TEXT.set(Measured::new());
    SCOPE_NAME_TEXT.set(Measured::new());
    let (_fixture, app, cx) = history_window_from(cx, history_script(40, 3)).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(&app, cx).await;
    let formatted = || SCOPE_TEXT_FORMATTED.with(std::cell::Cell::get);
    let at_rest = |cx: &mut VisualTestContext| {
        let before = formatted();
        for _ in 0..3 {
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
        }
        formatted() - before
    };
    let change = |what: &str, cx: &mut VisualTestContext, update: &dyn Fn(&mut GitTurtle)| {
        let before = formatted();
        app.update(cx, |app, cx| {
            update(app);
            cx.notify()
        });
        draw(cx);
        assert_eq!(formatted() - before, 1, "{what}: formatted once");
        assert_eq!(at_rest(cx), 0, "{what}: and not again at rest");
    };
    let width = |cx: &mut VisualTestContext, part: &'static str| {
        cx.debug_bounds(part)
            .unwrap_or_else(|| panic!("{part} is drawn"))
            .size
            .width
    };
    assert_eq!(at_rest(cx), 0, "frames at rest format neither");

    let (count, name) = (
        width(cx, "history-scope-count"),
        width(cx, "history-scope-name"),
    );
    change("a page further down", cx, &|app| {
        app.history_paging.offset = 1_000;
    });
    assert_eq!(
        app.read_with(cx, |app, _| app.history_scope_count()),
        SharedString::from("1001–1040"),
        "the count is the new page's"
    );
    assert!(
        width(cx, "history-scope-count") > count,
        "the toolbar draws the new count"
    );

    let scope = "feature/a-scope-wider-than-all-history";
    change("another scope", cx, &|app| {
        app.scope = Some((
            scope.into(),
            crate::worker::Scope::Branch {
                name: scope.into(),
                remote: false,
            },
        ));
    });
    assert!(
        width(cx, "history-scope-name") > name,
        "the toolbar draws the new name"
    );
    let before = formatted();
    app.update(cx, |app, cx| {
        app.scope = None;
        cx.notify()
    });
    draw(cx);
    assert_eq!(formatted(), before, "All history again finds its name kept");
    assert_eq!(width(cx, "history-scope-name"), name, "and draws it");
}

/// The narrowest the scope name is drawn in keeps a character before its
/// ellipsis, the first one a truncated line keeps, or is the whole name
/// where that is narrower; each name is measured afresh.
#[gpui::test]
fn scope_name_keeps_a_character_before_its_ellipsis(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    cx.update(|window, _| {
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        let mut style = window.text_style();
        style.font_weight = FontWeight::MEDIUM;
        let width = |text: &str| {
            window
                .text_system()
                .layout_line(text, size, &[style.to_run(text.len())], None)
                .width
        };
        // Drawn only where the element is wider than the cut line.
        let cut = |text: &str| width(text).floor() + px(1.);
        for (name, least) in [
            ("All history", cut("A…")),
            ("a", width("a").ceil()),
            // A truncated line drops trailing punctuation, which would
            // leave "(" a lone ellipsis.
            ("(detached", cut("(d…")),
            ("...", width("...").ceil()),
            ("東京 main", cut("東…")),
            ("All history", cut("A…")),
        ] {
            assert_eq!(scope_name_min_width(name, window), least, "{name:?}");
        }
    });
}

/// History's compact Columns, Latest, Previous and Older, and the
/// collapsed review options' Previous change, Next change and Options
/// trigger, are each given a specific accessible name when drawn without
/// their visible labels. The names are read from the test bookkeeping in
/// `compact_control_name`: the test platform builds no accessibility
/// tree, and a kit button's rendered AccessKit node is not reachable.
#[gpui::test]
async fn compact_controls_carry_their_accessible_names(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    let drawn = |cx: &mut VisualTestContext| {
        COMPACT_NAMES.with(|names| names.borrow_mut().clear());
        draw(cx);
        COMPACT_NAMES.with(|names| names.borrow().clone())
    };
    let expect = |cx: &mut VisualTestContext, expected: &[(&'static str, &'static str)]| {
        for (selector, _) in expected {
            assert!(cx.debug_bounds(selector).is_some(), "{selector} is drawn");
        }
        expected
            .iter()
            .copied()
            .collect::<std::collections::BTreeMap<_, _>>()
    };
    cx.simulate_resize(size(px(461.), px(490.)));
    let names = drawn(cx);
    assert_eq!(
        names,
        expect(
            cx,
            &[
                ("columns", "Columns"),
                ("history-newest", "Latest"),
                ("history-previous", "Previous"),
                ("load-more", "Older"),
                ("history-search-filters-toggle", "History search filters"),
                // The 240 px inspector's message toolbar holds the
                // commit's Actions beside its copy controls as icons.
                ("copy-message", "Copy full commit message"),
                ("copy-commit", "Copy full commit hash"),
                ("commit-recovery-menu", "Selected commit actions"),
            ]
        )
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let names = drawn(cx);
    assert_eq!(
        names,
        expect(
            cx,
            &[
                ("previous-text-change", "Previous change"),
                ("next-text-change", "Next change"),
                ("text-review-menu", "Review options"),
                // The whole path does not fit beside the actions' icons,
                // so Copy path, File history and Blame fold into one.
                ("file-actions-menu", "File actions"),
                ("copy-message", "Copy full commit message"),
                ("copy-commit", "Copy full commit hash"),
                ("commit-recovery-menu", "Selected commit actions"),
            ]
        )
    );
    // Labelled, the controls name themselves: from 1160 px the review
    // row holds its buttons and "Showing the original Git diff" whole.
    // Only the commit's Actions keeps its icon in the default 320 px
    // inspector, where the unit tests' text system leaves its label and
    // caret 10.5 px short beside the labelled copy controls (IBM Plex
    // Sans fits them, with 14.5 px to spare).
    cx.simulate_resize(size(px(1160.), px(680.)));
    assert_eq!(
        drawn(cx),
        [("commit-recovery-menu", "Selected commit actions")].into()
    );
}

/// Beside the header and the Git action bar on two rows each, Compare's
/// review options collapse to one row so a 461 × 490 window still shows
/// the diff.
#[gpui::test]
async fn narrow_compare_keeps_three_diff_lines(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for (width, height) in [(493., 526.), (461., 490.)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let lines = visible_diff_lines(&app, cx, height);
        assert!(lines >= 3., "{lines} diff lines at {width} × {height}");
        let layouts = LINE_LAYOUTS.with(std::cell::Cell::get);
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        assert_eq!(
            LINE_LAYOUTS.with(std::cell::Cell::get),
            layouts,
            "text laid out again by a steady render at {width}"
        );
        let row = cx.debug_bounds("text-review-options").unwrap();
        for selector in [
            "previous-text-change",
            "next-text-change",
            "text-review-menu",
        ] {
            let control = cx.debug_bounds(selector).unwrap();
            assert!(
                control.top() >= row.top()
                    && control.bottom() <= row.bottom()
                    && control.right() <= row.right(),
                "{selector} off the one options row at {width}: {control:?}, row {row:?}"
            );
            assert!(
                control.bottom() - control.top() > row.size.height / 2.,
                "{selector} {row:?}"
            );
        }
    }
}

/// In Compare the platform's Find shortcut finds in the comparison shown
/// from wherever focus is in the window: from the Changed files list, in
/// the patch, Split (its After side), Before and After, and from the
/// window itself, it opens Find on that text with its field focused,
/// which the next keys type into, and the page stays Compare. From the
/// Changed files list it left Compare for History's search, and Find
/// opened only once the text was clicked (QA-90, decided by the
/// coordinator). With an error shown or Blame open, which draw no text,
/// it does nothing, from the list or Blame's lines: focus stays and no
/// hidden editor opens Find. In History the key keeps its meaning: from
/// the commit list it focuses History's search.
#[gpui::test]
async fn the_find_shortcut_finds_in_the_comparison_from_anywhere_in_compare(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let (list, root) = app.read_with(cx, |app, _| (app.file_focus.clone(), app.app_focus.clone()));
    for (mode, name, from) in [
        (TextMode::Unified, "Diff", &list),
        (TextMode::Split, "Split", &list),
        (TextMode::Before, "Before", &list),
        (TextMode::After, "After", &list),
        (TextMode::Unified, "Diff from the window", &root),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.text_mode = mode;
                app.ensure_editor(window, cx);
                cx.notify();
            })
        });
        settle(&app, cx).await;
        let editor = app.read_with(cx, |app, cx| match mode {
            TextMode::Unified => app.patch_editor.clone().unwrap(),
            TextMode::Before => app.before_editor.clone().unwrap(),
            TextMode::After => app.after_editor.clone().unwrap(),
            _ => app.split_view.as_ref().unwrap().read(cx).editors()[1].clone(),
        });
        cx.update(|window, cx| window.focus(from, cx));
        draw(cx);
        cx.simulate_keystrokes(find);
        settle(&app, cx).await;
        draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.page == AppPage::Repository
                && app.mode == WorkspaceMode::Compare),
            "{name}: the page stays Compare"
        );
        assert!(
            cx.update(|_, cx| crate::editor_find::panel_height(&editor, cx) > px(0.)),
            "{name}: Find opens on the comparison shown"
        );
        let query = format!("line {name}");
        cx.simulate_input(&query);
        settle(&app, cx).await;
        assert_eq!(
            editor.read_with(cx, |editor, _| editor.search_session().query.clone()),
            query,
            "{name}: the find field holds focus and takes the keys"
        );
        assert!(
            app.read_with(cx, |app, cx| app.search.read(cx).value().is_empty()),
            "{name}: History's search takes nothing"
        );
        cx.simulate_keystrokes("escape");
        settle(&app, cx).await;
    }
    // Where Compare draws no text, an error shown or Blame open, the key
    // does nothing: focus stays where it was, in the Changed files list
    // or Blame's lines, and the editor kept hidden from before takes
    // neither focus nor an open Find. It focused that editor, so the
    // keys went where nothing showed them, and from Blame's lines the
    // key left Compare for History's search (QA-90's review).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = TextMode::Unified;
            app.ensure_editor(window, cx);
            cx.notify();
        })
    });
    settle(&app, cx).await;
    for case in ["an error shown", "Blame open"] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if case == "Blame open" {
                    app.open_blame(0, window, cx);
                } else {
                    app.error = Some("Preview unavailable".into());
                }
                cx.notify();
            })
        });
        settle(&app, cx).await;
        let mut places = vec![("the Changed files list", list.clone())];
        if case == "Blame open" {
            assert!(
                app.read_with(cx, |app, _| app.blame.is_visible()),
                "Blame opens"
            );
            let lines = cx.update(|window, cx| window.focused(cx));
            places.push(("Blame's lines", lines.expect("Blame's lines take focus")));
        }
        for (place, focus) in places {
            let at = format!("{case}, from {place}");
            cx.update(|window, cx| window.focus(&focus, cx));
            draw(cx);
            cx.simulate_keystrokes(find);
            settle(&app, cx).await;
            draw(cx);
            assert!(
                app.read_with(cx, |app, _| app.page == AppPage::Repository
                    && app.mode == WorkspaceMode::Compare),
                "{at}: the page stays Compare"
            );
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "{at}: focus stays where it was"
            );
            let hidden: Vec<Entity<EditorState>> = app.read_with(cx, |app, cx| {
                [&app.patch_editor, &app.before_editor, &app.after_editor]
                    .into_iter()
                    .flatten()
                    .cloned()
                    .chain(
                        app.split_view
                            .iter()
                            .flat_map(|view| view.read(cx).editors().clone()),
                    )
                    .collect()
            });
            for editor in hidden {
                assert_eq!(
                    cx.update(|_, cx| crate::editor_find::panel_height(&editor, cx)),
                    px(0.),
                    "{at}: no hidden text opens Find"
                );
            }
        }
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if case == "Blame open" {
                    assert!(app.close_blame(window, cx), "Blame closes");
                } else {
                    app.error = None;
                }
                cx.notify();
            })
        });
        settle(&app, cx).await;
    }
    // History, no comparison open: from the commit list the key focuses
    // History's search, as it did.
    cx.update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx)));
    settle(&app, cx).await;
    let (commits, search) = app.read_with(cx, |app, cx| {
        (app.focus.clone(), app.search.read(cx).focus_handle(cx))
    });
    cx.update(|window, cx| window.focus(&commits, cx));
    draw(cx);
    cx.simulate_keystrokes(find);
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.mode == WorkspaceMode::History),
        "History stays History"
    );
    assert!(
        cx.update(|window, _| search.is_focused(window)),
        "the key focuses History's search"
    );
}

/// A Find key never leaves Compare: in an image comparison, which shows
/// no text to find in, the platform's Find shortcut does nothing from the
/// Changed files list or the window, and the page stays Compare with
/// focus where it was. From the list it left Compare for History's
/// search, which lost the comparison; Back is the way out (decided by
/// the coordinator after QA-90's review).
#[gpui::test]
async fn a_find_key_never_leaves_an_image_comparison(cx: &mut TestAppContext) {
    let png = |color: [u8; 4]| {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(3, 2, image::Rgba(color))
            .write_to(
                &mut std::io::Cursor::new(&mut bytes),
                image::ImageFormat::Png,
            )
            .unwrap();
        bytes
    };
    let (before, after) = (png([200, 40, 40, 255]), png([40, 40, 200, 255]));
    let input = file_commits(&[
        ("add", &[("image.png", &before)]),
        ("change", &[("image.png", &after)]),
    ]);
    let (_fixture, app, cx) = history_window_from(cx, &input).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| matches!(
            app.content.as_deref(),
            Some(Content::Images { .. })
        )),
        "an image comparison is shown"
    );
    let (list, root, search) = app.read_with(cx, |app, cx| {
        (
            app.file_focus.clone(),
            app.app_focus.clone(),
            app.search.read(cx).focus_handle(cx),
        )
    });
    for (place, focus) in [("the Changed files list", &list), ("the window", &root)] {
        cx.update(|window, cx| window.focus(focus, cx));
        draw(cx);
        cx.simulate_keystrokes(find);
        settle(&app, cx).await;
        draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.page == AppPage::Repository
                && app.mode == WorkspaceMode::Compare),
            "from {place}: the page stays Compare"
        );
        assert!(
            cx.update(|window, _| focus.is_focused(window) && !search.is_focused(window)),
            "from {place}: focus stays where it was"
        );
    }
}

/// Compare's text, its editor focused from the keyboard, rings its own
/// edge with the window's 1 px accent ring, whole on every side, in each
/// text mode: the patch, each of Split's sides, Before and After. The
/// ring lies over the text, which moves by nothing for it, and goes when
/// focus leaves the text.
#[gpui::test]
async fn compare_text_rings_its_edge_while_focused(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    crate::focus_ring::sweep::prepare(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let list = app.read_with(cx, |app, _| app.file_focus.clone());
    for (mode, name) in [
        (TextMode::Unified, "Diff"),
        (TextMode::Split, "Split"),
        (TextMode::Before, "Before"),
        (TextMode::After, "After"),
    ] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.text_mode = mode;
                app.ensure_editor(window, cx);
                cx.notify();
            })
        });
        settle(&app, cx).await;
        let panes: Vec<(&str, Entity<EditorState>)> = app.read_with(cx, |app, cx| {
            let shown = |editor: &Option<Entity<EditorState>>| editor.clone().unwrap();
            match mode {
                TextMode::Unified => vec![("preview-content", shown(&app.patch_editor))],
                TextMode::Before => vec![("preview-content", shown(&app.before_editor))],
                TextMode::After => vec![("preview-content", shown(&app.after_editor))],
                _ => {
                    let split = app.split_view.as_ref().unwrap().read(cx);
                    let [before, after] = split.editors().clone();
                    vec![("split-text-0", before), ("split-text-1", after)]
                }
            }
        });
        for (selector, editor) in &panes {
            let at = format!("{selector} in {name}");
            let focus = editor.read_with(cx, |editor, cx| editor.focus_handle(cx));
            // Focus held by the file list leaves the text unringed.
            cx.update(|window, cx| window.focus(&list, cx));
            cx.simulate_keystrokes("down");
            draw(cx);
            let pane = cx.debug_bounds(selector).unwrap();
            let text = editor.read_with(cx, |editor, _| editor.text_bounds());
            let ring = |cx: &mut VisualTestContext, pane: Bounds<Pixels>| {
                crate::focus_ring::painted_outlines(cx, accent)
                    .into_iter()
                    .filter(|outline| {
                        [
                            (outline.bounds.left(), pane.left()),
                            (outline.bounds.top(), pane.top()),
                            (outline.bounds.right(), pane.right()),
                            (outline.bounds.bottom(), pane.bottom()),
                        ]
                        .into_iter()
                        .all(|(drawn, edge)| (drawn - edge).abs() <= px(0.5))
                    })
                    .collect::<Vec<_>>()
            };
            assert!(ring(cx, pane).is_empty(), "{at}: ringed while unfocused");
            // A key with the text focused shows its ring.
            cx.update(|window, cx| window.focus(&focus, cx));
            cx.simulate_keystrokes("right");
            draw(cx);
            let [edge] = ring(cx, pane)[..] else {
                panic!("{at}: one ring on the pane's edge, {pane:?}");
            };
            assert_eq!(edge.width, px(1.), "{at}: {edge:?}");
            assert!(edge.whole, "{at}: a clip cuts the ring: {edge:?}");
            assert_eq!(
                cx.debug_bounds(selector),
                Some(pane),
                "{at}: the pane moved"
            );
            assert_eq!(
                editor.read_with(cx, |editor, _| editor.text_bounds()),
                text,
                "{at}: the text moved"
            );
            // Only the focused side of Split rings its edge.
            for (other, _) in panes.iter().filter(|(other, _)| other != selector) {
                let other_pane = cx.debug_bounds(other).unwrap();
                assert!(
                    ring(cx, other_pane).is_empty(),
                    "{other} ringed while {selector} holds focus"
                );
            }
        }
    }
}

/// While Compare's text shows its keyboard ring, the selected file's row
/// beside it leaves its accent marker to the ring, keeping its selected
/// fill: at 13 pt in a 461 × 490 window the ring's right edge and the
/// row's 2 px accent bar, a few pixels apart, read as one doubled stroke.
/// The marker returns once the ring leaves the text, for the file list
/// by a key, or by a pointer press, and nothing in the row moves.
#[gpui::test]
async fn compare_text_ring_takes_the_selected_rows_accent(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    crate::focus_ring::sweep::prepare(&app, cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let (accent, fill) = cx.update(|_, cx| {
        let p = palette(cx);
        let solid = |color| Some(gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(color))));
        (solid(p.accent), solid(p.selected))
    });
    let (text, list) = app.read_with(cx, |app, cx| {
        let editor = app.patch_editor.clone().expect("a unified diff");
        (editor.read(cx).focus_handle(cx), app.file_focus.clone())
    });
    let row = cx.debug_bounds("selected-changed-file").unwrap();
    let marker = |cx: &mut VisualTestContext| painted_sides(cx, "selected-changed-file")[0];
    assert_eq!(marker(cx), accent, "at rest");

    cx.update(|window, cx| window.focus(&text, cx));
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(marker(cx), fill, "the text shows its ring");
    assert_eq!(
        cx.debug_bounds("selected-changed-file"),
        Some(row),
        "the row moved"
    );

    // A pointer press ends the ring; the text keeps focus.
    let pane = cx.debug_bounds("preview-content").unwrap();
    cx.simulate_mouse_down(pane.center(), MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(pane.center(), MouseButton::Left, Modifiers::default());
    draw(cx);
    assert_eq!(marker(cx), accent, "after a pointer press");

    cx.update(|window, cx| window.focus(&text, cx));
    cx.simulate_keystrokes("right");
    draw(cx);
    assert_eq!(marker(cx), fill, "a key shows the text's ring again");

    // An error in the pane draws no ring though the editor keeps focus,
    // so the row keeps its marker.
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.error = Some("The file is not available.".into());
            cx.notify();
        })
    });
    draw(cx);
    assert!(cx.update(|window, _| text.is_focused(window)));
    assert_eq!(marker(cx), accent, "the pane shows an error, unringed");
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.error = None;
            cx.notify();
        })
    });
    draw(cx);
    cx.update(|window, cx| window.focus(&list, cx));
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(marker(cx), accent, "the file list holds the ring");
}

/// The full header's and action bar's heights that decide the compact
/// chrome are predicted before layout from the interface font, and they
/// are the heights layout then gives them: in History and Compare, at
/// the default size and 18 pt, at widths where they take one, two and
/// three rows, with and without an upstream and beside the project pane.
#[gpui::test]
async fn chrome_prediction_matches_the_laid_out_header_and_action_bar(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(2, 3)).await;
    let check = |cx: &mut VisualTestContext, state: &str| {
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for width in [400., 461., 493., 560., 640., 700., 800., 1000., 1480.] {
                // Tall enough for the full chrome everywhere.
                cx.simulate_resize(size(px(width), px(1400.)));
                draw(cx);
                let ((header, actions), chrome) = predicted_chrome(&app, cx);
                assert!(!chrome.is_compact(), "{state}, {text} pt at {width}");
                let at = format!("{state}, {text} pt at {width}");
                let drawn = cx.debug_bounds("repository-header").unwrap().size.height;
                assert!(
                    (drawn - header).abs() < px(0.01),
                    "{at}: header {drawn:?}, predicted {header:?}"
                );
                let drawn = cx.debug_bounds("git-actions").unwrap().size.height;
                assert!(
                    (drawn - actions).abs() < px(0.01),
                    "{at}: action bar {drawn:?}, predicted {actions:?}"
                );
            }
        }
    };
    check(cx, "History without an upstream");
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    check(cx, "Compare without an upstream");
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    track_a_local_origin(fixture.path(), &app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app
            .work_status
            .as_ref()
            .map(|s| (s.ahead, s.behind))),
        Some((1, 0))
    );
    check(cx, "History tracking origin");
    app.update(cx, |app, cx| {
        app.settings.project_pane = true;
        cx.notify();
    });
    check(cx, "History beside the project pane");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At 18 pt in a 461 × 490 half tile the full header and action bar
/// take five rows; their compact rows leave History three whole rows and
/// Compare three whole diff lines.
#[gpui::test]
async fn short_large_text_keeps_history_rows_and_diff_lines(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 40)).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let (list, row) = app
        .read_with(cx, |app, _| app.history_list_layout)
        .expect("History's list is laid out");
    assert!(
        list.height >= row * 3.,
        "{:.2} History rows in {list:?}",
        list.height / row
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let lines = visible_diff_lines(&app, cx, 490.);
    assert!(lines >= 3., "{lines} diff lines");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Git action bar draws the ahead and behind counts whole at 13 and
/// 18 pt in 461 and 1,480 px windows: their words where they fit beside
/// the branch picker's whole label, then their digits beside the arrows,
/// then the arrows alone, with the counts always the state's accessible
/// name and, in the compact bar, leading its tooltip. At 18 pt in a
/// 461 × 490 half tile they were cut to "↑ 0…", and to "↑ …" beside a
/// longer branch name.
#[gpui::test]
async fn the_sync_counts_stay_whole_in_every_form(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(2, 3)).await;
    track_a_local_origin(fixture.path(), &app, cx).await;
    let mut seen = std::collections::BTreeMap::new();
    let mut branch = "main".to_owned();
    for renamed in ["main", "feature/counts"] {
        if renamed != branch {
            let repository = fixture.path().join("narrow");
            fixture_git(&repository, &["branch", "-m", &branch, renamed]);
            press_refresh(&app, cx).await;
            branch = renamed.to_owned();
        }
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            for (width, height) in [(461., 490.), (1480., 980.)] {
                cx.simulate_resize(size(px(width), px(height)));
                draw(cx);
                let at = format!("{branch} at {text} pt in {width} × {height}");
                let form = cx.update(|window, cx| {
                    let app = app.read(cx);
                    app.sync_fit(app.chrome(window, cx).is_compact(), window, cx)
                        .form
                });
                seen.entry((branch.clone(), text, width as u32))
                    .or_insert(form);
                for (word, value) in [("ahead", 1), ("behind", 0)] {
                    let drawn = cx.debug_bounds(format!("branch-{word}-count").leak());
                    let said = match form {
                        SyncForm::Words => Some(format!("{value} {word}")),
                        SyncForm::Digits => Some(value.to_string()),
                        SyncForm::Icons => None,
                    };
                    match (drawn, said) {
                        (Some(drawn), Some(said)) => {
                            let need = cx.update(|window, _| {
                                let weight = window.text_style().font_weight;
                                shaped_width(&said, appearance::ui_text(11.), weight, window).ceil()
                            });
                            assert!(
                                drawn.size.width >= need - px(0.5),
                                "{at}: {said:?} in {:?} of its {need:?}",
                                drawn.size.width
                            );
                        }
                        (None, None) => {}
                        (drawn, said) => panic!("{at}: {said:?} drawn at {drawn:?}"),
                    }
                }
                let state = cx.debug_bounds("branch-sync-state").expect("the counts");
                let fetch = cx.debug_bounds("fetch").expect("Fetch");
                let same_row = state.top() < fetch.bottom() && fetch.top() < state.bottom();
                assert!(
                    !same_row || state.right() <= fetch.left() + px(0.5),
                    "{at}: the counts {state:?} run into Fetch {fetch:?} after {:?}",
                    cx.debug_bounds("current-branch")
                );
                let name = crate::native_accessibility::written::get("branch-sync-state")
                    .and_then(|written| written.node.value().map(str::to_owned));
                assert_eq!(name.as_deref(), Some("1 ahead, 0 behind"), "{at}");
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    let forms: std::collections::BTreeSet<_> = seen.values().copied().collect();
    assert!(
        forms.len() == 3,
        "every form, the words wide and the arrows alone beside a long name: {seen:?}"
    );
    for ((_, _, width), form) in &seen {
        assert!(*width < 1480 || *form == SyncForm::Words, "{seen:?}");
    }
}

/// The chrome controls Tab reaches from History's list, in order, once
/// round the window.
fn chrome_tab_order(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Vec<&'static str> {
    cx.update(|window, cx| {
        let focus = app.read(cx).focus.clone();
        window.focus(&focus, cx);
    });
    draw(cx);
    let mut order = Vec::new();
    for _ in 0..80 {
        cx.simulate_keystrokes("tab");
        draw(cx);
        if let Some(control) = ringed(cx)
            && order.last() != Some(&control)
        {
            order.push(control);
        }
        if order.last() == Some(&"git-actions-toggle") {
            break;
        }
    }
    order
}

/// In the compact chrome every control that loses its label keeps its
/// action, a tooltip and its accessible name, the header and the action
/// bar are one row each, the turtle leaves where the name needs its room,
/// and Tab reaches the chrome's controls in the full chrome's order.
#[gpui::test]
async fn compact_chrome_keeps_each_control(cx: &mut TestAppContext) {
    use std::time::Duration;
    let (fixture, app, cx) = history_window_from(cx, &history_script(3, 3)).await;
    track_a_local_origin(fixture.path(), &app, cx).await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(1400.)));
    draw(cx);
    assert_eq!(predicted_chrome(&app, cx).1, Chrome::Full { narrow: true });
    let full = chrome_tab_order(&app, cx);
    assert_eq!(full, CHROME_CONTROLS, "the full chrome's Tab order");

    COMPACT_NAMES.with(|names| names.borrow_mut().clear());
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(matches!(
        predicted_chrome(&app, cx).1,
        Chrome::Compact {
            app_icon: false,
            ..
        }
    ));
    assert!(cx.debug_bounds("repository-heading").is_some());
    // One row each: the header's controls, the action bar's, 28 px.
    let (control, room) = cx.update(|window, cx| {
        (
            window.pixel_snap(appearance::ui_size(28.)),
            appearance::button_ring_room(cx),
        )
    });
    let header = cx.debug_bounds("repository-header").unwrap();
    let actions = cx.debug_bounds("git-actions").unwrap();
    assert_eq!(header.size.height, room * 2. + control, "{header:?}");
    assert_eq!(actions.size.height, control + room + px(1.), "{actions:?}");
    for (selectors, bar) in [
        (&CHROME_CONTROLS[..6], header),
        (&CHROME_CONTROLS[6..], actions),
    ] {
        for selector in selectors {
            let bounds = cx.debug_bounds(selector).unwrap();
            assert!(
                bounds.size.height == control
                    && bounds.top() == bar.top() + if bar == header { room } else { px(0.) }
                    && bounds.right() <= px(461.),
                "{selector} {bounds:?} off the {bar:?} row"
            );
        }
    }
    let names = COMPACT_NAMES.with(|names| names.borrow().clone());
    for (selector, name) in [
        ("history-tab", "History"),
        ("pull-requests", "Pull requests"),
        ("git-actions-toggle", "Targets"),
    ] {
        assert_eq!(names.get(selector), Some(&name), "{selector}");
    }
    let labels = COMPACT_LABELS.with(|names| names.borrow().clone());
    for (selector, name) in [
        ("changes-tab", "Changes · 1"),
        ("fetch", "Fetch: Fetch from origin"),
        (
            "pull",
            "Pull: Pull origin/main into main · fast-forward only",
        ),
        ("push", "Push: Push main to origin/main"),
    ] {
        assert_eq!(
            labels.get(selector).map(|name| name.as_ref()),
            Some(name),
            "{selector}"
        );
    }
    assert_eq!(
        chrome_tab_order(&app, cx),
        full,
        "the compact chrome's Tab order"
    );

    // Each collapsed control shows its tooltip.
    let popover =
        cx.read(|cx| Background::from(gpui_kit::component::Theme::global(cx).tokens.popover));
    let popups = move |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .count()
        })
    };
    for selector in [
        "history-tab",
        "changes-tab",
        "pull-requests",
        "fetch",
        "pull",
        "push",
        "git-actions-toggle",
    ] {
        let control = cx.debug_bounds(selector).unwrap();
        let before = popups(cx);
        cx.simulate_mouse_move(control.center(), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(500));
        draw(cx);
        assert_eq!(popups(cx), before + 1, "{selector} shows its tooltip");
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(Duration::from_millis(500));
        draw(cx);
    }

    // And each acts. Opening Targets keeps the compact form it opened in.
    let click = |cx: &mut VisualTestContext, selector: &'static str| {
        let control = cx.debug_bounds(selector).unwrap();
        cx.simulate_click(control.center(), Modifiers::default());
        draw(cx);
    };
    click(cx, "changes-tab");
    settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.mode == WorkspaceMode::Working));
    click(cx, "history-tab");
    settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.mode == WorkspaceMode::History));
    for open in [true, false] {
        click(cx, "git-actions-toggle");
        assert_eq!(app.read_with(cx, |app, _| app.git_actions_open), open);
        assert!(predicted_chrome(&app, cx).1.is_compact());
    }
    click(cx, "pull-requests");
    settle(&app, cx).await;
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Pull requests opens"
    );
    cx.simulate_keystrokes("escape");
    settle(&app, cx).await;
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));

    // Where the name keeps its full minimum beside it, the turtle shows.
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(700.), px(330.)));
    draw(cx);
    assert!(matches!(
        predicted_chrome(&app, cx).1,
        Chrome::Compact { app_icon: true, .. }
    ));
}

/// In the compact header the History and Changes toggles keep one place
/// in Changes, History and Compare, though Projects joins the trailing
/// controls outside History; the Changes toggle shows its count as a
/// badge inside its bounds; and the profile is one of its 28 px
/// neighbours, unfilled at rest like Settings.
#[gpui::test]
async fn compact_header_keeps_its_toggles_in_place_with_the_count(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(predicted_chrome(&app, cx).1.is_compact());
    let toggles = |cx: &mut VisualTestContext| {
        (
            cx.debug_bounds("history-tab").unwrap(),
            cx.debug_bounds("changes-tab").unwrap(),
        )
    };
    let changes = toggles(cx);
    assert!(cx.debug_bounds("projects").is_some(), "Projects in Changes");
    let badge = cx.debug_bounds("changes-count-badge").expect("the count");
    assert!(
        badge.left() >= changes.1.left()
            && badge.right() <= changes.1.right()
            && badge.top() >= changes.1.top()
            && badge.bottom() <= changes.1.bottom(),
        "badge {badge:?} inside {:?}",
        changes.1
    );
    assert_eq!(
        COMPACT_LABELS.with(|names| names.borrow().get("changes-tab").cloned()),
        Some("Changes · 3".into())
    );
    // The profile rests unfilled, as Settings does, at their height.
    let (profile, settings) = (
        cx.debug_bounds("profile-button").unwrap(),
        cx.debug_bounds("settings").unwrap(),
    );
    assert_eq!(profile.size, settings.size);
    assert_eq!(
        painted_fills(cx, "profile-button"),
        painted_fills(cx, "settings"),
        "the profile's resting fill"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    settle(&app, cx).await;
    assert!(
        cx.debug_bounds("projects").is_none(),
        "no Projects in History"
    );
    assert_eq!(toggles(cx), changes, "History");
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    assert_eq!(toggles(cx), changes, "Compare");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// In the full header History, Changes and Pull requests keep one place
/// in Changes, History and Compare: the return action's slot is as wide
/// as the labelled Projects in every mode, so the Back arrow outside
/// History's root leaves the controls after it where they were, History
/// keeps the slot Projects takes elsewhere, so the name takes the same
/// share of the row, and a click where Changes was never lands on Pull
/// requests. At the default size and 18 pt, in 1000 × 680 and 1480 × 800
/// windows, and at 800 × 718, where the other modes' header wraps.
#[gpui::test]
async fn full_header_keeps_its_toggles_in_place_across_pages(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let controls = |cx: &mut VisualTestContext| {
        ["history-tab", "changes-tab", "pull-requests"].map(|selector| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector}"))
        })
    };
    for (text, width, height) in [
        (13, 1000., 680.),
        (13, 1480., 800.),
        (18, 1000., 680.),
        (18, 1480., 800.),
        (13, 800., 718.),
    ] {
        let at = format!("{text} pt at {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        settle(&app, cx).await;
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert!(
            matches!(predicted_chrome(&app, cx).1, Chrome::Full { .. }),
            "{at}"
        );
        let changes = controls(cx);
        let back = cx.debug_bounds("page-back").unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
        settle(&app, cx).await;
        assert_eq!(
            app.read_with(cx, |app, _| app.back_label()),
            "Back to Projects"
        );
        assert_eq!(controls(cx), changes, "History, {at}");
        assert_eq!(
            cx.debug_bounds("page-back").unwrap().left(),
            back.left(),
            "the return action keeps its edge, {at}"
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        assert!(app.read_with(cx, |app, _| app.mode == WorkspaceMode::Compare));
        assert_eq!(controls(cx), changes, "Compare, {at}");
        // A click where Changes was lands on Changes.
        cx.simulate_click(changes[1].center(), Modifiers::default());
        settle(&app, cx).await;
        assert!(
            app.read_with(cx, |app, _| app.mode == WorkspaceMode::Working),
            "{at}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where the full header's trailing controls wrap onto a row of their
/// own, that row starts at the header's left edge in Changes, History
/// and Compare: the profile leads it below the return action, with no
/// empty slot before it at History's root, the profile and Settings keep
/// one place in every mode, and Projects follows Settings where it
/// shows. Both such rows are checked, at the default size and 18 pt: one
/// where the spacer stays on the row above, and one where it would have
/// started the row and pushed it to the trailing edge. Where they share
/// a row, at 1000 px, Projects still comes before the profile.
#[gpui::test]
async fn full_header_starts_its_trailing_row_at_the_left_edge(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let trailing = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let app = app.read(cx);
            app.trailing(
                body_size(window).width,
                narrow_header(window),
                &app.chrome_widths(window),
                window,
            )
        })
    };
    let controls = |cx: &mut VisualTestContext| {
        (
            cx.debug_bounds("page-back").expect("the return action"),
            cx.debug_bounds("profile-button").expect("the profile"),
            cx.debug_bounds("settings").expect("Settings"),
            cx.debug_bounds("projects"),
        )
    };
    let mut checked = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        // The narrowest windows, 2 px apart, whose header takes each own
        // row, as the prediction decides it before layout.
        let mut sizes = vec![(1000., Trailing::Shared)];
        for spacer in [true, false] {
            let width = (461..1000)
                .step_by(2)
                .map(|width| width as f32)
                .find(|&width| {
                    cx.update(|window, cx| {
                        let app = app.read(cx);
                        let narrow = px(width) < appearance::ui_size(COMPACT_HEADER_WIDTH);
                        let widths = app.chrome_widths(window);
                        app.full_header_layout(px(width), narrow, true, false, &widths, window)
                            .trailing
                            == Trailing::OwnRow { spacer }
                    })
                });
            sizes.extend(width.map(|width| (width, Trailing::OwnRow { spacer })));
        }
        for (width, expected) in sizes {
            let at = format!("{text} pt at {width} px, {expected:?}");
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
            settle(&app, cx).await;
            // Tall enough for the full chrome at either size.
            cx.simulate_resize(size(px(width), px(1400.)));
            draw(cx);
            assert!(
                matches!(predicted_chrome(&app, cx).1, Chrome::Full { .. }),
                "{at}"
            );
            assert_eq!(trailing(cx), expected, "{at}");
            checked.push(expected);
            let mut placed = None;
            for mode in ["Changes", "History", "Compare"] {
                match mode {
                    "History" => cx.update(|window, cx| {
                        app.update(cx, |app, cx| app.show_history(window, cx))
                    }),
                    "Compare" => cx.update(|window, cx| {
                        app.update(cx, |app, cx| app.select_file(0, window, cx))
                    }),
                    _ => {}
                }
                settle(&app, cx).await;
                let (back, profile, settings, projects) = controls(cx);
                assert_eq!(
                    projects.is_some(),
                    mode != "History",
                    "{mode}, {at}: Projects outside History's root"
                );
                if expected == Trailing::Shared {
                    assert!(
                        profile.top() < back.bottom()
                            && projects.is_none_or(|projects| projects.right() <= profile.left()),
                        "{mode}, {at}: one row, Projects {projects:?} before {profile:?}"
                    );
                    continue;
                }
                assert!(
                    profile.top() >= back.bottom(),
                    "{mode}, {at}: the profile {profile:?} below {back:?}"
                );
                assert!(
                    (profile.left() - back.left()).abs() < px(0.5),
                    "{mode}, {at}: the row starts at the left edge, {profile:?} under {back:?}"
                );
                if let Some(projects) = projects {
                    assert!(
                        projects.left() >= settings.right()
                            && (projects.top() - settings.top()).abs() < px(0.5),
                        "{mode}, {at}: Projects {projects:?} after Settings {settings:?}"
                    );
                }
                match placed {
                    None => placed = Some((profile, settings)),
                    Some(placed) => assert_eq!(
                        (profile, settings),
                        placed,
                        "{mode}, {at}: the profile and Settings keep their place"
                    ),
                }
            }
        }
    }
    for spacer in [true, false] {
        assert!(
            checked.contains(&Trailing::OwnRow { spacer }),
            "an own row with the spacer {}: {checked:?}",
            if spacer { "above" } else { "left out" }
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A running write's status, its progress label and Cancel, moves
/// nothing (DESIGN.md, "Selection, focus, and feedback"). At the default
/// size and 18 pt, in Changes and at History's root, in 1,480, 1,000,
/// 900, 800, 700, 600 and 461 px wide windows 980 px tall, in the
/// narrowest window that reaches each of the status's forms and each
/// trailing form where the qa windows do not, and in windows short
/// enough for the compact header, the header's controls (Settings and
/// the profile among them) keep their bounds, the header its height and
/// the first content row its top when the busy look appears, and the
/// controls when it goes. The status is drawn in its place: inside the
/// header, the label as wide as its starting text, naming the
/// repository where the form does, Cancel labelled or the 28 px icon
/// named "Cancel the running Git operation" with a tooltip that leads
/// with its label; or, where the header's rows hold not even its barest
/// form, in the status bar's line, the bar's hints in place. The status
/// once took a row of its own below the header at 13 pt from 1,000 px
/// down, moving the page below it by a row while the write ran.
#[gpui::test]
async fn a_running_write_leaves_the_header_controls_in_place(cx: &mut TestAppContext) {
    const CONTROLS: [&str; 8] = [
        "page-back",
        "repository-heading",
        "history-tab",
        "changes-tab",
        "pull-requests",
        "projects",
        "profile-button",
        "settings",
    ];
    let (_fixture, app, cx) = working_window(cx).await;
    let controls = |cx: &mut VisualTestContext| CONTROLS.map(|control| cx.debug_bounds(control));
    // The full header's trailing form, where the status goes, and the
    // full header's height with the status in its place.
    let layout = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let chrome = app.chrome(window, cx);
            let plan = app.header_plan(chrome, window);
            let place = plan.operation;
            match chrome {
                Chrome::Full { narrow } => {
                    let (trailing, slot) = plan.full.expect("the full header's arrangement");
                    let projects = app.back_label() != "Back to Projects" || slot;
                    let width = body_size(window).width;
                    let height =
                        app.full_header_height(width, narrow, projects, true, &widths, window);
                    (Some(trailing), place, Some(height))
                }
                Chrome::Compact { .. } => (None, place, None),
            }
        })
    };
    // The narrowest window from 461 px, 2 px apart, whose full header in
    // Changes lays out as `wanted` asks, for the write's label.
    let narrowest = |cx: &mut VisualTestContext, wanted: &dyn Fn(&HeaderLayout) -> bool| {
        cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            (461..=1480)
                .step_by(2)
                .map(|width| width as f32)
                .find(|&width| {
                    let narrow = px(width) < appearance::ui_size(COMPACT_HEADER_WIDTH);
                    wanted(&app.full_header_layout(px(width), narrow, true, false, &widths, window))
                })
        })
    };
    let start = |cx: &mut VisualTestContext| hold_stage_all(&app, cx);
    let mut seen = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        settle(&app, cx).await;
        let mut windows: Vec<(f32, f32)> = [1480., 1000., 461.].map(|width| (width, 980.)).into();
        // Each form and trailing form the qa windows leave out, found for
        // the write's label.
        let held = start(cx);
        const CASES: [&str; 6] = [
            "Cancel labelled in the header",
            "Cancel's icon in the header",
            "the label without its repository in the header",
            "the status bar",
            "the trailing controls' own row after the spacer",
            "the trailing controls' own row without the spacer",
        ];
        let wanted = |layout: &HeaderLayout, case: usize| match case {
            0..=2 => {
                layout.operation.place != OperationPlace::StatusBar
                    && layout.operation.form == OperationForm::ORDER[case]
            }
            3 => layout.operation.place == OperationPlace::StatusBar,
            4 => layout.trailing == Trailing::OwnRow { spacer: true },
            _ => layout.trailing == Trailing::OwnRow { spacer: false },
        };
        // Each is reached at either size: a form the header never takes
        // would otherwise go unchecked.
        let found: Vec<f32> = (0..CASES.len())
            .map(|case| {
                narrowest(cx, &|layout| wanted(layout, case))
                    .unwrap_or_else(|| panic!("{text} pt: a window for {}", CASES[case]))
            })
            .collect();
        // Keep any intermediate QA width only if it hits a distinct header
        // layout not already covered by `windows` + `found`.
        let extra: Vec<f32> = cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let layout_key = |w: f32| {
                let narrow = px(w) < appearance::ui_size(COMPACT_HEADER_WIDTH);
                let l = app.full_header_layout(px(w), narrow, true, false, &widths, window);
                (l.trailing, l.operation)
            };
            let mut covered: Vec<_> = windows
                .iter()
                .map(|&(w, _)| w)
                .chain(found.iter().copied())
                .map(layout_key)
                .collect();
            let mut extra = Vec::new();
            for w in [900., 800., 700., 600.] {
                let key = layout_key(w);
                if !covered.contains(&key) {
                    covered.push(key);
                    extra.push(w);
                }
            }
            extra
        });
        drop(held);
        let write = app
            .update(cx, |app, _| app.operation_task.take())
            .expect("the write");
        write.await;
        settle(&app, cx).await;
        for width in found.into_iter().chain(extra) {
            if !windows.contains(&(width, 980.)) {
                windows.push((width, 980.));
            }
        }
        // Too short for the full chrome.
        windows.extend([(461., 330.), (1480., 330.)]);
        for (width, height) in windows {
            for mode in ["Changes", "History"] {
                let at = format!("{text} pt in a {width} × {height} window, {mode}");
                cx.simulate_resize(size(px(width), px(height)));
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| match mode {
                        "History" => app.show_history(window, cx),
                        _ => app.show_working(window, cx),
                    })
                });
                settle(&app, cx).await;
                // The last write's notice, which the next write's press
                // dismisses at once, goes first: the busy look is what
                // this checks.
                app.update(cx, |app, cx| {
                    app.operation_notice = None;
                    cx.notify();
                });
                draw(cx);
                let row = if mode == "History" {
                    "history-row-0"
                } else {
                    "working-row-0"
                };
                let rest = controls(cx);
                assert_eq!(
                    rest[5].is_some(),
                    mode != "History",
                    "{at}: Projects outside History's root"
                );
                let header = cx.debug_bounds("repository-header").expect("the header");
                let first = cx.debug_bounds(row).map(|row| row.top());
                assert!(first.is_some() || height < 980., "{at}: {row} is drawn");
                let trailing = layout(cx).0;
                let held = start(cx);
                // Where the status goes, for the write's label, before
                // it looks busy.
                let form = layout(cx);
                assert_eq!(form.0, trailing, "{at}: the trailing controls' form");
                let OperationLayout { place, form: shape } = form.1;
                assert!(
                    form.0.is_some() || shape.icon,
                    "{at}: the compact row's Cancel is its icon"
                );
                seen.push((form.0, place, shape));
                COMPACT_NAMES.with(|names| names.borrow_mut().clear());
                CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow_mut().clear());
                cx.executor()
                    .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
                draw(cx);
                assert!(
                    app.read_with(cx, |app, _| app.operation_shown().is_some()),
                    "{at}: the write looks busy"
                );
                let at = format!("{at}, {form:?}");
                let busy = cx.debug_bounds("repository-header").expect("the header");
                assert_eq!(controls(cx), rest, "{at}: the controls keep their place");
                assert_eq!(busy, header, "{at}: the header keeps its bounds");
                assert_eq!(
                    cx.debug_bounds(row).map(|row| row.top()),
                    first,
                    "{at}: the first row keeps its top"
                );
                assert_eq!(layout(cx), form, "{at}: the header's forms");
                if let Some(height) = form.2 {
                    assert_eq!(header.size.height, height, "{at}: the predicted height");
                }
                let within =
                    |cx: &mut VisualTestContext, part: &'static str, area: Bounds<Pixels>| {
                        let drawn = cx
                            .debug_bounds(part)
                            .unwrap_or_else(|| panic!("{at}: {part} is drawn"));
                        assert!(
                            drawn.left() >= area.left()
                                && drawn.right() <= area.right()
                                && drawn.top() >= area.top()
                                && drawn.bottom() <= area.bottom(),
                            "{at}: {part} {drawn:?} inside {area:?}"
                        );
                        drawn
                    };
                let cancel = if place == OperationPlace::StatusBar {
                    assert!(
                        cx.debug_bounds("operation-status").is_none(),
                        "{at}: no status in the header"
                    );
                    // In the line's place, before the hints, which keep
                    // the form the bar fits them to, Cancel's room kept.
                    let bar = cx.debug_bounds("status-bar").expect("the status bar");
                    let progress = within(cx, "operation-progress", bar);
                    let cancel = within(cx, "cancel-git-operation", bar);
                    let hints = cx.debug_bounds("status-hints");
                    assert!(
                        progress.right() <= cancel.left()
                            && hints.is_none_or(|hints| cancel.right() <= hints.left()),
                        "{at}: the label {progress:?}, Cancel {cancel:?} and the hints \
                         {hints:?} in turn"
                    );
                    cancel
                } else {
                    let progress = within(cx, "operation-progress", header);
                    let (own, named) = cx.update(|window, cx| {
                        let widths = app.read(cx).chrome_widths(window);
                        let status = app.read(cx).operation_status_size(&widths, window);
                        (status.own, status.named)
                    });
                    let expected = if shape.named { named } else { own };
                    assert!(
                        (progress.size.width - expected).abs() < px(1.),
                        "{at}: the label {progress:?} is its starting text, {expected:?}"
                    );
                    within(cx, "cancel-git-operation", header)
                };
                let control = cx.update(|window, _| {
                    window.pixel_snap(appearance::ui_size(if place == OperationPlace::StatusBar {
                        WATCH_CONTROL
                    } else {
                        28.
                    }))
                });
                let icon = place == OperationPlace::StatusBar || shape.icon;
                assert_eq!(
                    cancel.size.width == control,
                    icon,
                    "{at}: Cancel {cancel:?} as its icon"
                );
                let name =
                    COMPACT_NAMES.with(|names| names.borrow().get("cancel-git-operation").copied());
                let tooltip = CONTROL_TOOLTIPS
                    .with(|tooltips| tooltips.borrow().get("cancel-git-operation").cloned());
                if icon {
                    assert_eq!(name, Some(crate::authentication::CANCEL_NAME), "{at}");
                    assert!(
                        tooltip
                            .as_deref()
                            .is_some_and(|tooltip| tooltip.starts_with(&format!(
                                "{} · ",
                                crate::authentication::CANCEL_LABELS[0]
                            ))),
                        "{at}: Cancel's tooltip {tooltip:?}"
                    );
                } else {
                    assert_eq!(name, None, "{at}: Cancel keeps its label");
                }
                drop(held);
                let write = app
                    .update(cx, |app, _| app.operation_task.take())
                    .expect("the write");
                write.await;
                settle(&app, cx).await;
                assert!(
                    cx.debug_bounds("operation-progress").is_none(),
                    "{at}: the status goes"
                );
                assert_eq!(
                    controls(cx),
                    rest,
                    "{at}: the controls keep their place once it goes"
                );
                assert_eq!(
                    cx.debug_bounds("repository-header"),
                    Some(header),
                    "{at}: the header keeps its bounds once it goes"
                );
            }
        }
    }
    // Each form in the header that draws it: the full header's three and
    // the compact row's two, Cancel there always its icon.
    for (full, forms) in [
        (true, &OperationForm::ORDER[..]),
        (false, &OperationForm::ORDER[1..]),
    ] {
        for &form in forms {
            assert!(
                seen.iter().any(|&(trailing, place, shape)| {
                    trailing.is_some() == full
                        && place != OperationPlace::StatusBar
                        && shape == form
                }),
                "{form:?} is checked in the {} header: {seen:?}",
                if full { "full" } else { "compact" }
            );
        }
    }
    for wanted in [
        (Some(Trailing::Shared), OperationPlace::Spacer),
        (Some(Trailing::Shared), OperationPlace::StatusBar),
        (
            Some(Trailing::OwnRow { spacer: true }),
            OperationPlace::After,
        ),
        (
            Some(Trailing::OwnRow { spacer: false }),
            OperationPlace::After,
        ),
        (None, OperationPlace::Spacer),
        (None, OperationPlace::StatusBar),
    ] {
        assert!(
            seen.iter()
                .any(|&(trailing, place, _)| (trailing, place) == wanted),
            "{wanted:?} is checked: {seen:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where the header's rows hold not even the barest form of a running
/// write's status, the status bar draws it in its line's place, and the
/// line keeps Cancel's room beside it wherever a write's status can come
/// there, whether or not a write runs, so the status's coming moves
/// nothing in the bar (DESIGN.md, "Shared repository header"). With the
/// local watch's warning crowding the bar, at 13 and 18 pt, in Changes
/// and History, in a short and a tall window at the narrowest width from
/// 461 px of each form the bar's hints and Details… take, where the line
/// has the least room, wherever the status goes to the bar: its label
/// keeps at least the line's ellipsis, Cancel stays inside the line, and
/// the warning and the hints, after Cancel, keep the bounds they had
/// before the write. Where the line kept no room for Cancel the hints
/// took it, and Cancel ran over the warning.
#[gpui::test]
async fn a_write_in_the_status_bar_moves_nothing_there(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    crate::width_walk::unwatch(&app, cx);
    let parts = |cx: &mut VisualTestContext| {
        ["local-refresh-warning", "status-hints"].map(|part| cx.debug_bounds(part))
    };
    let mut checked = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        for mode in ["Changes", "History"] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| match mode {
                    "History" => app.show_history(window, cx),
                    _ => app.show_working(window, cx),
                })
            });
            settle(&app, cx).await;
            // The last write's outcome and notice go first: the line's
            // least is its ellipsis.
            app.update(cx, |app, cx| {
                app.operation_notice = None;
                app.status_outcome = None;
                cx.notify();
            });
            draw(cx);
            // The narrowest bar of each form from 461 px, keeping
            // Cancel's room: a bar the status comes to keeps it.
            let mut forms: Vec<(f32, StatusFit)> = Vec::new();
            for width in (461..=1480).map(|width| width as f32) {
                let fit = cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        app.fit_status_bar_in(px(width), true, false, window, cx)
                    })
                });
                if forms.last().is_none_or(|(_, last)| *last != fit) {
                    forms.push((width, fit));
                }
            }
            let insets =
                cx.update(|window, _| window.viewport_size().width - body_size(window).width);
            let windows: Vec<Size<Pixels>> = [330., 980.]
                .into_iter()
                .flat_map(|height| {
                    forms
                        .iter()
                        .map(move |&(width, _)| size(px(width) + insets, px(height)))
                })
                .collect();
            let rest: Vec<_> = windows
                .iter()
                .map(|&window| {
                    cx.simulate_resize(window);
                    draw(cx);
                    parts(cx)
                })
                .collect();
            let held = hold_stage_all(&app, cx);
            cx.executor()
                .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
            draw(cx);
            for (&window, rest) in windows.iter().zip(rest) {
                cx.simulate_resize(window);
                draw(cx);
                let at = format!("{text} pt in a {window:?} window, {mode}");
                let place = cx.update(|window, cx| {
                    let app = app.read(cx);
                    app.header_plan(app.chrome(window, cx), window)
                        .operation
                        .place
                });
                if place != OperationPlace::StatusBar {
                    continue;
                }
                checked.push(text);
                let line = cx.debug_bounds("status-line").expect("the status line");
                let progress = cx.debug_bounds("operation-progress").expect("the label");
                let cancel = cx.debug_bounds("cancel-git-operation").expect("Cancel");
                let ellipsis =
                    cx.update(|window, _| line_widths(&[("…", appearance::ui_text(10.))], window));
                assert!(
                    progress.size.width >= ellipsis - px(1.),
                    "{at}: the label {progress:?} keeps the ellipsis, {ellipsis:?}"
                );
                assert!(
                    line.left() <= progress.left()
                        && progress.right() <= cancel.left()
                        && cancel.right() <= line.right(),
                    "{at}: the label {progress:?} and Cancel {cancel:?} inside the line \
                     {line:?}"
                );
                let busy = parts(cx);
                assert_eq!(
                    busy, rest,
                    "{at}: the warning and the hints keep their place"
                );
                for part in busy.into_iter().flatten() {
                    assert!(
                        cancel.right() <= part.left(),
                        "{at}: Cancel {cancel:?} before {part:?}"
                    );
                }
            }
            drop(held);
            let write = app
                .update(cx, |app, _| app.operation_task.take())
                .expect("the write");
            write.await;
            settle(&app, cx).await;
        }
    }
    for text in [13, 18] {
        assert!(
            checked.contains(&text),
            "{text} pt: a write in the status bar is checked"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The status bar keeps Cancel's room beside its line only where a
/// write's status can come to it ([`HeaderPlan::bar_room`]): where the
/// widest label's barest form, at the label's limit, which a GitHub
/// request's label reaches at 13 and 18 pt, finds no room in the header
/// with some header's contents at the window's width and text size.
/// In History, without and with the local watch's warning, at 13 and
/// 18 pt, at the narrowest width from 461 px to 1,480 px where keeping
/// that room changes the hints' form, where some header's widest goes
/// to the bar, and where every header holds every label's status if
/// the bar is crowded enough there for the room to matter: with
/// no write running the hints are drawn in the form the bar has without
/// the room where every header holds every status, and with it where
/// one does not; and the widest label's status, once it looks busy,
/// goes to the bar only where the room is kept, moving neither the
/// hints nor the warning, wherever this header puts it. The bar once
/// kept the room on every repository frame, so its hints and Details…
/// gave way about 28 px early with no write running.
#[gpui::test]
async fn the_status_bar_keeps_cancels_room_only_where_a_write_can_take_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let parts = |cx: &mut VisualTestContext| {
        ["local-refresh-warning", "status-hints"].map(|part| cx.debug_bounds(part))
    };
    let mut found = Vec::new();
    for warning in [false, true] {
        if warning {
            crate::width_walk::unwatch(&app, cx);
        }
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(1480.), px(980.)));
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
            settle(&app, cx).await;
            // The last outcome goes first: the line's least is its
            // ellipsis.
            app.update(cx, |app, cx| {
                app.operation_notice = None;
                app.status_outcome = None;
                cx.notify();
            });
            draw(cx);
            let (widest, limit) = cx.update(|window, _| {
                let widest = crate::github_view::request_labels()
                    .map(|label| {
                        (
                            label,
                            line_widths(&[(label, appearance::ui_text(11.))], window),
                        )
                    })
                    .into_iter()
                    .fold(
                        ("", px(0.)),
                        |wider, label| if label.1 > wider.1 { label } else { wider },
                    );
                (
                    widest,
                    window.pixel_snap(appearance::ui_size(OPERATION_PROGRESS_WIDTH)),
                )
            });
            assert!(
                widest.1 >= limit,
                "{text} pt: {widest:?} reaches the label's limit, {limit:?}"
            );
            let insets =
                cx.update(|window, _| window.viewport_size().width - body_size(window).width);
            // The narrowest width where keeping the room changes the
            // hints' form, where the header holds every label's status
            // and where the widest's goes to the bar.
            let mut cases: [Option<f32>; 2] = [None, None];
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let widths = app.chrome_widths(window);
                    for width in (461..=1480).map(|width| width as f32) {
                        let narrow = px(width) < appearance::ui_size(COMPACT_HEADER_WIDTH);
                        let room = app
                            .header_arrangement(px(width), narrow, &widths, window)
                            .bar_room;
                        if cases[usize::from(room)].is_none()
                            && app.fit_status_bar_in(px(width), true, false, window, cx)
                                != app.fit_status_bar_in(px(width), false, false, window, cx)
                        {
                            cases[usize::from(room)] = Some(width);
                        }
                    }
                })
            });
            for (room, width) in [false, true].into_iter().zip(cases) {
                let Some(width) = width else { continue };
                let at = format!("{text} pt, warning {warning}, {width} px, room {room}");
                cx.simulate_resize(size(px(width) + insets, px(980.)));
                draw(cx);
                let (plan, kept, other) = cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        let width = body_size(window).width;
                        (
                            app.frame_plan(window, cx),
                            app.fit_status_bar_in(width, room, false, window, cx).hints,
                            app.fit_status_bar_in(width, !room, false, window, cx).hints,
                        )
                    })
                });
                let plan = plan.expect("a Repository frame");
                assert!(plan.full.is_some(), "{at}: the full header");
                assert_eq!(plan.bar_room, room, "{at}: the frame's plan");
                let measured = |hints: Option<SharedString>, cx: &mut VisualTestContext| {
                    hints.map(|hints| {
                        cx.update(|window, _| {
                            line_widths(&[(&hints, appearance::ui_text(10.))], window)
                        })
                    })
                };
                let (kept, other) = (measured(kept, cx), measured(other, cx));
                let drawn = cx
                    .debug_bounds("status-hints")
                    .map(|hints| hints.size.width);
                let near = |a: Option<Pixels>, b: Option<Pixels>| match (a, b) {
                    (Some(a), Some(b)) => (a - b).abs() < px(1.),
                    (a, b) => a == b,
                };
                assert!(
                    near(drawn, kept) && !near(drawn, other),
                    "{at}: the hints {drawn:?} take the form {kept:?}, not {other:?}"
                );
                found.push(room);
                // The widest label's status goes to the bar only where
                // the room is kept, and moves nothing there.
                let rest = parts(cx);
                app.update(cx, |app, cx| {
                    app.operation_busy = Some(widest.0);
                    cx.notify()
                });
                draw(cx);
                cx.executor()
                    .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
                draw(cx);
                let place = cx.update(|window, cx| {
                    app.read(cx)
                        .frame_plan(window, cx)
                        .map(|plan| plan.operation.place)
                });
                assert!(
                    place != Some(OperationPlace::StatusBar) || room,
                    "{at}: {widest:?} goes to {place:?}"
                );
                // The walk's fit at this width, its line taken by the
                // write's status where the bar draws it, is the frame's.
                let carried = place == Some(OperationPlace::StatusBar);
                let (frame, walked) = cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        let plan = app.frame_plan(window, cx);
                        let width = body_size(window).width;
                        (
                            app.fit_status_bar(plan, window, cx),
                            app.fit_status_bar_in(width, room, carried, window, cx),
                        )
                    })
                });
                assert_eq!(
                    frame, walked,
                    "{at}: the fit carrying the write is the frame's"
                );
                assert!(
                    cx.debug_bounds("operation-progress").is_some(),
                    "{at}: the status is drawn"
                );
                assert_eq!(
                    parts(cx),
                    rest,
                    "{at}: the warning and the hints keep their place"
                );
                app.update(cx, |app, cx| {
                    app.operation_busy = None;
                    cx.notify()
                });
                draw(cx);
            }
        }
    }
    // Where no header sends the widest status to the bar, from about
    // 1,240 px at 13 pt and past 1,480 px at 18 pt in the test's text
    // system, this bar has room to spare: the hints taking the form the
    // bar has without the room there is checked with a fresh outcome
    // across that width
    // (`the_bars_room_for_cancel_follows_the_width_and_text_size_alone`).
    assert!(
        found.contains(&true),
        "a width where the room is kept and changes the hints is checked: {found:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The chrome's widths and the status bar's are kept for each text and
/// size they were measured for, so two drawn in turn are each measured
/// once ([`Measured`]): alternating 16 and 18 pt three times in a
/// repository window measures each once, and each size draws its
/// header, its status bar and its hints where it drew them the first
/// time. Each cache kept one slot, so two windows, or two text sizes,
/// measured again on each other's frames, every frame.
#[gpui::test]
async fn alternating_two_sizes_measures_the_chrome_and_the_status_bar_once_each(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.simulate_resize(size(px(1000.), px(700.)));
    settle(&app, cx).await;
    // Empty, as a GPUI test's seeds share the thread and its caches.
    CHROME_WIDTHS.with_borrow_mut(|cache| *cache = Measured::new());
    STATUS_WIDTHS.with_borrow_mut(|cache| *cache = Measured::new());
    let measured = || {
        (
            CHROME_MEASURED.with(std::cell::Cell::get),
            STATUS_MEASURED.with(std::cell::Cell::get),
        )
    };
    let before = measured();
    let mut first = std::collections::HashMap::new();
    for _ in 0..3 {
        for text in [16, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            draw(cx);
            let drawn = ["repository-header", "status-bar", "status-hints"]
                .map(|part| cx.debug_bounds(part));
            assert!(
                drawn[..2].iter().all(Option::is_some),
                "{text} pt: the header and the status bar are drawn"
            );
            assert_eq!(
                *first.entry(text).or_insert(drawn),
                drawn,
                "{text} pt: drawn where it was the first time"
            );
        }
    }
    let after = measured();
    assert_eq!(
        (after.0 - before.0, after.1 - before.1),
        (2, 2),
        "the chrome's and the status bar's widths are measured once for each size"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The chrome builds its text only when what it is made of changes
/// ([`ChromeInputs`]): frames at rest build none of it, nor the profile
/// picker's label, where every lookup, ten a frame, built its fifteen
/// strings only to find them unchanged, and formatted the profile's
/// label to compare it. A switched branch, changed counts, a renamed
/// project, another profile, a remote, a running write, an operation in
/// progress and a new text size each build it once, in the frame that
/// shows them, and the widths the chrome lays out are the new labels' as
/// the bar draws them; a state drawn lately, such as the write's end,
/// finds its text kept.
#[gpui::test]
async fn the_chrome_builds_its_text_only_when_what_it_shows_changes(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(&app, cx).await;
    let built = || CHROME_TEXT_BUILT.with(std::cell::Cell::get);
    let labels = || crate::profiles::PROFILE_LABELS_BUILT.with(std::cell::Cell::get);
    // The chrome's text and the profile's label built by frames at rest.
    let at_rest = |cx: &mut VisualTestContext| {
        let before = (built(), labels());
        for _ in 0..3 {
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
        }
        (built() - before.0, labels() - before.1)
    };
    // Each change builds the text once, in the frame that draws it, and
    // frames at rest after it build none.
    let change = |what: &str, cx: &mut VisualTestContext, update: &dyn Fn(&mut GitTurtle)| {
        let before = built();
        app.update(cx, |app, cx| {
            update(app);
            cx.notify()
        });
        draw(cx);
        assert_eq!(built() - before, 1, "{what}: the text is built once");
        assert_eq!(at_rest(cx), (0, 0), "{what}: and not again at rest");
    };
    fn status(app: &mut GitTurtle) -> &mut gitturtle_core::RepositoryStatus {
        Arc::make_mut(app.work_status.as_mut().expect("the status is read"))
    }
    // The width the chrome lays out for `pick`, and `text`'s as its
    // control draws it, at `size` and `weight` (the interface weight
    // where `None`).
    let width = |cx: &mut VisualTestContext,
                 pick: fn(&ChromeWidths) -> Pixels,
                 text: &str,
                 size: f32,
                 weight: Option<FontWeight>| {
        cx.update(|window, cx| {
            let weight = weight.unwrap_or(window.text_style().font_weight);
            (
                pick(&app.read(cx).chrome_widths(window)),
                laid_out_text_width(
                    shaped_width(text, appearance::ui_text(size), weight, window),
                    window,
                ),
            )
        })
    };
    assert_eq!(
        at_rest(cx),
        (0, 0),
        "frames at rest build none of the text, nor the profile's label"
    );

    let picker = cx
        .debug_bounds("current-branch")
        .expect("the branch picker");
    let branch = "feature/a-branch-name-long-enough-to-widen-the-picker";
    change("a switched branch", cx, &|app| {
        status(app).branch = Some(branch.into())
    });
    let (laid, drawn) = width(cx, |w| w.branch, branch, 12., Some(FontWeight::MEDIUM));
    assert_eq!(laid, drawn, "the branch's width is the new name's");
    assert!(
        cx.debug_bounds("current-branch")
            .is_some_and(|wider| wider.size.width > picker.size.width),
        "the picker draws the new name"
    );

    change("one fewer working file", cx, &|app| {
        status(app).entries.pop();
    });
    let (laid, drawn) = width(cx, |w| w.changes, "Changes · 2", 12., None);
    assert_eq!(laid, drawn, "the Changes label's width is the new count's");

    let name = "A renamed project";
    change("a renamed project", cx, &|app| {
        let path = app.repository.as_ref().expect("a repository").path();
        app.project_names.insert(path.to_owned(), name.into());
    });
    let (laid, drawn) = width(cx, |w| w.name, name, 14., Some(FontWeight::SEMIBOLD));
    assert_eq!(laid, drawn, "the compact header's name is the new one's");

    let button = cx
        .debug_bounds("profile-button")
        .expect("the profile picker");
    let profile = "Alexandra Montgomery-Fitzgerald";
    change("another profile", cx, &|app| {
        app.profile = Some(gitturtle_core::GitProfile {
            name: profile.into(),
            ..app.profile.clone().unwrap_or_default()
        });
    });
    let (laid, drawn) = cx.update(|window, cx| {
        (
            app.read(cx).chrome_widths(window).profile,
            laid_out_text_width(
                shaped_width(
                    profile,
                    window.rem_size(),
                    window.text_style().font_weight,
                    window,
                ),
                window,
            ),
        )
    });
    assert_eq!(laid, drawn, "the profile's width is the new label's");
    assert!(
        cx.debug_bounds("profile-button")
            .is_some_and(|wider| wider.size.width > button.size.width),
        "the picker draws the new label"
    );

    change("a remote", cx, &|app| {
        app.remotes.push(gitturtle_core::Remote {
            name: "origin".into(),
            url: "https://example.invalid/fixture.git".into(),
            push_url: "https://example.invalid/fixture.git".into(),
        });
    });
    for (pick, text) in [
        (
            (|w: &ChromeWidths| w.edge) as fn(&ChromeWidths) -> Pixels,
            "No upstream · Push sets one",
        ),
        (|w| w.edge_short, "No upstream"),
    ] {
        let (laid, drawn) = width(cx, pick, text, 12., None);
        assert_eq!(laid, drawn, "the edge's widths are {text:?}'s");
    }

    change("an upstream with counts", cx, &|app| {
        let status = status(app);
        status.upstream = Some("origin/main".into());
        status.ahead = 3;
        status.behind = 1_204;
    });
    for (pick, text) in [
        (
            (|w: &ChromeWidths| w.ahead) as fn(&ChromeWidths) -> Pixels,
            "3 ahead",
        ),
        (|w| w.behind, "1204 behind"),
        (|w| w.behind_count, "1204"),
    ] {
        let (laid, drawn) = width(cx, pick, text, 11., None);
        assert_eq!(laid, drawn, "the counts' widths are {text:?}'s");
    }
    assert!(
        cx.debug_bounds("branch-behind-count").is_some(),
        "the bar draws the counts"
    );

    change("a running write", cx, &|app| {
        app.operation_busy = Some("Fetching");
    });
    let (laid, drawn) = width(cx, |w| w.busy, "Fetching", 11., None);
    assert_eq!(laid, drawn, "the write's label's width");
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    draw(cx);
    assert!(
        cx.debug_bounds("operation-progress").is_some(),
        "the header draws the write's progress"
    );
    let before = built();
    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify()
    });
    draw(cx);
    assert_eq!(
        built(),
        before,
        "the write's end finds the text it had before"
    );

    change("an operation in progress", cx, &|app| {
        status(app).operation = Some("Rebase".into())
    });
    let (laid, drawn) = width(cx, |w| w.operation, "Rebase in progress", 11., None);
    assert_eq!(laid, drawn, "the operation's width");

    let before = built();
    cx.update(|window, cx| appearance::apply_text_sizes(16, 12, window, cx));
    draw(cx);
    assert_eq!(built() - before, 1, "a new text size builds the text once");
    assert_eq!(at_rest(cx), (0, 0), "and not again at rest");
    let (laid, drawn) = width(cx, |w| w.branch, branch, 12., Some(FontWeight::MEDIUM));
    assert_eq!(
        laid, drawn,
        "16 pt: the branch's width is its own at that size"
    );
    let before = built();
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    assert_eq!(built(), before, "13 pt again finds its text kept");
    let (laid, drawn) = width(cx, |w| w.branch, branch, 12., Some(FontWeight::MEDIUM));
    assert_eq!(laid, drawn, "13 pt: the branch's width");
}

/// The header draws the labels the chrome keeps with its widths
/// ([`ChromeLabels`]) and formats none of them at rest: at 13 pt, in a
/// 1,480 × 800 window and a 700 × 330 one, too short for the full
/// chrome, whose compact header draws the Changes toggle's own name and
/// tooltip, frames at rest find the chrome without allocating, build
/// none of its text and format neither the Changes label nor the
/// repository heading's name and tooltip, where every frame formatted
/// the Changes label, the compact toggle's tooltip and the heading's
/// accessible name and tooltip again beside the text the chrome kept.
/// A renamed project, another window
/// path and one fewer working file each build the text once, in the
/// frame that draws them, and the heading's accessible name and tooltip
/// and the compact Changes toggle's name and tooltip drawn then are the
/// new ones.
#[gpui::test]
async fn the_header_draws_the_chrome_s_kept_labels_and_formats_none_at_rest(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(&app, cx).await;
    let counts = || {
        (
            CHROME_TEXT_BUILT.get(),
            CHROME_LABELS_FORMATTED.get(),
            CHROME_LOOKUPS.get(),
        )
    };
    let at_rest = |at: &str, cx: &mut VisualTestContext| {
        let (built, formatted, (lookups, allocations)) = counts();
        for _ in 0..3 {
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
        }
        let (built_after, formatted_after, (lookups_after, allocations_after)) = counts();
        assert!(
            lookups_after > lookups,
            "{at}: frames at rest find the chrome"
        );
        assert_eq!(
            (
                built_after - built,
                formatted_after - formatted,
                allocations_after - allocations
            ),
            (0, 0, 0),
            "{at}: frames at rest build no text, format no label and allocate nothing to find them"
        );
    };
    // Each change builds the text once, in the frame that draws it, and
    // frames at rest after it build none.
    let change = |what: &str, cx: &mut VisualTestContext, update: &dyn Fn(&mut GitTurtle)| {
        let before = CHROME_TEXT_BUILT.get();
        app.update(cx, |app, cx| {
            update(app);
            cx.notify()
        });
        draw(cx);
        assert_eq!(
            CHROME_TEXT_BUILT.get() - before,
            1,
            "{what}: the text is built once"
        );
        at_rest(what, cx);
    };
    // The heading's accessible text (a label's value) and tooltip as the
    // header drew them last, and what they read for the window's state
    // now.
    let heading = |cx: &mut VisualTestContext| {
        let drawn = (
            crate::native_accessibility::written::get("repository-heading")
                .and_then(|written| written.node.value().map(str::to_owned)),
            CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get("repository-heading").cloned()),
        );
        let expected = app.read_with(cx, |app, _| {
            let repository = app.repository.as_ref().expect("a repository").path();
            let path = app.path.as_ref().expect("a window path");
            (
                Some(format!(
                    "Repository {}. {}",
                    app.project_name(repository),
                    path.display()
                )),
                Some(format!("{}\n{}", app.project_name(path), path.display())),
            )
        });
        (drawn, expected)
    };
    // The compact Changes toggle's name and tooltip as last drawn.
    let compact_changes = || {
        (
            COMPACT_LABELS.with(|names| {
                names
                    .borrow()
                    .get("changes-tab")
                    .map(|name| name.to_string())
            }),
            CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get("changes-tab").cloned()),
        )
    };
    fn status(app: &mut GitTurtle) -> &mut gitturtle_core::RepositoryStatus {
        Arc::make_mut(app.work_status.as_mut().expect("the status is read"))
    }

    at_rest("1480 × 800", cx);
    let (drawn, expected) = heading(cx);
    assert_eq!(drawn, expected, "the heading's name and tooltip");

    let name = "A renamed project";
    change("a renamed project", cx, &|app| {
        let path = app.repository.as_ref().expect("a repository").path();
        app.project_names.insert(path.to_owned(), name.into());
    });
    let (drawn, expected) = heading(cx);
    assert!(
        drawn.0.as_deref().is_some_and(|label| label.contains(name)),
        "the heading's name reads the new name: {drawn:?}"
    );
    assert_eq!(drawn, expected, "the renamed project's heading");

    let elsewhere = fixture.path().join("elsewhere");
    let shown = app.read_with(cx, |app, _| app.path.clone());
    change("another window path", cx, &|app| {
        app.path = Some(elsewhere.clone());
    });
    let (drawn, expected) = heading(cx);
    assert!(
        drawn
            .1
            .as_deref()
            .is_some_and(|tooltip| tooltip.ends_with("elsewhere")),
        "the heading's tooltip reads the new path: {drawn:?}"
    );
    assert_eq!(drawn, expected, "the other path's heading");
    let before = CHROME_TEXT_BUILT.get();
    app.update(cx, |app, cx| {
        app.path = shown;
        cx.notify()
    });
    draw(cx);
    assert_eq!(
        CHROME_TEXT_BUILT.get(),
        before,
        "the window's own path again finds the text it had before"
    );
    let (drawn, expected) = heading(cx);
    assert_eq!(drawn, expected, "the window's own path's heading");

    cx.simulate_resize(size(px(700.), px(330.)));
    draw(cx);
    assert!(
        cx.update(|window, cx| app.read(cx).chrome(window, cx).is_compact()),
        "the short window draws the compact chrome"
    );
    at_rest("700 × 330", cx);
    let tooltip = |label: &str| format!("{label} · {}2", primary_label());
    assert_eq!(
        compact_changes(),
        (Some("Changes · 3".to_owned()), Some(tooltip("Changes · 3"))),
        "the compact Changes toggle's name and tooltip"
    );
    change("one fewer working file", cx, &|app| {
        status(app).entries.pop();
    });
    assert_eq!(
        compact_changes(),
        (Some("Changes · 2".to_owned()), Some(tooltip("Changes · 2"))),
        "the toggle's name and tooltip read the new count"
    );
    let (drawn, expected) = heading(cx);
    assert_eq!(drawn, expected, "the compact header's heading");
}

/// The header's other text that follows from the window's state is
/// formatted only when it shows or changes: Back's and Projects'
/// tooltips only as they show (`GitTurtle::refusing_with_reason`), the
/// profile picker's accessible name and tooltip kept for what they read
/// (`GitTurtle::shown_profile_title`, `GitTurtle::shown_profile_tooltip`)
/// and the compact Changes toggle's badge with the chrome's text
/// ([`ChromeLabels`]), each of which every frame formatted again,
/// however steady. At 13 pt in History's root and in Changes at
/// 1,480 × 800 and in a 700 × 330 window, whose compact header draws the
/// badge, frames at rest format none of them. The first frame of Changes
/// reads Back's and Projects' own tooltips; another identity formats the
/// picker's name and tooltip once each; one fewer working file builds
/// the badge's count once; and each is drawn as it now reads.
#[gpui::test]
async fn the_header_formats_its_tooltips_names_and_badge_only_when_they_change(
    cx: &mut TestAppContext,
) {
    // Empty, as a GPUI test's seeds share the thread and its caches.
    crate::profiles::forget_picker_text();
    forget_chrome_text();
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(&app, cx).await;
    let counts = || {
        (
            crate::workspace::WAITING_TEXTS_FORMATTED.get(),
            crate::profiles::PROFILE_PICKER_TEXT_FORMATTED.get(),
            CHROME_LABELS_FORMATTED.get(),
        )
    };
    let since = |before: (usize, usize, usize)| {
        let after = counts();
        (after.0 - before.0, after.1 - before.1, after.2 - before.2)
    };
    let at_rest = |at: &str, cx: &mut VisualTestContext| {
        let before = counts();
        for _ in 0..3 {
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
        }
        assert_eq!(
            since(before),
            (0, 0, 0),
            "{at}: frames at rest format no tooltip, name or badge"
        );
    };
    // What a control's tooltip reads as the frame built it (the test's
    // record of `refusing_with_reason`), which its hover shows.
    let waiting = |key: &str| crate::workspace::refusals::tooltip(key).map(|t| t.to_string());
    let back = |label: &str| format!("{label} · {}[", primary_label());

    at_rest("History at 1480 × 800", cx);
    assert_eq!(
        waiting("page-back"),
        Some(back("Back to Projects")),
        "History's root: Back's tooltip"
    );

    // The first frame of Changes reads its own Back, never History's.
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    draw(cx);
    assert_eq!(
        waiting("page-back"),
        Some(back("Back to History")),
        "Changes: Back's tooltip"
    );
    assert_eq!(
        waiting("projects"),
        Some(format!(
            "Open Projects · {}",
            shortcuts::label(shortcuts::ShortcutId::Projects)
        )),
        "Changes: Projects' tooltip"
    );
    // The status read Changes asks for as it opens installs the
    // repository's identity and working status, which the steps below
    // set by hand, and `draw` does not wait for the operations thread
    // it runs on: on a slower host it landed after "Ada Lovelace" was
    // drawn, during that identity's frames at rest, so the shared
    // configuration was set on the fixture's identity, already drawn
    // in History, and formatted no tooltip. Land it, and the watcher's
    // setup queued with it, before the frames at rest.
    app.read_with(cx, |app, _| app.operations.drain());
    settle(&app, cx).await;
    at_rest("Changes at 1480 × 800", cx);

    let before = counts();
    app.update(cx, |app, cx| {
        app.profile = Some(gitturtle_core::GitProfile {
            name: "Ada Lovelace".into(),
            email: "ada@example.invalid".into(),
            private_worktree: true,
            ..app.profile.clone().unwrap_or_default()
        });
        cx.notify()
    });
    draw(cx);
    assert_eq!(
        since(before).1,
        2,
        "another identity formats the picker's name and tooltip once each"
    );
    assert_eq!(
        crate::profiles::PROFILE_PICKER_DRAWN.with(|drawn| drawn.borrow().clone()),
        Some((
            "Git profile: Ada Lovelace. Choose or manage profiles".into(),
            "Ada Lovelace <ada@example.invalid> · Private worktree configuration".into()
        )),
        "the picker's name and tooltip read the new identity"
    );
    at_rest("another identity", cx);

    // Only where the identity's configuration lives changes: the label,
    // and so the name, stay, and the tooltip reads the shared one.
    let before = counts();
    app.update(cx, |app, cx| {
        app.profile.as_mut().expect("a profile").private_worktree = false;
        cx.notify()
    });
    draw(cx);
    assert_eq!(
        since(before).1,
        1,
        "a shared configuration formats the picker's tooltip once"
    );
    assert_eq!(
        crate::profiles::PROFILE_PICKER_DRAWN.with(|drawn| drawn.borrow().clone()),
        Some((
            "Git profile: Ada Lovelace. Choose or manage profiles".into(),
            "Ada Lovelace <ada@example.invalid> · Repository configuration shared by linked worktrees"
                .into()
        )),
        "the picker's tooltip reads the shared configuration"
    );
    at_rest("a shared configuration", cx);

    cx.simulate_resize(size(px(700.), px(330.)));
    draw(cx);
    assert!(
        cx.update(|window, cx| app.read(cx).chrome(window, cx).is_compact()),
        "the short window draws the compact chrome"
    );
    assert!(
        cx.debug_bounds("changes-count: 3").is_some(),
        "the badge reads the three working files"
    );
    at_rest("Changes at 700 × 330", cx);
    let built = CHROME_TEXT_BUILT.get();
    app.update(cx, |app, cx| {
        Arc::make_mut(app.work_status.as_mut().expect("the status is read"))
            .entries
            .pop();
        cx.notify()
    });
    draw(cx);
    assert_eq!(
        CHROME_TEXT_BUILT.get() - built,
        1,
        "one fewer working file builds the chrome's text, the badge's count with it, once"
    );
    assert!(
        cx.debug_bounds("changes-count: 2").is_some()
            && cx.debug_bounds("changes-count: 3").is_none(),
        "the badge reads the new count"
    );
    at_rest("one fewer working file", cx);
}

/// The header's and the action bar's layout predictions take the line
/// height their text inherits from the root render's one read of the
/// window's text style ([`LineKey::line_height`]): in History at
/// 1,480 × 800 and in a 700 × 330 window, whose compact chrome places a
/// running write's status by its line height too, a frame reads the
/// window's text style once, as the root render begins, and the chrome,
/// the header's plan and the status's size read none of their own: each
/// of `GitTurtle::operation_status_size`, `header_layout` and
/// `full_actions_height_with` takes the frame's (both forms reach the
/// status's size with no write running, as they measure its room),
/// where they read it 13 times a frame at 1,480 × 800, an allocation
/// each.
#[gpui::test]
async fn the_header_reads_the_line_height_once_a_frame(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    settle(&app, cx).await;
    // Each layout function's lines in this file, after its signature to
    // the brace that closes it, where its line height is taken.
    let source =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/views/chrome.rs"))
            .expect("the view chrome source");
    let lines = source.lines().collect::<Vec<_>>();
    let body = |function: &str| {
        let signature = format!("fn {function}(");
        let pub_signature = format!("pub(super) fn {function}(");
        let start = (lines.iter())
            .position(|line| {
                let trimmed = line.trim_start();
                trimmed.starts_with(&signature) || trimmed.starts_with(&pub_signature)
            })
            .unwrap_or_else(|| panic!("{function} is in views/chrome.rs"));
        let end = start
            + (lines[start..].iter())
                .position(|line| *line == "    }")
                .unwrap_or_else(|| panic!("{function} ends"));
        (start + 2)..=(end + 1)
    };
    let functions = [
        "operation_status_size",
        "header_layout",
        "full_actions_height_with",
    ]
    .map(|function| (function, body(function)));
    for (width, height, compact) in [(1480., 800., false), (700., 330., true)] {
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert_eq!(
            cx.update(|window, cx| app.read(cx).chrome(window, cx).is_compact()),
            compact,
            "{width} × {height}: the chrome's form"
        );
        line_key_reads::watch("views/chrome.rs");
        let _ = line_key_reads::take_line_heights();
        let _ = line_key_reads::take_shared_callers();
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let frames = line_key_reads::take().frames;
        let (shared, read) = line_key_reads::take_line_heights();
        let callers = line_key_reads::take_shared_callers();
        line_key_reads::stop();
        for (function, body) in &functions {
            assert!(
                callers.iter().any(|line| body.contains(&(*line as usize))),
                "{width} × {height}: {function} takes the frame's line height (lines \
                 {body:?}; shared at {callers:?})"
            );
        }
        assert_eq!(frames, 1, "{width} × {height}: one root render");
        assert!(
            shared > 0,
            "{width} × {height}: the header's layout reads the line height"
        );
        assert_eq!(
            read, 0,
            "{width} × {height}: the frame reads the window's text style once, at its root \
             render, and the header's layout shares that read"
        );
    }
}

/// The status bar's keyboard hints are built only when what they follow
/// from changes ([`HintsFor`]), and Settings' Back tooltip only when its
/// label does ([`settings_back_tooltip`]): at 1,480 × 800, frames at rest
/// in History, Changes and Settings build neither; Changes builds its
/// hints once, History's again finds them kept, Settings builds its
/// hints and formats Back's tooltip once each, and Settings opened from
/// Projects formats the tooltip once for its label; each is drawn as it
/// now reads. Every frame built the page's hints again, a few
/// allocations, and Settings formatted Back's tooltip again.
#[gpui::test]
async fn the_status_hints_and_settings_back_are_built_only_when_they_change(
    cx: &mut TestAppContext,
) {
    // Empty, as a GPUI test's seeds share the thread and its caches.
    forget_status_hints();
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.simulate_resize(size(px(1480.), px(800.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
    settle(&app, cx).await;
    draw(cx);
    let counts = || (KEY_HINTS_BUILT.get(), SETTINGS_BACK_TOOLTIP_FORMATTED.get());
    let since = |before: (usize, usize)| {
        let after = counts();
        (after.0 - before.0, after.1 - before.1)
    };
    let at_rest = |at: &str, cx: &mut VisualTestContext| {
        let before = counts();
        for _ in 0..3 {
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
        }
        assert_eq!(since(before), (0, 0), "{at}: frames at rest build nothing");
    };
    let hints = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.status_hints(window, cx)))
    };
    // Back's tooltip as a fresh frame draws it: the note is made with
    // the value the Button takes (`noted_tooltip`).
    let back = |cx: &mut VisualTestContext| {
        CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow_mut().remove("page-back"));
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get("page-back").cloned())
    };
    let history = format!(
        "{}F Search · ↑↓ Navigate · {} Open file",
        primary_label(),
        shortcuts::ENTER
    );
    type Page = fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>);
    // What showing `page` builds, its reads landed, in the frame that
    // draws it.
    async fn show(
        app: &Entity<GitTurtle>,
        page: Page,
        cx: &mut VisualTestContext,
    ) -> (usize, usize) {
        let counts = || (KEY_HINTS_BUILT.get(), SETTINGS_BACK_TOOLTIP_FORMATTED.get());
        let before = counts();
        cx.update(|window, cx| app.update(cx, |app, cx| page(app, window, cx)));
        settle(app, cx).await;
        draw(cx);
        let after = counts();
        (after.0 - before.0, after.1 - before.1)
    }

    // The window opened in Changes, whose hints are kept from then:
    // emptied, History's frame builds its own once.
    forget_status_hints();
    let before = counts();
    draw(cx);
    assert_eq!(since(before), (1, 0), "History builds its hints once");
    at_rest("History", cx);
    assert_eq!(hints(cx).as_deref(), Some(history.as_str()));
    assert_eq!(
        show(&app, GitTurtle::show_working, cx).await,
        (1, 0),
        "Changes builds its hints once"
    );
    at_rest("Changes", cx);
    assert_eq!(
        hints(cx).as_deref(),
        Some("↑↓ Review files · Esc Back to history")
    );
    assert_eq!(
        show(&app, GitTurtle::show_history, cx).await,
        (0, 0),
        "History's hints are kept"
    );
    at_rest("History again", cx);
    assert_eq!(hints(cx).as_deref(), Some(history.as_str()));
    assert_eq!(
        show(&app, GitTurtle::show_settings, cx).await,
        (1, 1),
        "Settings builds its hints and formats Back's tooltip once each"
    );
    at_rest("Settings", cx);
    assert_eq!(
        hints(cx).as_deref(),
        Some("Tab Move between controls · Esc Back")
    );
    assert_eq!(
        back(cx),
        Some(format!("Back to repository · {}[", primary_label()))
    );

    let before = counts();
    app.update(cx, |app, cx| {
        app.page_origin = AppPage::Projects;
        cx.notify()
    });
    draw(cx);
    assert_eq!(
        since(before),
        (0, 1),
        "opened from Projects, Back's tooltip is formatted once for its label"
    );
    assert_eq!(
        back(cx),
        Some(format!("Back to Projects · {}[", primary_label()))
    );
    at_rest("Settings from Projects", cx);
}

/// The status bar's room for Cancel, and so the idle bar's hints, follow
/// the window's width and the text size alone ([`HeaderPlan::bar_room`]),
/// as if the header held its widest contents: at 13 and 18 pt, with a
/// fresh outcome long enough that the room decides the hints' form, a
/// compact row keeps the room with a one-letter repository name, which
/// leaves the widest status room beside it, as with a long name or a
/// long branch; a full header keeps one decision with a short profile
/// and a long one at a width where the two would send the widest
/// status to different places; and a resize across the width where the
/// room starts to be kept changes the hints' form there. The room once
/// followed the header's labels, so the hints changed form as a tab
/// with a shorter name showed, at a fixed size.
#[gpui::test]
async fn the_bars_room_for_cancel_follows_the_width_and_text_size_alone(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    // The repository's name, its branch and the profile are set by hand
    // below, and a quiet read landing after would put the fixture's back:
    // on macOS the fixture's identity replaced "Al" before its read.
    hold_quiet_reads_for_test(&app, cx);
    let path = app
        .read_with(cx, |app, _| app.path.clone())
        .expect("a repository");
    let insets = cx.update(|window, _| window.viewport_size().width - body_size(window).width);
    // The drawn hints' width, and the width of the form `fit` has for
    // them, to compare as `the_status_bar_keeps_cancels_room_only_where_a_write_can_take_it`
    // does.
    let drawn = |cx: &mut VisualTestContext| {
        cx.debug_bounds("status-hints")
            .map(|hints| hints.size.width)
    };
    let form = |fit: StatusFit, cx: &mut VisualTestContext| {
        fit.hints.map(|hints| {
            cx.update(|window, _| line_widths(&[(&hints, appearance::ui_text(10.))], window))
        })
    };
    let near = |a: Option<Pixels>, b: Option<Pixels>| match (a, b) {
        (Some(a), Some(b)) => (a - b).abs() < px(1.),
        (a, b) => a == b,
    };
    let fit = |app: &Entity<GitTurtle>, width: Pixels, room: bool, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.fit_status_bar_in(width, room, false, window, cx)
            })
        })
    };
    // A fresh outcome for which the bar's form at `one` differs from its
    // form at `other`, each a width and whether the room is kept.
    let tighten = |one: (Pixels, bool), other: (Pixels, bool), cx: &mut VisualTestContext| {
        (0..400).any(|length| {
            app.update(cx, |app, cx| {
                app.record_outcome(&path, format!("Pushed {}", "e".repeat(length)), cx)
            });
            fit(&app, one.0, one.1, cx).hints != fit(&app, other.0, other.1, cx).hints
        })
    };
    let plan = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.read(cx).frame_plan(window, cx))
            .expect("a Repository frame")
    };
    let mut profiles_checked = false;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));

        // A compact row: the name can take all its room.
        let width = px(1000.);
        cx.simulate_resize(size(width + insets, px(300.)));
        draw(cx);
        let at = format!("{text} pt, compact, {width:?}");
        assert!(
            cx.update(|window, cx| app.read(cx).chrome(window, cx).is_compact()),
            "{at}: the compact row"
        );
        assert!(
            tighten((width, true), (width, false), cx),
            "{at}: an outcome the room decides"
        );
        let mut seen = Vec::new();
        for (name, branch) in [
            ("r", None),
            (
                "a-repository-whose-name-takes-all-the-room-the-compact-row-leaves-it",
                None,
            ),
            (
                "r",
                Some("feature/a-branch-name-long-enough-to-crowd-the-branch-picker"),
            ),
        ] {
            app.update(cx, |app, cx| {
                app.project_names.insert(path.clone(), name.into());
                if let (Some(status), Some(branch)) = (app.work_status.as_mut(), branch) {
                    Arc::make_mut(status).branch = Some(branch.into());
                }
                cx.notify();
            });
            draw(cx);
            let at = format!("{at}, named {name:?}, on {branch:?}");
            if name == "r" && branch.is_none() {
                // The row holds the widest status beside a short name.
                let holds = cx.update(|window, cx| {
                    let app = app.read(cx);
                    let Chrome::Compact { name, .. } = app.chrome(window, cx) else {
                        return false;
                    };
                    let widths = app.chrome_widths(window);
                    let widest = app.operation_status_size(&widths, window).widest();
                    GitTurtle::compact_operation_width(widest, name, &widths, window).is_some()
                });
                assert!(holds, "{at}: the row holds the widest status");
            }
            assert!(plan(cx).bar_room, "{at}: the bar keeps the room");
            let kept = form(fit(&app, width, true, cx), cx);
            assert!(
                near(drawn(cx), kept),
                "{at}: the hints {:?} take {kept:?}",
                drawn(cx)
            );
            seen.push(drawn(cx));
        }
        seen.dedup();
        assert_eq!(
            seen.len(),
            1,
            "{text} pt: one form for every name and branch: {seen:?}"
        );

        // A full header, at a width where a short profile and a long one
        // send the widest status to different places.
        cx.simulate_resize(size(px(1480.) + insets, px(980.)));
        draw(cx);
        let profiles = cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let profile = |name: &str| {
                let label = line_widths(&[(name, window.rem_size())], window);
                ChromeWidths {
                    profile: label,
                    ..widths
                }
            };
            let (short, long) = (profile("Al"), profile("Alexandra Montgomery-Fitzgerald"));
            (461..=1480).map(|width| px(width as f32)).find(|&width| {
                let narrow = width < appearance::ui_size(COMPACT_HEADER_WIDTH);
                let to_bar = |widths: &ChromeWidths| {
                    app.full_header_layout(width, narrow, true, false, widths, window)
                        .widest_to_bar
                };
                to_bar(&short) != to_bar(&long)
            })
        });
        if let Some(width) = profiles {
            let at = format!("{text} pt, full, {width:?}");
            cx.simulate_resize(size(width + insets, px(980.)));
            draw(cx);
            let room = plan(cx).bar_room;
            assert!(
                room,
                "{at}: one of them sends it to the bar, so the room is kept"
            );
            if tighten((width, true), (width, false), cx) {
                let mut seen = Vec::new();
                for name in ["Al", "Alexandra Montgomery-Fitzgerald"] {
                    app.update(cx, |app, cx| {
                        app.profile = Some(gitturtle_core::GitProfile {
                            name: name.into(),
                            ..Default::default()
                        });
                        cx.notify();
                    });
                    draw(cx);
                    assert_eq!(app.read_with(cx, |app, _| app.profile_title()), name);
                    assert_eq!(plan(cx).bar_room, room, "{at}, {name:?}: the room");
                    seen.push(drawn(cx));
                }
                seen.dedup();
                assert_eq!(seen.len(), 1, "{at}: one form for both profiles: {seen:?}");
                profiles_checked = true;
            }
        }

        // A resize across the width from which the room is no longer
        // kept changes the hints' form there.
        let threshold = cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let room = |width: u32| {
                let width = px(width as f32);
                let narrow = width < appearance::ui_size(COMPACT_HEADER_WIDTH);
                app.header_arrangement(width, narrow, &widths, window)
                    .bar_room
            };
            (462..=2400)
                .rev()
                .find(|&width| room(width - 1) && !room(width))
        });
        let width = threshold.expect("the room is kept below some width and not above");
        let (narrower, wider) = (px(width as f32 - 1.), px(width as f32));
        let at = format!("{text} pt, across {wider:?}");
        assert!(
            tighten((narrower, true), (wider, false), cx),
            "{at}: an outcome the room decides there"
        );
        let mut forms = Vec::new();
        for (width, room) in [(narrower, true), (wider, false)] {
            cx.simulate_resize(size(width + insets, px(980.)));
            draw(cx);
            let plan = plan(cx);
            assert!(plan.full.is_some(), "{at}: the full header at {width:?}");
            assert_eq!(plan.bar_room, room, "{at}: the room at {width:?}");
            let form = form(fit(&app, width, room, cx), cx);
            assert!(
                near(drawn(cx), form),
                "{at}: the hints at {width:?} take {form:?}"
            );
            forms.push(drawn(cx));
        }
        assert!(
            !near(forms[0], forms[1]),
            "{at}: the hints change form: {forms:?}"
        );
    }
    assert!(
        profiles_checked,
        "a width where the profile's label would decide is checked"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The bar's room for Cancel ([`GitTurtle::full_bar_room`]) is kept
/// wherever some header's contents send the widest label's status to the
/// bar, and only there: at 13 and 18 pt, at full-header widths from 461
/// to 1,480 px, every set of controls with Changes and the profile's
/// label sampled across their ranges a few pixels apart sends it there
/// only where the room is kept, and the room is kept at some widths and
/// not at others; and at the widest width that keeps it, below the one
/// where it stops, some contents sampled a pixel apart do send it there,
/// where a pixel past that width none does. The widest labels alone
/// would not do: a profile that fills the spacer's line leaves it less
/// room than a longer one that wraps with Settings onto a line of their
/// own. Nothing checked that the room was not kept too early: deciding
/// it for a header 60 px narrower kept it where no header sends a write
/// to the bar.
#[gpui::test]
async fn the_bars_room_for_cancel_holds_for_every_header_s_contents(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let mut kept = [0, 0];
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let label = |text: &str| line_widths(&[(text, appearance::ui_text(12.))], window);
            let (least, most) = (label("Changes"), label("Changes · 888888"));
            let limit = window.pixel_snap(px(230.)) - profile_width(px(0.), window);
            let samples = |least: Pixels, most: Pixels, step: f32| {
                let count = (f32::from(most - least) / step).ceil() as usize;
                (0..=count).map(move |at| (least + px(at as f32 * step)).min(most))
            };
            let narrow = |width: Pixels| width < appearance::ui_size(COMPACT_HEADER_WIDTH);
            // The first sampled contents, Changes and the profile `step`
            // apart, that send the widest status to the bar in a header
            // `width` wide.
            let sends = |width: Pixels, step: (f32, f32)| {
                [(true, true), (true, false), (false, true), (false, false)]
                    .into_iter()
                    .find_map(|(repository, projects)| {
                        let controls = HeaderControls {
                            projects,
                            repository,
                        };
                        samples(least, most, step.0).find_map(|changes| {
                            samples(px(0.), limit, step.1).find_map(|profile| {
                                let widths = ChromeWidths {
                                    changes,
                                    profile,
                                    ..widths
                                };
                                app.header_layout(
                                    width,
                                    narrow(width),
                                    controls,
                                    false,
                                    &widths,
                                    window,
                                )
                                .widest_to_bar
                                .then_some((controls, changes, profile))
                            })
                        })
                    })
            };
            let room = |width: Pixels| app.full_bar_room(width, narrow(width), &widths, window);
            for width in (461..=1480).step_by(13) {
                let width = px(width as f32);
                let room = room(width);
                if !room {
                    let sent = sends(width, (5., 3.));
                    assert!(
                        sent.is_none(),
                        "{text} pt, {width:?}: {sent:?} sends the widest status to a bar \
                         that keeps no room"
                    );
                }
                kept[usize::from(room)] += 1;
            }
            // Where the room stops being kept, it is kept no earlier than
            // a header sends a write there.
            let stops = (462..=2400)
                .rev()
                .map(|width| px(width as f32))
                .find(|&width| room(width - px(1.)) && !room(width))
                .expect("the room stops being kept at some width");
            let last = stops - px(1.);
            assert!(
                sends(last, (1., 1.)).is_some(),
                "{text} pt: at {last:?}, the widest that keeps the room, some contents \
                 send the widest status to the bar"
            );
            let past = stops + px(1.);
            assert!(!room(past), "{text} pt: {past:?} keeps no room");
            let sent = sends(past, (1., 1.));
            assert!(
                sent.is_none(),
                "{text} pt: at {past:?} {sent:?} sends the widest status to the bar"
            );
        });
    }
    assert!(
        kept.iter().all(|&widths| widths > 0),
        "the room is kept at some widths and not at others: {kept:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The bar's room search ([`to_bar_anywhere`]) asks each arrangement
/// where its line fills exactly, which the line still holds
/// ([`wrapped_rows`] breaks only past the room): a control whose line
/// fills at 10 px, its room for the status shrinking as it grows and
/// coming back once a control wraps past 10 px, leaves the status too
/// little only at the fill width itself, and the search finds it.
/// Asked only a hair short of the fill width, it missed it, so a header
/// at an exact boundary could send a write to a bar that kept no room.
#[test]
fn the_bars_room_search_asks_the_exact_fill_width() {
    // The status's width: more than the room the line leaves where it
    // fills, less than the room a 64th of a pixel short of that.
    let status = 2. + 1. / 256.;
    let to_bar = |width: Pixels| {
        let width = f32::from(width);
        if width <= 10. {
            (12. - width < status, px(10. - width))
        } else {
            (false, px(100. - width))
        }
    };
    assert!(to_bar_anywhere(px(0.), px(50.), to_bar));
    // Nowhere in an arrangement whose room never falls short.
    assert!(!to_bar_anywhere(px(0.), px(50.), |width: Pixels| {
        let width = f32::from(width);
        (
            false,
            px(if width <= 10. {
                10. - width
            } else {
                100. - width
            }),
        )
    }));
}

/// The bar's room for Cancel and the status bar's widths are kept for
/// each scale factor, since the header and the bar snap to the window's
/// device pixels: at 13 and 18 pt, at a body width where scale factors
/// 1 and 1.25, 1.5 or 2 decide the room differently, a window drawn at
/// the scale that keeps no room and then at the one that keeps it, at
/// the same logical width, takes each scale's own answer, its own header
/// among those asked, and measures the bar's widths again. Kept by font
/// and sizes alone, a window moved to a monitor of another scale, or
/// two windows on two, read each other's answer near the threshold: the
/// bar's hints and Details… moved when a write started, and a debug
/// build failed the frame's assertion.
#[gpui::test]
async fn the_bars_room_and_widths_are_kept_for_each_scale_factor(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let initial = cx.update(|window, _| window.scale_factor());
    // Draws the window at `scale` with its body `width` wide, and gives
    // the frame's room. A resize sets the test window's own scale, 2,
    // so the scale is set after it.
    let drawn = |scale: f32, width: Pixels, cx: &mut VisualTestContext| {
        let insets = cx.update(|window, _| window.viewport_size().width - body_size(window).width);
        cx.simulate_resize(size(width + insets, px(980.)));
        // As a move to a monitor of another scale does, it lays the
        // whole window out again.
        cx.update(|window, _| {
            window.set_scale_factor(scale);
            window.refresh();
        });
        draw(cx);
        assert_eq!(
            cx.update(|window, _| (window.scale_factor(), body_size(window).width)),
            (scale, width),
            "the window's scale and body"
        );
        cx.update(|window, cx| app.read(cx).frame_plan(window, cx))
            .expect("a Repository frame")
    };
    let mut checked = Vec::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        // A width every scale lays out in whole device pixels where scale
        // factor 1 and another decide the room differently, each asked
        // afresh, in one update so the search draws no frames; the scale
        // that keeps no room first, as a window moving to the other
        // would draw it.
        let found = cx.update(|window, cx| {
            let app = app.read(cx);
            let widths = app.chrome_widths(window);
            let mut afresh = |scale: f32, width: Pixels| {
                window.set_scale_factor(scale);
                BAR_ROOM.with_borrow_mut(|cache| *cache = Measured::new());
                let narrow = width < appearance::ui_size(COMPACT_HEADER_WIDTH);
                app.full_bar_room(width, narrow, &widths, window)
            };
            let found = [1.25, 1.5, 2.].into_iter().find_map(|other| {
                (116..=600)
                    .map(|quarter| px(quarter as f32 * 4.))
                    .find_map(|width| {
                        let (one, two) = (afresh(1., width), afresh(other, width));
                        (one != two).then_some(if one {
                            (other, 1., width)
                        } else {
                            (1., other, width)
                        })
                    })
            });
            window.set_scale_factor(initial);
            found
        });
        let Some((without, with, width)) = found else {
            continue;
        };
        let at = format!("{text} pt, {width:?}, scale {without} then {with}");
        // The search drew frames at both scales; these two draws start
        // afresh.
        BAR_ROOM.with_borrow_mut(|cache| *cache = Measured::new());
        STATUS_WIDTHS.with_borrow_mut(|cache| *cache = Measured::new());
        assert!(
            !drawn(without, width, cx).bar_room,
            "{at}: no room at {without}"
        );
        let measured = STATUS_MEASURED.with(std::cell::Cell::get);
        let plan = drawn(with, width, cx);
        assert!(plan.full.is_some(), "{at}: the full header");
        assert!(plan.bar_room, "{at}: the room at {with}, its own answer");
        assert!(
            STATUS_MEASURED.with(std::cell::Cell::get) > measured,
            "{at}: the bar's widths are measured for the new scale"
        );
        checked.push(text);
    }
    assert!(
        !checked.is_empty(),
        "a width where the scales differ is checked"
    );
    cx.update(|window, _| window.set_scale_factor(initial));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The labelled Cancel is drawn as wide as the wider of its labels, the
/// room the header keeps for it, so pressing it, which turns "Cancel
/// operation" to the shorter "Cancelling…", moves nothing: in a
/// 1,480 px window at the default size, where the header draws Cancel
/// labelled, Cancel and the end of the progress label keep their bounds
/// across the press, as the whole group does. Drawn at its label's
/// width, Cancel shrank as it was pressed and the group's label moved
/// after it.
#[gpui::test]
async fn the_labelled_cancel_keeps_its_width_when_pressed(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    settle(&app, cx).await;
    let held = hold_stage_all(&app, cx);
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    draw(cx);
    let plan = cx.update(|window, cx| app.read(cx).frame_plan(window, cx));
    assert!(
        plan.is_some_and(
            |plan| plan.operation.place != OperationPlace::StatusBar && !plan.operation.form.icon
        ),
        "Cancel is labelled in the header: {plan:?}"
    );
    let parts = |cx: &mut VisualTestContext| {
        let [status, progress, cancel] = [
            "operation-status",
            "operation-progress",
            "cancel-git-operation",
        ]
        .map(|part| cx.debug_bounds(part).unwrap_or_else(|| panic!("{part}")));
        (status, progress.right(), cancel)
    };
    let before = parts(cx);
    let width = cx.update(|window, cx| app.read(cx).labelled_cancel_width(window));
    assert_eq!(
        before.2.size.width, width,
        "Cancel {:?} is as wide as its wider label",
        before.2
    );
    cx.simulate_click(before.2.center(), Modifiers::default());
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_cancelling()),
        "the press cancels the write"
    );
    assert_eq!(parts(cx), before, "pressed, Cancel moves nothing");
    drop(held);
    let write = app
        .update(cx, |app, _| app.operation_task.take())
        .expect("the write");
    write.await;
    settle(&app, cx).await;
}

/// Outside History's root the full header's return action, Back, fills
/// the slot the labelled Projects takes at History's root: its bounds,
/// and with them its hit area, hover and pressed fill and focus ring,
/// are that slot's, so no empty room before the turtle reads as a
/// missing control, and the name and the toggles keep their place.
/// Hovered at the slot's trailing end it shows its hover fill, and a
/// click there goes back. In Changes and Compare, in 1000 × 680 and
/// 1480 × 800 windows, at the default size and 18 pt, where the 1000 px
/// window takes the narrow form and its 28 px icon slot.
#[gpui::test]
async fn full_header_back_fills_its_slot(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let hover = cx.update(|_, cx| {
        let p = palette(cx);
        gpui_kit::Background::from(gpui_kit::Hsla::from(appearance::gpui_rgba(
            p.control_fill(p.hover),
        )))
    });
    let placed = |cx: &mut VisualTestContext| {
        [
            "page-back",
            "repository-heading",
            "history-tab",
            "changes-tab",
        ]
        .map(|selector| cx.debug_bounds(selector).expect(selector))
    };
    for (text, width, height) in [
        (13, 1000., 680.),
        (13, 1480., 800.),
        (18, 1000., 680.),
        (18, 1480., 800.),
    ] {
        let at = format!("{text} pt at {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
        settle(&app, cx).await;
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        // At 18 pt the 1000 px window takes the narrow form, whose slot
        // is the 28 px icon control in every mode.
        assert_eq!(
            predicted_chrome(&app, cx).1,
            Chrome::Full {
                narrow: text == 18 && width < 1100.
            },
            "{at}"
        );
        let root = placed(cx);
        for (name, mode) in [
            ("Changes", WorkspaceMode::Working),
            ("Compare", WorkspaceMode::Compare),
        ] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| match mode {
                    WorkspaceMode::Working => app.show_working(window, cx),
                    _ => app.select_file(0, window, cx),
                })
            });
            settle(&app, cx).await;
            assert!(app.read_with(cx, |app, _| app.mode == mode), "{name}, {at}");
            assert_eq!(
                placed(cx),
                root,
                "{name}, {at}: Back fills the slot, and the name and toggles stay"
            );
            let back = root[0];
            // The labelled Back's arrow and label keep the leading edge
            // Projects' folder and label take: the slot's spare room
            // trails them, up to the Button's inset.
            let room = cx.debug_bounds("page-back-room");
            if back.size.width > appearance::ui_size(28.) + px(0.5) {
                let room = room.unwrap_or_else(|| panic!("{name}, {at}: no trailing room"));
                assert!(
                    room.size.width > px(0.)
                        && (room.right() - (back.right() - appearance::ui_size(10.))).abs()
                            < px(0.5),
                    "{name}, {at}: the room {room:?} trails Back's content in {back:?}"
                );
            } else {
                assert_eq!(room, None, "{name}, {at}: the narrow form's icon");
            }
            // The slot's trailing end, past the arrow and its label.
            let end = point(back.right() - px(4.), back.center().y);
            cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
            draw(cx);
            assert_eq!(
                painted_fills(cx, "page-back"),
                vec![],
                "{name}, {at}: at rest"
            );
            cx.simulate_mouse_move(end, None, Modifiers::default());
            draw(cx);
            assert_eq!(
                painted_fills(cx, "page-back"),
                vec![hover],
                "{name}, {at}: hovered at the slot's end"
            );
            cx.simulate_click(end, Modifiers::default());
            settle(&app, cx).await;
            assert!(
                app.read_with(cx, |app, _| app.mode == WorkspaceMode::History),
                "{name}, {at}: a click at the slot's end goes back"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// What [`changes_badge_ring`] reads from the compact Changes count.
#[derive(Debug)]
struct BadgeRingProbe {
    /// The fills of the quads at the count's outer bounds: its cut-out.
    cutouts: Vec<gpui_kit::Background>,
    /// How many quads at those bounds draw a border, whose fill GPUI
    /// paints out to the outer edge beneath it.
    borders: usize,
    /// Each quad filled with the accent that meets the count's bounds, as
    /// its inset from them on the left, top, right and bottom.
    pills: Vec<[f32; 4]>,
    /// Whether every such quad is painted after the cut-out, inside it.
    pills_above: bool,
    /// The colour the quads painted before the count composite to just
    /// inside the cut-out's band at its left, mid-height: what the
    /// cut-out covers.
    beneath: u32,
}

/// The compact Changes count as the last frame painted it, with its pill
/// in the palette's `accent`.
fn changes_badge_ring(cx: &mut VisualTestContext, accent: u32) -> BadgeRingProbe {
    let badge = cx.debug_bounds("changes-count-badge").expect("the count");
    let ring = appearance::ui_size(CHANGES_BADGE_RING);
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let device = |logical: Pixels| logical.as_f32() * scale;
        let near = |device: gpui_kit::ScaledPixels, logical: Pixels| {
            (device.as_f32() - logical.as_f32() * scale).abs() < 0.5
        };
        let quads = window.painted_quads();
        let at_badge = |quad: &&gpui_kit::Quad| {
            near(quad.bounds.left(), badge.left())
                && near(quad.bounds.top(), badge.top())
                && near(quad.bounds.right(), badge.right())
                && near(quad.bounds.bottom(), badge.bottom())
        };
        let cutouts = quads
            .iter()
            .filter(at_badge)
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| quad.background)
            .collect::<Vec<_>>();
        let borders = quads
            .iter()
            .filter(at_badge)
            .filter(|quad| {
                let widths = quad.border_widths;
                quad.border_color.a > 0.
                    && [widths.left, widths.top, widths.right, widths.bottom]
                        .into_iter()
                        .any(|width| width.as_f32() > 0.)
            })
            .count();
        let accent = gpui_kit::Background::from(rgb(accent));
        let meets = |quad: &gpui_kit::Quad| {
            quad.background == accent
                && quad.bounds.left().as_f32() < device(badge.right())
                && quad.bounds.right().as_f32() > device(badge.left())
                && quad.bounds.top().as_f32() < device(badge.bottom())
                && quad.bounds.bottom().as_f32() > device(badge.top())
        };
        let pills = quads
            .iter()
            .filter(|quad| meets(quad))
            .map(|quad| {
                [
                    quad.bounds.left().as_f32() - device(badge.left()),
                    quad.bounds.top().as_f32() - device(badge.top()),
                    device(badge.right()) - quad.bounds.right().as_f32(),
                    device(badge.bottom()) - quad.bounds.bottom().as_f32(),
                ]
                .map(|inset| inset / scale)
            })
            .collect::<Vec<_>>();
        let first = quads
            .iter()
            .position(|quad| at_badge(&quad))
            .expect("the count's quads");
        let pills_above = quads[..=first].iter().all(|quad| !meets(quad));
        let (x, y) = (
            (badge.left() + ring * 0.5).as_f32() * scale,
            badge.center().y.as_f32() * scale,
        );
        let contains = |area: gpui_kit::Bounds<gpui_kit::ScaledPixels>| {
            x >= area.left().as_f32()
                && x < area.right().as_f32()
                && y >= area.top().as_f32()
                && y < area.bottom().as_f32()
        };
        let beneath = quads[..first]
            .iter()
            .filter(|quad| contains(quad.bounds) && contains(quad.content_mask.bounds))
            .fold(0, |surface, quad| {
                let (area, widths) = (quad.bounds, quad.border_widths);
                let in_border = x < area.left().as_f32() + widths.left.as_f32()
                    || x >= area.right().as_f32() - widths.right.as_f32()
                    || y < area.top().as_f32() + widths.top.as_f32()
                    || y >= area.bottom().as_f32() - widths.bottom.as_f32();
                let layer = if in_border && quad.border_color.a > 0. {
                    quad.border_color
                } else if let Some(fill) = quad.background.as_solid() {
                    fill
                } else {
                    return surface;
                };
                appearance::composite(layer.to_rgb(), surface)
            });
        BadgeRingProbe {
            cutouts,
            borders,
            pills,
            pills_above,
            beneath,
        }
    })
}

/// Checks the compact Changes count as the last frame painted it: inside
/// its toggle, a cut-out of the colour beneath it, to a channel step for
/// the blend, is the outermost shape at its bounds, with no border whose
/// fill would reach past it, and the accent pill is painted after it,
/// its 14 px whole and inset from the cut-out's edge by the ring's 1–2
/// px on every side, so nothing of the pill's antialiased edge shows
/// past the cut-out. Returns the cut-out's colour.
fn assert_badge_cut_out(cx: &mut VisualTestContext, at: &str, p: appearance::Palette) -> u32 {
    let same = |a: u32, b: u32| {
        [16, 8, 0]
            .into_iter()
            .all(|shift| ((a >> shift) & 0xff).abs_diff((b >> shift) & 0xff) <= 1)
    };
    let badge = cx.debug_bounds("changes-count-badge").expect("the count");
    let toggle = cx.debug_bounds("changes-tab").unwrap();
    assert!(
        badge.left() >= toggle.left()
            && badge.right() <= toggle.right()
            && badge.top() >= toggle.top()
            && badge.bottom() <= toggle.bottom(),
        "{at}: badge {badge:?} inside {toggle:?}"
    );
    let probe = changes_badge_ring(cx, p.accent);
    let [cutout] = probe.cutouts.as_slice() else {
        panic!("{at}: one cut-out at the count's bounds: {probe:?}");
    };
    let color = appearance::packed(cutout.as_solid().expect("a solid cut-out"));
    assert!(
        color != p.accent && same(color, probe.beneath),
        "{at}: the outermost shape {color:06x} is the fill beneath it, {:06x}, not the \
         accent pill: {probe:?}",
        probe.beneath
    );
    assert_eq!(probe.borders, 0, "{at}: no bordered quad: {probe:?}");
    let [insets] = probe.pills.as_slice() else {
        panic!("{at}: one accent pill: {probe:?}");
    };
    assert!(
        probe.pills_above && insets.iter().all(|inset| (1. ..=2.).contains(inset)),
        "{at}: the pill lies inside the cut-out, 1–2 px from its edge all round: {probe:?}"
    );
    let pill = badge.size.height - px(insets[1] + insets[3]);
    assert!(
        pill >= appearance::ui_size(14.) - px(0.5),
        "{at}: the pill keeps its 14 px, to layout's half-pixel snapping, inside the \
         cut-out: {pill:?} in {badge:?}"
    );
    color
}

/// The compact Changes count is cut out of the glyph it overlaps: its
/// accent pill keeps its 14 px inside a cut-out that stays inside the
/// toggle, filled with the colour the count sits on, so it reads as a cut
/// in that fill rather than a halo around the pill
/// ([`assert_badge_cut_out`]). In every palette with the toggle selected
/// in Changes, and in Midnight and Daylight also selected and hovered,
/// and in History on the toggle group's fill at rest, hovered and
/// pressed.
#[gpui::test]
async fn compact_changes_badge_is_ringed_in_the_fill_beneath(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let check = assert_badge_cut_out;

    let away = |cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
    };
    // On the toggle, clear of the count at its trailing corner.
    let on_toggle = |cx: &mut VisualTestContext| {
        let toggle = cx.debug_bounds("changes-tab").unwrap();
        point(toggle.left() + px(3.), toggle.center().y)
    };
    for (name, palette) in appearance::test_palettes() {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        away(cx);
        let ring = check(cx, &format!("{name}, selected"), palette);
        assert_eq!(ring, palette.selected, "{name}: the selected toggle's fill");
    }
    for theme in [
        crate::appearance::ThemeChoice::Midnight,
        crate::appearance::ThemeChoice::Daylight,
    ] {
        cx.update(|_, cx| theme.apply(None, cx));
        let p = cx.update(|_, cx| palette(cx));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        settle(&app, cx).await;
        away(cx);
        assert_eq!(check(cx, &format!("{theme:?}, selected"), p), p.selected);
        let point = on_toggle(cx);
        cx.simulate_mouse_move(point, None, Modifiers::default());
        draw(cx);
        assert_eq!(
            check(cx, &format!("{theme:?}, selected and hovered"), p),
            p.row_hover(true)
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
        settle(&app, cx).await;
        away(cx);
        let rest = check(cx, &format!("{theme:?}, at rest"), p);
        assert_eq!(rest, p.subtle, "{theme:?}: the toggle group's fill");
        cx.simulate_mouse_move(point, None, Modifiers::default());
        draw(cx);
        let hovered = check(cx, &format!("{theme:?}, hovered"), p);
        assert_ne!(
            hovered, rest,
            "{theme:?}: the hover lifts the ring with the toggle"
        );
        cx.simulate_mouse_down(point, gpui_kit::MouseButton::Left, Modifiers::default());
        draw(cx);
        let pressed = check(cx, &format!("{theme:?}, pressed"), p);
        assert_ne!(
            pressed, hovered,
            "{theme:?}: the press moves the ring with the toggle"
        );
        cx.simulate_mouse_up(point, gpui_kit::MouseButton::Left, Modifiers::default());
        settle(&app, cx).await;
        assert!(
            app.read_with(cx, |app, _| app.mode == WorkspaceMode::Working),
            "{theme:?}: the press selects Changes"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Nothing of the compact Changes count's accent pill shows past its
/// cut-out, where a half-pixel fringe of it once did (1.23:1 against the
/// toggle group's fill in Braden, 1.43:1 in Midnight): in Midnight and
/// Braden, in Changes, where the toggle is selected, and in History, on
/// the group's fill, the cut-out is the outermost shape
/// ([`assert_badge_cut_out`]) wherever the chrome is compact, as at 18
/// pt in a 461 × 490 window, at scale factors 1 and 2, where the ring
/// and the pill each round to whole device pixels. The toggle keeps its
/// name with the count, "Changes · 3". Where the full header stays, as
/// at the default size in 461 × 490 and 640 × 680 windows, its Changes
/// tab reads the count and no badge is drawn.
#[gpui::test]
async fn compact_changes_badge_shows_nothing_past_its_cut_out(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    for (theme, scale) in [
        crate::appearance::ThemeChoice::Midnight,
        crate::appearance::ThemeChoice::Daylight,
    ]
    .into_iter()
    .flat_map(|theme| [(theme, 1.), (theme, 2.)])
    {
        cx.update(|_, cx| theme.apply(None, cx));
        let p = cx.update(|_, cx| palette(cx));
        for (text, width, height) in [
            (13, 461., 490.),
            (13, 640., 680.),
            (18, 461., 490.),
            (18, 640., 680.),
        ] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            // A resize takes the test window's own factor, 2.
            cx.simulate_resize(size(px(width), px(height)));
            cx.update(|window, _| window.set_scale_factor(scale));
            for history in [false, true] {
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        if history {
                            app.show_history(window, cx)
                        } else {
                            app.show_working(window, cx)
                        }
                    })
                });
                settle(&app, cx).await;
                cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
                COMPACT_LABELS.with(|names| names.borrow_mut().clear());
                draw(cx);
                let at = format!(
                    "{theme:?} in {} at {text} pt in {width} × {height} at {scale}x",
                    if history { "History" } else { "Changes" }
                );
                let compact = cx.update(|window, cx| app.read(cx).chrome(window, cx));
                assert!(
                    compact.is_compact() || (text, width) != (18, 461.),
                    "{at}: the compact chrome"
                );
                if !compact.is_compact() {
                    assert!(
                        cx.debug_bounds("changes-count-badge").is_none(),
                        "{at}: no badge beside the full tab"
                    );
                    continue;
                }
                let cutout = assert_badge_cut_out(cx, &at, p);
                let fill = if history { p.subtle } else { p.selected };
                assert_eq!(cutout, fill, "{at}: the fill the count sits on");
                assert_eq!(
                    COMPACT_LABELS.with(|names| names.borrow().get("changes-tab").cloned()),
                    Some("Changes · 3".into()),
                    "{at}: the toggle's name"
                );
            }
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(2.);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
}
