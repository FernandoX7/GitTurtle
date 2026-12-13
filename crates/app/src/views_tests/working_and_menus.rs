use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

/// The Working Changes header's count leaves with its "Changes" label:
/// alone it would repeat the count the Changes tab reads above it. At
/// 18 pt in a 461 × 1400 window the inspector has room for neither, and
/// the header holds only Actions and Refresh, where it showed a lone
/// "3"; at 560 × 1400 and at the default size the count follows its
/// label. (Shorter, at 18 pt the header gives way to the controls' one
/// row before the composer's one-line description would.)
#[gpui::test]
async fn working_header_count_leaves_with_its_label(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    for (text, width, height) in [(18, 461., 1400.), (18, 560., 1400.), (13, 1000., 680.)] {
        let at = format!("{text} pt at {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert!(cx.debug_bounds("working-header").is_some(), "{at}");
        let label = cx.debug_bounds("working-header-label");
        let count = cx.debug_bounds("working-header-count");
        assert_eq!(
            label.is_some(),
            count.is_some(),
            "{at}: {label:?}, {count:?}"
        );
        if let (Some(label), Some(count)) = (label, count) {
            assert!(
                count.left() >= label.right(),
                "{at}: the count follows its label"
            );
        }
        if width == 461. {
            assert!(count.is_none(), "{at}: no lone count");
            assert!(cx.debug_bounds("changes-tab").is_some());
            assert_eq!(
                app.read_with(cx, |app, _| app.changes_label()),
                "Changes · 3"
            );
        } else {
            assert!(count.is_some(), "{at}: the count beside its label");
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The compact chrome's breakpoint counts Compare's need as well as
/// History's: wherever the full chrome is drawn, Compare shows three
/// whole diff lines, at the default and 18 pt interface sizes and code
/// at 12 and 24 pt, and at 13 pt with 24 pt code a 461 × 462 window,
/// where History alone would keep the full chrome, takes the compact
/// one. With the header's profile picker 28 px tall the full chrome
/// holds there from 469 px tall, and History alone would keep it from
/// 457, each 8 px lower than with the 36 px picker, which put the window
/// between them at 470. In a narrow column the text modes keep one row
/// as a menu named by the current mode, which chooses another.
#[gpui::test]
async fn the_chrome_breakpoint_keeps_compare_diff_lines(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 60)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    for (text, code) in [(13, 12), (13, 24), (18, 12), (18, 24)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, code, window, cx));
        // Bisect the exact height in `380..=700` where full chrome begins
        // (`!chrome.is_compact()`), then check across the breakpoint and up
        // to 700 px.
        let mut is_full = |h: u16| -> bool {
            cx.simulate_resize(size(px(461.), px(h as f32)));
            draw(cx);
            !predicted_chrome(&app, cx).1.is_compact()
        };
        let mut heights = vec![380u16, 550, 700];
        let full_380 = is_full(380);
        let full_700 = is_full(700);
        if full_380 != full_700 {
            let (mut lo, mut hi) = (380u16, 700u16);
            while hi - lo > 1 {
                let mid = lo + (hi - lo) / 2;
                if is_full(mid) == full_380 {
                    lo = mid;
                } else {
                    hi = mid;
                }
            }
            heights.extend([lo, hi, (hi + 1).min(700), (hi + 3).min(700)]);
        }
        heights.sort_unstable();
        heights.dedup();
        for height in heights.into_iter().rev() {
            let height = height as f32;
            cx.simulate_resize(size(px(461.), px(height)));
            draw(cx);
            let (_, chrome) = predicted_chrome(&app, cx);
            if !chrome.is_compact() {
                let lines = visible_diff_lines(&app, cx, height);
                assert!(
                    lines >= 3.,
                    "{lines} diff lines under the full chrome, {text}/{code} pt at 461 × {height}"
                );
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 24, window, cx));
    cx.simulate_resize(size(px(461.), px(462.)));
    draw(cx);
    let ((header, actions), chrome) = predicted_chrome(&app, cx);
    let (room, history) = cx.update(|window, cx| {
        let tabs = window.pixel_snap(repository_tabs::tab_strip_height(window, cx));
        let status = window.pixel_snap(appearance::ui_size(26.));
        (
            body_size(window).height - tabs - status - header - actions,
            app.read(cx).history_minimum(window),
        )
    });
    assert!(
        chrome.is_compact() && room >= history,
        "{chrome:?} with {room:?} left beside History's {history:?}"
    );
    assert!(visible_diff_lines(&app, cx, 462.) >= 3.);

    // At 18 pt the modes are one menu; choosing Split from it.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(cx.debug_bounds("Split").is_none());
    let menu = cx.debug_bounds("text-mode-menu").expect("the modes' menu");
    let toolbar = cx.debug_bounds("compare-toolbar").unwrap();
    let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
    assert!(
        toolbar.size.height <= control * 2. + px(20.),
        "the toolbar takes two rows: {toolbar:?}"
    );
    cx.simulate_click(menu.center(), Modifiers::default());
    draw(cx);
    cx.simulate_keystrokes("down down enter");
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.text_mode == TextMode::Split));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Blame keeps its own artwork beside the profile's person: at 18 pt in a
/// 461 × 490 window Compare shows Blame as an icon and the compact
/// header the profile as one, and the two draw different icons, which
/// the app's assets hold as different artwork.
#[gpui::test]
async fn blame_and_the_profile_draw_different_icons(cx: &mut TestAppContext) {
    let script = history_script(2, 40).replace("notes.txt", "note.txt");
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    CONTROL_ICONS.with(|icons| icons.borrow_mut().clear());
    draw(cx);
    let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
    for selector in ["open-blame", "profile-button"] {
        let bounds = cx.debug_bounds(selector).expect(selector);
        assert_eq!(bounds.size.width, control, "{selector} is an icon");
    }
    let icons = CONTROL_ICONS.with(|icons| icons.borrow().clone());
    let (blame, profile) = (
        icons.get("open-blame").expect("Blame's icon").clone(),
        icons.get("profile").expect("the profile's icon").clone(),
    );
    assert_eq!(
        profile.as_ref(),
        "icons/user.svg",
        "the profile keeps the person"
    );
    assert_ne!(blame, profile, "Blame and the profile share an icon");
    let artwork = |path: &SharedString| {
        crate::Assets
            .load(path)
            .unwrap()
            .unwrap_or_else(|| panic!("{path} is an app asset"))
            .into_owned()
    };
    assert_ne!(
        artwork(&blame),
        artwork(&profile),
        "{blame} repeats {profile}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The text modes' menu, on a row of its own below the path, starts its
/// label at the path's left edge: at 18 pt in a 461 × 490 window "Diff"
/// stood 14 px right of the path, the transparent button's padding. The
/// menu gives that inset back to the toolbar's padding, and its focus
/// ring keeps its room inside the column.
#[gpui::test]
async fn narrow_mode_menu_label_starts_with_the_path(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert_eq!(
        COMPACT_LABELS.with(|names| names.borrow().get("text-mode-menu").cloned()),
        Some("Comparison mode: Diff".into())
    );
    let menu = cx.debug_bounds("text-mode-menu").expect("the modes' menu");
    let path = cx.debug_bounds("preview-file-path").unwrap();
    let toolbar = cx.debug_bounds("compare-toolbar").unwrap();
    assert!(
        menu.top() >= path.bottom(),
        "a row of its own: {menu:?} below {path:?}"
    );
    let label = menu.left() + appearance::ui_size(TEXT_MODE_MENU_INSET);
    assert!(
        (label - path.left()).abs() < px(0.5),
        "Diff starts at {label:?}, the path at {:?}",
        path.left()
    );
    let room = cx.read(appearance::button_ring_room);
    assert!(
        menu.left() - room >= toolbar.left(),
        "the ring's room {room:?} left of {menu:?} inside {toolbar:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A path too long for its room is elided in its middle, as macOS elides
/// a path, so its top directory and its file name stay: the nearest
/// whole directories between them where they fit, else none, else as
/// much of the top directory's start as fits, down to "…/" and the name;
/// where not even that fits, the name alone, itself elided in its middle,
/// keeping its start and its extension. Measured a pixel per character.
#[test]
fn a_long_path_keeps_its_top_directory_and_file_name() {
    let tail =
        |path: &str, room: f32| path_tail(path, px(room), |text| px(text.chars().count() as f32));
    assert_eq!(tail("src/app/views.rs", 16.), "src/app/views.rs");
    let deep = "crates/app/src/components/views.rs";
    assert_eq!(tail(deep, 33.), "crates/…/src/components/views.rs");
    assert_eq!(tail(deep, 31.), "crates/…/components/views.rs");
    assert_eq!(tail(deep, 27.), "crates/…/views.rs");
    let path = "crates/app/src/views.rs";
    assert_eq!(tail(path, 22.), "crates/…/src/views.rs");
    assert_eq!(tail(path, 20.), "crates/…/views.rs");
    assert_eq!(tail(path, 16.), "crate…/views.rs");
    assert_eq!(tail(path, 13.), "cra…/views.rs");
    assert_eq!(tail(path, 10.), "…/views.rs");
    assert_eq!(tail(path, 9.), "views.rs");
    assert_eq!(tail(path, 7.), "vi…s.rs");
    assert_eq!(tail(path, 4.), "views.rs", "left to the line's elision");
    assert_eq!(tail("assets/turtle.png", 15.), "ass…/turtle.png");
    assert_eq!(tail("assets/turtle.png", 12.), "…/turtle.png");
    assert_eq!(tail("assets/turtle.png", 11.), "turtle.png");
    // An absolute path's root stays with its top directory, as the
    // header's repository path keeps "/tmp".
    let absolute = "/tmp/gitturtle-evidence/compact";
    assert_eq!(tail(absolute, 14.), "/tmp/…/compact");
    assert_eq!(tail(absolute, 12.), "/tm…/compact");
    assert_eq!(tail("/tmp/ab/b/compact", 16.), "/tmp/…/b/compact");
    // A name alone keeps its start, the larger half, and its extension.
    assert_eq!(
        tail("RepositoryNavigationSidebar.tsx", 20.),
        "Reposito…Sidebar.tsx"
    );
    assert_eq!(tail("README.md", 6.), "R…E.md");
    assert_eq!(
        tail(".gitignore", 6.),
        ".gi…re",
        "a dot file has no extension"
    );
    assert_eq!(tail("README.md", 4.), "README.md");
    // A name that is not UTF-8 keeps the replacement characters its
    // display shows, cut only at character boundaries.
    let lossy = "pl\u{FFFD}\u{FFFD}an/na\u{FFFD}ve.rs";
    assert_eq!(tail(lossy, 13.), "pl\u{FFFD}…/na\u{FFFD}ve.rs");
    assert_eq!(
        tail("n\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}e.rs", 8.),
        "n\u{FFFD}…\u{FFFD}e.rs"
    );
    // Cuts fall between graphemes: a combining accent stays on its
    // letter, in a directory and in a name, and a flag stays whole.
    assert_eq!(tail("Re\u{301}sume\u{301}s/cv.pdf", 10.), "R…/cv.pdf");
    assert_eq!(
        tail("Re\u{301}sume\u{301}-final-draft.pdf", 9.),
        "Re\u{301}…t.pdf"
    );
    assert_eq!(
        tail(
            "\u{1F1EF}\u{1F1F5}\u{1F1FA}\u{1F1F8}\u{1F1EB}\u{1F1F7}.png",
            7.
        ),
        "\u{1F1EF}\u{1F1F5}….png"
    );
}

/// The header's path never drops its directory, since the name line
/// above it shows the name: where "…/" and its last component no longer
/// fit, the top directory stays whole and the component is elided in its
/// middle in the room left, "…/" standing for any directories between,
/// down to "…/" and the elided component, and only past that the
/// component alone; a path whose directory `path_tail` keeps is
/// unchanged. Measured a pixel per character. The component alone,
/// elided, read as a second elided name and lost "/tmp".
#[test]
fn the_headers_path_keeps_its_directory_where_its_name_overflows() {
    let location = |path: &str, room: f32| {
        location_tail(path, px(room), |text| px(text.chars().count() as f32))
    };
    let tmp = "/tmp/gitturtle-evidence-qa87";
    assert_eq!(location(tmp, 28.), tmp);
    assert_eq!(location(tmp, 20.), "/tmp/gitturt…ce-qa87");
    assert_eq!(location(tmp, 7.), "/tmp/g…");
    assert_eq!(location(tmp, 6.), "…/gi…7");
    assert_eq!(location(tmp, 3.), "g…7", "past that, the component alone");
    let deep = "/home/fernando/projects/a-very-long-repository-name";
    assert_eq!(location(deep, 25.), "/home/…/a-very-l…ory-name");
    // Where the component fits whole but not after "…/", "…/" stays and
    // the component gives way, so the line still reads as a path.
    assert_eq!(location("/tmp/ab/compact", 9.), "…/compact");
    assert_eq!(location("/tmp/ab/compact", 8.), "…/com…ct");
    // What `path_tail` already keeps a directory in stays as it is.
    let kept = "/tmp/gitturtle-evidence/compact";
    assert_eq!(location(kept, 14.), "/tmp/…/compact");
    assert_eq!(location(kept, 12.), "/tm…/compact");
    assert_eq!(
        location("A clearer view of your code", 30.),
        "A clearer view of your code"
    );
}

/// The header's repository name and path, too long for their room, are
/// elided in their middle, so what tells two tabs apart stays: at 461
/// and 1000 px wide, at 13 and 18 pt, the name keeps its start and its
/// end ("sysp…mod"), and the full header's path its top directory and
/// its last component ("/tmp/…/compact"), each measured as laid out and
/// fitting the line it is drawn in, so the line's own elision cuts
/// nothing more. Both ended in an ellipsis, "sysprev…" and
/// "/tmp/gitturtle-evi…", cutting the part that tells tabs apart.
#[gpui::test]
async fn the_headers_name_and_path_keep_both_ends(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, git, window};
    let fixture = tempfile::tempdir().unwrap();
    let parent = fixture
        .path()
        .join("gitturtle-evidence-2026-11-02-header-elision");
    std::fs::create_dir_all(&parent).unwrap();
    let repo = fixture_repository(parent.join("compact"));
    git(
        repo.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let (app, cx) = window(cx, &repo);
    let path = app.read_with(cx, |app, _| app.path.clone().expect("the repository"));
    let whole = path.display().to_string();
    let top = format!("/{}", whole[1..].split('/').next().unwrap());
    const NAME: &str = "sysprev-model-compare-fixture";
    app.update(cx, |app, cx| {
        app.project_names.insert(path.clone(), NAME.into());
        cx.notify();
    });
    let measure = |cx: &mut VisualTestContext, text: &str, size: f32, weight: FontWeight| {
        cx.update(|window, _| {
            laid_out_text_width(
                shaped_width(text, appearance::ui_text(size), weight, window),
                window,
            )
        })
    };
    let mut seen = (false, false);
    for (width, height) in [(461., 490.), (1000., 680.)] {
        for text in [13, 18] {
            let at = format!("{text} pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            draw(cx);
            let (name, shown) = HEADER_SHOWN
                .with(|kept| kept.borrow().clone())
                .expect("the header is drawn");
            if name.as_ref() != NAME {
                seen.0 = true;
                let (front, back) = name
                    .split_once('…')
                    .unwrap_or_else(|| panic!("{at}: {name:?} is elided in its middle"));
                assert!(
                    NAME.starts_with(front)
                        && NAME.ends_with(back)
                        && !back.is_empty()
                        && front.len() >= back.len(),
                    "{at}: {name:?} keeps the name's start, the larger half, and its end"
                );
            }
            // The compact row shows the name alone, in its room.
            let Some(line) = cx.debug_bounds("repository-path") else {
                let heading = cx.debug_bounds("repository-heading").expect("the name");
                let drawn = measure(cx, &name, 14., FontWeight::SEMIBOLD);
                assert!(
                    drawn <= heading.size.width + px(0.01),
                    "{at}: {name:?}, {drawn:?} wide, fits the compact name {heading:?}"
                );
                continue;
            };
            let room = line.size.width - px(ELLIPSIS_SLACK) + px(0.01);
            for (text, size, weight, selector) in [
                (&name, 14., FontWeight::SEMIBOLD, "repository-name"),
                (&shown, 11., FontWeight::NORMAL, "repository-path"),
            ] {
                let drawn = measure(cx, text, size, weight);
                let box_width = cx.debug_bounds(selector).unwrap().size.width;
                assert!(
                    drawn <= box_width - px(ELLIPSIS_SLACK) + px(0.01),
                    "{at}: {text:?}, {drawn:?} wide, fits its line, {box_width:?}"
                );
            }
            if shown.as_ref() != whole {
                seen.1 = true;
                let kept = format!("{top}/…/compact");
                let fits = measure(cx, &kept, 11., FontWeight::NORMAL) <= room;
                assert!(
                    shown.ends_with("…/compact")
                        && if fits {
                            shown.as_ref() == kept
                        } else {
                            top.starts_with(shown.trim_end_matches("…/compact"))
                        },
                    "{at}: {shown:?} keeps {top} and compact, as {kept:?} where it fits"
                );
            }
        }
    }
    assert!(
        seen.0 && seen.1,
        "the walk elides the name and the path: {seen:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The header's path line keeps its top directory where its last
/// component alone overflows the line, since the name line above shows
/// the name: in 461 × 490 and 1000 × 680 windows at 13 and 18 pt, a
/// repository whose own directory's name is longer than the line shows
/// its top directory, "…" for the directories between, and that name
/// elided in its middle, its start and its end kept, fitting its line.
/// It showed the name alone, elided as the name line above it was, and
/// lost "/tmp".
#[gpui::test]
async fn the_headers_path_keeps_its_directory_beneath_a_long_name(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, git, window};
    const LONG: &str = "gitturtle-evidence-2026-11-02-a-repository-named-longer-than-its-line";
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture_repository(fixture.path().join(LONG));
    git(
        repo.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let (app, cx) = window(cx, &repo);
    let whole = app.read_with(cx, |app, _| {
        app.path
            .as_ref()
            .expect("the repository")
            .display()
            .to_string()
    });
    let top = format!("/{}", whole[1..].split('/').next().unwrap());
    let prefix = if whole[top.len()..].matches('/').count() > 1 {
        format!("{top}/…/")
    } else {
        format!("{top}/")
    };
    let mut seen = [false; 2];
    for (width, height) in [(461., 490.), (1000., 680.)] {
        for (at_size, text) in [13, 18].into_iter().enumerate() {
            let at = format!("{text} pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            draw(cx);
            // The compact row shows the name alone.
            let Some(line) = cx.debug_bounds("repository-path") else {
                continue;
            };
            let (_, shown) = HEADER_SHOWN
                .with(|kept| kept.borrow().clone())
                .expect("the header is drawn");
            let rest = shown
                .strip_prefix(prefix.as_str())
                .unwrap_or_else(|| panic!("{at}: {shown:?} keeps {prefix:?}"));
            let (front, back) = rest
                .split_once('…')
                .unwrap_or_else(|| panic!("{at}: {shown:?} elides the name in its middle"));
            assert!(
                LONG.starts_with(front)
                    && LONG.ends_with(back)
                    && !front.is_empty()
                    && !back.is_empty(),
                "{at}: {shown:?} keeps the name's start and its end"
            );
            let drawn = cx.update(|window, _| {
                laid_out_text_width(
                    shaped_width(&shown, appearance::ui_text(11.), FontWeight::NORMAL, window),
                    window,
                )
            });
            assert!(
                drawn <= line.size.width - px(ELLIPSIS_SLACK) + px(0.01),
                "{at}: {shown:?}, {drawn:?} wide, fits its line, {line:?}"
            );
            seen[at_size] = true;
        }
    }
    assert_eq!(
        seen,
        [true, true],
        "the walk draws the path line at 13 and 18 pt"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A frame drawn again with nothing changed finds the header's name and
/// path where they were kept, measuring nothing and allocating nothing
/// to find them, in 461 × 490 and 1000 × 680 windows at 13 and 18 pt,
/// the compact row (18 pt in the narrower) and the full header; a new
/// name for the project is measured once and shows. Looked up by the
/// name and the path line built as owned strings, a steady frame made
/// two allocations to find what it had kept.
#[gpui::test]
async fn a_steady_frame_finds_the_headers_identity_without_measuring_or_allocating(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::{draw, git, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture_repository(fixture.path().join("steady"));
    git(
        repo.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "First"],
    );
    let (app, cx) = window(cx, &repo);
    let path = app.read_with(cx, |app, _| app.path.clone().expect("the repository"));
    let drawn = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        IDENTITY_LOOKUPS.get()
    };
    let frame = |cx: &mut VisualTestContext| {
        IDENTITY_LOOKUPS.set((0, 0, 0));
        drawn(cx)
    };
    let mut rows = Vec::new();
    for (width, height) in [(461., 490.), (1000., 680.)] {
        for text in [13, 18] {
            let at = format!("{text} pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            rows.push(cx.debug_bounds("repository-path").is_none());
            let (lookups, measured, allocations) = frame(cx);
            assert!(lookups > 0, "{at}: the frame draws the header's identity");
            assert_eq!(
                (measured, allocations),
                (0, 0),
                "{at}: a steady frame measures nothing and allocates nothing to find \
                 the identity"
            );
            let renamed = format!("R{text}");
            IDENTITY_LOOKUPS.set((0, 0, 0));
            app.update(cx, |app, cx| {
                app.project_names.insert(path.clone(), renamed.clone());
                cx.notify();
            });
            let (_, measured, _) = drawn(cx);
            assert_eq!(measured, 1, "{at}: a new name is measured once");
            let (name, _) = HEADER_SHOWN
                .with(|kept| kept.borrow().clone())
                .expect("the header is drawn");
            assert_eq!(name.as_ref(), renamed, "{at}: the new name shows");
            assert_eq!(frame(cx).1, 0, "{at}: and is then kept");
            app.update(cx, |app, cx| {
                app.project_names.remove(&path);
                cx.notify();
            });
        }
    }
    // The compact row draws at 18 pt in the narrow window; 13 pt keeps
    // the full header there.
    assert_eq!(
        rows,
        [false, true, false, false],
        "the compact row and the full header are each drawn"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Compare's path in a 461 × 490 half tile at 13 and 18 pt: a path too
/// long for its room is elided in its middle, as macOS elides a path, so
/// its top directory, or as much of its start as fits, and its file name
/// stay, where the line's own start elision showed
/// "…avigationSidebar.tsx" with no directory and then "…/" and the name
/// with none either. Where "…/" and the name do not fit beside File
/// actions, the name alone shows, elided in its middle where it does not
/// fit either, keeping its start and its extension, where its start was
/// cut. The toolbar is as tall as Compare's minimum
/// (`compare_toolbar_minimum`) counts for every path. The shown text fits
/// its box; the whole path stays the accessible name, and a name that is
/// not UTF-8 shows the replacement characters its display does.
#[gpui::test]
async fn a_long_compare_path_keeps_its_top_directory_and_file_name(cx: &mut TestAppContext) {
    const DIRECTORY: &str = "src/components/navigation/";
    let names = [
        "Repository.tsx",
        "RepositoryNav.tsx",
        "RepositoryNavigat.tsx",
        "RepositoryNavigation.tsx",
        "RepositoryNavigationSi.tsx",
        "RepositoryNavigationSide.tsx",
        "RepositoryNavigationSidebar.tsx",
    ];
    let mut script = String::from(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 10\nlong paths\n",
    );
    let mut paths: Vec<String> = names
        .iter()
        .map(|name| format!("{DIRECTORY}{name}"))
        .collect();
    paths.push("crates/app/src/components/views.rs".into());
    for path in &paths {
        script.push_str(&format!("M 100644 inline {path}\ndata 5\ntext\n\n"));
    }
    // "src/plan\xe9/components/na\xefve.rs", its bytes not UTF-8.
    script.push_str(
        "M 100644 inline \"src/plan\\351/components/na\\357ve.rs\"\ndata 5\ntext\n\ndone\n",
    );
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    let files = app.read_with(cx, |app, _| app.files.len());
    assert_eq!(files, paths.len() + 1);
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        let (mut cut, mut elided) = (0, 0);
        for index in 0..files {
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(index, window, cx)));
            settle(&app, cx).await;
            COMPARE_PATH_SHOWN.with(|shown| shown.borrow_mut().take());
            draw(cx);
            let (shown, whole) = COMPARE_PATH_SHOWN
                .with(|shown| shown.borrow().clone())
                .expect("the path drawn");
            let display = app.read_with(cx, |app, _| app.files[index].path().display().to_string());
            let at = format!("{display:?} at {text} pt");
            assert_eq!(whole.as_ref(), display, "{at}: the whole path is its name");
            let measure = |cx: &mut VisualTestContext, line: &str| {
                cx.update(|window, _| {
                    shaped_width(line, appearance::ui_text(12.), FontWeight::MEDIUM, window)
                })
            };
            let path = cx.debug_bounds("preview-file-path").unwrap();
            let toolbar = cx.debug_bounds("compare-toolbar").unwrap();
            let minimum = cx.update(|window, cx| app.read(cx).compare_toolbar_minimum(window, cx));
            assert!(
                (toolbar.size.height - minimum).abs() <= px(0.5),
                "{at}: the toolbar {toolbar:?} is as tall as Compare's minimum counts, {minimum:?}"
            );
            let slash = display.rfind('/').unwrap();
            let name = &display[slash..];
            let top = &display[..display.find('/').unwrap()];
            let least = format!("…{name}");
            let fits = |cx: &mut VisualTestContext, line: &str| {
                measure(cx, line) <= path.size.width + px(0.5)
            };
            if fits(cx, &least) {
                assert!(shown.ends_with(name), "{at}: {shown:?} keeps {name:?}");
                assert!(fits(cx, &shown), "{at}: {shown:?} fits {path:?}");
                if shown.as_ref() != display {
                    elided += 1;
                    // Before "…" stands the top directory, or its start.
                    let (head, _) = shown.split_once('…').expect("an ellipsis");
                    assert!(
                        head == format!("{top}/") || top.starts_with(head),
                        "{at}: {shown:?} keeps {top:?} or its start"
                    );
                    if shown.as_ref() == least {
                        let first = top.chars().next().unwrap();
                        let more = format!("{first}…{name}");
                        assert!(
                            measure(cx, &more) > path.size.width,
                            "{at}: {shown:?} where {more:?} fits {path:?}"
                        );
                    }
                }
            } else {
                // The name alone, its start and its extension kept.
                let alone = &name[1..];
                let extension = &alone[alone.rfind('.').unwrap()..];
                let first = alone.chars().next().unwrap();
                assert!(
                    !shown.contains('/') && shown.starts_with(first) && shown.ends_with(extension),
                    "{at}: {shown:?} keeps the start and {extension:?} of {alone:?}"
                );
                assert!(fits(cx, &shown), "{at}: {shown:?} fits {path:?}");
                cut += 1;
            }
            if let Some(menu) = cx.debug_bounds("file-actions-menu") {
                assert!(
                    menu.top() < path.bottom() && menu.left() >= path.right() - px(0.5),
                    "{at}: File actions {menu:?} stays beside the path {path:?}"
                );
            }
        }
        assert!(
            cut > 0,
            "at {text} pt a name was elided beside File actions"
        );
        assert!(elided >= 3, "at {text} pt {elided} paths elided");
        let lossy = app.read_with(cx, |app, _| {
            app.files
                .iter()
                .map(|file| file.path().display().to_string())
                .find(|path| path.contains('\u{FFFD}'))
        });
        assert_eq!(
            lossy.as_deref(),
            Some("src/plan\u{FFFD}/components/na\u{FFFD}ve.rs"),
            "the display of a name that is not UTF-8"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Compare's path keeps its room before its actions keep theirs: in the
/// 177 px column of a 461 × 490 window "notes.txt" does not fit beside
/// Copy path, File history and Blame as icons, where it read "notes.t…",
/// so the three fold into one 28 px File actions control showing the
/// overflow chevrons and the path is whole. Its menu lists them; Copy
/// file path copies the path and confirms on that control, the check
/// taking the chevrons' place, and Blame opens the file's attribution. In
/// a 1,000 px window the actions stand beside the path, Blame labelled.
/// The inspector's Actions beside it in the same row keeps the
/// more-actions dots, so the row shows one control with the dots.
#[gpui::test]
async fn compare_folds_its_actions_so_the_path_stays_whole(cx: &mut TestAppContext) {
    const COPY: &str = "menu-item: Copy file path · MenuItem";
    const BLAME: &str = "menu-item: Blame · MenuItem";
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    let icon = |selector: &str| {
        CONTROL_ICONS.with(|icons| icons.borrow().get(selector).map(ToString::to_string))
    };
    cx.simulate_resize(size(px(461.), px(490.)));
    CONTROL_ICONS.with(|icons| icons.borrow_mut().clear());
    COMPACT_NAMES.with(|names| names.borrow_mut().clear());
    draw(cx);
    let whole = cx.update(|window, _| {
        shaped_width(
            "notes.txt",
            appearance::ui_text(12.),
            FontWeight::MEDIUM,
            window,
        )
    });
    let path = cx.debug_bounds("preview-file-path").unwrap();
    assert!(path.size.width >= whole, "path {path:?}, whole {whole:?}");
    assert!(cx.debug_bounds("copy-path").is_none(), "Copy path folds");
    assert!(cx.debug_bounds("open-blame").is_none(), "Blame folds");
    assert_eq!(icon("file-history"), None, "File history folds");
    let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
    let trigger = cx.debug_bounds("file-actions-menu").expect("File actions");
    assert_eq!(trigger.size, size(control, control), "{trigger:?}");
    assert!(
        trigger.left() >= path.right(),
        "after the path: {trigger:?}"
    );
    assert_eq!(
        icon("file-actions-menu").as_deref(),
        Some("icons/overflow.svg")
    );
    // The commit's compact Actions shows the dots in the same row.
    let menu = cx.debug_bounds("file-actions-menu").unwrap();
    let dots = cx
        .debug_bounds("commit-recovery-more")
        .expect("the commit's Actions keeps only its dots at 461 px");
    assert!(
        dots.top() < menu.bottom() && menu.top() < dots.bottom(),
        "one row: File actions {menu:?}, Actions {dots:?}"
    );
    assert_eq!(
        COMPACT_NAMES.with(|names| names.borrow().get("file-actions-menu").copied()),
        Some("File actions")
    );

    // Its menu copies the path, and the control confirms it.
    cx.simulate_click(trigger.center(), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    for item in [COPY, "menu-item: File history… · MenuItem", BLAME] {
        assert!(cx.debug_bounds(item).is_some(), "the menu offers {item}");
    }
    let copy = cx.debug_bounds(COPY).unwrap();
    cx.simulate_click(copy.center(), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    assert_eq!(
        cx.read(|cx| cx.read_from_clipboard().and_then(|item| item.text())),
        Some("notes.txt".to_owned())
    );
    assert_eq!(
        icon("file-actions-menu").as_deref(),
        Some("icons/check.svg"),
        "the control confirms the copy"
    );
    // Blame from the menu opens the file's attribution.
    let trigger = cx.debug_bounds("file-actions-menu").unwrap();
    cx.simulate_click(trigger.center(), Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    let blame = cx.debug_bounds(BLAME).expect("Blame in the menu");
    cx.simulate_click(blame.center(), Modifiers::default());
    cx.run_until_parked();
    assert!(
        app.read_with(cx, |app, _| app.blame.is_visible()),
        "Blame opens from File actions"
    );
    let closed = cx.update(|window, cx| app.update(cx, |app, cx| app.close_blame(window, cx)));
    assert!(closed, "Blame closes");
    settle(&app, cx).await;

    // Wide enough, the actions stand beside the path, Blame labelled.
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    assert!(cx.debug_bounds("file-actions-menu").is_none(), "no menu");
    assert!(cx.debug_bounds("copy-path").is_some());
    let blame = cx.debug_bounds("open-blame").expect("Blame");
    assert!(blame.size.width > control, "labelled: {blame:?}");
}

/// In the 156 px inspector and 243 px comparison column of a 461 × 490
/// window at 18 pt, no text gives way to a lone ellipsis or a clipped
/// character: the changed-file rows leave out their status words so the
/// name takes the width, Blame keeps only its icon so the path is whole,
/// and the footer drops its object IDs and stays inside the column. At
/// the default size, and in a wide window at 18 pt, each keeps its word.
#[gpui::test]
async fn narrow_large_text_rows_and_footer_keep_their_text(cx: &mut TestAppContext) {
    // A path that fits whole at 18 pt only once Blame gives up its label.
    let script = history_script(2, 40).replace("notes.txt", "note.txt");
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    let control = |cx: &mut VisualTestContext| {
        cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)))
    };
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    COMPACT_NAMES.with(|names| names.borrow_mut().clear());
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(cx.debug_bounds("changed-file-status").is_none(), "History");
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle(&app, cx).await;
    assert!(cx.debug_bounds("changed-file-status").is_none(), "Compare");
    let footer = cx.debug_bounds("compare-footer").unwrap();
    let text = cx.debug_bounds("compare-footer-text").unwrap();
    let inset = cx.update(|window, _| window.rem_size() * 0.75);
    assert!(
        text.right() <= footer.right() - inset + px(0.5),
        "footer text {text:?} in {footer:?}"
    );
    let blame = cx.debug_bounds("open-blame").unwrap();
    assert_eq!(blame.size.width, control(cx), "Blame keeps its icon");
    assert_eq!(
        COMPACT_NAMES.with(|names| names.borrow().get("open-blame").copied()),
        Some("Blame")
    );
    let (path, whole) = (
        cx.debug_bounds("preview-file-path").unwrap(),
        cx.update(|window, _| {
            shaped_width(
                "note.txt",
                appearance::ui_text(12.),
                FontWeight::MEDIUM,
                window,
            )
        }),
    );
    assert!(path.size.width >= whole, "path {path:?}, whole {whole:?}");
    // Wide enough each keeps its word; at the default size the file rows
    // keep theirs even in the half tile.
    for (text, width, height) in [(18, 1000., 680.), (13, 1000., 680.), (13, 461., 490.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt at {width}");
        assert!(cx.debug_bounds("changed-file-status").is_some(), "{at}");
        if width > 461. {
            let blame = cx.debug_bounds("open-blame").unwrap();
            assert!(blame.size.width > control(cx), "{at}: {blame:?}");
            assert!(cx.debug_bounds("compare-footer").is_some());
        }
    }
}

/// The hint below the commit's Description is the field's accessible
/// description, so a screen reader reads it with the field, and it
/// follows what the hint says as the staged count changes. The hint
/// stays drawn, and its own node is hidden, so walking past it does not
/// read the same words again. The kit gained the description for this;
/// the field had none and the hint reached no assistive technology.
#[gpui::test]
async fn the_commit_description_hint_is_read_with_its_field(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    let message = app.read_with(cx, |app, _| app.commit_message.clone());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let node = input_node(cx, &message);
    assert_eq!(node.label(), Some("Commit description, optional"));
    assert_eq!(
        node.description(),
        Some("Only staged changes will be committed")
    );
    assert!(
        cx.debug_bounds("commit-description-hint").is_some(),
        "the hint stays drawn"
    );
    let hint = crate::native_accessibility::written::get("commit-description-hint")
        .expect("the hint's node");
    assert!(hint.node.is_hidden(), "{hint:?}");

    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--quiet"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        0
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert_eq!(
        input_node(cx, &message).description(),
        Some("Stage files to include in your commit"),
        "it says what the hint says now"
    );
}

/// The bounds of the painted quad whose border is `color` and that
/// matches `bounds`, if any.
fn bordered_quad(
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
    color: Hsla,
) -> Option<Bounds<Pixels>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.border_widths.top.0 > 0. && quad.border_color == color)
            .map(|quad| {
                Bounds::new(
                    point(logical(quad.bounds.origin.x), logical(quad.bounds.origin.y)),
                    size(
                        logical(quad.bounds.size.width),
                        logical(quad.bounds.size.height),
                    ),
                )
            })
            .find(|quad| {
                (quad.top() - bounds.top()).abs() < px(0.5)
                    && (quad.bottom() - bounds.bottom()).abs() < px(0.5)
                    && (quad.left() - bounds.left()).abs() < px(0.5)
            })
    })
}

/// The Working Changes inspector with two staged files and one modified,
/// in a 461 × 490 half tile and a 640 × 680 window, at the default size
/// and at 18 pt. The file list keeps its Staged heading and its first
/// file row whole inside its border, which its focus ring surrounds.
/// Every control above the list is whole: where the filter, the selection
/// controls and the Changes header fit whole beside the list's floor and
/// the composer's minimum they keep their rows, and otherwise the filter,
/// Actions and Refresh share one row, Refresh joining the Actions menu
/// where the filter would lose its room beside it. The composer keeps the
/// title's label and field a scaled 4 px apart above the commit action;
/// its heading reads "Commit to" and the branch's first character, or, in
/// the tightest inspector, leaves whole. Every row starts at one leading
/// inset, and a steady frame asks the text system nothing.
#[gpui::test]
async fn short_working_inspector_keeps_a_whole_file_row_and_whole_controls(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    assert!(app.read_with(cx, |app, _| matches!(
        app.working_rows[..2],
        [
            workspace::WorkingRow::Heading(..),
            workspace::WorkingRow::File(..)
        ]
    )));
    // Each size's form: whether the controls share one row, whether
    // Refresh keeps its control there, whether the composer keeps its
    // heading, and whether the list and the composer scroll together.
    for (width, height, text, tight, refresh, heading, scrolls) in [
        (461., 490., 13, true, true, false, true),
        (461., 490., 18, true, false, false, true),
        (640., 680., 13, false, true, true, false),
        (640., 680., 18, true, true, false, true),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        COMPACT_NAMES.with(|names| names.borrow_mut().clear());
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let (row, border, inset, gap, field, status, cut) = cx.update(|window, cx| {
            let snap = |length: Pixels| window.pixel_snap(length);
            (
                snap(px(app.read(cx).settings.density.file_row_height())),
                snap(px(1.)),
                snap(window.rem_size() * 0.75),
                snap(appearance::ui_size(4.)),
                window.rem_size() * 2.,
                snap(appearance::ui_size(26.)),
                shaped_width(
                    "Commit to m…",
                    appearance::ui_text(13.),
                    FontWeight::SEMIBOLD,
                    window,
                )
                .floor(),
            )
        });
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} at {at}"))
        };
        // The Staged heading and the first file, whole inside the border.
        let pane = bounds(cx, "working-pane");
        for selector in ["working-row-0", "working-row-1"] {
            let item = bounds(cx, selector);
            assert!(
                item.size.height >= row - px(0.01)
                    && item.top() >= pane.top() + border - px(0.01)
                    && item.bottom() <= pane.bottom() - border + px(0.01),
                "{at}: {selector} {item:?} in the list {pane:?}"
            );
        }
        // Each control whole, inside the inspector's inset.
        let whole = |outer: Bounds<Pixels>, inner: Bounds<Pixels>| {
            inner.top() >= outer.top() - px(0.01)
                && inner.bottom() <= outer.bottom() + px(0.01)
                && inner.left() >= outer.left() + inset - px(0.5)
                && inner.right() <= outer.right() - inset + px(0.5)
        };
        let toolbar = cx.debug_bounds("working-toolbar");
        assert_eq!(toolbar.is_some(), tight, "{at}: {toolbar:?}");
        let (inspector, first) = if let Some(toolbar) = toolbar {
            for selector in [
                "working-selection",
                "working-header",
                "group-working",
                "stage-selection",
                "unstage-selection",
            ] {
                assert!(cx.debug_bounds(selector).is_none(), "{at}: {selector}");
            }
            assert_eq!(
                cx.debug_bounds("refresh-working").is_some(),
                refresh,
                "{at}: Refresh"
            );
            let mut controls = vec!["working-filter", "working-recovery-menu"];
            if refresh {
                controls.push("refresh-working");
            }
            for selector in controls {
                let control = bounds(cx, selector);
                assert!(
                    whole(toolbar, control),
                    "{at}: {selector} {control:?} in {toolbar:?}"
                );
            }
            assert!(
                toolbar.bottom() <= pane.top() + px(0.01),
                "{at}: {toolbar:?}"
            );
            (toolbar, bounds(cx, "working-filter"))
        } else {
            let selection = bounds(cx, "working-selection");
            for selector in [
                "working-filter",
                "group-working",
                "stage-selection",
                "unstage-selection",
                "working-selection-count",
            ] {
                let control = bounds(cx, selector);
                assert!(
                    whole(selection, control),
                    "{at}: {selector} {control:?} in {selection:?}"
                );
            }
            let header = bounds(cx, "working-header");
            for selector in ["working-recovery-menu", "refresh-working"] {
                let control = bounds(cx, selector);
                assert!(
                    whole(header, control),
                    "{at}: {selector} {control:?} in {header:?}"
                );
            }
            // The header starts at the shared inset, or, its icon and
            // label with their count gone, holds only Actions and Refresh.
            if let Some(first_in_header) = cx
                .debug_bounds("working-header-icon")
                .or_else(|| cx.debug_bounds("working-header-label"))
            {
                assert!(
                    (first_in_header.left() - selection.left() - inset).abs() < px(0.5),
                    "{at}: the header starts at {first_in_header:?}"
                );
            }
            (selection, bounds(cx, "working-filter"))
        };
        // The composer below the list: its heading whole or absent, then
        // the title's label and field a scaled 4 px apart, whole above the
        // commit action, in a body that ends above the status bar and
        // scrolls the list and the composer together where it must.
        let body = bounds(cx, "working-body");
        let composer = bounds(cx, "commit-composer");
        let label = bounds(cx, "commit-title-label");
        let title = bounds(cx, "commit-title");
        let commit = bounds(cx, "commit-staged");
        let shown = cx.debug_bounds("commit-composer-heading");
        assert_eq!(shown.is_some(), heading, "{at}: heading {shown:?}");
        let above = shown.map_or(composer.top(), |shown| {
            assert!(shown.size.width >= cut, "{at}: heading {shown:?}");
            shown.bottom()
        });
        assert!(
            composer.top() >= pane.bottom() - px(0.01)
                && label.top() - above >= gap - px(0.01)
                && title.top() - label.bottom() >= gap - px(0.01)
                && commit.top() - title.bottom() >= gap - px(0.01)
                && title.size.height >= field
                && commit.bottom() <= composer.bottom()
                && body.bottom() <= px(height) - status + px(0.01),
            "{at}: {composer:?}, title {label:?} {title:?}, commit {commit:?} in {body:?}"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            scrolls,
            "{at}: the body scrolls"
        );
        // Where nothing scrolls, Commit lies whole above the status bar.
        assert!(
            scrolls || commit.bottom() <= px(height) - status,
            "{at}: {commit:?} above the status bar"
        );
        // One leading inset for every row.
        let leading = inspector.left() + inset;
        let first_in_heading = cx
            .debug_bounds("commit-composer-icon")
            .or(shown)
            .unwrap_or(title);
        for (what, edge) in [
            ("filter", first.left()),
            ("heading", first_in_heading.left()),
            ("title", title.left()),
            ("commit", commit.left()),
        ] {
            assert!(
                (edge - leading).abs() < px(0.5),
                "{at}: {what} at {edge:?}, the inset at {leading:?}"
            );
        }
        // The focused list draws its ring around both rows.
        cx.update(|window, cx| {
            let focus = app.read(cx).file_focus.clone();
            window.focus(&focus, cx);
        });
        cx.simulate_keystrokes("shift");
        draw(cx);
        let accent = cx.update(|_, cx| Hsla::from(rgb(palette(cx).accent)));
        let focused = bounds(cx, "working-pane");
        let ring = bordered_quad(cx, focused, accent);
        assert!(
            ring.is_some_and(|ring| ring.size.height >= row * 2. + border * 2.),
            "{at}: the focused list's ring {ring:?}"
        );
        // A steady frame lays out no text.
        let layouts = LINE_LAYOUTS.with(std::cell::Cell::get);
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        assert_eq!(LINE_LAYOUTS.with(std::cell::Cell::get), layouts, "{at}");
        if tight {
            assert_eq!(
                COMPACT_NAMES.with(|names| names.borrow().get("working-recovery-menu").copied()),
                Some("Working changes and recovery actions"),
                "{at}"
            );
        }
    }
    // In the tightest form the Actions menu leads with the selection
    // controls and Refresh, and they act.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let menu = cx.debug_bounds("working-recovery-menu").unwrap();
    cx.simulate_click(menu.center(), Modifiers::default());
    draw(cx);
    for selector in [
        "menu-item: Stage 0 selected · MenuItem disabled",
        "menu-item: Unstage 0 selected · MenuItem disabled",
        "menu-item: Refresh working changes · MenuItem",
    ] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    let directories = cx
        .debug_bounds("menu-item: Directories · MenuItemCheckBox False")
        .expect("Directories, unchecked");
    cx.simulate_click(directories.center(), Modifiers::default());
    settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.working_selection.grouped));
    // A wide window keeps the labelled forms.
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
    for selector in [
        "group-working",
        "stage-selection",
        "unstage-selection",
        "working-recovery-menu",
    ] {
        let bounds = cx.debug_bounds(selector).unwrap();
        assert!(bounds.size.width > control, "{selector} {bounds:?}");
    }
    assert!(cx.debug_bounds("working-header-label").is_some());
    assert!(cx.debug_bounds("commit-composer-icon").is_some());
}

/// Labelled, the Changes header's "Actions" with its caret is the shared
/// 28 px compact control, as tall as Refresh beside it and centred on
/// the same line in the header, in a 640 × 680, a 1000 × 680 and a 1480 ×
/// 980 window at the default size and in a 1480 × 980 one at 18 pt: it
/// was the kit's small Button, 1.5 rem tall (19.5 px at the default
/// size, which AT-SPI read as 39 physical px), beside Refresh's 28 px.
#[gpui::test]
async fn labelled_actions_matches_refresh_beside_it(cx: &mut TestAppContext) {
    let (_fixture, _app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    for (text, width, height) in [
        (13, 640., 680.),
        (13, 1000., 680.),
        (13, 1480., 980.),
        (18, 1480., 980.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector}"))
        };
        let header = bounds(cx, "working-header");
        let actions = bounds(cx, "working-recovery-menu");
        let refresh = bounds(cx, "refresh-working");
        // Labelled: wider than the icon-only square, without its dots.
        assert!(
            actions.size.width > control && cx.debug_bounds("working-recovery-more").is_none(),
            "{at}: the labelled form {actions:?}"
        );
        assert_eq!(actions.size.height, control, "{at}: {actions:?}");
        assert_eq!(refresh.size.height, control, "{at}: {refresh:?}");
        let slack = px(0.5);
        assert!(
            (actions.center().y - refresh.center().y).abs() <= slack
                && (actions.center().y - header.center().y).abs() <= slack,
            "{at}: {actions:?} beside {refresh:?} in {header:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A restore never writes the inspector's width: restored at 18 pt from a
/// preference of 300 px, below the 388 px a drag allows there, the width
/// the user chose stays 300 px, and the panel's range draws it within
/// the window.
#[gpui::test]
async fn a_restored_inspector_width_is_kept_as_chosen(cx: &mut TestAppContext) {
    use crate::{Preferences, activity, recovery_drafts, repository_tabs};
    use std::{cell::RefCell, rc::Rc};
    // The app's background executors answer on their own threads.
    cx.executor().allow_parking();
    init_app(cx);
    let mut preferences = Preferences::default();
    preferences.settings.interface_text_size = 18;
    preferences.settings.inspector_width = 300.;
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            GitTurtle::new(
                None,
                preferences,
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        *captured.borrow_mut() = Some(app.clone());
        gpui_kit::component::Root::new(app, window, cx)
    });
    let view = observed.borrow_mut().take().unwrap();
    let restored = cx.update(|_, cx| view.read(cx).settings.inspector_width);
    assert_eq!(restored, 300., "the width chosen, unwritten");
    cx.update(|window, cx| {
        view.update(cx, |app, _| app._display_preferences_task = None);
        appearance::apply_text_sizes(13, 12, window, cx);
    });
}

/// Showing a tab in a window narrower than its saved inspector draws the
/// inspector narrower without writing its width: a tab saved at 480 px
/// and shown in a 461 × 490 half tile at 18 pt draws it 156.5 px wide,
/// and a save made there, as a theme change makes one, still writes
/// 480 px, so the tab shown again in a 1,480 × 980 window draws it
/// 480 px wide. Only a drag writes the width, within its bounds then.
#[gpui::test]
async fn a_narrow_window_draws_the_saved_inspector_narrower_and_keeps_it(cx: &mut TestAppContext) {
    use crate::{Preferences, repository_tabs};
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    let saved = repository_tabs::Bookmark {
        inspector_width: Some(480.),
        ..Default::default()
    };
    // Shows the tab `saved` names in this window, as switching to it
    // does: its widths restored and its panels laid out afresh.
    let show = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.restore_tab_widths(&saved);
                app.content_panels = cx.new(|_| ResizableState::default());
                cx.notify();
            })
        });
        draw(cx);
        cx.debug_bounds("commit-inspector").unwrap().size.width
    };
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    let narrow = show(cx);
    assert_eq!(narrow, px(156.5), "pinned in the half tile");
    cx.update(|window, cx| app.update(cx, |app, cx| app.save_preferences(window, cx)));
    let written = app.read_with(cx, |app, _| app.preferences_writer.submit_read(|| Ok(())));
    written.await.unwrap().unwrap();
    cx.executor().run_until_parked();
    let kept = cx.read(|cx| app.read(cx).settings.inspector_width);
    assert_eq!(kept, 480., "the width chosen, unwritten");
    assert_eq!(
        Preferences::load().settings.inspector_width,
        480.,
        "the preferences hold the width chosen"
    );
    cx.simulate_resize(size(px(1480.), px(980.)));
    assert_eq!(show(cx), px(480.), "shown wide again");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The message toolbar is laid out for the width the inspector is drawn
/// at, which can be narrower than its saved width: the panel group keeps
/// the size a drag gave the inspector and rescales it with the window,
/// as when a tiling window manager narrows a window after it opens,
/// while the saved width stays what the drag left. Dragged 440 px wide
/// in a 1,480 px window, the inspector is drawn about 297 px wide in a
/// 1,000 px one at the default size; dragged 470 px wide at 18 pt, about
/// 394 px at 1,240 px and its 388 px minimum at 1,000 px. Dragged 480 px
/// wide in a 1,000 px window, it is drawn within the 380 px the content
/// column's minimum leaves it at 900 px, ending at the window's edge. In
/// each, Copy message, Hash and Actions share the toolbar's one row,
/// Actions at its trailing edge, inside the inspector and the window.
/// Laid out for the saved width, Actions kept its label and caret, which
/// the drawn inspector has no room for beside the copy controls, and
/// wrapped onto a row of its own below them; at 900 px the inspector ran
/// 52 px past the window, Actions with it.
#[gpui::test]
async fn the_message_toolbar_fits_the_inspector_as_drawn(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    // Drags the divider before the inspector so that it is `wide` px
    // wide, as the user does.
    let drag = |cx: &mut VisualTestContext, wide: f32| {
        let inspector = cx.debug_bounds("commit-inspector").unwrap();
        let target = point(inspector.right() - px(wide), inspector.center().y);
        let from = point(inspector.left() - px(2.), inspector.center().y);
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_move(
            from - point(px(10.), px(0.)),
            Some(MouseButton::Left),
            Modifiers::default(),
        );
        cx.simulate_mouse_move(target, Some(MouseButton::Left), Modifiers::default());
        cx.simulate_mouse_up(target, MouseButton::Left, Modifiers::default());
        draw(cx);
    };
    let saved =
        |cx: &mut VisualTestContext| cx.read(|cx| px(app.read(cx).settings.inspector_width));
    // The inspector as drawn, its toolbar's controls on one row.
    let one_row = |cx: &mut VisualTestContext, at: &str| {
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector}"))
        };
        let inspector = bounds(cx, "commit-inspector");
        let toolbar = bounds(cx, "commit-message-toolbar");
        let copy = bounds(cx, "copy-message");
        let hash = bounds(cx, "copy-commit");
        let actions = bounds(cx, "commit-recovery-menu");
        let (window, rem) = cx.update(|window, _| {
            (
                Bounds::new(point(px(0.), px(0.)), window.viewport_size()),
                window.rem_size(),
            )
        });
        assert!(
            copy.top() == hash.top() && hash.top() == actions.top(),
            "{at}: one row: {copy:?} {hash:?} {actions:?} in {inspector:?}"
        );
        assert!(
            copy.right() < hash.left() && hash.right() < actions.left(),
            "{at}: in order: {copy:?} {hash:?} {actions:?}"
        );
        // Its `py_1` either side, to within the half pixel layout snaps.
        assert!(
            (toolbar.size.height - (actions.size.height + rem * 0.5)).abs() < px(1.),
            "{at}: the toolbar is that row: {toolbar:?}"
        );
        assert!(
            (actions.right() - (toolbar.right() - rem * 0.75)).abs() < px(0.5),
            "{at}: Actions at the trailing edge: {actions:?} in {toolbar:?}"
        );
        assert!(
            within(actions, toolbar) && within(toolbar, inspector) && within(inspector, window),
            "{at}: {actions:?} in {toolbar:?} in {inspector:?} in {window:?}"
        );
        inspector.size.width
    };
    for (text, dragged, from, to) in [
        (13, 440., 1480., &[1000.][..]),
        (18, 470., 1480., &[1240., 1000.][..]),
        (13, 480., 1000., &[900.][..]),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(from), px(680.)));
        draw(cx);
        drag(cx, dragged);
        let at = format!("{text} pt dragged {dragged} px wide in {from} px");
        assert!((saved(cx) - px(dragged)).abs() < px(0.5), "{at}: saved");
        let wide = one_row(cx, &at);
        assert!((wide - px(dragged)).abs() < px(0.5), "{at}: drawn {wide:?}");
        for &width in to {
            cx.simulate_resize(size(px(width), px(680.)));
            draw(cx);
            let at = format!("{at}, then in {width} px");
            let drawn = one_row(cx, &at);
            assert!(
                drawn < px(dragged) - px(40.),
                "{at}: drawn {drawn:?} narrower than the saved width"
            );
            assert!(
                (saved(cx) - px(dragged)).abs() < px(0.5),
                "{at}: the saved width stays"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The selected commit's Actions stands in the message toolbar, outside
/// the scrolling message and metadata, so it stays in view at every size:
/// at the trailing edge of the copy controls' last row, on Hash's row, as
/// tall as the copy controls, inside the inspector and above the message,
/// where scrolling the message to its end leaves it. Labelled where its
/// label and caret fit on that row, as in a 440 px inspector at the
/// default size and a 480 px one at 18 pt, it is as wide as its label and
/// caret in the shared 28 px compact control; otherwise it keeps only its
/// more-actions icon in a 28 px square named "Selected commit actions",
/// as in the 280 px inspector of a 1,000 × 680 window, the 388 px one at
/// 18 pt and the half tiles, where Copy message and Hash keep only their
/// icons too rather than leave Actions a row of the message's. It was
/// the scrolling metadata's last row, below its fold at 18 pt in
/// 1,000 × 680. At rest it paints no fill; hovered and pressed it takes
/// the palette's hover and pressed layers, in a dark and a light palette.
#[gpui::test]
async fn commit_actions_stay_in_view_in_the_message_toolbar(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let saved = cx.read(|cx| app.read(cx).settings.inspector_width);
    for (text, width, height, inspector, labelled, compact_copy) in [
        (13, 1000., 680., None, false, false),
        (13, 1480., 980., Some(440.), true, false),
        (13, 461., 490., None, false, true),
        (18, 1000., 680., None, false, false),
        (18, 1480., 800., None, false, false),
        (18, 1480., 980., Some(480.), true, false),
        (18, 461., 490., None, false, true),
    ] {
        // The panel group first measures the inspector in this window, as
        // in a window opened at its size: measured in the last one, it
        // rescales the inspector with the window, so at 18 pt in
        // 1,480 × 800 it was drawn 480 px wide rather than at its 388 px
        // minimum (`the_message_toolbar_fits_the_inspector_as_drawn`).
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.settings.inspector_width = inspector.unwrap_or(saved);
                app.content_panels = cx.new(|_| ResizableState::default());
                cx.notify();
            });
        });
        COMPACT_NAMES.with(|names| names.borrow_mut().clear());
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector}"))
        };
        let actions = bounds(cx, "commit-recovery-menu");
        let copy = bounds(cx, "copy-message");
        let hash = bounds(cx, "copy-commit");
        let toolbar = bounds(cx, "commit-message-toolbar");
        let viewport = bounds(cx, "commit-message-viewport");
        let panel = bounds(cx, "commit-inspector");
        let (control, inset, whole) = cx.update(|window, _| {
            let rem = window.rem_size();
            let label = shaped_width(
                "Actions",
                appearance::ui_text(12.),
                window.text_style().font_weight,
                window,
            );
            (
                window.pixel_snap(appearance::ui_size(28.)),
                rem * 0.75,
                // The helper's padding either side, its label, its 6 px
                // gap and the caret, 0.875 rem square.
                label + appearance::ui_size(10.) * 2. + appearance::ui_size(6.) + rem * 0.875,
            )
        });
        let slack = px(0.5);
        assert_eq!(actions.size.height, control, "{at}: {actions:?}");
        assert_eq!(
            actions.top(),
            hash.top(),
            "{at}: on Hash's row: {actions:?}"
        );
        assert!(
            hash.right() < actions.left()
                && (actions.right() - (toolbar.right() - inset)).abs() <= slack,
            "{at}: {actions:?} at the trailing edge of {toolbar:?}"
        );
        assert!(
            within(actions, toolbar) && within(actions, panel),
            "{at}: {actions:?} inside {toolbar:?} and the inspector {panel:?}"
        );
        assert!(
            actions.bottom() <= viewport.top(),
            "{at}: {actions:?} above the scrolling {viewport:?}"
        );
        assert_eq!(
            (copy.size.width == control, hash.size.width == control),
            (compact_copy, compact_copy),
            "{at}: Copy message {copy:?}, Hash {hash:?}"
        );
        let named = COMPACT_NAMES.with(|names| names.borrow().get("commit-recovery-menu").copied());
        if labelled {
            assert!(
                (actions.size.width - whole).abs() <= px(1.),
                "{at}: {actions:?} is as wide as its label and caret, {whole:?}"
            );
            assert_eq!(named, None, "{at}");
            assert!(cx.debug_bounds("commit-recovery-more").is_none(), "{at}");
        } else {
            assert_eq!(actions.size.width, control, "{at}: {actions:?}");
            assert_eq!(named, Some("Selected commit actions"), "{at}");
            assert!(cx.debug_bounds("commit-recovery-more").is_some(), "{at}");
        }
        // Scrolled to the message's end, Actions has not moved.
        cx.simulate_click(viewport.center(), Modifiers::default());
        cx.simulate_keystrokes("end");
        draw(cx);
        assert_eq!(
            bounds(cx, "commit-recovery-menu"),
            actions,
            "{at}: scrolled"
        );
        cx.simulate_keystrokes("home");
        draw(cx);
    }
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.settings.inspector_width = saved;
            app.content_panels = cx.new(|_| ResizableState::default());
        })
    });
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    for theme in [
        crate::appearance::ThemeChoice::Midnight,
        crate::appearance::ThemeChoice::Daylight,
    ] {
        cx.update(|_, cx| theme.apply(None, cx));
        let (hover, pressed) = cx.update(|_, cx| {
            let p = palette(cx);
            let fill = |color| {
                gpui_kit::Background::from(gpui_kit::Hsla::from(appearance::gpui_rgba(
                    p.control_fill(color),
                )))
            };
            (fill(p.hover), fill(p.selected))
        });
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
        assert_eq!(
            painted_fills(cx, "commit-recovery-menu"),
            vec![],
            "{theme:?} at rest"
        );
        let center = cx.debug_bounds("commit-recovery-menu").unwrap().center();
        cx.simulate_mouse_move(center, None, Modifiers::default());
        draw(cx);
        assert_eq!(
            painted_fills(cx, "commit-recovery-menu"),
            vec![hover],
            "{theme:?} hovered"
        );
        cx.simulate_mouse_down(center, MouseButton::Left, Modifiers::default());
        draw(cx);
        assert_eq!(
            painted_fills(cx, "commit-recovery-menu"),
            vec![pressed],
            "{theme:?} pressed"
        );
        cx.simulate_mouse_up(center, MouseButton::Left, Modifiers::default());
        draw(cx);
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
}

/// The selected commit's message and metadata draw no scrollbar where
/// they fit, as the compact fixture's one-line commits do at 18 pt in a
/// 1,480 × 800 and a 1,000 × 680 window and at the default size in 961
/// and 1,240 px wide tiles 520 px tall: the metadata ends inside the
/// message's viewport and the list has nothing to scroll, so its
/// scrollbar draws nothing. With Actions as the metadata's last row they
/// ran 7 px past it at 18 pt, its row's gap and the metadata's padding,
/// and 31 px in the tiles; with the metadata's bottom padding they ran
/// 13 px past it at 18 pt in 1,000 × 680.
#[gpui::test]
async fn commit_details_that_fit_draw_no_scrollbar(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    for (text, width, height) in [
        (18, 1480., 800.),
        (18, 1000., 680.),
        (13, 961., 520.),
        (13, 1240., 520.),
        (13, 1480., 980.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let viewport = cx.debug_bounds("commit-message-viewport").unwrap();
        let metadata = cx.debug_bounds("commit-metadata").unwrap();
        assert!(
            metadata.bottom() <= viewport.bottom(),
            "{at}: {metadata:?} past {viewport:?}"
        );
        assert_eq!(
            cx.read(|cx| app.read(cx).inspector_message.overflow()),
            Some(px(0.)),
            "{at}: nothing to scroll"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The commit inspector's message panel is as tall as the message and
/// metadata where they fit, with one inset after the last parent, as
/// wide as the metadata's inset above its first line, so Changed files
/// follows P1 at the inspector's rhythm: at 13 pt the panel kept a fixed
/// 45% of the inspector and left about 60 px blank under P1. A message
/// too long for that 45% still stops there and scrolls.
#[gpui::test]
async fn changed_files_follow_the_last_parent(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    for (text, width, height) in [
        (13, 1000., 680.),
        (13, 1280., 800.),
        (13, 461., 980.),
        (18, 1480., 980.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let parent = cx.debug_bounds("commit-parent-0").unwrap();
        let header = cx.debug_bounds("changed-files-header").unwrap();
        // The inset, then the panel's 1 px bottom border.
        let rhythm = cx.update(|window, _| window.rem_size() * 0.75) + px(1.);
        let gap = header.top() - parent.bottom();
        assert!(
            (gap - rhythm).abs() <= px(0.5),
            "{at}: {gap:?} from P1 {parent:?} to Changed files {header:?}, not {rhythm:?}"
        );
        assert_eq!(
            cx.read(|cx| app.read(cx).inspector_message.overflow()),
            Some(px(0.)),
            "{at}: nothing to scroll"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A message too long for 45% of the inspector keeps that 45% and
/// scrolls, its panel no longer as tall as what it holds
/// (`changed_files_follow_the_last_parent`).
#[gpui::test]
async fn a_long_message_keeps_its_share_and_scrolls(cx: &mut TestAppContext) {
    let body: String = (1..=80).map(|line| format!("Body line {line}\n")).collect();
    let message = format!("fixture notes\n\n{body}");
    let script = format!(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata {}\n{message}\nM 100644 inline notes.txt\ndata 5\nnote\n\ndone\n",
        message.len(),
    );
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let inspector = cx.debug_bounds("commit-inspector").unwrap();
    let panel = cx.debug_bounds("commit-message-panel").unwrap();
    assert!(
        (panel.size.height - inspector.size.height * 0.45).abs() <= px(1.),
        "{panel:?} keeps 45% of {inspector:?}"
    );
    // Measured only as far as the panel's share: the pieces past it,
    // which never show, are not laid out.
    let measured = cx
        .read(|cx| app.read(cx).inspector_message.measured())
        .expect("the message measured");
    assert!(
        measured < panel.size.height * 2.,
        "{measured:?} measured for a {panel:?} panel"
    );
    assert!(
        cx.read(|cx| app.read(cx).inspector_message.overflow())
            .is_some_and(|overflow| overflow > px(0.)),
        "a long message scrolls"
    );
}

/// A commit with a parent, its body `lines` lines long, the newest of
/// two, so its metadata follows a message of that length.
fn parented_script(lines: usize) -> String {
    let body: String = (1..=lines)
        .map(|line| format!("Body line {line}\n"))
        .collect();
    let message = format!("fixture notes\n\n{body}");
    format!(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nfirst\nM 100644 inline notes.txt\ndata 5\nnote\n\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000001 +0000\ndata {}\n{message}\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n",
        message.len(),
    )
}

/// Whether the last frame painted an accent ring whole around `control`.
fn ring_whole_around(cx: &mut VisualTestContext, control: Bounds<Pixels>) -> bool {
    let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    crate::focus_ring::painted_outlines_where(cx, |color| {
        color.a > 0.
            && gpui::Hsla {
                a: accent.a,
                ..color
            } == accent
    })
    .iter()
    .any(|ring| {
        ring.whole
            && ring.bounds.contains(&control.center())
            && ring.bounds.size.width >= control.size.width
            && ring.bounds.size.height >= control.size.height
    })
}

/// Shrinks the window, tallest first, until the message's viewport and
/// its first parent's control, painted in the list's row, satisfy
/// `found`: where they do depends on the fixture's message and the
/// inspector's share of the window. Whether any height did.
fn resize_until_parent(
    cx: &mut VisualTestContext,
    found: impl Fn(Bounds<Pixels>, Bounds<Pixels>) -> bool,
) -> bool {
    let probe = |cx: &mut VisualTestContext, height: u16| -> i8 {
        cx.simulate_resize(size(px(1000.), px(height as f32)));
        draw(cx);
        let viewport = cx.debug_bounds("commit-message-viewport").unwrap();
        match cx.debug_bounds("commit-parent-0") {
            None => -1,
            Some(link) if found(viewport, link) => 0,
            Some(link) if link.top() >= viewport.bottom() => -1,
            Some(_) => 1,
        }
    };
    let (mut lo, mut hi) = (440u16, 980u16);
    let c_lo = probe(cx, lo);
    if c_lo == 0 {
        return true;
    }
    let c_hi = probe(cx, hi);
    if c_hi == 0 {
        return true;
    }
    if c_lo < 0 && c_hi > 0 {
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            match probe(cx, mid) {
                0 => return true,
                c if c < 0 => lo = mid,
                _ => hi = mid,
            }
        }
    }
    // Linear fallback only if non-monotonicity skipped a narrow band.
    (440..=980).rev().step_by(4).any(|height| {
        cx.simulate_resize(size(px(1000.), px(height as f32)));
        draw(cx);
        let viewport = cx.debug_bounds("commit-message-viewport").unwrap();
        cx.debug_bounds("commit-parent-0")
            .is_some_and(|link| found(viewport, link))
    })
}

/// Only the keyboard reveals a parent's control. A press on the part of
/// one the message's fold leaves in view scrolls nothing, and focus
/// placed on it while the pointer was the last input leaves it cut by
/// the fold where it is.
#[gpui::test]
async fn a_parent_s_control_a_pointer_reaches_is_not_revealed(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &parented_script(10)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    assert!(
        resize_until_parent(cx, |viewport, link| {
            link.top() + px(4.) < viewport.bottom() && link.bottom() > viewport.bottom() + px(4.)
        }),
        "a window height leaves the fold across the parent's control"
    );
    let link = cx.debug_bounds("commit-parent-0").expect("drawn");
    cx.simulate_click(
        point(link.center().x, link.top() + px(2.)),
        Modifiers::none(),
    );
    settle(&app, cx).await;
    draw(cx);
    assert_eq!(
        cx.debug_bounds("commit-parent-0"),
        Some(link),
        "a click on the control scrolls nothing"
    );
    // Focus moves here, whatever the click did with it: onto the
    // message, then onto the control, the pointer still the last input.
    let message = app
        .read_with(cx, |app, _| app.inspector_message.focus())
        .expect("the message is presented");
    cx.update(|window, cx| window.focus(&message, cx));
    draw(cx);
    assert!(
        cx.update(|window, _| message.is_focused(window)),
        "the message holds focus before the control takes it"
    );
    let parent =
        cx.update(|_, cx| app.update(cx, |app, cx| app.inspector_message.parent_focus(0, cx)));
    cx.update(|window, cx| window.focus(&parent, cx));
    draw(cx);
    draw(cx);
    assert!(
        cx.update(|window, _| parent.is_focused(window)),
        "the control holds focus"
    );
    assert_eq!(
        cx.debug_bounds("commit-parent-0"),
        Some(link),
        "focus placed after the pointer leaves the control where it is"
    );
}

/// The list paints the metadata's row whole once its top is in the
/// message's view, so a parent's control can lie past the fold, where
/// Tab lands on it and the frame shows nothing of it. Revealed as the
/// keyboard moves onto it, the control shows whole, its ring whole and
/// clear of the message's edges, the last parent's room kept below it;
/// and a person who then scrolls the message by hand is not pulled back.
#[gpui::test]
async fn a_parent_s_control_is_revealed_whole_as_tab_reaches_it(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &parented_script(10)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    // The list paints a row that starts in its view, the metadata whole
    // with the parents' row below the fold: a window that leaves the
    // metadata's top inside the message's view and its parents past it.
    assert!(
        resize_until_parent(cx, |viewport, link| link.top() >= viewport.bottom()),
        "a window height leaves the parent's control past the fold, in a painted row"
    );

    let message = app
        .read_with(cx, |app, _| app.inspector_message.focus())
        .expect("the message is presented");
    let parent =
        cx.update(|_, cx| app.update(cx, |app, cx| app.inspector_message.parent_focus(0, cx)));
    cx.update(|window, cx| window.focus(&message, cx));
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| parent.is_focused(window)),
        "Tab moves from the message onto its parent's control"
    );
    let viewport = cx.debug_bounds("commit-message-viewport").unwrap();
    let link = cx.debug_bounds("commit-parent-0").expect("drawn");
    let room = cx.read(appearance::button_ring_room);
    assert!(
        link.top() - room >= viewport.top() && link.bottom() + room <= viewport.bottom() + px(0.5),
        "the control is shown whole with its ring's room: {link:?} in {viewport:?}"
    );
    assert!(
        ring_whole_around(cx, link),
        "its ring is drawn whole in that frame: {link:?}"
    );

    // By hand, the person scrolls the message back up and away from it;
    // no later frame brings it back.
    crate::tags::tests::scroll_down(
        cx,
        viewport.center(),
        ScrollDelta::Pixels(point(px(0.), px(200.))),
    );
    draw(cx);
    draw(cx);
    let scrolled = cx.debug_bounds("commit-parent-0");
    assert!(
        scrolled.is_none_or(|bounds| bounds.top() > viewport.bottom() - room),
        "scrolled back by hand, the control is not pulled into view again: {scrolled:?}"
    );
}

/// A merge whose message runs `lines` lines, the head of main: two
/// parents' controls, in the metadata's row after that message.
fn merged_script(lines: usize) -> String {
    let body: String = (1..=lines)
        .map(|line| format!("Body line {line}\n"))
        .collect();
    let message = format!("fixture notes\n\n{body}");
    format!(
        "commit refs/heads/main\nmark :1\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nfirst\nM 100644 inline notes.txt\ndata 5\nnote\n\ncommit refs/heads/side\nmark :2\ncommitter Fixture <fixture@example.invalid> 1700000001 +0000\ndata 4\nside\nfrom :1\nM 100644 inline side.txt\ndata 5\nside\n\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000002 +0000\ndata {}\n{message}\nfrom :1\nmerge :2\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n",
        message.len(),
    )
}

/// Presses `key`, which moves focus onto `parent`, the control drawn as
/// `selector`: in every frame painted since, the first that draws the
/// new focus included, the control lies whole in the message's view with
/// its ring's room, and its ring is drawn whole.
fn key_reveals_parent(
    cx: &mut VisualTestContext,
    reveal: &crate::focus_reveal::FocusReveal,
    key: &str,
    parent: &FocusHandle,
    selector: &'static str,
) {
    let room = cx.read(appearance::button_ring_room);
    reveal.take_painted();
    cx.simulate_keystrokes(key);
    draw(cx);
    assert!(
        cx.update(|window, _| parent.is_focused(window)),
        "{key} moves onto {selector}"
    );
    // A frame drawn as the key arrives still holds the focus before it.
    let frames: Vec<_> = reveal
        .take_painted()
        .into_iter()
        .filter(|frame| frame.focus == Some(parent.downgrade()))
        .collect();
    assert!(!frames.is_empty(), "{key} paints {selector}'s focus");
    for (index, frame) in frames.iter().enumerate() {
        let ring = frame
            .control
            .unwrap_or_else(|| panic!("frame {index} after {key} draws {selector}"))
            .dilate(room);
        assert!(
            ring.top() + px(0.01) >= frame.viewport.top()
                && ring.bottom() <= frame.viewport.bottom() + px(0.01),
            "frame {index} of {} after {key} shows {selector} whole: {ring:?} in {:?}",
            frames.len(),
            frame.viewport
        );
    }
    let link = cx.debug_bounds(selector).expect("drawn");
    assert!(
        ring_whole_around(cx, link),
        "{selector}'s ring is drawn whole: {link:?}"
    );
}

/// The list draws no row below its view, so under a long message the
/// parents' controls are not in the window at all: Tab went from the
/// message straight to the files, and the parents could be reached only
/// after scrolling to them. Tab now meets each parent there, from either
/// side, and shows it whole with its ring in the first frame that draws
/// the focus; a person who scrolls away from a focused parent is left
/// where they scrolled to, and the keyboard goes on from that parent.
#[gpui::test]
async fn tab_reaches_a_parent_s_control_below_a_long_message(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &merged_script(200)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    assert!(
        cx.debug_bounds("commit-parent-0").is_none(),
        "the long message leaves the metadata's row undrawn"
    );
    let (message, reveal) = app.read_with(cx, |app, _| {
        (
            app.inspector_message
                .focus()
                .expect("the message is presented"),
            app.inspector_message
                .parent_reveal()
                .expect("the message's reveal"),
        )
    });
    let (first, second) = cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            (
                app.inspector_message.parent_focus(0, cx),
                app.inspector_message.parent_focus(1, cx),
            )
        })
    });
    cx.update(|window, cx| window.focus(&message, cx));
    draw(cx);
    key_reveals_parent(cx, &reveal, "tab", &first, "commit-parent-0");
    key_reveals_parent(cx, &reveal, "tab", &second, "commit-parent-1");

    let away = |cx: &mut VisualTestContext| {
        let viewport = cx.debug_bounds("commit-message-viewport").unwrap();
        crate::tags::tests::scroll_down(
            cx,
            viewport.center(),
            ScrollDelta::Pixels(point(px(0.), px(200_000.))),
        );
        draw(cx);
        draw(cx);
        assert!(
            cx.debug_bounds("commit-parent-0").is_none(),
            "scrolled back by hand, the parents are not pulled into view"
        );
    };
    away(cx);
    assert!(
        cx.update(|window, _| second.is_focused(window)),
        "the control scrolled away from keeps focus"
    );
    key_reveals_parent(cx, &reveal, "shift-tab", &first, "commit-parent-0");

    // From the stop after the last parent, Shift+Tab comes back to it.
    key_reveals_parent(cx, &reveal, "tab", &second, "commit-parent-1");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| !second.is_focused(window)
            && !first.is_focused(window)
            && !message.is_focused(window)),
        "Tab goes on past the parents"
    );
    away(cx);
    key_reveals_parent(cx, &reveal, "shift-tab", &second, "commit-parent-1");
}

/// With the metadata's row drawn its controls are the parents' only
/// stops: a stand-in drawn beside them would hold a second place in
/// Tab's order under the same handle, and Shift+Tab would go round
/// between the two parents and never reach the message.
#[gpui::test]
async fn shift_tab_walks_a_drawn_row_s_parents_to_the_message(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &merged_script(1)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    assert!(
        cx.debug_bounds("commit-parent-1").is_some(),
        "the short message leaves the metadata's row drawn"
    );
    let message = app
        .read_with(cx, |app, _| app.inspector_message.focus())
        .expect("the message is presented");
    let (first, second) = cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            (
                app.inspector_message.parent_focus(0, cx),
                app.inspector_message.parent_focus(1, cx),
            )
        })
    });
    cx.update(|window, cx| window.focus(&second, cx));
    draw(cx);
    for (handle, stop) in [(&first, "the first parent"), (&message, "the message")] {
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        assert!(
            cx.update(|window, _| handle.is_focused(window)),
            "Shift+Tab meets {stop}"
        );
    }
}

/// Three commits on main, the newest two with a message of `lines` lines
/// and a parent each.
fn chained_script(lines: usize) -> String {
    let body: String = (1..=lines)
        .map(|line| format!("Body line {line}\n"))
        .collect();
    let message = format!("fixture notes\n\n{body}");
    let length = message.len();
    format!(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nfirst\nM 100644 inline notes.txt\ndata 5\nnote\n\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000001 +0000\ndata {length}\n{message}\nM 100644 inline notes.txt\ndata 6\nnotes\n\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000002 +0000\ndata {length}\n{message}\nM 100644 inline notes.txt\ndata 7\nnotes2\n\ndone\n",
    )
}

/// A parent's control keeps focus through a change of commit, its handle
/// being every commit's, and that is no move of focus: the new commit's
/// long message opens at its top, not scrolled to its metadata.
#[gpui::test]
async fn a_new_commit_opens_at_its_message_while_a_parent_keeps_focus(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &chained_script(200)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    let (message, reveal) = app.read_with(cx, |app, _| {
        (
            app.inspector_message
                .focus()
                .expect("the message is presented"),
            app.inspector_message
                .parent_reveal()
                .expect("the message's reveal"),
        )
    });
    let parent =
        cx.update(|_, cx| app.update(cx, |app, cx| app.inspector_message.parent_focus(0, cx)));
    cx.update(|window, cx| window.focus(&message, cx));
    draw(cx);
    key_reveals_parent(cx, &reveal, "tab", &parent, "commit-parent-0");

    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(1, window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert!(
        cx.update(|window, _| parent.is_focused(window)),
        "the parent's control keeps focus across the commits"
    );
    assert!(
        cx.debug_bounds("commit-parent-0").is_none(),
        "the new commit's long message opens at its top"
    );
}

/// A control taller than the view, with its ring, cannot be whole: it
/// shows its leading edge from the first frame that draws the focus,
/// where the reveal's own rule leaves it, so no later frame moves it.
#[gpui::test]
async fn a_parent_taller_than_the_view_leads_from_its_first_frame(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &merged_script(200)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let room = cx.read(appearance::button_ring_room);
    let mut probe_view = |height: u16| -> Pixels {
        cx.simulate_resize(size(px(1000.), px(height as f32)));
        draw(cx);
        cx.debug_bounds("commit-message-viewport")
            .unwrap()
            .size
            .height
    };
    let in_band = |h: Pixels| h > room * 2. && h < px(40.);
    let mut found = in_band(probe_view(440)) || in_band(probe_view(260));
    if !found {
        let (mut lo, mut hi) = (260u16, 440u16);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            let h = probe_view(mid);
            if in_band(h) {
                found = true;
                break;
            } else if h <= room * 2. {
                lo = mid;
            } else {
                hi = mid;
            }
        }
    }
    if !found {
        found = (260..=440)
            .rev()
            .step_by(2)
            .any(|height| in_band(probe_view(height)));
    }
    assert!(
        found,
        "a window height leaves a view shorter than the control"
    );
    let (message, reveal) = app.read_with(cx, |app, _| {
        (
            app.inspector_message
                .focus()
                .expect("the message is presented"),
            app.inspector_message
                .parent_reveal()
                .expect("the message's reveal"),
        )
    });
    let parent =
        cx.update(|_, cx| app.update(cx, |app, cx| app.inspector_message.parent_focus(0, cx)));
    cx.update(|window, cx| window.focus(&message, cx));
    draw(cx);
    reveal.take_painted();
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| parent.is_focused(window)),
        "Tab moves onto the parent's control"
    );
    let frames: Vec<_> = reveal
        .take_painted()
        .into_iter()
        .filter(|frame| frame.focus == Some(parent.downgrade()))
        .collect();
    let first = frames.first().expect("a frame draws the new focus");
    let ring = first
        .control
        .expect("the first frame draws it")
        .dilate(room);
    assert!(
        (ring.top() - first.viewport.top()).abs() < px(0.01),
        "its leading edge starts the view: {ring:?} in {:?}",
        first.viewport
    );
    for frame in &frames {
        assert!(
            (frame.offset - first.offset).abs() < px(0.01),
            "no later frame moves it: {:?} after {:?}",
            frame.offset,
            first.offset
        );
    }
}

/// At 18 pt in a window 440 px tall the message's view is shorter than
/// the metadata's row, so bringing that row to the top of the view
/// leaves the parent's control below the fold: the first frame that
/// draws the focus still shows it whole, with its ring.
#[gpui::test]
async fn tab_shows_a_parent_s_control_whole_in_a_view_shorter_than_its_row(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = history_window_from(cx, &merged_script(200)).await;
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(1000.), px(440.)));
    draw(cx);
    assert!(
        cx.debug_bounds("commit-parent-0").is_none(),
        "the long message leaves the metadata's row undrawn"
    );
    let (message, reveal) = app.read_with(cx, |app, _| {
        (
            app.inspector_message
                .focus()
                .expect("the message is presented"),
            app.inspector_message
                .parent_reveal()
                .expect("the message's reveal"),
        )
    });
    let first =
        cx.update(|_, cx| app.update(cx, |app, cx| app.inspector_message.parent_focus(0, cx)));
    cx.update(|window, cx| window.focus(&message, cx));
    draw(cx);
    key_reveals_parent(cx, &reveal, "tab", &first, "commit-parent-0");
}

/// A parent's control fits the 156 px inspector of an 18 pt half tile,
/// 461 × 980: "P1 · ‹hash›", 148 px wide where the inspector leaves
/// 128.5 px, widened the metadata past the inspector and the date line,
/// wrapped at that width, ran past its edge. There it reads "P1", named
/// for its parent's full hash as its tooltip is, and the metadata stays
/// inside the viewport; in a 1,000 px window it keeps the hash.
#[gpui::test]
async fn parent_controls_fit_a_half_tile_inspector(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(2, 40)).await;
    let parent = app.read_with(cx, |app, _| {
        app.selected_commit
            .and_then(|index| app.commits.get(index))
            .and_then(|commit| commit.parents.first().cloned())
            .expect("the selected commit's parent")
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    cx.simulate_resize(size(px(461.), px(980.)));
    draw(cx);
    let viewport = cx.debug_bounds("commit-message-viewport").unwrap();
    let metadata = cx.debug_bounds("commit-metadata").unwrap();
    let control = cx.debug_bounds("commit-parent-0").unwrap();
    let inset = cx.update(|window, _| window.rem_size() * 0.75);
    // A list item is laid out as a root, which rounds its 155.5 px to
    // 156: the half pixel is the metadata's padding, beyond its text.
    assert!(
        metadata.right() <= viewport.right() + px(0.5),
        "{metadata:?} inside {viewport:?}"
    );
    assert!(
        control.right() <= viewport.right() - inset,
        "{control:?} inside {viewport:?}"
    );
    assert_eq!(
        COMPACT_LABELS.with(|names| names.borrow().get("commit-parent-0").cloned()),
        Some(format!("Compare against parent 1 · {parent}").into()),
        "P1, named for its parent's hash"
    );
    let short = cx.update(|window, _| {
        line_widths(&[("P1", appearance::ui_text(12.))], window) + appearance::ui_size(20.)
    });
    assert!(
        control.size.width <= short.max(appearance::ui_size(28.)) + px(0.5),
        "{control:?} reads P1"
    );
    // Wide, it keeps the hash.
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let wide = cx.debug_bounds("commit-parent-0").unwrap();
    assert!(
        wide.size.width > control.size.width,
        "{wide:?} keeps the hash"
    );
    assert_eq!(
        COMPACT_LABELS.with(|names| names.borrow().get("commit-parent-0").cloned()),
        None
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// In a 461 × 490 window, at the default size and at 18 pt, the compact
/// Actions trigger beside the filter is a 28 px control in Refresh's
/// frame showing the more-actions dots centred in it, not a bare caret;
/// it is a button named "Working changes and recovery actions", and Tab
/// from the filter and Enter open its menu, which Escape closes.
#[gpui::test]
async fn compact_actions_is_a_named_more_actions_menu(cx: &mut TestAppContext) {
    const NAME: &str = "Working changes and recovery actions";
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let directories = "menu-item: Directories · MenuItemCheckBox False";
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        let at = format!("{text} pt");
        assert!(cx.debug_bounds("working-toolbar").is_some(), "{at}: tight");
        let control = cx.update(|window, _| window.pixel_snap(appearance::ui_size(28.)));
        let trigger = cx.debug_bounds("working-recovery-menu").unwrap();
        assert_eq!(
            (trigger.size.width, trigger.size.height),
            (control, control),
            "{at}: {trigger:?}"
        );
        if let Some(refresh) = cx.debug_bounds("refresh-working") {
            assert_eq!(refresh.size, trigger.size, "{at}: beside {refresh:?}");
            assert_eq!(refresh.top(), trigger.top(), "{at}: beside {refresh:?}");
        }
        // The dots, centred: no caret beside them.
        let dots = cx
            .debug_bounds("working-recovery-more")
            .unwrap_or_else(|| panic!("{at}: the more-actions dots"));
        let slack = px(0.5);
        assert!(
            (dots.center().x - trigger.center().x).abs() <= slack
                && (dots.center().y - trigger.center().y).abs() <= slack,
            "{at}: {dots:?} centred in {trigger:?}"
        );
        assert_eq!(
            COMPACT_NAMES.with(|names| names.borrow().get("working-recovery-menu").copied()),
            Some(NAME),
            "{at}"
        );

        // Tab from the filter reaches it, and Enter opens its menu.
        let filter = app.read_with(cx, |app, cx| app.working_filter.read(cx).focus_handle(cx));
        cx.update(|window, cx| window.focus(&filter, cx));
        draw(cx);
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert!(cx.debug_bounds(directories).is_none(), "{at}: closed");
        cx.simulate_keystrokes("enter");
        draw(cx);
        assert!(
            cx.debug_bounds(directories).is_some(),
            "{at}: Enter opens the menu"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds(directories).is_none(), "{at}: Escape");
    }
    // It is a button with its name.
    let nodes = crate::worktrees::ring_room_tests::row_nodes(
        cx,
        vec![crate::recovery::working_actions_trigger(true, true)],
    );
    let [node] = nodes.as_slice() else {
        panic!("one node, not {nodes:?}");
    };
    assert_eq!(node.role(), gpui::accesskit::Role::Button);
    assert_eq!(node.label(), Some(NAME));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// From a 461 and a 640 px wide window's shortest height to a tall one,
/// 1,010 px at the default size and 1,400 px at 18 pt, where the
/// controls keep their own rows beside the composer's one-line
/// description, the Working Changes inspector never
/// cuts a control above its list: the selection controls are whole in
/// their own rows, the icon-only ones in a narrow inspector included, or
/// they have given way to the one row of the tight form, and the list
/// keeps its heading and first file whole.
#[gpui::test]
async fn working_controls_stay_whole_at_every_height(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let mut forms = std::collections::BTreeSet::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let tallest = if text == 18 { 1400 } else { 1010 };
        for width in [461., 640.] {
            let mut is_tight = |h: u16| -> bool {
                cx.simulate_resize(size(px(width), px(h as f32)));
                draw(cx);
                cx.debug_bounds("working-toolbar").is_some()
            };
            let tight_lo = is_tight(490);
            let tight_hi = is_tight(tallest);
            let mut heights = vec![490u16, tallest];
            if tight_lo != tight_hi {
                let (mut lo, mut hi) = (490u16, tallest);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if is_tight(mid) == tight_lo {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                heights.extend([lo.saturating_sub(2).max(490), lo, hi, (hi + 2).min(tallest)]);
            }
            heights.sort_unstable();
            heights.dedup();
            for height in heights {
                cx.simulate_resize(size(px(width), px(height as f32)));
                draw(cx);
                let at = format!("{text} pt in {width} × {height}");
                let (outer, controls) = match cx.debug_bounds("working-toolbar") {
                    Some(toolbar) => (toolbar, vec!["working-filter", "working-recovery-menu"]),
                    None => (
                        cx.debug_bounds("working-selection").expect(&at),
                        vec![
                            "working-filter",
                            "group-working",
                            "stage-selection",
                            "unstage-selection",
                            "working-selection-count",
                        ],
                    ),
                };
                forms.insert((
                    text,
                    cx.debug_bounds("working-toolbar").is_some(),
                    cx.debug_bounds("group-working")
                        .is_some_and(|control| control.size.width <= control.size.height),
                ));
                for selector in controls {
                    let control = cx.debug_bounds(selector).expect(selector);
                    assert!(
                        control.top() >= outer.top() - px(0.01)
                            && control.bottom() <= outer.bottom() + px(0.01),
                        "{at}: {selector} {control:?} in {outer:?}"
                    );
                }
                let pane = cx.debug_bounds("working-pane").expect(&at);
                let file = cx.debug_bounds("working-row-1").expect(&at);
                assert!(
                    file.top() >= pane.top() && file.bottom() <= pane.bottom(),
                    "{at}: {file:?} in {pane:?}"
                );
            }
        }
    }
    // The sweep reached the tight form, the labelled controls and the
    // icon-only ones at 18 pt.
    for form in [
        (13, true, false),
        (13, false, false),
        (18, true, false),
        (18, false, true),
    ] {
        assert!(forms.contains(&form), "{form:?} in {forms:?}");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    let _ = app;
}

/// The Working Changes list, whose five rows overflow it in a 461 × 490
/// and a 640 × 680 window at the default size and at 18 pt, is a whole
/// number of rows tall inside its border: every row it shows is whole,
/// and the next begins at its bottom edge rather than being cut through
/// its text, as the Unstaged heading was at 640 × 680. What is left
/// below its last whole row lies between it and the short composer.
#[gpui::test]
async fn working_list_shows_whole_rows(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    let total = app.read_with(cx, |app, _| app.working_rows.len());
    assert_eq!(total, 5);
    for (width, height, text) in [
        (461., 490., 13),
        (461., 490., 18),
        (640., 680., 13),
        (640., 680., 18),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let (row, border) = cx.update(|window, cx| {
            (
                window.pixel_snap(px(app.read(cx).settings.density.file_row_height())),
                window.pixel_snap(px(1.)),
            )
        });
        let pane = cx.debug_bounds("working-pane").expect(&at);
        let (top, bottom) = (pane.top() + border, pane.bottom() - border);
        let rows = (bottom - top) / row;
        assert!(
            (rows - rows.round()).abs() < 0.01 && rows.round() < total as f32,
            "{at}: the list {pane:?} holds {rows} rows of {row:?}"
        );
        let mut shown = 0;
        for index in 0..total {
            let selector: &'static str = format!("working-row-{index}").leak();
            let Some(item) = cx.debug_bounds(selector) else {
                continue;
            };
            if item.bottom() <= top + px(0.01) || item.top() >= bottom - px(0.01) {
                continue;
            }
            assert!(
                item.top() >= top - px(0.01) && item.bottom() <= bottom + px(0.01),
                "{at}: {selector} {item:?} cut by the list {pane:?}"
            );
            shown += 1;
        }
        assert_eq!(shown as f32, rows.round(), "{at}");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Staged and Unstaged headings keep their texts and their trailing
/// Unstage all and Stage all inside the file list's inset, in a 461 × 490
/// window at the default size and at 18 pt and in a 1480 × 980 one. At
/// 18 pt in the 156 px inspector each action keeps its icon as a 28 px
/// control named "Unstage all" or "Stage all", and the group's name
/// leaves with the glyph kept beside the count; at the default size and
/// in the wide window each heading keeps its labelled form.
#[gpui::test]
async fn section_headings_keep_their_actions_inside_the_list(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let unstaged = app.read_with(cx, |app, _| {
        app.working_rows
            .iter()
            .position(|row| {
                matches!(
                    row,
                    crate::workspace::WorkingRow::Heading(gitturtle_core::ChangeArea::Unstaged, _)
                )
            })
            .unwrap()
    });
    let headings = [
        (
            0,
            "unstage-all",
            "Unstage all",
            [
                "staged-heading-icon",
                "staged-heading-label",
                "staged-heading-count",
            ],
        ),
        (
            unstaged,
            "stage-all",
            "Stage all",
            [
                "unstaged-heading-icon",
                "unstaged-heading-label",
                "unstaged-heading-count",
            ],
        ),
    ];
    for (text, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 1480., 980.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt at {width} × {height}");
        let (inset, control) = cx.update(|window, _| {
            (
                window.pixel_snap(window.rem_size() * 0.75),
                window.pixel_snap(appearance::ui_size(28.)),
            )
        });
        let narrow = text == 18;
        for (row, selector, name, [glyph, label, count]) in headings {
            app.update(cx, |app, _| {
                app.working_scroll.scroll_to_item(row, ScrollStrategy::Top)
            });
            draw(cx);
            // Only the names the settled layout gives: a frame laid out
            // at the previous width can have named a compact form.
            COMPACT_NAMES.with(|names| names.borrow_mut().clear());
            app.update(cx, |_, cx| cx.notify());
            draw(cx);
            let pane = cx.debug_bounds("working-pane").unwrap();
            // Inside the list's 1 px border, at the rows' leading inset.
            let (start, end) = (
                pane.left() + px(1.) + inset - px(0.5),
                pane.right() - px(1.) - inset + px(0.5),
            );
            let action = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} at {at}"));
            let count = cx
                .debug_bounds(count)
                .unwrap_or_else(|| panic!("{count} at {at}"));
            let mut parts = vec![(selector, action)];
            for part in [glyph, label] {
                parts.extend(cx.debug_bounds(part).map(|bounds| (part, bounds)));
            }
            parts.push(("count", count));
            for (part, bounds) in &parts {
                assert!(
                    bounds.left() >= start && bounds.right() <= end,
                    "{at}: {part} {bounds:?} outside {start:?}..{end:?}"
                );
            }
            assert!(
                count.right() <= action.left(),
                "{at}: {count:?} before {action:?}"
            );
            // The file rows' tiles stand in the headings' column, the list's,
            // and the Changes header's icon, at the filter's inset, the list's
            // 1 px margin and border before it (DESIGN.md, "One left edge").
            if let Some(heading) = cx.debug_bounds(glyph) {
                let rows = app.read_with(cx, |app, _| app.working_rows.len());
                let mut column: Vec<(&str, Bounds<Pixels>)> = cx
                    .debug_bounds("working-header-icon")
                    .map(|icon| {
                        let on = icon.origin + point(px(2.), px(0.));
                        ("the header's icon, 2 px on", Bounds::new(on, icon.size))
                    })
                    .into_iter()
                    .collect();
                for row in 0..rows {
                    let tile: &'static str = format!("working-tile-{row}").leak();
                    column.extend(
                        cx.debug_bounds(tile)
                            .map(|bounds| ("a file's tile", bounds)),
                    );
                }
                for (part, bounds) in column {
                    assert!(
                        (bounds.left() - heading.left()).abs() <= px(0.5),
                        "{at}: {part} {bounds:?} in {glyph}'s column {heading:?}"
                    );
                }
            }
            // The glyph tells the groups apart wherever the name has left.
            assert!(cx.debug_bounds(glyph).is_some(), "{at}: {glyph}");
            assert_eq!(cx.debug_bounds(label).is_some(), !narrow, "{at}: {label}");
            let names = COMPACT_NAMES.with(|names| names.borrow().clone());
            if narrow {
                assert_eq!(action.size.width, control, "{at}: {selector} {action:?}");
                assert_eq!(names.get(selector), Some(&name), "{at}: {selector}");
            } else {
                assert!(action.size.width > control, "{at}: {selector} {action:?}");
                assert_eq!(names.get(selector), None, "{at}: {selector}");
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The composer's title line, fields and commit action stay inside its
/// column in a 461 × 490 window at the default size and at 18 pt, in a
/// 430 × 490 and a 461 × 1400 one at 18 pt and in a 1480 × 980 one; where
/// the list and the composer scroll together, that column ends the scroll
/// cue's gutter short of the body's right. At 18 pt in the 156 px
/// inspector the title counter reads "0/72", named "0/72 suggested";
/// the title's placeholder reads its short whole word, "Summarize", where
/// it once read "Summarize t…", and the description's, where the composer
/// draws it, ends with an ellipsis at a character boundary inside its
/// field; and the commit action reads "Commit", named with its whole
/// label, such as "Write a commit title". In the narrowest form, at 18
/// pt in the 125.5 px inspector of a 430 × 490 window, where the
/// composer lies beside the body's scroll cue, the title's placeholder
/// reads "Summary", since "Summarize" (89.7 px) does not fit its field,
/// rather than "Summari…", and since "Commit" (64.8 px) does not fit the
/// 43.5 px beside its icon, Commit keeps its word, drawn whole, and drops
/// its icon: a lone glyph is less clear than the word for a full-width
/// primary action. Wherever they fit, the counter, the title's
/// placeholder, the label and the icon stay whole.
#[gpui::test]
async fn narrow_composer_keeps_its_texts_inside_the_column(cx: &mut TestAppContext) {
    use crate::workspace::{
        DESCRIPTION_PLACEHOLDER, TITLE_PLACEHOLDER, TITLE_SHORT_PLACEHOLDER,
        TITLE_SHORTEST_PLACEHOLDER,
    };
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let sizes = [
        (13, 461., 490.),
        (18, 461., 490.),
        (18, 430., 490.),
        (18, 461., 1400.),
        (13, 1480., 980.),
    ];
    let gutter = crate::tags::ScrollCue::gutter();
    for (text, width, height) in sizes {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        // Only the names the settled layout gives: a frame laid out at
        // the previous width can have named a compact form.
        COMPACT_LABELS.with(|names| names.borrow_mut().clear());
        CONTROL_ICONS.with(|icons| icons.borrow_mut().clear());
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        let at = format!("{text} pt at {width} × {height}");
        let narrow = text == 18;
        let narrowest = narrow && width < 461.;
        let (rem, inset) = cx.update(|window, _| {
            (
                window.rem_size(),
                window.pixel_snap(window.rem_size() * 0.75),
            )
        });
        let width_of = |cx: &mut VisualTestContext, text: &str, size: Pixels| {
            cx.update(|window, _| shaped_width(text, size, window.text_style().font_weight, window))
        };
        let composer = cx.debug_bounds("commit-composer").unwrap();
        let body = cx.debug_bounds("working-body").unwrap();
        let scrolled =
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.);
        let (start, end) = (
            composer.left() + inset - px(0.5),
            if scrolled {
                body.right() - gutter
            } else {
                composer.right() - inset
            } + px(0.5),
        );
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} at {at}"))
        };
        for selector in [
            "commit-title-name",
            "commit-title-counter",
            "commit-title",
            "commit-staged",
        ] {
            let bounds = bounds(cx, selector);
            assert!(
                bounds.left() >= start && bounds.right() <= end,
                "{at}: {selector} {bounds:?} outside {start:?}..{end:?}"
            );
        }
        let labels = COMPACT_LABELS.with(|names| names.borrow().clone());
        let name = |selector| labels.get(selector).map(|name| name.to_string());
        // The counter draws "suggested" where it fits, else names it.
        let counter = bounds(cx, "commit-title-counter");
        let shown = if narrow { "0/72" } else { "0/72 suggested" };
        assert_eq!(
            counter.size.width,
            width_of(cx, shown, appearance::ui_text(11.)).ceil(),
            "{at}: the counter reads {shown:?}"
        );
        assert_eq!(
            name("commit-title-counter").as_deref(),
            narrow.then_some("0/72 suggested"),
            "{at}"
        );
        // The commit action's label fits inside the edge a disabled
        // action keeps, beside its icon: its whole label, or "Commit"
        // named with it; where not even "Commit" fits there, "Commit"
        // alone, whole, without the icon. The label depends on the Git
        // identity the fixture finds ("Write a commit title" with one),
        // so it is read back.
        let commit = bounds(cx, "commit-staged");
        let edge = commit.size.width - rem * 0.625 * 2. - px(2.);
        let beside = edge - px(16.) - rem * 0.5;
        let whole = app.read_with(cx, |app, cx| app.commit_action_label(cx));
        let compact = width_of(cx, &whole, rem) > beside;
        assert!(compact || !narrow, "{at}: {whole:?} in {beside:?}");
        assert!(!compact || width < 1000., "{at}: {whole:?} in {beside:?}");
        let bare = width_of(cx, "Commit", rem) > beside;
        assert_eq!(
            bare, narrowest,
            "{at}: \"Commit\" beside its icon in {beside:?}"
        );
        let icon = CONTROL_ICONS.with(|icons| icons.borrow().get("commit-staged").cloned());
        assert_eq!(
            icon.as_deref(),
            (!bare).then_some("icons/commit.svg"),
            "{at}: Commit's icon"
        );
        let shown = if compact { "Commit" } else { whole.as_str() };
        let room = if bare { edge } else { beside };
        assert!(
            width_of(cx, shown, rem) <= room,
            "{at}: {shown:?} in {room:?}"
        );
        assert_eq!(
            name("commit-staged"),
            compact.then(|| whole.clone()),
            "{at}"
        );
        // Each placeholder fits the field it painted in: whole, the
        // title's in its short whole word, or cut before an ellipsis.
        let placeholders = app.read_with(cx, |app, cx| {
            [
                (
                    TITLE_PLACEHOLDER,
                    app.commit_title.read(cx).text_bounds(),
                    app.commit_title
                        .read(cx)
                        .presentation()
                        .placeholder()
                        .clone(),
                ),
                (
                    DESCRIPTION_PLACEHOLDER,
                    app.commit_message.read(cx).text_bounds(),
                    app.commit_message
                        .read(cx)
                        .presentation()
                        .placeholder()
                        .clone(),
                ),
            ]
        });
        assert!(
            cx.debug_bounds("commit-description").is_some(),
            "{at}: the description"
        );
        for (whole, field, shown) in placeholders {
            let field = field.unwrap_or_else(|| panic!("{at}: {whole:?} unpainted"));
            assert!(
                width_of(cx, &shown, appearance::ui_text(12.)) <= field.size.width,
                "{at}: {shown:?} in {field:?}"
            );
            // Its whole-word forms, from the longest; only the shortest
            // is ever cut.
            let forms: &[&str] = if whole == TITLE_PLACEHOLDER {
                &[
                    TITLE_PLACEHOLDER,
                    TITLE_SHORT_PLACEHOLDER,
                    TITLE_SHORTEST_PLACEHOLDER,
                ]
            } else {
                &[whole]
            };
            let shortest = forms[forms.len() - 1];
            let stem = shown.trim_end_matches('…');
            assert!(
                forms.contains(&shown.as_ref())
                    || (shown.ends_with('…') && !stem.is_empty() && shortest.starts_with(stem)),
                "{at}: {shown:?} for {whole:?}"
            );
            if whole == TITLE_PLACEHOLDER {
                // Where the whole title placeholder does not fit, it reads
                // the short "Summarize", not "Summarize t…", and beside
                // the body's scroll cue "Summary", not "Summari…".
                let expected = if narrowest {
                    TITLE_SHORTEST_PLACEHOLDER
                } else if narrow {
                    TITLE_SHORT_PLACEHOLDER
                } else {
                    TITLE_PLACEHOLDER
                };
                assert_eq!(shown.as_ref(), expected, "{at}");
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The title counter counts the title as committed, without what an
/// input method is still composing in it, which is not yet text: with
/// "Fixed: " typed and "nihaoshijie" composing after it, as Pinyin
/// composes, the counter reads "7/72 suggested" at 13 pt in a 1480 × 980
/// window, not "18/72"; with "你好世界" committed in its place it reads
/// "11/72 suggested"; and at 18 pt in a 461 × 490 one, with "nihao"
/// composing after it, it draws "11/72", named "11/72 suggested", not
/// "16/72 suggested". It counted the composition: while fcitx5 composed
/// "U+4e2d" in an empty title the counter read "6/72 suggested" (QA-92).
#[gpui::test]
async fn the_title_counter_counts_committed_text_only(cx: &mut TestAppContext) {
    use gpui::EntityInputHandler as _;
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let title = app.read_with(cx, |app, _| app.commit_title.clone());
    let value = |cx: &mut VisualTestContext| title.read_with(cx, |title, _| title.value());
    let compose = |cx: &mut VisualTestContext, text: &str| {
        cx.update(|window, cx| {
            title.update(cx, |title, cx| {
                title.replace_and_mark_text_in_range(None, text, None, window, cx)
            })
        });
        draw(cx);
    };
    let width = |cx: &mut VisualTestContext, text: &str| {
        cx.update(|window, _| {
            shaped_width(
                text,
                appearance::ui_text(11.),
                window.text_style().font_weight,
                window,
            )
        })
        .ceil()
    };
    // Digits share one width, so each reading is told from the one it is
    // not by a count of other digits.
    let reads = |cx: &mut VisualTestContext, at: &str, shown: &str, not: Option<&str>| {
        if let Some(not) = not {
            assert_ne!(
                width(cx, shown),
                width(cx, not),
                "{at}: {shown:?} and {not:?} differ in width"
            );
        }
        let counter = cx
            .debug_bounds("commit-title-counter")
            .expect("the counter is drawn");
        assert_eq!(
            counter.size.width,
            width(cx, shown),
            "{at}: the counter reads {shown:?}, not {not:?}"
        );
    };

    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|window, cx| title.update(cx, |title, cx| title.set_value("Fixed: ", window, cx)));
    compose(cx, "nihaoshijie");
    assert_eq!(
        value(cx),
        "Fixed: nihaoshijie",
        "the composition is in the field"
    );
    reads(cx, "composing", "7/72 suggested", Some("18/72 suggested"));
    cx.update(|window, cx| {
        title.update(cx, |title, cx| {
            title.replace_text_in_range(None, "你好世界", window, cx)
        })
    });
    draw(cx);
    assert_eq!(value(cx), "Fixed: 你好世界", "the composition is committed");
    reads(cx, "committed", "11/72 suggested", Some("7/72 suggested"));

    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    compose(cx, "nihao");
    assert_eq!(
        value(cx),
        "Fixed: 你好世界nihao",
        "the field composes again"
    );
    // Only the names the settled layout gives.
    COMPACT_LABELS.with(|names| names.borrow_mut().clear());
    app.update(cx, |_, cx| cx.notify());
    draw(cx);
    reads(cx, "18 pt composing", "11/72", None);
    assert_eq!(
        COMPACT_LABELS
            .with(|names| names.borrow().get("commit-title-counter").cloned())
            .as_deref(),
        Some("11/72 suggested"),
        "18 pt composing: the counter is named by its committed count"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The accessible name the last frame gave `field`: what AccessKit reads
/// from its editing element, which the kit names after the field's
/// `aria_label`, or without one after the placeholder it shows.
fn field_name(cx: &mut VisualTestContext, field: &Entity<InputState>) -> Option<String> {
    input_node(cx, field).label().map(str::to_owned)
}

/// The Changes filter's placeholder fits its field in whole words. In
/// the tight form's one row at 18 pt in a 461 × 490 window, where the
/// field is about 86 px, it reads the short "Filter", whole, where it
/// once read "Filte…", a cut word; in its own row in a 1480 × 980 window,
/// at 13 and at 18 pt, it is the whole "Filter working paths…". Only a
/// field too narrow for "Filter" cuts it before an ellipsis. Whichever
/// form shows, the field keeps its whole name, "Filter working paths",
/// where it was once announced as its fitted placeholder ("Filter…").
#[gpui::test]
async fn working_filter_placeholder_fits_its_field(cx: &mut TestAppContext) {
    use crate::workspace::{FILTER_NAME, FILTER_PLACEHOLDER, FILTER_SHORT_PLACEHOLDER};
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    for (text, width, height, tight) in [
        (18, 461., 490., true),
        (13, 1480., 980., false),
        (18, 1480., 980., false),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        assert_eq!(
            cx.debug_bounds("working-toolbar").is_some(),
            tight,
            "{at}: the one-row form"
        );
        let (field, shown) = app.read_with(cx, |app, cx| {
            let filter = app.working_filter.read(cx);
            (
                filter.text_bounds(),
                filter.presentation().placeholder().clone(),
            )
        });
        let field = field.unwrap_or_else(|| panic!("{at}: the filter unpainted"));
        let drawn = cx.update(|window, _| {
            shaped_width(
                &shown,
                appearance::ui_text(12.),
                window.text_style().font_weight,
                window,
            )
        });
        assert!(drawn <= field.size.width, "{at}: {shown:?} in {field:?}");
        let expected = if tight {
            FILTER_SHORT_PLACEHOLDER
        } else {
            FILTER_PLACEHOLDER
        };
        assert_eq!(shown.as_ref(), expected, "{at}: in {field:?}");
        let filter = app.read_with(cx, |app, _| app.working_filter.clone());
        assert_eq!(
            field_name(cx, &filter).as_deref(),
            Some(FILTER_NAME),
            "{at}: the name"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The History inspector's changed-file filter fits its placeholder in
/// whole words as the Working filter does: in the 156 px inspector at 18
/// pt in a 461 × 490 window it reads the short "Filter", where it once
/// showed "Filter changed" cut at the field's edge, and in a 1480 × 980
/// window the whole "Filter changed paths…". Either way the field keeps
/// its whole name, "Filter changed paths".
#[gpui::test]
async fn changed_file_filter_fits_in_whole_words_and_keeps_its_name(cx: &mut TestAppContext) {
    use crate::workspace::FILTER_SHORT_PLACEHOLDER;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    for (text, width, height, short) in [
        (18, 461., 490., true),
        (13, 1480., 980., false),
        (18, 1480., 980., false),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let filter = app.read_with(cx, |app, _| app.file_filter.clone());
        let (field, shown) = filter.read_with(cx, |filter, _| {
            (
                filter.text_bounds(),
                filter.presentation().placeholder().clone(),
            )
        });
        let field = field.unwrap_or_else(|| panic!("{at}: the filter unpainted"));
        let drawn = cx.update(|window, _| {
            shaped_width(
                &shown,
                appearance::ui_text(12.),
                window.text_style().font_weight,
                window,
            )
        });
        assert!(drawn <= field.size.width, "{at}: {shown:?} in {field:?}");
        let expected = if short {
            FILTER_SHORT_PLACEHOLDER
        } else {
            CHANGED_FILTER_PLACEHOLDER
        };
        assert_eq!(shown.as_ref(), expected, "{at}: in {field:?}");
        assert_eq!(
            field_name(cx, &filter).as_deref(),
            Some(CHANGED_FILTER_NAME),
            "{at}: the name"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// History's search field fits its placeholder in whole phrases and keeps
/// its name. At 13 and 18 pt in 461 × 490 and 640 × 680 windows, and in
/// a 1480 × 980 one, the placeholder is the first of its forms that fits
/// the width the field draws its text in, and lies whole inside it: at
/// 18 pt it once showed "…history, a" cut at the field's edge in the 640
/// px window and a dangling comma in the 461 px one, where it now reads
/// a shorter form; in the 1480 px window it is the whole "Search
/// repository history, author, hash…". Whichever form shows, the field
/// is named "Search repository history", where it was once announced as
/// the placeholder it showed.
#[gpui::test]
async fn history_search_fits_its_placeholder_and_keeps_its_name(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    for (text, width, height) in [
        (13, 461., 490.),
        (13, 640., 680.),
        (18, 461., 490.),
        (18, 640., 680.),
        (13, 1480., 980.),
        (18, 1480., 980.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let search = app.read_with(cx, |app, _| app.search.clone());
        let (field, shown) = search.read_with(cx, |search, _| {
            (
                search.text_bounds(),
                search.presentation().placeholder().clone(),
            )
        });
        let field = field.unwrap_or_else(|| panic!("{at}: the search field unpainted"));
        let measure = |cx: &mut VisualTestContext, text: &str| {
            cx.update(|window, _| {
                shaped_width(
                    text,
                    appearance::ui_text(12.),
                    window.text_style().font_weight,
                    window,
                )
            })
        };
        let drawn = measure(cx, &shown);
        assert!(drawn <= field.size.width, "{at}: {shown:?} in {field:?}");
        let form = SEARCH_PLACEHOLDERS
            .iter()
            .position(|form| *form == shown.as_ref())
            .unwrap_or_else(|| panic!("{at}: {shown:?} is one of the whole forms"));
        for longer in &SEARCH_PLACEHOLDERS[..form] {
            assert!(
                measure(cx, longer) > field.size.width,
                "{at}: {longer:?} fits {field:?}, yet {shown:?} shows"
            );
        }
        if width > 1000. {
            assert_eq!(form, 0, "{at}: the whole placeholder in {field:?}");
        } else if text == 18 {
            assert!(form > 0, "{at}: a shorter form in {field:?}");
        }
        assert_eq!(
            field_name(cx, &search).as_deref(),
            Some(SEARCH_NAME),
            "{at}: the name"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The navigation gives way in the one responsive order at the width it
/// is drawn at. In 360 px at 13 pt Local, Remote and Worktrees keep their
/// labels on one row, the filter reads its whole placeholder and the
/// keyboard hint shows. At its 180 px minimum at 18 pt, where "Worktrees"
/// once wrapped under the others, the hint wrapped inside its phrases and
/// the filter read "Filter branches & worktre" cut at its edge, each
/// mode is its 28 px glyph on that row, named after the mode, the hint
/// gives way whole and the filter reads a shorter whole form. At every
/// size the modes share one row inside the navigation, the placeholder
/// lies inside its field, the hint shows exactly where the form keeps
/// it, and the field is named "Filter branches and worktrees".
#[gpui::test]
async fn the_navigation_folds_its_modes_and_hint_before_they_wrap(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(1480.), px(800.)));
    draw(cx);
    let panels = app.read_with(cx, |app, _| app.history_panels.clone());
    let search = app.read_with(cx, |app, _| app.nav_search.clone());
    for (text, navigation) in [(13, 360.), (13, 180.), (18, 360.), (18, 180.)] {
        let at = format!("{text} pt in a {navigation} px navigation");
        cx.update(|window, cx| {
            appearance::apply_text_sizes(text, 12, window, cx);
            panels.update(cx, |panels, cx| {
                panels.resize_panel(0, px(navigation), window, cx)
            });
        });
        draw(cx);
        // Only what this layout names.
        COMPACT_NAMES.with(|names| names.borrow_mut().clear());
        CONTROL_ICONS.with(|icons| icons.borrow_mut().clear());
        app.update(cx, |_, cx| cx.notify());
        draw(cx);
        let sidebar = cx
            .debug_bounds("history-sidebar")
            .unwrap_or_else(|| panic!("{at}: the navigation drawn"));
        // The window's 1,480 px leave History its minimum beside 327.5
        // px of navigation at 18 pt.
        if navigation == 180. {
            assert_eq!(sidebar.size.width, px(navigation), "{at}");
        } else {
            assert!(sidebar.size.width > px(300.), "{at}: {sidebar:?}");
        }
        let at = format!("{at}, drawn {:?} wide", sidebar.size.width);
        let form = cx.update(|window, cx| app.read(cx).sidebar_form(window, cx));
        let (named, icons) = (
            COMPACT_NAMES.with(|names| names.borrow().clone()),
            CONTROL_ICONS.with(|icons| icons.borrow().clone()),
        );
        let row = cx.debug_bounds("nav-mode-local").unwrap();
        for (_, name, symbol, selector) in NAV_MODES {
            let mode = cx
                .debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {name} drawn"));
            assert_eq!(mode.top(), row.top(), "{at}: {name} on the modes' row");
            assert!(
                mode.right() <= sidebar.right(),
                "{at}: {name} {mode:?} inside {sidebar:?}"
            );
            if form.labelled_modes {
                assert_eq!(named.get(selector), None, "{at}: {name} labelled");
            } else {
                assert_eq!(named.get(selector), Some(&name), "{at}: {name} named");
                assert_eq!(
                    icons.get(name).map(SharedString::as_ref),
                    Some(format!("icons/{symbol}.svg").as_str()),
                    "{at}: {name}'s glyph"
                );
                assert_eq!(
                    mode.size.width,
                    appearance::ui_size(28.).ceil(),
                    "{at}: {name} is its glyph"
                );
            }
        }
        assert_eq!(
            cx.debug_bounds("navigation-hint").is_some(),
            form.hint,
            "{at}: the hint where its lines fit whole"
        );
        let (field, shown) = search.read_with(cx, |search, _| {
            (
                search.text_bounds(),
                search.presentation().placeholder().clone(),
            )
        });
        let field = field.unwrap_or_else(|| panic!("{at}: the filter unpainted"));
        let drawn = cx.update(|window, _| {
            shaped_width(
                &shown,
                appearance::ui_text(11.),
                window.text_style().font_weight,
                window,
            )
        });
        assert!(drawn <= field.size.width, "{at}: {shown:?} in {field:?}");
        assert_eq!(
            field_name(cx, &search).as_deref(),
            Some(NAV_FILTER_NAME),
            "{at}: the filter's name"
        );
        match (text, navigation) {
            (13, 360.) => {
                assert!(form.labelled_modes && form.hint, "{at}: {form:?}");
                assert_eq!(shown.as_ref(), NAV_FILTER_PLACEHOLDERS[0], "{at}");
            }
            (18, 180.) => {
                assert!(!form.labelled_modes && !form.hint, "{at}: {form:?}");
                assert!(
                    NAV_FILTER_PLACEHOLDERS[1..].contains(&shown.as_ref()),
                    "{at}: a shorter whole form, not {shown:?}"
                );
            }
            _ => {}
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A History row's ID is its commit's: equal for one commit however its
/// hexadecimal is cased, different for commits that differ in any of the
/// 160 bits it keeps, a SHA-256 ID keyed by its first 160 bits, and a
/// text that is not an object ID kept as itself.
#[test]
fn commit_row_ids_follow_the_commit() {
    let oid = "0123456789abcdef0123456789abcdef01234567";
    assert_eq!(commit_row_id(oid), commit_row_id(&oid.to_uppercase()));
    let mut bytes = [0u8; 20];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = [0x01, 0x23, 0x45, 0x67, 0x89, 0xab, 0xcd, 0xef][index % 8];
    }
    assert_eq!(commit_row_id(oid), ElementId::OpaqueId(bytes));
    for at in [0, 19, 39] {
        let mut other = oid.as_bytes().to_vec();
        other[at] = if other[at] == b'f' { b'e' } else { b'f' };
        let other = String::from_utf8(other).unwrap();
        assert_ne!(commit_row_id(oid), commit_row_id(&other), "digit {at}");
    }
    let sha256 = format!("{oid}{}", "9".repeat(24));
    assert_eq!(commit_row_id(&sha256), commit_row_id(oid));
    assert_eq!(
        commit_row_id("not an id"),
        ElementId::Name("not an id".into())
    );
}

/// Checks that the toggle `selector` draws the selected mode's mark, the
/// 2 px accent bar `bar` lying inside it under its label or glyph, over
/// the `selected` fill it keeps, at 3:1 or more against that fill, and
/// that none of `others` draws one.
fn assert_selected_mode_mark(
    cx: &mut VisualTestContext,
    at: &str,
    selector: &'static str,
    bar: &'static str,
    others: &[&'static str],
) {
    let toggle = cx.debug_bounds(selector).expect("the toggle is drawn");
    let mark = cx
        .debug_bounds(bar)
        .unwrap_or_else(|| panic!("{at}: the selected toggle draws its bar"));
    assert!(
        toggle.contains(&mark.origin) && toggle.contains(&mark.bottom_right()),
        "{at}: the bar {mark:?} lies inside its toggle {toggle:?}"
    );
    assert!(mark.size.height >= px(2.), "{at}: {mark:?} is 2 px tall");
    let p = cx.update(|_, cx| palette(cx));
    let (fills, _) = appearance::painted_row(cx, mark);
    let accent = Background::from(Hsla::from(rgb(p.accent)));
    assert_eq!(fills, [accent], "{at}: the bar paints the accent");
    let selected = Background::from(Hsla::from(rgb(p.selected)));
    assert!(
        appearance::painted_row(cx, toggle).0.contains(&selected),
        "{at}: the toggle keeps its selected fill"
    );
    let ratio = appearance::custom::contrast(p.accent, p.selected);
    assert!(
        ratio >= 3.,
        "{at}: the bar #{:06x} on the fill #{:06x} reads {ratio:.2}:1",
        p.accent,
        p.selected
    );
    for other in others.iter().filter(|other| **other != selector) {
        let other = cx.debug_bounds(other).expect("the toggle is drawn");
        assert!(
            !other.intersects(&mark),
            "{at}: the bar marks only the selected mode"
        );
    }
}

/// Labelled and as glyphs, the selected navigation mode draws a 2 px
/// accent bar under its label or glyph, inside its toggle, at 3:1 or
/// more against the toggle's `selected` fill in Midnight and Daylight; it
/// was told apart only by that fill, 1.40:1 against the panel in
/// Midnight, and labelled it still was once the glyphs had the bar. The
/// bar follows the selection, and no other mode draws one.
#[gpui::test]
async fn the_selected_mode_draws_an_accent_bar_in_either_form(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    cx.simulate_resize(size(px(1480.), px(800.)));
    let panels = app.read_with(cx, |app, _| app.history_panels.clone());
    let modes = NAV_MODES.map(|mode| mode.3);
    for (text, width, labelled) in [(18, 180., false), (13, 360., true)] {
        cx.update(|window, cx| {
            appearance::apply_text_sizes(text, 12, window, cx);
            panels.update(cx, |panels, cx| {
                panels.resize_panel(0, px(width), window, cx)
            });
        });
        draw(cx);
        for (theme, mode, selector) in [
            (
                appearance::ThemeChoice::Midnight,
                NavMode::Local,
                "nav-mode-local",
            ),
            (
                appearance::ThemeChoice::Daylight,
                NavMode::Local,
                "nav-mode-local",
            ),
            (
                appearance::ThemeChoice::Midnight,
                NavMode::Worktrees,
                "nav-mode-worktrees",
            ),
            (
                appearance::ThemeChoice::Daylight,
                NavMode::Remote,
                "nav-mode-remote",
            ),
        ] {
            let at = format!("{text} pt, {} with {selector} selected", theme.label());
            cx.update(|window, cx| theme.apply(Some(window), cx));
            app.update(cx, |app, cx| {
                app.nav_mode = mode;
                cx.notify();
            });
            draw(cx);
            let form = cx.update(|window, cx| app.read(cx).sidebar_form(window, cx));
            assert_eq!(form.labelled_modes, labelled, "{at}: {form:?}");
            assert_selected_mode_mark(cx, &at, selector, "nav-mode-selected-bar", &modes);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The header's History and Changes toggles carry the navigator's mark,
/// labelled in the full header and as glyphs in the compact one: the
/// selected toggle draws the 2 px accent bar over its fill, which alone
/// stood 1.40:1 against the panel in Midnight, and the bar follows the
/// mode.
#[gpui::test]
async fn the_selected_header_mode_draws_an_accent_bar_in_either_form(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window(cx).await;
    let tabs = ["history-tab", "changes-tab"];
    for (width, height, text, compact) in [(1480., 800., 13, false), (461., 490., 18, true)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        assert_eq!(
            matches!(predicted_chrome(&app, cx).1, Chrome::Compact { .. }),
            compact,
            "{width} x {height}: the header's form"
        );
        for theme in [
            appearance::ThemeChoice::Midnight,
            appearance::ThemeChoice::Daylight,
        ] {
            cx.update(|window, cx| theme.apply(Some(window), cx));
            for (working, selector) in [(false, "history-tab"), (true, "changes-tab")] {
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        if working {
                            app.show_working(window, cx)
                        } else {
                            app.show_history(window, cx)
                        }
                    })
                });
                draw(cx);
                let at = format!(
                    "{width} x {height} at {text} pt, {} with {selector}",
                    theme.label()
                );
                assert_selected_mode_mark(cx, &at, selector, "mode-tab-selected-bar", &tabs);
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The selected commit's author is one line in the inspector, whole or
/// ending in an ellipsis inside its box, with the whole name in its
/// tooltip and accessible name: "GitTurtle QA" was cut by its box at 18
/// pt. A name longer than the inspector, at 13 and 18 pt in a 461 × 490
/// window and at 18 pt in a 1480 × 800 one, keeps one line, lies inside
/// the metadata's edge, and every run of it ends inside its box and its
/// clip; hovering it shows its tooltip, and its node is a label whose
/// value, the name adapters announce, is the whole name.
#[gpui::test]
async fn the_inspector_ends_a_long_author_inside_its_box(cx: &mut TestAppContext) {
    use gpui::Element as _;
    use gpui_kit::component::Theme;
    /// gpui-base's tooltip show delay.
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(500);
    const AUTHOR: &str = "GitTurtle QA Reviewer, whose name runs past a narrow inspector";
    let script = format!(
        "commit refs/heads/main\nauthor {AUTHOR} <qa@example.invalid> 1700000000 +0000\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 13\nfixture notes\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n"
    );
    let (_fixture, _app, cx) = styled_history_window(cx, script.as_bytes(), |root| {
        root.text_bg(crate::width_walk::text_mark())
    })
    .await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let popover = cx.read(|cx| Background::from(Theme::global(cx).tokens.popover));
    let popups = move |cx: &mut VisualTestContext| {
        cx.update(|window, _| {
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == popover)
                .count()
        })
    };
    let mark = Background::from(crate::width_walk::text_mark());
    for (text, width, height) in [(18, 461., 490.), (18, 1480., 800.), (13, 461., 490.)] {
        let at = format!("{text} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        draw(cx);
        let author = cx
            .debug_bounds("commit-author")
            .unwrap_or_else(|| panic!("{at}: the author drawn"));
        let metadata = cx.debug_bounds("commit-metadata").unwrap();
        let inspector = cx.debug_bounds("commit-inspector").unwrap();
        assert!(
            author.right() <= metadata.right() && metadata.right() <= inspector.right(),
            "{at}: {author:?} inside {metadata:?} inside {inspector:?}"
        );
        assert!(
            author.size.height < appearance::ui_text(11.) * 2.,
            "{at}: one line, not {author:?}"
        );
        let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
        let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
        let runs: Vec<(Pixels, Pixels)> = quads
            .iter()
            .filter(|quad| quad.background == mark)
            .filter(|quad| {
                let middle = point(
                    logical(quad.bounds.left() + quad.bounds.size.width / 2.),
                    logical(quad.bounds.top() + quad.bounds.size.height / 2.),
                );
                author.contains(&middle)
            })
            .map(|quad| {
                (
                    logical(quad.bounds.right()),
                    logical(quad.content_mask.bounds.right()),
                )
            })
            .collect();
        assert!(!runs.is_empty(), "{at}: the author's text painted");
        for (right, clip) in runs {
            assert!(
                right <= author.right() + px(0.5) && right <= clip + px(0.5),
                "{at}: a run ends at {right:?}, its box at {:?}, its clip at {clip:?}",
                author.right()
            );
        }
        let resting = popups(cx);
        cx.simulate_mouse_move(author.center(), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
        assert_eq!(popups(cx), resting + 1, "{at}: the author's tooltip");
        cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
        cx.executor().advance_clock(SHOW_DELAY);
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    let line = author_line(AUTHOR.into(), div()).into_element();
    let mut node = gpui::accesskit::Node::new(line.a11y_role().expect("a role"));
    line.write_a11y_info(&mut node);
    assert_eq!(node.role(), gpui::accesskit::Role::Label);
    assert_eq!(node.value(), Some(AUTHOR), "the name adapters announce");
    assert_eq!(node.label(), Some(AUTHOR));
}

/// With "README.md" staged first, as the native review's fixture has,
/// each file row keeps its name whole in every window from 430 to 480
/// px wide and 490 tall at the default size and at 18 pt, around the 156
/// px inspector of a 461 px window, where the list and the composer
/// scroll together beside the scroll cue: where the name does not fit
/// beside the 26 px status tile, the tile gives way to its bare glyph,
/// left of the name, before the name is cut. At the default size in a
/// 461 × 490 window, and at 18 pt in a 1480 × 980 one, the rows keep
/// their tiles. Every width that cuts a name is reported: beside the
/// cue's whole gutter, "README.md" (89.7 px) was drawn in 76.5 px at 18
/// pt in a 430 × 490 window.
#[gpui::test]
async fn narrow_file_rows_give_the_status_tile_up_before_the_name(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--hard", "--quiet"]);
    std::fs::write(root.join("README.md"), "readme\n").unwrap();
    std::fs::write(root.join("alpha.txt"), "alpha\n").unwrap();
    fixture_git(&root, &["add", "README.md", "alpha.txt"]);
    std::fs::write(root.join("notes.txt"), "edited\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let files = app.read_with(cx, |app, _| {
        let entries = &app.work_status.as_ref().unwrap().entries;
        app.working_rows
            .iter()
            .enumerate()
            .filter_map(|(position, row)| match row {
                crate::workspace::WorkingRow::File(index, _) => Some((
                    position,
                    entries[*index].path.to_string_lossy().into_owned(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        files.first().map(|(_, name)| name.as_str()),
        Some("README.md")
    );
    let mut sizes = vec![(18, 1480., 980.)];
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let mut probe_states = |w: u16| -> Vec<(bool, bool)> {
            cx.simulate_resize(size(px(w as f32), px(490.)));
            draw(cx);
            files
                .iter()
                .map(|(position, _)| {
                    app.update(cx, |app, _| {
                        app.working_scroll
                            .scroll_to_item(*position, ScrollStrategy::Top)
                    });
                    draw(cx);
                    (
                        cx.debug_bounds(format!("working-tile-{position}").leak())
                            .is_some(),
                        cx.debug_bounds(format!("working-glyph-{position}").leak())
                            .is_some(),
                    )
                })
                .collect()
        };
        let s_430 = probe_states(430);
        let s_480 = probe_states(480);
        let mut widths = vec![430u16, 461, 480];
        for file_idx in 0..files.len() {
            if s_430[file_idx] != s_480[file_idx] {
                let (mut lo, mut hi) = (430u16, 480u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe_states(mid)[file_idx] == s_430[file_idx] {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                widths.extend([lo.saturating_sub(1).max(430), lo, hi, (hi + 1).min(480)]);
            }
        }
        widths.sort_unstable();
        widths.dedup();
        sizes.extend(widths.into_iter().map(|width| (text, width as f32, 490.)));
    }
    let mut forms = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    for (text, width, height) in sizes {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt at {width} × {height}");
        let inset = cx.update(|window, _| window.pixel_snap(window.rem_size() * 0.75));
        for (position, name) in &files {
            app.update(cx, |app, _| {
                app.working_scroll
                    .scroll_to_item(*position, ScrollStrategy::Top)
            });
            draw(cx);
            let pane = cx.debug_bounds("working-pane").unwrap();
            let end = pane.right() - px(1.) - inset + px(0.5);
            let selector =
                |part: &str| -> &'static str { format!("working-{part}-{position}").leak() };
            let shown = cx
                .debug_bounds(selector("name"))
                .unwrap_or_else(|| panic!("{at}: {name}"));
            let whole = cx.update(|window, _| {
                shaped_width(name, appearance::ui_text(12.), FontWeight::MEDIUM, window)
            });
            if shown.size.width < whole || shown.right() > end {
                failures.push(format!(
                    "{at}: {name:?} ({whole:?}) in {shown:?}, the list ending at {end:?}"
                ));
            }
            let tile = cx.debug_bounds(selector("tile"));
            let glyph = cx.debug_bounds(selector("glyph"));
            if tile.is_some() && glyph.is_some() {
                failures.push(format!("{at}: {name:?} draws its tile and its glyph"));
            }
            if ((text == 13 && width == 461.) || width > 1000.) && tile.is_none() {
                failures.push(format!("{at}: {name:?} draws no tile"));
            }
            if let Some(status) = tile.or(glyph)
                && (status.right() > shown.left() || status.left() < pane.left())
            {
                failures.push(format!(
                    "{at}: {name:?}'s status {status:?} before {shown:?}"
                ));
            }
            forms.insert((tile.is_some(), glyph.is_some()));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    // The walk reaches both forms: the tile, and its glyph in its place.
    assert!(forms.contains(&(true, false)), "{forms:?}");
    assert!(forms.contains(&(false, true)), "{forms:?}");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Status outranks location in a narrow file row. From 430 to 480 px
/// wide at 18 pt, where the list and the composer scroll together beside
/// the scroll cue, a row keeps its folder only beside a status mark, the
/// tile or its bare glyph; before the glyph would leave it comes a
/// `gap_1` (4.5 px) from the name, and it leaves only where not even
/// that keeps "README.md" whole beside it, the folder with it, never
/// after it. The walk reaches the glyph `gap_2` from the name, the glyph
/// `gap_1` from it and the name alone. At 18 pt in a 461 × 490 window
/// the rows once read their names and folders with no status at all.
#[gpui::test]
async fn narrow_file_rows_keep_their_status_before_their_folder(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--hard", "--quiet"]);
    std::fs::write(root.join("README.md"), "readme\n").unwrap();
    std::fs::create_dir_all(root.join("docs")).unwrap();
    std::fs::write(root.join("docs").join("guide.md"), "guide\n").unwrap();
    fixture_git(&root, &["add", "README.md", "docs/guide.md"]);
    std::fs::write(root.join("notes.txt"), "edited\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let files = app.read_with(cx, |app, _| {
        let entries = &app.work_status.as_ref().unwrap().entries;
        app.working_rows
            .iter()
            .enumerate()
            .filter_map(|(position, row)| match row {
                crate::workspace::WorkingRow::File(index, _) => Some((
                    position,
                    entries[*index].path.to_string_lossy().into_owned(),
                )),
                _ => None,
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(
        files.first().map(|(_, path)| path.as_str()),
        Some("README.md")
    );
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let (gap, close, floor) = cx.update(|window, _| {
        (
            window.rem_size() * 0.5,
            window.rem_size() * 0.25,
            shaped_width(
                "README.md",
                appearance::ui_text(12.),
                FontWeight::MEDIUM,
                window,
            ),
        )
    });
    let mut forms = std::collections::BTreeSet::new();
    let mut failures = Vec::new();
    let target_positions: Vec<usize> = files
        .iter()
        .filter(|(_, path)| path == "README.md" || path == "docs/guide.md")
        .map(|(position, _)| *position)
        .collect();
    assert_eq!(
        target_positions.len(),
        2,
        "README.md and docs/guide.md are both present: {files:?}"
    );
    let mut probe_row_tiers = |w: u16| -> Vec<u8> {
        cx.simulate_resize(size(px(w as f32), px(490.)));
        draw(cx);
        target_positions
            .iter()
            .map(|&position| {
                app.update(cx, |app, _| {
                    app.working_scroll
                        .scroll_to_item(position, ScrollStrategy::Top)
                });
                draw(cx);
                let part = |cx: &mut VisualTestContext, kind: &str| {
                    cx.debug_bounds(format!("working-{kind}-{position}").leak())
                };
                let (tile, glyph) = (part(cx, "tile"), part(cx, "glyph"));
                let column = part(cx, "path").expect("row path");
                if tile.is_some() {
                    2
                } else if let Some(glyph) = glyph {
                    let spacing = column.left() - glyph.right();
                    if (spacing - close).abs() <= px(0.5) {
                        1
                    } else {
                        2
                    }
                } else {
                    0
                }
            })
            .collect()
    };
    let t_430 = probe_row_tiers(430);
    let t_480 = probe_row_tiers(480);
    let mut widths = vec![430u16, 461, 480];
    for row_idx in 0..target_positions.len() {
        for threshold in [1u8, 2u8] {
            if t_430[row_idx] < threshold && t_480[row_idx] >= threshold {
                let (mut lo, mut hi) = (430u16, 480u16);
                while hi - lo > 1 {
                    let mid = lo + (hi - lo) / 2;
                    if probe_row_tiers(mid)[row_idx] < threshold {
                        lo = mid;
                    } else {
                        hi = mid;
                    }
                }
                widths.extend([lo.saturating_sub(1).max(430), lo, hi, (hi + 1).min(480)]);
            }
        }
    }
    widths.sort_unstable();
    widths.dedup();
    for width in widths {
        let width = width as f32;
        cx.simulate_resize(size(px(width), px(490.)));
        draw(cx);
        let at = format!("18 pt at {width} × 490");
        assert!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            "{at}: the body scrolls"
        );
        for (position, path) in &files {
            app.update(cx, |app, _| {
                app.working_scroll
                    .scroll_to_item(*position, ScrollStrategy::Top)
            });
            draw(cx);
            let part = |cx: &mut VisualTestContext, kind: &str| {
                cx.debug_bounds(format!("working-{kind}-{position}").leak())
            };
            let (tile, glyph, folder) = (part(cx, "tile"), part(cx, "glyph"), part(cx, "folder"));
            let column = part(cx, "path").unwrap_or_else(|| panic!("{at}: {path}"));
            let mark = tile.is_some() || glyph.is_some();
            if folder.is_some() != mark {
                failures.push(format!(
                    "{at}: {path:?} draws its folder {folder:?} beside a status mark: {mark}"
                ));
            }
            let spacing = glyph.map(|glyph| column.left() - glyph.right());
            if let Some(spacing) = spacing
                && (spacing - gap).abs() > px(0.5)
                && (spacing - close).abs() > px(0.5)
            {
                failures.push(format!(
                    "{at}: {path:?}'s glyph {spacing:?} from its name, not {gap:?} or {close:?}"
                ));
            }
            // The glyph leaves only where it does not fit a `gap_1` from
            // the floor's name.
            if !mark && px(16.) + close + floor <= column.size.width + px(0.01) {
                failures.push(format!(
                    "{at}: {path:?} gives its glyph up with {column:?} for {floor:?}"
                ));
            }
            forms.insert((
                tile.is_some(),
                glyph.is_some(),
                spacing.is_some_and(|spacing| (spacing - close).abs() <= px(0.5)),
            ));
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    for form in [
        (false, true, false),
        (false, true, true),
        (false, false, false),
    ] {
        assert!(forms.contains(&form), "{form:?} among {forms:?}");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A file row takes the widest of its forms that its drawn room holds,
/// beside "README.md" whole, measured from what the row draws: from 430
/// to 520 px wide and 490 tall at the default size and at 18 pt, the
/// form a row draws fits between its first and last drawn part, and
/// every wider form would not. Its fit once counted a fixed 12 px
/// leading inset against the drawn one, the list's leading inset with
/// the 2 px selection marker out of it, 9.75 px at the default size and
/// 13.5 at 18 pt: 2.25 px too strict at the one, 1.5 too lax at the
/// other.
#[gpui::test]
async fn narrow_file_rows_take_the_widest_form_their_room_holds(cx: &mut TestAppContext) {
    let (fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--hard", "--quiet"]);
    std::fs::write(root.join("README.md"), "readme\n").unwrap();
    std::fs::write(root.join("alpha.txt"), "alpha\n").unwrap();
    fixture_git(&root, &["add", "README.md", "alpha.txt"]);
    std::fs::write(root.join("notes.txt"), "edited\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let position = app.read_with(cx, |app, _| {
        let entries = &app.work_status.as_ref().unwrap().entries;
        app.working_rows
            .iter()
            .position(|row| {
                matches!(row, crate::workspace::WorkingRow::File(index, _)
                    if entries[*index].path.as_os_str() == "README.md")
            })
            .expect("README.md's row")
    });
    let part = |cx: &mut VisualTestContext, kind: &str| {
        cx.debug_bounds(format!("working-{kind}-{position}").leak())
    };
    let mut failures = Vec::new();
    let mut drawn = std::collections::BTreeSet::new();
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        // Each text whole, its width rounded up as the fit measures it.
        let (gap, close, control, floor, word) = cx.update(|window, _| {
            let regular = window.text_style().font_weight;
            let word = ["Conflict", "New", "Modified", "Deleted", "Renamed", "Type"]
                .into_iter()
                .map(|word| shaped_width(word, appearance::ui_text(10.), regular, window))
                .fold(px(0.), Pixels::max)
                .ceil();
            (
                window.rem_size() * 0.5,
                window.rem_size() * 0.25,
                appearance::ui_size(28.),
                shaped_width(
                    "README.md",
                    appearance::ui_text(12.),
                    FontWeight::MEDIUM,
                    window,
                ),
                word,
            )
        });
        // What a form takes with the name: its mark and the mark's gap
        // before it, its word and its control after it.
        let takes = |(status, tile, action, glyph, near): (bool, bool, bool, bool, bool)| {
            let lead = if tile {
                px(26.) + gap
            } else if glyph {
                px(16.) + if near { close } else { gap }
            } else {
                px(0.)
            };
            lead + floor.ceil()
                + if status { gap + word } else { px(0.) }
                + if action { gap + control } else { px(0.) }
        };
        let mut probe_form = |w: u16| -> (bool, bool, bool, bool, bool) {
            cx.simulate_resize(size(px(w as f32), px(490.)));
            draw(cx);
            let (tile, glyph, status, stage) = (
                part(cx, "tile"),
                part(cx, "glyph"),
                part(cx, "status"),
                part(cx, "stage"),
            );
            let column = part(cx, "path").expect("README.md");
            let near = glyph.is_some_and(|glyph| column.left() - glyph.right() < gap - px(0.5));
            (
                status.is_some(),
                tile.is_some(),
                stage.is_some(),
                glyph.is_some(),
                near,
            )
        };
        let f_430 = probe_form(430);
        let f_520 = probe_form(520);
        let mut widths = vec![430u16, 520];
        if f_430 != f_520 {
            let mut stack = vec![(430u16, 520u16, f_430, f_520)];
            while let Some((lo, hi, flo, fhi)) = stack.pop() {
                if hi - lo <= 1 {
                    widths.extend([lo.saturating_sub(1).max(430), lo, hi, (hi + 1).min(520)]);
                    continue;
                }
                let mid = lo + (hi - lo) / 2;
                let fmid = probe_form(mid);
                if fmid != fhi {
                    stack.push((mid, hi, fmid, fhi));
                }
                if flo != fmid {
                    stack.push((lo, mid, flo, fmid));
                }
            }
        }
        widths.sort_unstable();
        widths.dedup();
        for width in widths {
            let width = width as f32;
            cx.simulate_resize(size(px(width), px(490.)));
            draw(cx);
            let at = format!("{text} pt at {width} × 490");
            let (tile, glyph, status, stage) = (
                part(cx, "tile"),
                part(cx, "glyph"),
                part(cx, "status"),
                part(cx, "stage"),
            );
            let column = part(cx, "path").unwrap_or_else(|| panic!("{at}: README.md"));
            let name = part(cx, "name").unwrap_or_else(|| panic!("{at}: its name"));
            let near = glyph.is_some_and(|glyph| column.left() - glyph.right() < gap - px(0.5));
            let form = (
                status.is_some(),
                tile.is_some(),
                stage.is_some(),
                glyph.is_some(),
                near,
            );
            drawn.insert((text, form));
            // The row's room, from its first drawn part to its last.
            let first = tile.or(glyph).unwrap_or(column).left();
            let last = stage.or(status).unwrap_or(column).right();
            let room = last - first;
            if name.size.width < floor - px(0.01) || takes(form) > room + px(0.01) {
                failures.push(format!(
                    "{at}: {form:?} takes {:?} in {room:?}, its name {name:?}",
                    takes(form)
                ));
            }
            for wider in crate::workspace::FILE_FORMS
                .into_iter()
                .take_while(|wider| *wider != form)
            {
                if takes(wider) <= room - px(0.01) {
                    failures.push(format!(
                        "{at}: {form:?} drawn where {wider:?}, {:?}, fits {room:?}",
                        takes(wider)
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{failures:#?}");
    // The walk reaches at least the tile and the bare glyph at each size.
    assert!(drawn.len() >= 3, "{drawn:?}");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A file row keeps its name whole, at least a short one such as
/// "README.md": at 18 pt in the 156 px inspector of a 461 × 490 window
/// every row gives up its status word and then its Stage or Unstage
/// control, which its menu then leads with, and the fixture's names
/// ("alpha.txt", "beta.txt", "notes.txt") are whole inside the list. At
/// the default size and in a 1480 × 980 window the rows keep both.
#[gpui::test]
async fn narrow_file_rows_keep_their_names_whole(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    let files = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let entries = &app.work_status.as_ref().unwrap().entries;
            app.working_rows
                .iter()
                .enumerate()
                .filter_map(|(position, row)| match row {
                    crate::workspace::WorkingRow::File(index, area) => Some((
                        position,
                        *area,
                        entries[*index].path.to_string_lossy().into_owned(),
                    )),
                    _ => None,
                })
                .collect::<Vec<_>>()
        })
    };
    assert_eq!(files(cx).len(), 3);
    for (text, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 1480., 980.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt at {width} × {height}");
        let narrow = text == 18;
        let inset = cx.update(|window, _| window.pixel_snap(window.rem_size() * 0.75));
        for (position, _, name) in files(cx) {
            app.update(cx, |app, _| {
                app.working_scroll
                    .scroll_to_item(position, ScrollStrategy::Top)
            });
            draw(cx);
            let pane = cx.debug_bounds("working-pane").unwrap();
            let end = pane.right() - px(1.) - inset + px(0.5);
            let selector =
                |part: &str| -> &'static str { format!("working-{part}-{position}").leak() };
            let shown = cx
                .debug_bounds(selector("name"))
                .unwrap_or_else(|| panic!("{at}: {name}"));
            let whole = cx.update(|window, _| {
                shaped_width(&name, appearance::ui_text(12.), FontWeight::MEDIUM, window)
            });
            assert!(
                shown.size.width >= whole && shown.right() <= end,
                "{at}: {name:?} ({whole:?}) in {shown:?}, the list ending at {end:?}"
            );
            for part in ["status", "stage"] {
                let bounds = cx.debug_bounds(selector(part));
                assert_eq!(bounds.is_some(), !narrow, "{at}: {name:?}'s {part}");
                if let Some(bounds) = bounds {
                    assert!(
                        bounds.left() >= shown.right() && bounds.right() <= end,
                        "{at}: {name:?}'s {part} {bounds:?}"
                    );
                }
            }
        }
    }
    // At 18 pt in the narrow window, the unstaged row's menu leads with
    // Stage.
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let (position, _, name) = files(cx)
        .into_iter()
        .find(|(_, area, _)| *area == gitturtle_core::ChangeArea::Unstaged)
        .unwrap();
    app.update(cx, |app, _| {
        app.working_scroll
            .scroll_to_item(position, ScrollStrategy::Top)
    });
    draw(cx);
    let selector: &'static str = format!("working-row-{position}").leak();
    let row = cx.debug_bounds(selector).unwrap();
    cx.simulate_mouse_move(row.center(), None, Modifiers::default());
    cx.simulate_mouse_down(row.center(), MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(row.center(), MouseButton::Right, Modifiers::default());
    // The kit builds the menu in a deferred callback.
    cx.run_until_parked();
    draw(cx);
    let stage = cx
        .debug_bounds("menu-item: Stage · MenuItem")
        .expect("the row's menu offers Stage");
    cx.simulate_click(stage.center(), Modifiers::default());
    wait_until(cx, &app, "the menu's Stage", |app| {
        app.operation_busy.is_none() && app.working_paths.staged_count == 3
    });
    assert!(
        files(cx)
            .iter()
            .any(|(_, area, path)| *path == name && *area == gitturtle_core::ChangeArea::Staged),
        "{name:?} staged from its menu"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Menu key where the platform reports one (Linux), else Shift-F10.
const MENU_KEY: &str = if cfg!(target_os = "macos") {
    "shift-f10"
} else {
    "menu"
};

fn menu_surface(cx: &mut VisualTestContext, item: Bounds<Pixels>) -> Bounds<Pixels> {
    find_menu_surface(cx, item)
        .map(|(_, surface)| surface)
        .expect("the menu's surface")
}

/// At 461 × 490, at 13 and 18 pt, the Working Actions menu ("Working
/// changes and recovery actions") opens below its button and ends 8 px
/// above the status bar, its items scrolling past that: at 18 pt it ran
/// over the bar. Its items stay reachable by the keyboard.
#[gpui::test]
async fn the_working_actions_menu_stays_above_the_status_bar(cx: &mut TestAppContext) {
    const BROWSE: &str = "menu-item: Browse stashes… · MenuItem";
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| {
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
        app.update(cx, |app, cx| app.show_working(window, cx));
    });
    settle(&app, cx).await;
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        let at = format!("{text} pt in 461 × 490");
        let trigger = cx
            .debug_bounds("working-recovery-menu")
            .unwrap_or_else(|| panic!("{at}: the Actions button"));
        cx.simulate_click(trigger.center(), Modifiers::default());
        draw(cx);
        let browse = cx
            .debug_bounds(BROWSE)
            .unwrap_or_else(|| panic!("{at}: the menu"));
        let surface = menu_surface(cx, browse);
        let status = crate::theme_editor::tests::status_bar_top(cx);
        assert!(
            surface.top() >= trigger.bottom(),
            "{at}: the menu {surface:?} opens below its button {trigger:?}"
        );
        assert!(
            surface.bottom() <= status - px(8.) + px(0.25),
            "{at}: the menu {surface:?} ends 8 px above the status bar at {status:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds(BROWSE).is_none(), "{at}: Escape closed it");
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At 13 and 18 pt in a 461 × 490 window, a dropdown, the Working
/// Actions menu, and a right-click menu on History's lowest whole row
/// keep their drawn edge, the ring the kit paints in the band outside
/// the fill, 8 px or more above the status bar. The row's menu, taller
/// than the room below the pointer, goes wholly above the row it was
/// opened on, its edge clear of the row: it ran 19.5 px over the bar at
/// 13 pt, and then the kit's clamp moved it up over the row. In a
/// 1480 × 800 window, with room below, it opens at the pointer, its
/// drawn edge on the device pixel row below the pointer's.
#[gpui::test]
async fn menus_keep_their_edge_8_px_above_the_status_bar(cx: &mut TestAppContext) {
    const BROWSE: &str = "menu-item: Browse stashes… · MenuItem";
    const REVERT: &str = "Revert this commit…";
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    for text in [13, 18] {
        cx.update(|window, cx| {
            appearance::apply_text_sizes(text, 12, window, cx);
            app.update(cx, |app, cx| app.show_working(window, cx));
        });
        settle(&app, cx).await;
        let at = format!("{text} pt in 461 × 490");
        open_working_actions(cx, size(px(461.), px(490.)));
        let browse = cx
            .debug_bounds(BROWSE)
            .unwrap_or_else(|| panic!("{at}: the Actions menu"));
        let surface = menu_surface(cx, browse);
        let status = crate::theme_editor::tests::status_bar_top(cx);
        assert!(
            surface.bottom() + edge <= status - px(8.) + px(0.01),
            "{at}: the Actions menu {surface:?} draws its edge 8 px above the bar at {status:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);

        cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
        settle(&app, cx).await;
        let status = crate::theme_editor::tests::status_bar_top(cx);
        let row = (0..40)
            .filter_map(|index| cx.debug_bounds(format!("history-row-{index}").leak()))
            .filter(|row| row.bottom() <= status)
            .max_by(|a, b| f32::from(a.bottom()).total_cmp(&f32::from(b.bottom())))
            .unwrap_or_else(|| panic!("{at}: a whole History row"));
        // Near the row's leading edge: the row runs past the list's
        // viewport, under the inspector.
        let pointer = point(row.left() + px(16.), row.center().y);
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        cx.simulate_mouse_down(pointer, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(pointer, MouseButton::Right, Modifiers::default());
        // The kit builds the menu in a deferred callback.
        cx.run_until_parked();
        draw(cx);
        let item = menu_rows(cx, &[REVERT])
            .first()
            .map(|(_, item)| *item)
            .unwrap_or_else(|| panic!("{at}: the row's menu"));
        let surface = menu_surface(cx, item);
        assert!(
            surface.size.height > status - pointer.y - px(8.),
            "{at}: the row's menu {surface:?} is taller than the room below {pointer:?}"
        );
        assert!(
            surface.bottom() + edge <= status - px(8.) + px(0.01),
            "{at}: the row's menu {surface:?} draws its edge 8 px above the bar at {status:?}"
        );
        assert!(
            surface.bottom() + edge <= row.top() + px(0.01),
            "{at}: the row's menu {surface:?} draws its edge clear above the row {row:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(800.)));
    settle(&app, cx).await;
    let row = cx
        .debug_bounds("history-row-0")
        .expect("History's first row");
    let pointer = point(row.left() + px(16.), row.center().y);
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    cx.simulate_mouse_down(pointer, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(pointer, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    draw(cx);
    let item = menu_rows(cx, &[REVERT])
        .first()
        .map(|(_, item)| *item)
        .expect("the first row's menu");
    let surface = menu_surface(cx, item);
    // Its drawn edge starts on the device pixel row below the pointer's.
    let scale = cx.update(|window, _| window.scale_factor());
    let below = px(((f32::from(pointer.y) * scale).floor() + 1.) / scale);
    let drawn = surface.dilate(edge);
    assert!(
        drawn.top() >= below - px(0.01)
            && drawn.top() < below + px(1.)
            && (surface.left() - pointer.x).abs() <= px(1.),
        "the first row's menu {surface:?} opens at the pointer {pointer:?}, its edge just below it, in 1480 × 800"
    );
    cx.simulate_keystrokes("escape");
    draw(cx);
}

/// Right-clicks a text field at `pointer` and returns the field's open
/// menu, which Linux draws in the window as a kit menu (the kit's
/// `NativeMenu` fallback, as for every kit input, text area and
/// editor), by its surface, read around the row labelled `item`.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn right_click_field(
    cx: &mut VisualTestContext,
    pointer: Point<Pixels>,
    item: &str,
    at: &str,
) -> Bounds<Pixels> {
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    cx.simulate_mouse_down(pointer, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(pointer, MouseButton::Right, Modifiers::default());
    // The field shows its menu in a deferred callback.
    cx.run_until_parked();
    draw(cx);
    let row = menu_rows(cx, &[item])
        .first()
        .map(|(_, row)| *row)
        .unwrap_or_else(|| panic!("{at}: the field's menu at {pointer:?}"));
    menu_surface(cx, row)
}

/// At 13 and 18 pt in a 461 × 490 window, a right-click in the Working
/// Changes filter, whose menu has room below the pointer, opens it below
/// the pointer's pixel row with its leading edge at the pointer, at
/// scale 1 and 2, for a pointer 0.4 px into a pixel, as Wayland reports
/// one, and on a whole pixel, as X11 does: its drawn edge, the ring the
/// kit paints in the band outside its fill, starts on the row below the
/// pointer's, so neither fill nor ring holds the point. With its fill
/// at the pointer, the ring lay on the row clicked, and a pointer on a
/// whole pixel lay inside the fill; a point 0.4 px into a pixel once put
/// the fill's top 0.4 px above it.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_menu_opens_at_the_pointer_where_it_fits_below(cx: &mut TestAppContext) {
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    for scale in [1., 2.] {
        for text in [13, 18] {
            // A resize takes the test window's own factor, 2.
            cx.simulate_resize(size(px(461.), px(490.)));
            cx.update(|window, cx| {
                window.set_scale_factor(scale);
                appearance::apply_text_sizes(text, 12, window, cx);
            });
            settle(&app, cx).await;
            let field = cx
                .debug_bounds("working-filter")
                .unwrap_or_else(|| panic!("{text} pt: the Working Changes filter"));
            let status = crate::theme_editor::tests::status_bar_top(cx);
            for into in [0.4, 0.] {
                let at = format!("{text} pt in 461 × 490 at scale {scale}, {into} px in");
                let pointer = point(field.left() + px(16.), field.center().y.floor() + px(into));
                // The lower edge of the device pixel row the pointer
                // lies in.
                let row = px(((f32::from(pointer.y) * scale).floor() + 1.) / scale);
                let surface = right_click_field(cx, pointer, "Select All", &at);
                let drawn = surface.dilate(edge);
                assert!(
                    drawn.bottom() <= status - px(8.) + px(0.01),
                    "{at}: the menu {surface:?} fits below {pointer:?} above the bar at {status:?}"
                );
                assert!(
                    !drawn.contains(&pointer),
                    "{at}: the menu {surface:?} draws over the point clicked {pointer:?}"
                );
                assert!(
                    drawn.top() >= row - px(0.01) && drawn.top() < row + px(1.),
                    "{at}: the menu {surface:?} draws its edge on the row below {pointer:?}"
                );
                // Its leading edge at the pointer, or, at 18 pt, moved
                // in until its drawn edge stands 8 px inside the
                // window's side, by whole pixels, never nearer.
                let side = px(461.) - drawn.right();
                assert!(
                    (surface.left() - pointer.x).abs() <= px(1.)
                        || (side >= px(8.) - px(0.01) && side < px(9.)),
                    "{at}: the menu {surface:?} opens with its leading edge at the pointer {pointer:?}"
                );
                cx.simulate_keystrokes("escape");
                draw(cx);
                assert!(
                    menu_rows(cx, &["Select All"]).is_empty(),
                    "{at}: Escape closed it"
                );
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At 13 and 18 pt in a 461 × 490 window, at scale 1 and 2, a
/// right-click in the commit title, near the window's foot, opens the
/// field's menu, taller than the room below the pointer, wholly above
/// the pointer's pixel row: its drawn edge ends on the row above the
/// pointer's, so neither fill nor ring holds the point, for a pointer
/// on a whole pixel, early in one, as 0.3 px in, where a fill moved
/// half a pixel down to the nearest pixel would bring its ring over the
/// point, and late in one; and its drawn edge stays 8 px or more above
/// the status bar, as the app's other menus keep theirs. (These menus
/// are whole pixels tall, so the kit's
/// `a_popup_above_a_point_ends_where_its_gap_does` covers one whose
/// height ends in half a pixel, which ends on the device pixel its gap
/// ends on.) Kept only
/// inside the window, it ended over the bar; then moved up only far
/// enough to clear the bar, it covered the line clicked; with its
/// fill's bottom at the pointer, its ring lay on the row clicked.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_menu_opens_wholly_above_the_pointer_where_it_does_not_fit_below(
    cx: &mut TestAppContext,
) {
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    for scale in [1., 2.] {
        for text in [13, 18] {
            // A resize takes the test window's own factor, 2.
            cx.simulate_resize(size(px(461.), px(490.)));
            cx.update(|window, cx| {
                window.set_scale_factor(scale);
                appearance::apply_text_sizes(text, 12, window, cx);
            });
            settle(&app, cx).await;
            let editor = cx
                .debug_bounds("commit-title")
                .unwrap_or_else(|| panic!("{text} pt: the commit title"));
            let status = crate::theme_editor::tests::status_bar_top(cx);
            for into in [0.3, 0., 0.6] {
                let at = format!("{text} pt in 461 × 490 at scale {scale}, {into} px in");
                let pointer = point(
                    editor.left() + px(16.),
                    editor.center().y.floor() + px(into),
                );
                // The upper edge of the device pixel row the pointer
                // lies in.
                let row = px((f32::from(pointer.y) * scale).floor() / scale);
                let surface = right_click_field(cx, pointer, "Select All", &at);
                let drawn = surface.dilate(edge);
                assert!(
                    surface.size.height > status - px(8.) - pointer.y,
                    "{at}: the menu {surface:?} is taller than the room below {pointer:?} above the bar at {status:?}"
                );
                assert!(
                    !drawn.contains(&pointer),
                    "{at}: the menu {surface:?} draws over the point clicked {pointer:?}"
                );
                assert!(
                    drawn.bottom() <= row + px(0.01) && drawn.bottom() > row - px(2.),
                    "{at}: the menu {surface:?} draws its edge on the rows just above {pointer:?}"
                );
                assert!(
                    drawn.bottom() <= status - px(8.) + px(0.01),
                    "{at}: the menu {surface:?} draws its edge 8 px above the bar at {status:?}"
                );
                cx.simulate_keystrokes("escape");
                draw(cx);
                assert!(
                    menu_rows(cx, &["Select All"]).is_empty(),
                    "{at}: Escape closed it"
                );
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A kit code editor 120 px tall, `top` below the window's top, as
/// Compare's text and the dialogs' details are, whose right-click menu
/// holds a code editor's items.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
struct CodeEditorProbe {
    editor: Entity<EditorState>,
    top: Pixels,
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl Render for CodeEditorProbe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().pt(self.top).px(px(16.)).child(
            div()
                .debug_selector(|| "code-editor-probe".into())
                .h(px(120.))
                .child(gpui_kit::component::input::Editor::new(&self.editor).h_full()),
        )
    }
}

/// At 18 pt in a 461 × 330 window, as the app keeps its menus above the
/// status bar, a right-click low in a code editor, with more room above
/// the pointer than below, opens its menu (Go to Definition, Show Code
/// Actions, Cut, Copy, Paste, Select All), which fits neither below the
/// pointer nor above it, above it, the side with more room, its items
/// capped at that room, taller than the room below, and scrolled past it
/// with the scrollbar a capped menu shows: its drawn edge never covers
/// the point clicked, stays 8 px or more above the status bar and stays
/// where it opened. Down reaches its last item, Select All, below its
/// fold, and scrolls it into view. A resized window closes it, focus
/// back in the editor. Clamped into the window, it lay over the point;
/// capped for the size it opened in, it could after a resize again.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_editors_menu_too_tall_for_either_side_scrolls_beside_the_point(
    cx: &mut TestAppContext,
) {
    const LABELS: [&str; 6] = [
        "Go to Definition",
        "Show Code Actions",
        "Cut",
        "Copy",
        "Paste",
        "Select All",
    ];
    let at = "18 pt in 461 × 330";
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::native_accessibility::set_overlay_room(cx);
    });
    let editor = std::rc::Rc::new(RefCell::new(None));
    let (_, cx) = cx.add_window_view({
        let editor = editor.clone();
        move |window, cx| {
            let state = cx.new(|cx| {
                EditorState::new(window, cx).default_value("one\ntwo\nthree\nfour\nfive")
            });
            *editor.borrow_mut() = Some(state.clone());
            let probe = cx.new(|_| CodeEditorProbe {
                editor: state,
                top: px(90.),
            });
            gpui_kit::component::Root::new(probe, window, cx)
        }
    });
    let editor = editor.borrow().clone().expect("the editor");
    cx.update(|window, cx| {
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
        appearance::apply_text_sizes(18, 12, window, cx);
    });
    cx.simulate_resize(size(px(461.), px(330.)));
    draw(cx);
    let field = cx.debug_bounds("code-editor-probe").expect("the editor");
    let (status, foot) = cx.update(|window, _| {
        (
            crate::theme_editor::status_bar_top(window),
            crate::native_accessibility::menu_foot(window),
        )
    });
    // Below the middle of the room between the window's 8 px margin and
    // the menu's foot, so more of it lies above the pointer.
    let pointer = point(
        field.center().x,
        (px(8.) + (foot - px(8.)) * 0.6).floor() + px(0.3),
    );
    assert!(
        field.contains(&pointer),
        "{at}: {pointer:?} lies in {field:?}"
    );
    // Focus in the editor, as a click into it leaves it.
    cx.update(|window, cx| editor.read(cx).focus_handle(cx).focus(window, cx));
    let surface = right_click_field(cx, pointer, "Go to Definition", at);
    let rows = menu_rows(cx, &LABELS);
    assert_eq!(
        rows.len(),
        LABELS.len(),
        "{at}: the code editor's menu {rows:?}"
    );
    let tall = rows[5].1.bottom() - rows[0].1.top();
    // The rooms either side of the device pixel row the pointer lies in,
    // at the test window's scale, 2, past the band of the menu's drawn
    // edge, rounded out to whole pixels.
    let device = (f32::from(pointer.y) * 2.).floor();
    let (row_top, row_bottom) = (px(device / 2.), px((device + 1.) / 2.));
    let below = foot - (row_bottom + edge).ceil();
    let above = (row_top - edge).floor() - px(8.);
    assert!(
        tall > below && tall > above,
        "{at}: its rows, {tall:?} tall, fit neither the {below:?} below {pointer:?} nor the {above:?} above"
    );
    assert!(
        above > below,
        "{at}: {pointer:?} leaves more room above, {above:?}, than below, {below:?}"
    );
    let drawn = surface.dilate(edge);
    assert!(
        drawn.bottom() <= row_top + px(0.01),
        "{at}: the menu {surface:?} draws wholly above the point clicked {pointer:?}, the side with more room"
    );
    assert!(
        surface.size.height > below,
        "{at}: the menu {surface:?} takes the room above, more than the {below:?} below holds"
    );
    assert!(
        !drawn.contains(&pointer),
        "{at}: the menu {surface:?} draws over the point clicked {pointer:?}"
    );
    assert!(
        surface.top() >= px(8.) - px(0.01) && surface.bottom() + edge <= status - px(8.) + px(0.01),
        "{at}: the menu {surface:?} stays 8 px inside the window and above the bar at {status:?}"
    );
    // Whole rows above its fold, the rest past it, and the scrollbar
    // that cues them.
    for (label, row) in &rows {
        assert!(
            row.bottom() <= surface.bottom() + px(0.01) || row.top() >= surface.bottom() - px(0.01),
            "{at}: the menu {surface:?} cuts {label:?} at {row:?}"
        );
    }
    assert!(
        cx.debug_bounds("popup-menu-scrollbar").is_some(),
        "{at}: the menu shows its scrollbar"
    );
    assert!(
        rows[5].1.top() >= surface.bottom() - px(0.01),
        "{at}: Select All {:?} lies past the fold of {surface:?}",
        rows[5].1
    );
    let cursor = cx.update(|_, cx| {
        gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).list_active)
    });
    let on_select_all = |cx: &mut VisualTestContext| {
        let row = menu_rows(cx, &["Select All"])[0].1;
        (row, appearance::painted_row(cx, row).0.contains(&cursor))
    };
    for _ in 0..LABELS.len() {
        if on_select_all(cx).1 {
            break;
        }
        cx.simulate_keystrokes("down");
        draw(cx);
    }
    let (row, reached) = on_select_all(cx);
    assert!(reached, "{at}: Down reaches Select All");
    assert_eq!(
        menu_surface(cx, row),
        surface,
        "{at}: the menu stays where it opened"
    );
    assert!(
        row.top() >= surface.top() - px(0.01) && row.bottom() <= surface.bottom() + px(0.01),
        "{at}: Select All {row:?} scrolled into the menu {surface:?}"
    );
    cx.simulate_resize(size(px(461.), px(360.)));
    draw(cx);
    assert!(
        menu_rows(cx, &["Select All"]).is_empty(),
        "{at}: a resized window closes the menu"
    );
    assert!(
        cx.update(|window, cx| editor.read(cx).focus_handle(cx).is_focused(window)),
        "{at}: focus is back in the editor"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At 18 pt in a 461 × 110 window, as the app keeps its menus above the
/// status bar, a right-click mid-way down a code editor, a little below
/// the middle of the room, opens its menu above the pointer, capped at
/// the room there, which holds less than its first row: its items column
/// takes the whole room, and its drawn edge, the ring outside its fill,
/// stays 8 px inside the window's top, as every other menu's edge keeps
/// its margin. Capped at the room for its fill, the menu drew its ring
/// 7 px from the window's top.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_capped_menu_keeps_its_drawn_edge_inside_the_window_margin(
    cx: &mut TestAppContext,
) {
    let at = "18 pt in 461 × 110";
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::native_accessibility::set_overlay_room(cx);
    });
    let editor = std::rc::Rc::new(RefCell::new(None));
    let (_, cx) = cx.add_window_view({
        let editor = editor.clone();
        move |window, cx| {
            let state = cx.new(|cx| {
                EditorState::new(window, cx).default_value("one\ntwo\nthree\nfour\nfive")
            });
            *editor.borrow_mut() = Some(state.clone());
            let probe = cx.new(|_| CodeEditorProbe {
                editor: state,
                top: px(16.),
            });
            gpui_kit::component::Root::new(probe, window, cx)
        }
    });
    let editor = editor.borrow().clone().expect("the editor");
    cx.update(|window, cx| {
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
        appearance::apply_text_sizes(18, 12, window, cx);
    });
    cx.simulate_resize(size(px(461.), px(110.)));
    draw(cx);
    let field = cx.debug_bounds("code-editor-probe").expect("the editor");
    let (status, foot) = cx.update(|window, _| {
        (
            crate::theme_editor::status_bar_top(window),
            crate::native_accessibility::menu_foot(window),
        )
    });
    // A little below the middle of the room between the window's 8 px
    // margin and the menu's foot, so more of it lies above the pointer.
    let pointer = point(
        field.center().x,
        (px(8.) + (foot - px(8.)) * 0.55).floor() + px(0.3),
    );
    assert!(
        field.contains(&pointer),
        "{at}: {pointer:?} lies in {field:?}"
    );
    cx.update(|window, cx| editor.read(cx).focus_handle(cx).focus(window, cx));
    let surface = right_click_field(cx, pointer, "Go to Definition", at);
    let first = menu_rows(cx, &["Go to Definition"])[0].1;
    // The items column's padding above and below its rows.
    let padding = first.top() - surface.top();
    assert!(
        surface.bottom() < pointer.y && surface.size.height < first.size.height + padding * 2.,
        "{at}: the menu {surface:?} opens above {pointer:?}, capped short of its first row {first:?}"
    );
    assert!(
        cx.debug_bounds("popup-menu-scrollbar").is_some(),
        "{at}: the capped menu shows its scrollbar"
    );
    let drawn = surface.dilate(edge);
    assert!(
        drawn.top() >= px(8.) - px(0.01),
        "{at}: the menu {surface:?} draws its edge {:?} from the window's top, inside its 8 px margin",
        drawn.top()
    );
    assert!(
        drawn.bottom() <= status - px(8.) + px(0.01),
        "{at}: the menu {surface:?} draws its edge 8 px above the bar at {status:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The content mask the open menu that holds `item` is drawn in, in
/// logical pixels: the clip on its surface's fill, which its shadow is
/// painted in too.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn menu_mask(cx: &mut VisualTestContext, item: Bounds<Pixels>) -> Bounds<Pixels> {
    cx.update(|window, cx| {
        let fill = Background::from(gpui_kit::component::Theme::global(cx).popover);
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
        let corners = |bounds: Bounds<gpui_kit::ScaledPixels>| {
            Bounds::from_corners(
                point(logical(bounds.left()), logical(bounds.top())),
                point(logical(bounds.right()), logical(bounds.bottom())),
            )
        };
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == fill)
            .filter(|quad| corners(quad.bounds).contains(&item.center()))
            .max_by_key(|quad| quad.order)
            .map(|quad| corners(quad.content_mask.bounds))
            .expect("the menu's surface")
    })
}

/// A text field's menu draws nothing on the pixel row the pointer lies
/// in, its soft shadow included, and cuts nothing short of it: opened
/// above the pointer, low in a code editor, all it draws ends where that
/// device row begins, and opened below it, high in the editor, all it
/// draws begins where the row ends, its fill and its drawn edge, the
/// ring outside the fill, whole either way, at scales 1, 1.5 and 2, for
/// a pointer on a whole pixel and part way into one, as a dropdown's
/// shadow ends where its button begins. Its shadow, which falls 4 px
/// with a 3 px blur, darkened the row clicked below a menu above the
/// pointer; then cut at the ring, it stopped up to two device pixels
/// short of the row above the pointer at scale 2, where the menu moves
/// up to a whole pixel, while below it at 1.5 it reached the row.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_menu_draws_nothing_on_the_pointers_row(cx: &mut TestAppContext) {
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    cx.update(|cx| {
        gpui_kit::init(cx);
        crate::native_accessibility::set_overlay_room(cx);
    });
    let editor = std::rc::Rc::new(RefCell::new(None));
    let (_, cx) = cx.add_window_view({
        let editor = editor.clone();
        move |window, cx| {
            let state = cx.new(|cx| {
                EditorState::new(window, cx).default_value("one\ntwo\nthree\nfour\nfive")
            });
            *editor.borrow_mut() = Some(state.clone());
            let probe = cx.new(|_| CodeEditorProbe {
                editor: state,
                top: px(90.),
            });
            gpui_kit::component::Root::new(probe, window, cx)
        }
    });
    let editor = editor.borrow().clone().expect("the editor");
    cx.update(|window, cx| appearance::ThemeChoice::Daylight.apply(Some(window), cx));
    for scale in [1., 1.5, 2.] {
        // A resize takes the test window's own factor, 2.
        cx.simulate_resize(size(px(461.), px(330.)));
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        let field = cx.debug_bounds("code-editor-probe").expect("the editor");
        for into in [0., 0.3, 0.6, 0.9] {
            for (y, above) in [
                (field.top().floor() + px(10. + into), false),
                (field.bottom().floor() - px(10. - into), true),
            ] {
                let at = format!("13 pt in 461 × 330 at scale {scale}, the pointer at {y:?}");
                let pointer = point(field.center().x, y);
                cx.update(|window, cx| editor.read(cx).focus_handle(cx).focus(window, cx));
                let surface = right_click_field(cx, pointer, "Go to Definition", &at);
                let item = menu_rows(cx, &["Go to Definition"])[0].1;
                let mask = menu_mask(cx, item);
                let drawn = surface.dilate(edge);
                // The device pixel row the pointer lies in.
                let device = (f32::from(pointer.y) * scale).floor();
                let (row_top, row_bottom) = (px(device / scale), px((device + 1.) / scale));
                if above {
                    assert!(
                        drawn.bottom() <= row_top + px(0.01),
                        "{at}: the menu {surface:?} opens above the pointer"
                    );
                    assert!(
                        (mask.bottom() - row_top).abs() <= px(0.01)
                            && mask.bottom() >= drawn.bottom() - px(0.01),
                        "{at}: the menu {surface:?} draws within {mask:?}, ending where the pointer's row {row_top:?} begins, its edge whole"
                    );
                } else {
                    assert!(
                        drawn.top() >= row_bottom - px(0.01),
                        "{at}: the menu {surface:?} opens below the pointer"
                    );
                    assert!(
                        (mask.top() - row_bottom).abs() <= px(0.01)
                            && mask.top() <= drawn.top() + px(0.01),
                        "{at}: the menu {surface:?} draws within {mask:?}, beginning where the pointer's row {row_bottom:?} ends, its edge whole"
                    );
                }
                cx.simulate_keystrokes("escape");
                draw(cx);
            }
        }
    }
}

/// As on macOS, a right-click in a text field acts on that field, not
/// on whatever held focus before: with focus and a selected file in the
/// Working Changes list, a right-click's press in its filter focuses the
/// filter before its menu opens, so Paste puts the clipboard's text in
/// the filter, the list's selected row unchanged and focus back in the
/// filter, and Escape or a resized window that closes the menu returns
/// focus to the filter. The menu's actions go to the focus the window
/// held as it opened; had the press left focus in the list, Paste would
/// have gone there and done nothing.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_menu_acts_on_the_field_right_clicked(cx: &mut TestAppContext) {
    let at = "13 pt in 461 × 490";
    let (_fixture, app, cx) = working_window(cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    settle(&app, cx).await;
    let notes = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .position(|entry| entry.path == std::path::Path::new("notes.txt"))
            .unwrap()
    });
    let unstaged = gitturtle_core::ChangeArea::Unstaged;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_working_selection(notes, unstaged, false, false, window, cx);
            window.focus(&app.file_focus, cx);
        })
    });
    draw(cx);
    // The list's selected row. A new filter query clears the files
    // checked for Stage and Unstage, however it is typed
    // (`filter_working_paths`), so the row is what Paste must keep.
    let selection = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.working_selected);
    let chosen = selection(cx);
    assert_eq!(chosen, Some((notes, unstaged)), "{at}: notes.txt chosen");
    let (filter, list) = app.read_with(cx, |app, cx| {
        (
            app.working_filter.read(cx).focus_handle(cx),
            app.file_focus.clone(),
        )
    });
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "{at}: focus starts in the list"
    );
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("notes".into())));
    let field = cx
        .debug_bounds("working-filter")
        .unwrap_or_else(|| panic!("{at}: the Working Changes filter"));
    let pointer = point(field.left() + px(16.), field.center().y.floor() + px(0.4));
    cx.simulate_mouse_move(pointer, None, Modifiers::default());
    cx.simulate_mouse_down(pointer, MouseButton::Right, Modifiers::default());
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "{at}: the right-click's press focused the filter"
    );
    cx.simulate_mouse_up(pointer, MouseButton::Right, Modifiers::default());
    // The field shows its menu in a deferred callback.
    cx.run_until_parked();
    draw(cx);
    let paste = menu_rows(cx, &["Paste"])
        .first()
        .map(|(_, row)| *row)
        .unwrap_or_else(|| panic!("{at}: the filter's menu at {pointer:?}"));
    cx.simulate_click(paste.center(), Modifiers::default());
    cx.run_until_parked();
    // The filter's rows, which still show notes.txt, are prepared on
    // the path filter's thread.
    crate::path_filter::filters_land(&app, cx);
    assert!(
        menu_rows(cx, &["Paste"]).is_empty(),
        "{at}: Paste closed the menu"
    );
    assert_eq!(
        cx.update(|_, cx| app.read(cx).working_filter.read(cx).value().to_string()),
        "notes",
        "{at}: Paste put the clipboard's text in the filter"
    );
    assert_eq!(
        selection(cx),
        chosen,
        "{at}: the list's selected row is kept"
    );
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "{at}: focus is in the filter"
    );

    // Escape closes the field's menu and returns focus to the field.
    right_click_field(cx, pointer, "Paste", at);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        menu_rows(cx, &["Paste"]).is_empty(),
        "{at}: Escape closed the menu"
    );
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "{at}: Escape returned focus to the filter"
    );

    // A resize closes the field's menu and returns focus to the field.
    right_click_field(cx, pointer, "Paste", at);
    cx.simulate_resize(size(px(461.), px(520.)));
    draw(cx);
    assert!(
        menu_rows(cx, &["Paste"]).is_empty(),
        "{at}: a resized window closes the menu"
    );
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "{at}: focus is back in the filter"
    );
}

/// At 13 pt in a 461 × 490 window, a text field opens its right-click
/// menu only for a right-press that began on it and is released over it.
/// A right-press in the Working Changes filter dragged onto the commit
/// title and released there once left the filter's press pending, so a
/// right-press in the title, which focused the title, dragged into the
/// filter and released there opened the filter's menu at the old point,
/// and its Paste, which acts on the window's focus, pasted into the
/// title.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_menu_opens_only_for_a_right_click_pressed_on_it(cx: &mut TestAppContext) {
    let at = "13 pt in 461 × 490";
    let (_fixture, app, cx) = working_window(cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    settle(&app, cx).await;
    let title = app.read_with(cx, |app, cx| app.commit_title.read(cx).focus_handle(cx));
    let field = |selector: &'static str, cx: &mut VisualTestContext| {
        let bounds = cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("{at}: {selector}"));
        point(bounds.left() + px(16.), bounds.center().y.floor() + px(0.4))
    };
    let in_filter = field("working-filter", cx);
    let in_title = field("commit-title", cx);
    let right_drag = |from: Point<Pixels>, to: Point<Pixels>, cx: &mut VisualTestContext| {
        cx.simulate_mouse_move(from, None, Modifiers::default());
        cx.simulate_mouse_down(from, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_move(to, MouseButton::Right, Modifiers::default());
        cx.simulate_mouse_up(to, MouseButton::Right, Modifiers::default());
        // A field shows its menu in a deferred callback.
        cx.run_until_parked();
        draw(cx);
    };

    // A right-click in the filter opens the filter's menu.
    right_click_field(cx, in_filter, "Paste", at);
    cx.simulate_keystrokes("escape");
    draw(cx);

    right_drag(in_filter, in_title, cx);
    assert!(
        menu_rows(cx, &["Paste"]).is_empty(),
        "{at}: a right-press in the filter released over the title opens no menu"
    );
    right_drag(in_title, in_filter, cx);
    assert!(
        menu_rows(cx, &["Paste"]).is_empty(),
        "{at}: a right-press in the title released over the filter opens no menu"
    );
    assert!(
        cx.update(|window, _| title.is_focused(window)),
        "{at}: the title's right-press focused it, and focus stays there"
    );

    // A right-click in the title opens the title's menu.
    right_click_field(cx, in_title, "Paste", at);
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        cx.update(|window, _| title.is_focused(window)),
        "{at}: Escape returned focus to the title"
    );
}

/// On Linux a text field's drawn right-click menu gives Cut, Copy,
/// Paste and Select All the role of the plain menu items they are, as
/// a macOS menu item without a mark is one: built as unticked check
/// items, each was announced as an unchecked check box. The kit names
/// each item's role in its debug selector, since the test platform runs
/// no accessibility client.
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
#[gpui::test]
async fn an_inputs_menu_announces_its_items_as_plain_items(cx: &mut TestAppContext) {
    const CHECK_BOXES: [&str; 4] = [
        "MenuItemCheckBox True",
        "MenuItemCheckBox False",
        "MenuItemCheckBox True disabled",
        "MenuItemCheckBox False disabled",
    ];
    let at = "13 pt in 461 × 490";
    let (_fixture, app, cx) = working_window(cx).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    settle(&app, cx).await;
    let field = cx
        .debug_bounds("working-filter")
        .unwrap_or_else(|| panic!("{at}: the Working Changes filter"));
    let pointer = point(field.left() + px(16.), field.center().y.floor() + px(0.4));
    right_click_field(cx, pointer, "Select All", at);
    let mut has = |label: &str, role: &str| {
        cx.debug_bounds(format!("menu-item: {label} · {role}").leak())
            .is_some()
    };
    for label in ["Cut", "Copy", "Paste", "Select All"] {
        assert!(
            has(label, "MenuItem") || has(label, "MenuItem disabled"),
            "{at}: {label} is a plain menu item"
        );
        for role in CHECK_BOXES {
            assert!(!has(label, role), "{at}: {label} is a {role}");
        }
    }
    cx.simulate_keystrokes("escape");
    draw(cx);
}

/// The Working Actions menu, opened with a click in a window of `window`.
fn open_working_actions(cx: &mut VisualTestContext, window: Size<Pixels>) {
    cx.simulate_resize(window);
    draw(cx);
    let trigger = cx
        .debug_bounds("working-recovery-menu")
        .expect("the Actions button");
    cx.simulate_click(trigger.center(), Modifiers::default());
    draw(cx);
}

/// At 461 × 490, at 13 and 18 pt, the Working Actions menu is shorter
/// than its rows. Each row keeps the height and spacing it has where the
/// menu fits, at 1280 × 800, and the menu ends after its last whole row,
/// above the status bar, scrolling the rest with its scrollbar shown; Up
/// brings its last row whole into view. Capped at the room above the
/// bar, the menu once squeezed its rows, 24.5 px apart instead of 27.5
/// at 13 pt, and at 18 pt cut its last row with no scrollbar.
#[gpui::test]
async fn a_capped_working_actions_menu_keeps_its_rows_and_scrolls(cx: &mut TestAppContext) {
    const SHARED: [&str; 9] = [
        "Ignore selected untracked file…",
        "Save changes to stash…",
        "Browse stashes…",
        "Commit & Push",
        "Insert Signed-off-by",
        "Apply commit.template",
        "Recent commit messages…",
        "Amend last commit…",
        "Undo last local commit…",
    ];
    // In an inspector too short for its selection controls, the menu
    // leads with them, and at 18 pt with Refresh.
    const LEADING: [&str; 4] = [
        "Directories",
        "Stage 0 selected",
        "Unstage 0 selected",
        "Refresh working changes",
    ];
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| {
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
        app.update(cx, |app, cx| app.show_working(window, cx));
    });
    settle(&app, cx).await;
    let top = |rows: &[(String, Bounds<Pixels>)], label: &str| {
        rows.iter()
            .find(|(name, _)| name == label)
            .map(|(_, row)| row.top())
            .unwrap_or_else(|| panic!("{label:?} in {rows:?}"))
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let at = format!("{text} pt in 1280 × 800");
        open_working_actions(cx, size(px(1280.), px(800.)));
        let uncapped = menu_rows(cx, &SHARED);
        assert_eq!(uncapped.len(), SHARED.len(), "{at}: {uncapped:?}");
        let (surface, folded) = assert_menu_keeps_its_rows(cx, &at, &uncapped, &uncapped);
        assert!(!folded, "{at}: every row fits");
        // A wheel over a menu whose rows fit moves none of them.
        cx.simulate_event(gpui::ScrollEvent {
            position: surface.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-40.))),
            ..Default::default()
        });
        draw(cx);
        assert_eq!(menu_rows(cx, &SHARED), uncapped, "{at}: after a wheel");
        cx.simulate_keystrokes("escape");
        draw(cx);

        let capped_height = if text == 13 { 350. } else { 490. };
        let at = format!("{text} pt in 461 × {capped_height}");
        open_working_actions(cx, size(px(461.), px(capped_height)));
        let rows = menu_rows(cx, &[&LEADING[..], &SHARED[..]].concat());
        let lead = rows.len() - SHARED.len();
        assert!(
            lead >= 3,
            "{at}: the menu leads with the selection controls {rows:?}"
        );
        let (surface, folded) = assert_menu_keeps_its_rows(cx, &at, &rows, &uncapped);
        assert!(folded, "{at}: rows lie past the menu's fold at {surface:?}");
        // The leading rows lie as far apart as Ignore… and Save…, and the
        // last of them as far above Ignore… as Browse… lies above Amend….
        let item = top(&uncapped, SHARED[1]) - top(&uncapped, SHARED[0]);
        let group = top(&uncapped, SHARED[3]) - top(&uncapped, SHARED[2]);
        for pair in rows[..lead].windows(2) {
            let apart = top(&rows, &pair[1].0) - top(&rows, &pair[0].0);
            assert_eq!(apart, item, "{at}: {pair:?}");
        }
        let apart = top(&rows, SHARED[0]) - top(&rows, &rows[lead - 1].0);
        assert_eq!(
            apart,
            group,
            "{at}: {:?} and {:?}",
            rows[lead - 1],
            rows[lead]
        );
        cx.simulate_keystrokes("up");
        draw(cx);
        let last_label = SHARED[SHARED.len() - 1];
        let last = menu_rows(cx, &[last_label])[0].1;
        assert!(
            last.top() >= surface.top() - px(0.01) && last.bottom() <= surface.bottom() + px(0.01),
            "{at}: Up brings {last_label:?} at {last:?} whole into the menu {surface:?}",
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A wheel notch over the capped Working Actions menu, at 13 and 18 pt in
/// 461 × 490, moves its rows under a pointer that stays where it was: no
/// row lights up until the pointer moves, as nothing the Changes rows
/// move under a still pointer does, and a 1 px move lights the one row
/// now under it. The row the pointer had lit kept its fill and the row
/// that arrived under the pointer took the hover's, two rows at once.
#[gpui::test]
async fn a_wheel_over_a_capped_menu_lights_no_row_under_the_still_pointer(cx: &mut TestAppContext) {
    const ROWS: [&str; 13] = [
        "Directories",
        "Stage 0 selected",
        "Unstage 0 selected",
        "Refresh working changes",
        "Ignore selected untracked file…",
        "Save changes to stash…",
        "Browse stashes…",
        "Commit & Push",
        "Insert Signed-off-by",
        "Apply commit.template",
        "Recent commit messages…",
        "Amend last commit…",
        "Undo last local commit…",
    ];
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|window, cx| {
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
        app.update(cx, |app, cx| app.show_working(window, cx));
    });
    settle(&app, cx).await;
    // The rows that draw a fill of their own: the pointer's or the
    // keyboard's highlight.
    let lit = |cx: &mut VisualTestContext| -> Vec<String> {
        menu_rows(cx, &ROWS)
            .into_iter()
            .filter(|(_, row)| !appearance::painted_row(cx, *row).0.is_empty())
            .map(|(label, _)| label)
            .collect()
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let capped_height = if text == 13 { 350. } else { 490. };
        let at = format!("{text} pt in 461 × {capped_height}");
        open_working_actions(cx, size(px(461.), px(capped_height)));
        let rows = menu_rows(cx, &ROWS);
        let (surface, folded) = assert_menu_keeps_its_rows(cx, &at, &rows, &rows);
        assert!(folded, "{at}: rows lie past the menu's fold at {surface:?}");
        // The pointer rests on the last row wholly inside the menu.
        let (label, row) = rows
            .iter()
            .rfind(|(_, row)| row.bottom() <= surface.bottom())
            .cloned()
            .unwrap_or_else(|| panic!("{at}: a whole row in {surface:?}"));
        let pointer = row.center();
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        draw(cx);
        assert_eq!(lit(cx), [label], "{at}: the pointer lights its row");

        cx.simulate_event(gpui::ScrollEvent {
            position: pointer,
            delta: gpui::ScrollDelta::Lines(point(0., -1.)),
            ..Default::default()
        });
        draw(cx);
        let moved = menu_rows(cx, &ROWS);
        assert_ne!(moved, rows, "{at}: one notch scrolled the rows");
        assert_eq!(
            lit(cx),
            Vec::<String>::new(),
            "{at}: nothing lights under the still pointer"
        );
        // A frame drawn again with the pointer where it was lights none.
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        draw(cx);
        assert_eq!(lit(cx), Vec::<String>::new(), "{at}: after a frame");

        let pointer = pointer + point(px(1.), px(0.));
        cx.simulate_mouse_move(pointer, None, Modifiers::default());
        draw(cx);
        let under = moved
            .iter()
            .find(|(_, row)| row.contains(&pointer))
            .map(|(label, _)| label.clone())
            .unwrap_or_else(|| panic!("{at}: a row under {pointer:?} in {moved:?}"));
        assert_eq!(lit(cx), [under], "{at}: the moved pointer lights its row");
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// At 461 × 490 the Linux Main Menu, with Browse stashes… among its
/// rows, is taller than the room above the status bar at 13 and 18 pt.
/// Its rows keep the height and spacing they have in 1280 × 800, where
/// every row fits, and it ends after its last whole row, scrolling the
/// rest with its scrollbar shown. A capped menu once squeezed its rows.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn a_capped_main_menu_keeps_its_rows(cx: &mut TestAppContext) {
    use crate::command_palette::{COMMANDS, CommandId};
    let labels: Vec<&str> = [
        CommandId::Open,
        CommandId::Projects,
        CommandId::History,
        CommandId::Changes,
        CommandId::QuickOpen,
        CommandId::Compare,
        CommandId::Stashes,
        CommandId::Editor,
        CommandId::Terminal,
        CommandId::Reveal,
        CommandId::Palette,
        CommandId::Activity,
        CommandId::Settings,
        CommandId::Help,
        CommandId::About,
        CommandId::CheckForUpdates,
    ]
    .into_iter()
    .map(|id| COMMANDS.iter().find(|spec| spec.id == id).unwrap().label)
    .collect();
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    settle(&app, cx).await;
    let open = |cx: &mut VisualTestContext, viewport: Size<Pixels>| {
        cx.simulate_resize(viewport);
        draw(cx);
        let trigger = cx.debug_bounds("main-menu").expect("the Main Menu button");
        cx.simulate_click(trigger.center(), Modifiers::default());
        draw(cx);
        menu_rows(cx, &labels)
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let at = format!("{text} pt in 1280 × 800");
        let uncapped = open(cx, size(px(1280.), px(800.)));
        assert_eq!(uncapped.len(), labels.len(), "{at}: {uncapped:?}");
        let (_, folded) = assert_menu_keeps_its_rows(cx, &at, &uncapped, &uncapped);
        assert!(!folded, "{at}: every row fits");
        cx.simulate_keystrokes("escape");
        draw(cx);

        let capped_height = if text == 13 { 400. } else { 490. };
        let at = format!("{text} pt in 461 × {capped_height}");
        let rows = open(cx, size(px(461.), px(capped_height)));
        assert_eq!(rows.len(), labels.len(), "{at}: {rows:?}");
        let (surface, folded) = assert_menu_keeps_its_rows(cx, &at, &rows, &uncapped);
        assert!(folded, "{at}: rows past the fold at {surface:?}");
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Linux Main Menu keeps the gap every menu keeps from what it opened
/// from (`appearance::popup_gap`, 4 px at 13 pt, scaled with the text)
/// between its button and its drawn edge, the ring outside its fill, as
/// the app's dropdowns and row menus keep theirs
/// (`native_accessibility::menu_tests::menus_keep_one_gap_from_their_button_or_row`).
/// Its 4 px of top padding put its edge 3 px below the button at 13 pt.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_main_menu_keeps_the_menu_gap_below_its_button(cx: &mut TestAppContext) {
    let open = crate::command_palette::COMMANDS
        .iter()
        .find(|spec| spec.id == crate::command_palette::CommandId::Open)
        .unwrap()
        .label;
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    settle(&app, cx).await;
    for text in [13, 18] {
        let at = format!("{text} pt in 1280 × 800");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(1280.), px(800.)));
        draw(cx);
        let trigger = cx.debug_bounds("main-menu").expect("the Main Menu button");
        cx.simulate_click(trigger.center(), Modifiers::default());
        draw(cx);
        let item = menu_rows(cx, &[open])
            .first()
            .map(|(_, row)| *row)
            .unwrap_or_else(|| panic!("{at}: the Main Menu opened"));
        let drawn = menu_surface(cx, item).dilate(edge);
        let gap = drawn.top() - trigger.bottom();
        let expected = appearance::popup_gap();
        assert!(
            (gap - expected).abs() <= px(0.5),
            "{at}: the Main Menu {drawn:?} draws its edge {gap:?} below its button {trigger:?}, not {expected:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Linux Main Menu, whose button leads the tab strip, draws its edge,
/// the ring outside its fill, 8 px from the window's left side at 13 and
/// 18 pt, as every menu does: at 13 pt, where the button starts 6.5 px
/// in, the menu is moved in from the side, and its fill stood 8 px in
/// and its edge 7 px; at 18 pt the button starts 9 px in, its edge 8 px
/// in beside it.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_main_menu_keeps_its_drawn_edge_8_px_from_the_windows_side(cx: &mut TestAppContext) {
    let open = crate::command_palette::COMMANDS
        .iter()
        .find(|spec| spec.id == crate::command_palette::CommandId::Open)
        .unwrap()
        .label;
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    settle(&app, cx).await;
    for (text, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 1280., 800.)] {
        let at = format!("{text} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let trigger = cx.debug_bounds("main-menu").expect("the Main Menu button");
        cx.simulate_click(trigger.center(), Modifiers::default());
        draw(cx);
        let item = menu_rows(cx, &[open])
            .first()
            .map(|(_, row)| *row)
            .unwrap_or_else(|| panic!("{at}: the Main Menu opened"));
        let drawn = menu_surface(cx, item).dilate(edge);
        assert!(
            trigger.left() - edge <= px(8.),
            "{at}: the button {trigger:?} puts the menu's edge further than 8 px from the side"
        );
        assert!(
            drawn.left() >= px(8.) - px(0.01) && drawn.left() < px(9.),
            "{at}: the Main Menu {drawn:?} draws its edge {:?} from the window's side, not 8 px",
            drawn.left()
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A Working row's menu reads the same at every width (one responsive
/// order), whichever way it opens: Stage, or Unstage on a staged row,
/// leads it, then Ignore… and Discard changes…, at 13 pt in 1480 × 973,
/// where the row draws that control beside its name, and at 18 pt in
/// 461 × 490, where it does not. It once led with the action only where
/// the row drew no control, so the same row's menu read differently as
/// the window narrowed.
#[gpui::test]
async fn a_working_rows_menu_reads_the_same_at_every_width(cx: &mut TestAppContext) {
    const STAGE: &str = "menu-item: Stage · MenuItem";
    const UNSTAGE: &str = "menu-item: Unstage · MenuItem";
    const IGNORE: &str = "menu-item: Ignore…, untracked files only · MenuItem disabled";
    const DISCARD: &str = "menu-item: Discard changes… · MenuItem";
    let (_fixture, app, cx) = working_window(cx).await;
    hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    let index_of = |cx: &mut VisualTestContext, name: &str| {
        app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .unwrap()
                .entries
                .iter()
                .position(|entry| entry.path == std::path::Path::new(name))
                .unwrap()
        })
    };
    let notes = index_of(cx, "notes.txt");
    let alpha = index_of(cx, "alpha.txt");
    for (text, width, height, row_control) in [(13, 1480., 973., true), (18, 461., 490., false)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        for (index, area, lead) in [
            (notes, gitturtle_core::ChangeArea::Unstaged, STAGE),
            (alpha, gitturtle_core::ChangeArea::Staged, UNSTAGE),
        ] {
            for keyboard in [false, true] {
                let at = format!(
                    "{text} pt in {width} × {height}, {lead}, {}",
                    if keyboard { "keyboard" } else { "right-click" }
                );
                choose_working_row(&app, index, area, cx).await;
                let position = app.read_with(cx, |app, _| {
                    app.working_rows
                        .iter()
                        .position(|row| {
                            matches!(row, crate::workspace::WorkingRow::File(i, a)
                                if *i == index && *a == area)
                        })
                        .unwrap()
                });
                // Choosing a row scrolls nothing; a narrow list may not
                // draw it yet.
                app.update(cx, |app, _| {
                    app.working_scroll
                        .scroll_to_item(position, ScrollStrategy::Nearest)
                });
                draw(cx);
                assert_eq!(
                    cx.debug_bounds(format!("working-stage-{position}").leak())
                        .is_some(),
                    row_control,
                    "{at}: the row's own control"
                );
                if keyboard {
                    cx.simulate_keystrokes("shift-f10");
                } else {
                    let row = cx
                        .debug_bounds(format!("working-row-{position}").leak())
                        .unwrap_or_else(|| panic!("{at}: the row"));
                    let pointer = point(row.left() + px(16.), row.center().y);
                    cx.simulate_mouse_move(pointer, None, Modifiers::default());
                    cx.simulate_mouse_down(pointer, MouseButton::Right, Modifiers::default());
                    cx.simulate_mouse_up(pointer, MouseButton::Right, Modifiers::default());
                }
                cx.run_until_parked();
                draw(cx);
                draw(cx);
                let tops: Vec<_> = [lead, IGNORE, DISCARD]
                    .into_iter()
                    .map(|item| {
                        cx.debug_bounds(item)
                            .unwrap_or_else(|| panic!("{at}: the menu's {item}"))
                            .top()
                    })
                    .collect();
                assert!(
                    tops.is_sorted() && tops[0] < tops[1] && tops[1] < tops[2],
                    "{at}: the items, in order, at {tops:?}"
                );
                cx.simulate_keystrokes("escape");
                draw(cx);
                assert!(cx.debug_bounds(DISCARD).is_none(), "{at}: Escape closed it");
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Shift-F10 and the Menu key open the Working Changes cursor row's
/// menu, the one a right-click opens, below the row: Stage, Ignore and
/// Discard, at 13 pt in a 1480 × 973 window and at 18 pt in 461 × 490,
/// where the row has no room for its own control. Escape closes it and
/// returns focus to the list; it opens on its first action, so Enter
/// alone stages the file. The menu, and with it a narrow row's Stage,
/// once opened only on a right-click.
#[gpui::test]
async fn working_row_menu_opens_from_the_keyboard(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    let notes = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .unwrap()
            .entries
            .iter()
            .position(|entry| entry.path == std::path::Path::new("notes.txt"))
            .unwrap()
    });
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.read(cx).file_focus.is_focused(window))
    };
    const STAGE: &str = "menu-item: Stage · MenuItem";
    const IGNORE: &str = "menu-item: Ignore…, untracked files only · MenuItem disabled";
    const DISCARD: &str = "menu-item: Discard changes… · MenuItem";
    for (text, width, height, narrow) in [(13, 1480., 973., false), (18, 461., 490., true)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.choose_working_selection(
                    notes,
                    gitturtle_core::ChangeArea::Unstaged,
                    false,
                    false,
                    window,
                    cx,
                );
                window.focus(&app.file_focus, cx);
            })
        });
        draw(cx);
        let position = app.read_with(cx, |app, _| {
            app.working_rows
                .iter()
                .position(|row| {
                    matches!(row, crate::workspace::WorkingRow::File(index, area)
                        if *index == notes && *area == gitturtle_core::ChangeArea::Unstaged)
                })
                .unwrap()
        });
        let row = cx
            .debug_bounds(format!("working-row-{position}").leak())
            .unwrap_or_else(|| panic!("{at}: the cursor row"));
        assert!(cx.debug_bounds(DISCARD).is_none(), "{at}: no menu yet");
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        for item in [STAGE, IGNORE, DISCARD] {
            assert!(cx.debug_bounds(item).is_some(), "{at}: {item}");
        }
        // A tracked file's Ignore reads as the command, its condition
        // apart from it at the row's end in secondary text: it read as
        // one phrase, "Ignore applies to untracked files".
        let muted = cx.update(|_, cx| {
            gpui::Rgba::from(gpui_kit::component::Theme::global(cx).muted_foreground)
        });
        let (command, detail, ignore) = (
            cx.debug_bounds("menu-command: Ignore…"),
            cx.debug_bounds(format!("menu-detail: Untracked files only · {muted:?}").leak()),
            cx.debug_bounds(IGNORE).unwrap(),
        );
        let (Some(command), Some(detail)) = (command, detail) else {
            panic!("{at}: Ignore… {command:?} and its condition {detail:?}");
        };
        assert!(
            command.right() < detail.left() && (detail.right() - ignore.right()).abs() <= px(12.),
            "{at}: the condition {detail:?} after the command {command:?} at the end of {ignore:?}"
        );
        assert!(!focused(cx), "{at}: the menu takes the keys");
        // Below the cursor row where the menu fits there, or flipped wholly
        // above it in a cramped 18 pt viewport, and kept inside the window
        // horizontally.
        let first = cx.debug_bounds(STAGE).unwrap();
        let last = cx
            .debug_bounds("menu-item: More · MenuItem")
            .unwrap_or_else(|| cx.debug_bounds(DISCARD).unwrap());
        let below = first.top() >= row.bottom() && first.top() < row.bottom() + row.size.height;
        let above = narrow && first.top() >= px(0.) && last.bottom() <= row.top();
        assert!(
            (below || above)
                && first.left() >= px(0.)
                && first.right() <= px(width)
                && (narrow || first.left() >= row.left()),
            "{at}: the menu's first item {first:?} / last item {last:?} beside the row {row:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds(DISCARD).is_none(), "{at}: Escape closed it");
        assert!(focused(cx), "{at}: Escape returned focus to the list");
    }
    // The menu opens on Stage, its first action.
    cx.simulate_keystrokes(MENU_KEY);
    draw(cx);
    assert!(
        cx.debug_bounds(STAGE).is_some(),
        "{MENU_KEY} opened the menu"
    );
    cx.simulate_keystrokes("enter");
    wait_until(cx, &app, "the menu's Stage", |app| {
        app.operation_busy.is_none() && app.working_paths.staged_count == 3
    });
    draw(cx);
    assert!(cx.debug_bounds(STAGE).is_none(), "the menu closed");
    assert!(focused(cx), "focus is back on the list");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Shift-F10 and the Menu key open the highlighted changed file's menu
/// in History's inspector, the one a right-click opens, below its row.
/// Escape closes it and returns focus to the list; it opens on File
/// history…, so Enter alone opens it.
#[gpui::test]
async fn changed_file_menu_opens_from_the_keyboard(cx: &mut TestAppContext) {
    const HISTORY: &str = "menu-item: File history… · MenuItem";
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.read(cx).file_focus.is_focused(window))
    };
    // A highlighted file, as Back from Compare leaves it.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert!(!app.files.is_empty(), "the commit's changed files");
            app.selected_file = Some(0);
            app.pane = Pane::Files;
            window.focus(&app.file_focus, cx);
            cx.notify();
        })
    });
    draw(cx);
    let row = cx
        .debug_bounds("selected-changed-file")
        .expect("the highlighted row");
    cx.simulate_keystrokes("shift-f10");
    draw(cx);
    let item = cx.debug_bounds(HISTORY).expect("the row's menu");
    assert!(
        item.top() >= row.bottom()
            && item.top() < row.bottom() + row.size.height
            && item.left() >= row.left(),
        "the menu's item {item:?} below the row {row:?}"
    );
    assert!(!focused(cx), "the menu takes the keys");
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(cx.debug_bounds(HISTORY).is_none(), "Escape closed it");
    assert!(focused(cx), "Escape returned focus to the list");
    cx.simulate_keystrokes(MENU_KEY);
    draw(cx);
    assert!(cx.debug_bounds(HISTORY).is_some(), "{MENU_KEY} opened it");
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.file_history.is_active()),
        "File history… opened"
    );
}

/// Shift-F10 and the Menu key open History's selected commit's menu,
/// the one a right-click on its row opens, below the row: Revert and
/// Cherry-pick, and for HEAD Amend and Undo. Escape closes it and
/// returns focus to the list. The commit list had no keyboard menu, so
/// its actions were the pointer's alone.
#[gpui::test]
async fn commit_menu_opens_from_the_keyboard(cx: &mut TestAppContext) {
    const REVERT: &str = "menu-item: Revert this commit… · MenuItem";
    const UNDO: &str = "menu-item: Undo last local commit… · MenuItem";
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    let focused =
        |cx: &mut VisualTestContext| cx.update(|window, cx| app.read(cx).focus.is_focused(window));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_commit(0, window, cx);
            app.pane = Pane::History;
            window.focus(&app.focus, cx);
        })
    });
    settle(&app, cx).await;
    let index = app.read_with(cx, |app, _| app.selected_commit.expect("a selected commit"));
    let row = cx
        .debug_bounds(format!("history-row-{index}").leak())
        .expect("the selected row");
    let window = cx.update(|window, _| window.viewport_size());
    for key in ["shift-f10", MENU_KEY] {
        assert!(cx.debug_bounds(REVERT).is_none(), "{key}: no menu yet");
        cx.simulate_keystrokes(key);
        draw(cx);
        let item = cx
            .debug_bounds(REVERT)
            .unwrap_or_else(|| panic!("{key} opened the commit's menu"));
        assert!(cx.debug_bounds(UNDO).is_some(), "{key}: HEAD's actions");
        assert!(
            item.top() >= row.bottom()
                && item.top() < row.bottom() + row.size.height
                && item.left() >= row.left()
                && item.right() <= window.width,
            "{key}: the menu's item {item:?} below the row {row:?}"
        );
        assert!(!focused(cx), "{key}: the menu takes the keys");
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{key}: nothing opened past the menu"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(cx.debug_bounds(REVERT).is_none(), "{key}: Escape closed it");
        assert!(focused(cx), "{key}: Escape returned focus to the list");
    }
}

/// History's keyboard commit menu belongs to its commit, not to its
/// row's place: Shift-F10 on the third row, then two commits made
/// outside the app arrive above it with a quiet reload. The menu stays
/// open and focused, drawn beside the row that holds its commit now, two
/// rows down, as far below that row as it was below the row it opened
/// on; a reset that takes the commit from History outside the app, which
/// leaves it retained for the inspector, then closes it, focus back on
/// History's list. Kept to the row's place, the menu closed as soon as
/// the rows moved.
#[gpui::test]
async fn a_keyboard_commit_menu_follows_its_commit_as_rows_arrive_above(cx: &mut TestAppContext) {
    const REVERT: &str = "menu-item: Revert this commit… · MenuItem";
    let (fixture, app, cx) = history_window_from(cx, &history_script(40, 1)).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    fixture_git(&repository, &["reset", "-q", "--hard"]);
    let opened = 2;
    let (index, oid) = app.read_with(cx, |app, _| {
        let index = app.visible[opened];
        (index, app.commits[index].oid.clone())
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_commit(index, window, cx);
            app.pane = Pane::History;
            window.focus(&app.focus, cx);
        })
    });
    settle(&app, cx).await;
    let row_of = |cx: &mut VisualTestContext| {
        let index = app.read_with(cx, |app, _| {
            app.visible
                .iter()
                .position(|index| app.commits[*index].oid == oid)
                .map(|row| (row, app.visible[row]))
        });
        index.map(|(row, index)| {
            let bounds = cx
                .debug_bounds(format!("history-row-{index}").leak())
                .unwrap_or_else(|| panic!("the commit's row {row} is drawn"));
            (row, bounds)
        })
    };
    let (row, before) = row_of(cx).expect("the commit's row");
    assert_eq!(row, opened);
    cx.simulate_keystrokes("shift-f10");
    draw(cx);
    let item = cx.debug_bounds(REVERT).expect("Shift-F10 opened the menu");
    let below = item.top() - before.bottom();
    let reload = |cx: &mut VisualTestContext| {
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
        for _ in 0..8 {
            if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        draw(cx);
        draw(cx);
    };
    for subject in ["Arrived first", "Arrived second"] {
        fixture_git(
            &repository,
            &["commit", "-q", "--allow-empty", "-m", subject],
        );
    }
    reload(cx);
    let (row, after) = row_of(cx).expect("the commit is still listed");
    assert_eq!(row, opened + 2, "two rows arrived above the commit");
    assert!(
        app.read_with(cx, |app, _| app.commit_menu.is_some()),
        "the menu stays open on its commit"
    );
    assert!(
        cx.update(|window, cx| app
            .read(cx)
            .commit_menu
            .as_ref()
            .is_some_and(|menu| menu.has_focus(window, cx))),
        "and keeps focus"
    );
    let item = cx.debug_bounds(REVERT).expect("the menu is drawn");
    assert!(
        (item.top() - after.bottom() - below).abs() <= px(0.5),
        "the menu's first item {item:?} lies {below:?} below the commit's row {after:?}"
    );
    fixture_git(&repository, &["reset", "-q", "--hard", &format!("{oid}~1")]);
    reload(cx);
    assert!(
        app.read_with(cx, |app, _| app
            .automatic
            .retained_commit
            .is_some_and(|index| app.commits[index].oid == oid)),
        "the reset took the commit from History, retained for the inspector"
    );
    assert!(
        app.read_with(cx, |app, _| app.commit_menu.is_none()),
        "the menu closed with its commit"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).focus.is_focused(window)),
        "focus is back on History's list"
    );
    drop(fixture);
}

/// History's keyboard menu on a changed file belongs to its file, by
/// path, not to its row's place, and so does the selection: Shift-F10 on
/// the second file, then the commit's files land again with two more
/// above it. The file stays selected, and the
/// menu stays open and focused beside the row that holds it now, two
/// rows down, as far below that row as it was below the row it opened
/// on; files arriving without it close the menu, focus back on the
/// list. Kept to the row's place, the menu stayed beside whichever file
/// took it.
#[gpui::test]
async fn a_changed_files_keyboard_menu_follows_its_file_as_rows_arrive_above(
    cx: &mut TestAppContext,
) {
    const HISTORY: &str = "menu-item: File history… · MenuItem";
    let mut script = String::from(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nfiles\n",
    );
    for name in ["c.txt", "e.txt", "g.txt", "i.txt"] {
        script.push_str(&format!("M 100644 inline {name}\ndata 2\n{}\n", &name[..1]));
    }
    script.push_str("\ndone\n");
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    hold_quiet_reads_for_test(&app, cx);
    let path = std::path::Path::new("e.txt");
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.read(cx).file_focus.is_focused(window))
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let index = app
                .files
                .iter()
                .position(|file| file.path() == path)
                .expect("the commit changes e.txt");
            assert_eq!(index, 1, "e.txt is the second file");
            app.selected_file = Some(index);
            app.preferred_file = Some(path.to_owned());
            app.pane = Pane::Files;
            window.focus(&app.file_focus, cx);
            cx.notify();
        })
    });
    draw(cx);
    let selected = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.selected_file
                .and_then(|index| app.files.get(index))
                .map(|file| file.path().to_owned())
        })
    };
    // e.txt's row writes one accessibility node, by its path, wherever
    // it stands: keyed by its place, the node that had held it was
    // renamed for the file that moved into it.
    let node = app.read_with(cx, |app, _| {
        let file = app.files.iter().find(|file| file.path() == path);
        changed_file_id(file.expect("e.txt")).to_string()
    });
    let names_e = |cx: &mut VisualTestContext| {
        native_accessibility::written::forget();
        draw(cx);
        native_accessibility::written::get(&node)
            .and_then(|written| written.node.label().map(str::to_owned))
            .is_some_and(|name| name.starts_with("e.txt · "))
    };
    assert!(names_e(cx), "e.txt's row writes its node {node}");
    let before = cx
        .debug_bounds("selected-changed-file")
        .expect("the selected file's row");
    cx.simulate_keystrokes("shift-f10");
    draw(cx);
    let item = cx.debug_bounds(HISTORY).expect("Shift-F10 opened the menu");
    let below = item.top() - before.bottom();
    let arrive = |cx: &mut VisualTestContext, files: Vec<FileChange>| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.receive(
                    Output::Changes(files, std::time::Duration::ZERO),
                    window,
                    cx,
                )
            })
        });
        draw(cx);
    };
    let mut files = app.read_with(cx, |app, _| app.files.clone());
    for name in ["b.txt", "a.txt"] {
        let mut file = files[0].clone();
        file.old_path = Some(name.into());
        file.new_path = Some(name.into());
        files.insert(0, file);
    }
    arrive(cx, files.clone());
    assert_eq!(
        selected(cx).as_deref(),
        Some(path),
        "the selection stays on e.txt"
    );
    let row = app.read_with(cx, |app, _| app.selected_file);
    assert_eq!(row, Some(3), "two rows arrived above e.txt");
    assert!(names_e(cx), "e.txt's row keeps its node {node}");
    assert!(
        app.read_with(cx, |app, _| app.file_menu.is_some()),
        "the menu stays open on its file"
    );
    assert!(
        cx.update(|window, cx| app
            .read(cx)
            .file_menu
            .as_ref()
            .is_some_and(|menu| menu.has_focus(window, cx))),
        "and keeps focus"
    );
    let after = cx
        .debug_bounds("selected-changed-file")
        .expect("the selected file's row");
    assert!(
        after.top() >= before.bottom() + before.size.height - px(0.5),
        "e.txt's row {after:?} moved two rows down from {before:?}"
    );
    let item = cx.debug_bounds(HISTORY).expect("the menu is drawn");
    assert!(
        (item.top() - after.bottom() - below).abs() <= px(0.5),
        "the menu's item {item:?} lies {below:?} below e.txt's row {after:?}"
    );
    files.retain(|file| file.path() != path);
    arrive(cx, files);
    assert!(
        app.read_with(cx, |app, _| app.file_menu.is_none()),
        "the menu closed with its file"
    );
    assert!(focused(cx), "focus is back on the changed-file list");
}

/// History's keyboard menu on a changed file stays open while a path
/// filter answers for the commit's files landing again: with a query
/// typed, the files arriving afresh leave the filter's rows unknown
/// until its answer lands, and the menu, judging by those rows, closed
/// though its file was still listed. It closes only once its file is
/// gone.
#[gpui::test]
async fn a_changed_files_keyboard_menu_stays_while_the_filter_answers(cx: &mut TestAppContext) {
    let mut script = String::from(
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nfiles\n",
    );
    for name in ["c.txt", "e.txt", "g.txt", "i.txt"] {
        script.push_str(&format!("M 100644 inline {name}\ndata 2\n{}\n", &name[..1]));
    }
    script.push_str("\ndone\n");
    let (_fixture, app, cx) = history_window_from(cx, &script).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    hold_quiet_reads_for_test(&app, cx);
    let path = std::path::Path::new("e.txt");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.file_filter
                .update(cx, |input, cx| input.set_value("txt", window, cx));
            app.change_file_filter(window, cx);
        })
    });
    crate::path_filter::filters_land(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let index = app.files.iter().position(|file| file.path() == path);
            app.selected_file = Some(index.expect("the commit changes e.txt"));
            app.preferred_file = Some(path.to_owned());
            app.pane = Pane::Files;
            window.focus(&app.file_focus, cx);
            cx.notify();
        })
    });
    draw(cx);
    cx.simulate_keystrokes("shift-f10");
    draw(cx);
    let open = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.file_menu.is_some());
    assert!(open(cx), "Shift-F10 opened the menu");
    let mut files = app.read_with(cx, |app, _| app.files.clone());
    let arrive = |cx: &mut VisualTestContext, files: Vec<FileChange>| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.receive(
                    Output::Changes(files, std::time::Duration::ZERO),
                    window,
                    cx,
                )
            })
        });
        draw(cx);
    };
    // The same files landing again, the filter's answer for them
    // pending as the menu checks them.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.receive(
                Output::Changes(files.clone(), std::time::Duration::ZERO),
                window,
                cx,
            )
        })
    });
    assert!(
        app.read_with(cx, |app, _| app.file_paths.pending),
        "the filter answers for the files afresh"
    );
    assert!(open(cx), "the menu stays open while the filter answers");
    draw(cx);
    crate::path_filter::filters_land(&app, cx);
    assert!(open(cx), "and once it has answered");
    files.retain(|file| file.path() != path);
    arrive(cx, files);
    crate::path_filter::filters_land(&app, cx);
    assert!(!open(cx), "the menu closed with its file");
}

/// A 461 × 490 window at scale 1.25 and 1.5, sized as the Linux backend
/// reports it, paints its last device pixel column and row: its
/// background, across the root's full width and height, and the status
/// bar across its foot end on the drawable's right side and foot. At 1.5
/// the window's right side falls on half a device pixel, 691.5, and at
/// 1.25 its foot does, 612.5; the drawable rounds those up and the layout
/// rounds edges down, so laid out at the window's own size every
/// full-width quad ended a device pixel short and the last column or row
/// was never painted.
#[gpui::test]
async fn a_window_paints_its_last_device_pixel_at_every_scale(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(4, 1)).await;
    cx.update(|window, cx| appearance::ThemeChoice::Midnight.apply(Some(window), cx));
    let surface = size(px(461.), px(490.));
    for scale in [1.25f32, 1.5] {
        simulate_window_at_scale(cx, surface, scale);
        settle(&app, cx).await;
        draw(cx);
        let (drawn, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
        assert_eq!(drawn, scale, "drawn at its scale");
        let drawable = surface.to_device_pixels(scale);
        let whole = Bounds::from_corners(
            point(gpui_kit::ScaledPixels(0.), gpui_kit::ScaledPixels(0.)),
            point(drawable.width.into(), drawable.height.into()),
        );
        let background = quads
            .iter()
            .filter(|quad| quad.bounds.origin == whole.origin)
            .map(|quad| quad.bounds)
            .max_by(|a, b| {
                let far = |quad: &Bounds<gpui_kit::ScaledPixels>| {
                    quad.right().as_f32() + quad.bottom().as_f32()
                };
                far(a).total_cmp(&far(b))
            })
            .expect("a quad at the window's origin");
        assert_eq!(
            background, whole,
            "at {scale}: the window's background ends on the drawable's last column and row"
        );
        crate::theme_editor::tests::status_bar_top(cx);
    }
}

/// Shift-F10 on History's lowest whole row scrolls nothing and moves no
/// row, at display scale 1 and 1.5 and at 13 and 18 pt in a 461 × 490
/// window, sized as the Linux backend reports it
/// ([`simulate_window_at_scale`]): the row's foot lies under the list's
/// 1 px edge, which the menu's row place counts as shown
/// (`ListRow::framed`), so its reveal has nothing to do, however a
/// fractional scale rounds that edge.
#[gpui::test]
async fn a_keyboard_menu_on_the_lowest_row_moves_nothing_at_any_scale(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 1)).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    for scale in [1.0f32, 1.5] {
        for text in [13, 18] {
            let at = format!("{text} pt at {scale}x");
            simulate_window_at_scale(cx, size(px(461.), px(490.)), scale);
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            settle(&app, cx).await;
            assert_eq!(
                cx.update(|window, _| window.scale_factor()),
                scale,
                "{at}: drawn at its scale"
            );
            let status = crate::theme_editor::tests::status_bar_top(cx);
            let lowest = (0..40)
                .filter_map(|row| bounds_of(cx, format!("history-row-{row}")).map(|b| (row, b)))
                .filter(|(_, bounds)| bounds.bottom() <= status)
                .max_by(|(_, a), (_, b)| f32::from(a.bottom()).total_cmp(&f32::from(b.bottom())))
                .map(|(row, _)| row)
                .unwrap_or_else(|| panic!("{at}: a whole row above the status bar"));
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.select_commit(lowest, window, cx);
                    app.pane = Pane::History;
                    window.focus(&app.focus, cx);
                })
            });
            settle(&app, cx).await;
            let row = format!("history-row-{lowest}");
            let before = bounds_of(cx, row.clone()).expect("the lowest row");
            let offset = app.read_with(cx, |app, _| {
                app.history_scroll.0.borrow().base_handle.offset()
            });
            cx.simulate_keystrokes("shift-f10");
            draw(cx);
            assert!(
                app.read_with(cx, |app, _| app.commit_menu.is_some()),
                "{at}: Shift-F10 opened the menu"
            );
            let after = bounds_of(cx, row).expect("the lowest row");
            let moved = app.read_with(cx, |app, _| {
                app.history_scroll.0.borrow().base_handle.offset()
            });
            assert_eq!(offset, moved, "{at}: Shift-F10 scrolled the list");
            assert_eq!(before, after, "{at}: the row moved");
            cx.simulate_keystrokes("escape");
            draw(cx);
        }
    }
    cx.update(|window, cx| {
        window.set_scale_factor(1.0);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
}

/// Shift-F10 on History's lowest whole row, where the room down to the
/// status bar holds too few of the commit's menu's rows, opens the menu
/// wholly above the row, with the gap every menu keeps from what it
/// opened from (`appearance::popup_gap`, 4 px at 13 pt, scaled with the
/// text) between the row's top and the menu's drawn edge, the ring
/// outside its fill, and nothing it draws, its shadow included, below
/// the row's top. A keyboard's menu above its row drew its edge on the
/// row's top.
#[gpui::test]
async fn a_keyboard_menu_above_its_row_keeps_the_menu_gap(cx: &mut TestAppContext) {
    const REVERT: &str = "menu-item: Revert this commit… · MenuItem";
    let edge = gpui_kit::component::POPOVER_EDGE_WIDTH;
    let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 1)).await;
    cx.update(|window, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
    });
    for text in [13, 18] {
        let at = format!("{text} pt in 461 × 490");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        settle(&app, cx).await;
        let status = crate::theme_editor::tests::status_bar_top(cx);
        let lowest = (0..40)
            .filter_map(|index| {
                cx.debug_bounds(format!("history-row-{index}").leak())
                    .map(|row| (index, row))
            })
            .filter(|(_, row)| row.bottom() <= status)
            .max_by(|(_, a), (_, b)| f32::from(a.bottom()).total_cmp(&f32::from(b.bottom())))
            .map(|(index, _)| index)
            .unwrap_or_else(|| panic!("{at}: a whole History row"));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.select_commit(lowest, window, cx);
                app.pane = Pane::History;
                window.focus(&app.focus, cx);
            })
        });
        settle(&app, cx).await;
        let row = cx
            .debug_bounds(format!("history-row-{lowest}").leak())
            .unwrap_or_else(|| panic!("{at}: the selected row"));
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        let item = cx
            .debug_bounds(REVERT)
            .unwrap_or_else(|| panic!("{at}: Shift-F10 opened the commit's menu"));
        let surface = menu_surface(cx, item);
        let drawn = surface.dilate(edge);
        assert!(
            drawn.bottom() <= row.top(),
            "{at}: the menu {drawn:?} lies wholly above the row {row:?}"
        );
        let gap = row.top() - drawn.bottom();
        let expected = appearance::popup_gap();
        assert!(
            (gap - expected).abs() <= px(0.5),
            "{at}: the menu {drawn:?} draws its edge {gap:?} above the row {row:?}, not {expected:?}"
        );
        let mask = cx.update(|window, cx| {
            let fill = Background::from(gpui_kit::component::Theme::global(cx).popover);
            let scale = window.scale_factor();
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == fill)
                .filter(|quad| {
                    let bounds = quad.bounds;
                    Bounds::from_corners(
                        point(
                            px(bounds.left().as_f32() / scale),
                            px(bounds.top().as_f32() / scale),
                        ),
                        point(
                            px(bounds.right().as_f32() / scale),
                            px(bounds.bottom().as_f32() / scale),
                        ),
                    )
                    .contains(&item.center())
                })
                .max_by_key(|quad| quad.order)
                .map(|quad| px(quad.content_mask.bounds.bottom().as_f32() / scale))
                .expect("the menu's surface")
        });
        assert!(
            mask <= row.top() + px(0.01),
            "{at}: the menu draws down to {mask:?}, below the row's top {:?}",
            row.top()
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Shift-F10 on a commit opens its menu ending at the commit list's
/// trailing inset, the visible list's inner right edge less the inset
/// its rows start at, at 13 pt in 1000 × 680 and at 18 pt in 461 × 490.
/// Started at the row's leading inset, it lay over the graph's lanes,
/// and in Daylight and at 18 pt the next row's ellipsis showed past it.
#[gpui::test]
async fn keyboard_commit_menu_ends_at_the_lists_trailing_inset(cx: &mut TestAppContext) {
    const REVERT: &str = "menu-item: Revert this commit… · MenuItem";
    let (_fixture, app, cx) = history_window_from(cx, &history_script(6, 1)).await;
    cx.update(|window, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
    });
    for (text, width, height) in [(13, 1000., 680.), (18, 461., 490.)] {
        let at = format!("{text} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.select_commit(1, window, cx);
                app.pane = Pane::History;
                window.focus(&app.focus, cx);
            })
        });
        settle(&app, cx).await;
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        let item = cx
            .debug_bounds(REVERT)
            .unwrap_or_else(|| panic!("{at}: the commit's menu"));
        let surface = menu_surface(cx, item);
        // The list's 1 px edge, drawn over the part of the list the
        // viewport shows, and the inset its rows start at.
        let edge = cx
            .debug_bounds("history-list-edge")
            .unwrap_or_else(|| panic!("{at}: the list's edge"));
        let (inset, device) = cx.update(|window, _| {
            (
                appearance::ui_size(appearance::PANE_INSET),
                px(1. / window.scale_factor()),
            )
        });
        let end = edge.right() - px(1.) - inset;
        assert!(
            (surface.right() - end).abs() <= device,
            "{at}: the menu {surface:?} ends at the list's trailing inset, {end:?}"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The 1 px band outside a menu's fill where the kit draws its edge, a
/// ring in the popup's shadow (`popover_shadow`), which the test scene
/// does not report as a quad.
const MENU_RING: Pixels = px(1.);

/// At 13 and 18 pt in a 461 × 490 window, Shift-F10 on any of History's
/// rows opens the commit's menu with its edge, the ring outside its fill,
/// at least 8 px above the status bar. Below its row where it fits there,
/// and otherwise wholly above it, its edge clear of the row, rather than
/// slid up just far enough: a raised menu once covered its own row, and
/// the edge of a menu kept 8 px above the bar by its fill alone ended
/// 7 px above it, 6.5 px on the lowest row at 13 pt. A press on the bar
/// below the menu still closes it and returns focus to the list, as one
/// anywhere outside it does.
#[gpui::test]
async fn keyboard_commit_menu_stays_above_the_status_bar(cx: &mut TestAppContext) {
    const REVERT: &str = "menu-item: Revert this commit… · MenuItem";
    const COMMITS: usize = 12;
    let (_fixture, app, cx) = history_window_from(cx, &history_script(COMMITS, 1)).await;
    cx.update(|window, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
        appearance::ThemeChoice::Midnight.apply(Some(window), cx);
    });
    let focused =
        |cx: &mut VisualTestContext| cx.update(|window, cx| app.read(cx).focus.is_focused(window));
    let open = |index: usize, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.select_commit(index, window, cx);
                app.pane = Pane::History;
                window.focus(&app.focus, cx);
            })
        });
    };
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        let status = crate::theme_editor::tests::status_bar_top(cx);
        // Each whole row of the list, selected in place as a click
        // selects it, from the top down to the list's foot.
        let mut lowest = None;
        for index in 0..COMMITS {
            let at = format!("{text} pt, row {index}");
            open(index, cx);
            settle(&app, cx).await;
            let list = app.read_with(cx, |app, _| {
                app.history_scroll.0.borrow().base_handle.bounds()
            });
            let Some(row) = cx
                .debug_bounds(format!("history-row-{index}").leak())
                .filter(|row| row.bottom() <= list.bottom())
            else {
                break;
            };
            cx.simulate_keystrokes("shift-f10");
            draw(cx);
            let item = cx
                .debug_bounds(REVERT)
                .unwrap_or_else(|| panic!("{at} {row:?}: the commit's menu"));
            let surface = menu_surface(cx, item);
            assert!(
                surface.bottom() + MENU_RING <= status - px(8.) + px(0.01)
                    && surface.top() - MENU_RING >= px(0.),
                "{at} {row:?}: the menu {surface:?} ends with its edge 8 px above \
                 the status bar at {status:?}"
            );
            let raised = surface.top() < row.bottom() - px(0.01);
            assert!(
                !raised || surface.bottom() + MENU_RING <= row.top() + px(0.01),
                "{at}: the raised menu {surface:?} lies wholly above its row {row:?}"
            );
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(cx.debug_bounds(REVERT).is_none(), "{at}: Escape closed it");
            lowest = Some((index, row, raised, surface.size.height));
        }
        let (lowest, row, raised, height) = lowest.expect("the list's whole rows");
        assert!(
            lowest >= 1,
            "{text} pt: the rows down to a low one, {lowest}"
        );
        assert!(
            raised,
            "{text} pt: the lowest row's menu, with no room below {row:?}, moved above it"
        );
        // A press on the bar, below the lowest row's menu, closes it.
        open(lowest, cx);
        settle(&app, cx).await;
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        let item = cx.debug_bounds(REVERT).expect("the lowest row's menu");
        let surface = menu_surface(cx, item);
        cx.simulate_click(
            point(surface.center().x, status + px(4.)),
            Modifiers::default(),
        );
        draw(cx);
        assert!(
            cx.debug_bounds(REVERT).is_none(),
            "{text} pt: a press on the bar closed the menu"
        );
        assert!(
            focused(cx),
            "{text} pt: the press returned focus to the list"
        );

        // A window that leaves the lowest row's menu room below it down
        // to half a pixel short of its edge's 8 px above the bar: its
        // fill would fit there and its edge would not, so it goes above.
        let short = row.bottom() + height + MENU_RING + px(8.) - px(0.5);
        cx.simulate_resize(size(px(461.), px(490.) + (short - status)));
        draw(cx);
        let status = crate::theme_editor::tests::status_bar_top(cx);
        open(lowest, cx);
        settle(&app, cx).await;
        let row = cx
            .debug_bounds(format!("history-row-{lowest}").leak())
            .expect("the lowest row");
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        let item = cx.debug_bounds(REVERT).expect("the lowest row's menu");
        let surface = menu_surface(cx, item);
        let at = format!("{text} pt with the bar at {status:?}, row {lowest} {row:?}");
        assert!(
            surface.bottom() + MENU_RING <= row.top() + px(0.01),
            "{at}: the menu {surface:?} lies wholly above its row"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Shift-F10 and the Menu key open the navigator's cursor row's menu,
/// the one a right-click opens, below the row: a branch's name and
/// Branch actions…. Escape closes it and returns focus to the tree.
/// Shift-F10 used to skip the menu for the branch's dialog, and the
/// Menu key did nothing.
#[gpui::test]
async fn navigator_row_menu_opens_from_the_keyboard(cx: &mut TestAppContext) {
    const ACTIONS: &str = "menu-item: Branch actions… · MenuItem";
    let (_fixture, app, cx) = history_window(cx).await;
    cx.update(|_, cx| {
        shortcuts::bind_keys(cx);
        native_accessibility::bind_keys(cx);
    });
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.read(cx).nav_focus.is_focused(window))
    };
    let branch = app.read_with(cx, |app, _| {
        app.nav_rows
            .iter()
            .position(|row| matches!(row, NavRow::Branch(..)))
            .expect("a branch row")
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.nav_cursor = Some(branch);
            window.focus(&app.nav_focus, cx);
            cx.notify();
        })
    });
    draw(cx);
    let row = cx
        .debug_bounds(format!("nav-row-{branch}").leak())
        .expect("the cursor row");
    for key in ["shift-f10", MENU_KEY] {
        assert!(cx.debug_bounds(ACTIONS).is_none(), "{key}: no menu yet");
        cx.simulate_keystrokes(key);
        draw(cx);
        let item = cx
            .debug_bounds(ACTIONS)
            .unwrap_or_else(|| panic!("{key} opened the row's menu"));
        assert!(
            cx.debug_bounds("menu-item: main · Label").is_some(),
            "{key}: the menu names its branch"
        );
        assert!(
            item.top() >= row.bottom() && item.left() >= row.left(),
            "{key}: the menu's item {item:?} below the row {row:?}"
        );
        assert!(!focused(cx), "{key}: the menu takes the keys");
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{key}: the menu, not the branch's dialog"
        );
        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(
            cx.debug_bounds(ACTIONS).is_none(),
            "{key}: Escape closed it"
        );
        assert!(focused(cx), "{key}: Escape returned focus to the tree");
    }
}

/// With two staged files in a 461 px wide window, the composer's heading
/// is drawn whole or not at all, above the commit action, in a body that
/// ends above the status bar: whole where the inspector keeps it beside
/// the list's floor and the composer's rows with a one-line description,
/// in a 640 px tall window at the default size and a 980 px one at 18 pt,
/// and in a 490 px tall one, where they do not fit even without it, it
/// leaves before the list and the composer scroll together, and the
/// title's label leads the composer. At the default size the heading
/// once stayed there and scrolled with the composer.
#[gpui::test]
async fn composer_heading_stays_whole_in_a_short_window(cx: &mut TestAppContext) {
    // The import leaves the index empty: both files are staged deletions.
    let (_fixture, app, cx) = history_window_from(cx, &files_script(1, 1)).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        2
    );
    // Each size, whether the heading shows, and whether the list and the
    // composer scroll together.
    for (text, height, shown, scrolls) in [
        (13, 490., false, true),
        (18, 490., false, true),
        (13, 640., true, false),
        (18, 980., true, false),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(height)));
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in 461 × {height}");
        let (status, line) = cx.update(|window, _| {
            let text = window.text_style();
            (
                window.pixel_snap(appearance::ui_size(26.)),
                window.pixel_snap(
                    text.line_height
                        .to_pixels(appearance::ui_text(13.).into(), window.rem_size()),
                ),
            )
        });
        let composer = cx.debug_bounds("commit-composer").unwrap();
        let label = cx.debug_bounds("commit-title-label").unwrap();
        let commit = cx.debug_bounds("commit-staged").unwrap();
        let body = cx.debug_bounds("working-body").unwrap();
        assert!(
            body.bottom() <= px(height) - status + px(0.01)
                && commit.bottom() <= composer.bottom()
                && label.top() >= composer.top(),
            "{at}: {composer:?}, {label:?}, {commit:?} in {body:?}"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            scrolls,
            "{at}: the body scrolls"
        );
        assert!(
            scrolls || commit.bottom() <= px(height) - status,
            "{at}: {commit:?} above the status bar"
        );
        let heading = cx.debug_bounds("commit-composer-heading");
        if shown {
            let heading = heading.unwrap_or_else(|| panic!("{at}: the heading"));
            assert!(
                heading.size.height >= line
                    && heading.top() >= composer.top()
                    && heading.bottom() <= label.top()
                    && heading.right() <= px(461.),
                "{at}: heading {heading:?} in {composer:?}"
            );
        } else {
            assert!(heading.is_none(), "{at}: heading {heading:?}");
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// With a Git identity, as the native review's fixture has, a short
/// composer keeps its scaled 4 px between the title's label and field
/// and between its last row (the description's hint) and the commit
/// action, in a 461 × 490 window at the default size and at 18 pt and in
/// a 640 × 680 one at both: the height its share leaves over once
/// gathered between the field and the action (10 px at the default size
/// and 16.5 px at 18 pt in 640 × 680). Below the action is only the
/// composer's padding, and the composer ends at the body's foot above
/// the status bar, or, where the list and the composer scroll together,
/// directly below the list's floor in a body that ends there; the rest,
/// less than a row, lies between the list's last whole row and the
/// composer, where it once lay below the action.
#[gpui::test]
async fn short_composer_keeps_its_rhythm_down_to_the_commit_action(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["config", "user.name", "Ada"]);
    fixture_git(&root, &["config", "user.email", "ada@example.com"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    // Each size, and whether the list and the composer scroll together.
    for (text, width, height, scrolls) in [
        (13, 461., 490., true),
        (18, 461., 490., true),
        (13, 640., 680., false),
        (18, 640., 680., true),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        assert_eq!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            scrolls,
            "{at}: the body scrolls"
        );
        let (gap, padding, row, status) = cx.update(|window, cx| {
            (
                window.pixel_snap(appearance::ui_size(4.)),
                window.pixel_snap(window.rem_size() * 0.5),
                window.pixel_snap(px(app.read(cx).settings.density.file_row_height())),
                window.pixel_snap(appearance::ui_size(26.)),
            )
        });
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector}"))
        };
        let composer = bounds(cx, "commit-composer");
        let label = bounds(cx, "commit-title-label");
        let title = bounds(cx, "commit-title");
        let commit = bounds(cx, "commit-staged");
        let last = bounds(cx, "commit-description-hint");
        let slack = px(0.5);
        assert!(
            (title.top() - label.bottom() - gap).abs() <= slack,
            "{at}: {label:?} then {title:?}, {gap:?} apart"
        );
        assert!(
            (commit.top() - last.bottom() - gap).abs() <= slack,
            "{at}: {last:?} then {commit:?}, {gap:?} apart"
        );
        assert!(
            (composer.bottom() - commit.bottom() - padding).abs() <= slack,
            "{at}: {commit:?} then the composer's end {composer:?}"
        );
        // The list, whole rows, ends at the composer or less than a row
        // above it, and the composer ends at the body's foot: the rest
        // once lay below the commit action, a band of the inspector's
        // background above the status bar (6 px at the default size and
        // 3.5 px at 18 pt in 461 × 490, 11 and 14 px in 640 × 680).
        let list = bounds(cx, "working-pane");
        let body = bounds(cx, "working-body");
        assert!(
            list.bottom() <= composer.top() + slack && composer.top() - list.bottom() < row,
            "{at}: the list {list:?} above {composer:?}"
        );
        assert!(
            (scrolls || (body.bottom() - composer.bottom()).abs() <= slack)
                && (px(height) - status - body.bottom()).abs() <= slack,
            "{at}: {composer:?} ends at the body's foot {body:?}, above the status bar"
        );
        assert!(
            scrolls || commit.bottom() <= px(height) - status,
            "{at}: {commit:?} above the status bar"
        );
        assert!(
            !scrolls || (composer.top() - list.bottom()).abs() <= slack,
            "{at}: scrolling, {composer:?} follows the list's floor {list:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// With a Git identity, a taller composer keeps its fields' 0.5 rem
/// rhythm down to the commit action, as a short one keeps its scaled
/// 4 px: the title's label and field, the Description section's label,
/// field and hint, and the action, each a gap apart, with the composer's
/// padding below the action and the composer ending at the body's foot.
/// The height its share leaves over goes to the description's field,
/// which grows past its preference to take it, so nothing gathers above
/// the action: at the default size in a 1480 × 980 window the hint and
/// the action stood 32 px apart, where the rhythm gives 6.5 px, the
/// composer's floor and its padding between
/// them. The hint wraps inside the column, as the rows are predicted: at
/// 18 pt in a 461 × 1400 window it ran on one line past the column, and
/// the three lines predicted for it lay empty above the action. In
/// 1480 × 980 and 1000 × 900 windows at the default size, and in
/// 1480 × 1300 and 461 × 1400 ones at 18 pt (at 18 pt a 1480 × 980
/// window's composer is the short one).
#[gpui::test]
async fn tall_composer_keeps_its_rhythm_down_to_the_commit_action(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["config", "user.name", "Ada"]);
    fixture_git(&root, &["config", "user.email", "ada@example.com"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    for (text, width, height) in [
        (13, 1480., 980.),
        (13, 1000., 900.),
        (18, 1480., 1300.),
        (18, 461., 1400.),
    ] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let (gap, padding, status) = cx.update(|window, _| {
            let rem = window.rem_size();
            (
                window.pixel_snap(rem * 0.5),
                window.pixel_snap(rem * 0.75),
                window.pixel_snap(appearance::ui_size(26.)),
            )
        });
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{at}: {selector}"))
        };
        let composer = bounds(cx, "commit-composer");
        let fields = bounds(cx, "commit-composer-fields");
        let commit = bounds(cx, "commit-staged");
        let rows = [
            "commit-title-label",
            "commit-title",
            "commit-description-label",
            "commit-description",
            "commit-description-hint",
        ]
        .map(|selector| bounds(cx, selector));
        let slack = px(0.5);
        for pair in rows.windows(2) {
            assert!(
                (pair[1].top() - pair[0].bottom() - gap).abs() <= slack,
                "{at}: {:?} then {:?}, {gap:?} apart",
                pair[0],
                pair[1]
            );
        }
        let hint = rows[4];
        assert!(
            (commit.top() - hint.bottom() - gap).abs() <= slack
                && hint.bottom() <= fields.bottom() + slack,
            "{at}: the hint {hint:?} then {commit:?}, {gap:?} apart, in {fields:?}"
        );
        assert!(
            (composer.bottom() - commit.bottom() - padding).abs() <= slack,
            "{at}: {commit:?} then the composer's end {composer:?}"
        );
        // The composer ends at the body's foot, above the status bar.
        let body = bounds(cx, "working-body");
        assert!(
            (body.bottom() - composer.bottom()).abs() <= slack
                && (px(height) - status - body.bottom()).abs() <= slack,
            "{at}: {composer:?} ends at the body's foot {body:?}, above the status bar"
        );
        // The hint wraps inside the column, as the composer's rows are
        // predicted: at 18 pt in a 461 px window it ran on one 308 px
        // line past the 129.5 px column.
        let (line, whole) = cx.update(|window, cx| {
            let size = appearance::ui_text(10.);
            let hint = if app.read(cx).working_paths.staged_count == 0 {
                "Stage files to include in your commit"
            } else {
                "Only staged changes will be committed"
            };
            (
                window
                    .text_style()
                    .line_height
                    .to_pixels(size.into(), window.rem_size()),
                shaped_width(hint, size, window.text_style().font_weight, window),
            )
        });
        let lines = (whole / hint.size.width).ceil();
        assert!(
            hint.size.height + slack >= line * lines,
            "{at}: the hint {hint:?}, {whole:?} on one line, in {lines} lines of {line:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The composer's conflict note, "Resolve conflicted files before
/// committing.", wraps inside the composer's fields as their rows are
/// predicted, as the description's hint has since e3fc123: its text,
/// unable to shrink below its one line, ran past the column at 18 pt in
/// a 461 px window. At the default size in 1480 × 980 and 461 × 1400
/// windows, and at 18 pt in a 461 × 1400 one.
#[gpui::test]
async fn composer_conflict_note_wraps_inside_its_column(cx: &mut TestAppContext) {
    const NOTE: &str = "Resolve conflicted files before committing.";
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    for (text, width, height) in [(13, 1480., 980.), (13, 461., 1400.), (18, 461., 1400.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                app.working_paths.conflicted = true;
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
        let at = format!("{text} pt in {width} × {height}");
        let fields = cx
            .debug_bounds("commit-composer-fields")
            .unwrap_or_else(|| panic!("{at}: the composer's fields"));
        let note = cx
            .debug_bounds("commit-conflict-note")
            .unwrap_or_else(|| panic!("{at}: the conflict note"));
        let slack = px(0.5);
        assert!(
            note.left() >= fields.left() - slack && note.right() <= fields.right() + slack,
            "{at}: the note {note:?} lies across the fields {fields:?}"
        );
        let (line, whole) = cx.update(|window, _| {
            let size = appearance::ui_text(11.);
            (
                window
                    .text_style()
                    .line_height
                    .to_pixels(size.into(), window.rem_size()),
                shaped_width(NOTE, size, window.text_style().font_weight, window),
            )
        });
        let lines = (whole / note.size.width).ceil();
        assert!(
            note.size.height + slack >= line * lines,
            "{at}: the note {note:?}, {whole:?} on one line, in {lines} lines of {line:?}"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The composer's Description section (its label, field and hint) is
/// always drawn whole, above the commit action, with and without a Git
/// identity (whose absence adds the "Set your commit identity" guidance
/// below it), at the default size and at 18 pt, in 461 × 490, 640 × 680,
/// 461 × 980, 461 × 1400 and 1480 × 980 windows: inside the composer's
/// fields and the window where the body holds the list and the
/// composer, and otherwise inside the composer as the two scroll
/// together, where Tab from the title reaches the description. Its
/// label keeps one line and drops "· optional" where the two do not
/// share it, as in a 461 × 1400 window at 18 pt. In a 461 × 490 window
/// the section once left, its field out of the Tab order.
#[gpui::test]
async fn composer_description_is_whole_and_revealed_on_focus(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| crate::appearance::ThemeChoice::Midnight.apply(None, cx));
    const SECTION: [&str; 3] = [
        "commit-description-label",
        "commit-description",
        "commit-description-hint",
    ];
    // Each size, and whether the list and the composer scroll together
    // there, with and without an identity.
    let sizes = [
        (13, 461., 490., true),
        (18, 461., 490., true),
        (13, 640., 680., false),
        (18, 640., 680., true),
        (18, 461., 980., false),
        (18, 461., 1400., false),
        (13, 1480., 980., false),
        (18, 1480., 980., false),
    ];
    for identity in [false, true] {
        // The repository's own identity, which the app reads back. The app
        // reads global configuration too, so without one the repository
        // sets empty values, which win over a developer's own identity.
        let (name, email) = if identity {
            ("Ada", "ada@example.com")
        } else {
            ("", "")
        };
        let root = fixture.path().join("narrow");
        fixture_git(&root, &["config", "user.name", name]);
        fixture_git(&root, &["config", "user.email", email]);
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        settle(&app, cx).await;
        assert_eq!(
            app.read_with(cx, |app, _| app
                .profile
                .as_ref()
                .map(|p| (p.name.clone(), p.email.clone()))),
            Some((name.to_owned(), email.to_owned())),
            "the fixture's identity"
        );
        for (text, width, height, scrolls) in sizes {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{text} pt at {width} × {height}, identity {identity}");
            // A new size and text size can take a few measured passes:
            // read the layout once it holds still.
            let geometry = |cx: &mut VisualTestContext| {
                ["commit-composer", "commit-composer-fields", SECTION[1]]
                    .map(|selector| cx.debug_bounds(selector))
            };
            for _ in 0..4 {
                let before = geometry(cx);
                draw(cx);
                if geometry(cx) == before {
                    break;
                }
            }
            let composer = cx.debug_bounds("commit-composer").unwrap();
            let fields = cx.debug_bounds("commit-composer-fields").unwrap();
            let commit = cx.debug_bounds("commit-staged").unwrap();
            let body = cx.debug_bounds("working-body").unwrap();
            let slack = px(0.5);
            // The composer scrolls with the list where the body cannot
            // hold both; otherwise it ends inside the window.
            assert_eq!(
                app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
                scrolls,
                "{at}: the body scrolls"
            );
            assert!(
                (scrolls || composer.bottom() <= body.bottom() + slack)
                    && commit.bottom() <= composer.bottom(),
                "{at}: {commit:?} in {composer:?}, the body {body:?}"
            );
            // The whole section, always.
            let section = SECTION.map(|selector| cx.debug_bounds(selector));
            assert!(section.iter().all(Option::is_some), "{at}: {section:?}");
            // Every text and field inside the composer's fields is whole
            // in their box, which ends above the commit action.
            for selector in ["commit-title-label", "commit-title"]
                .into_iter()
                .chain(SECTION)
            {
                let Some(part) = cx.debug_bounds(selector) else {
                    continue;
                };
                assert!(
                    part.top() + slack >= fields.top()
                        && part.bottom() <= fields.bottom() + slack
                        && part.bottom() <= commit.top(),
                    "{at}: {selector} {part:?} outside {fields:?}, above {commit:?}"
                );
                assert!(
                    part.left() >= composer.left() && part.right() <= composer.right() + slack,
                    "{at}: {selector} {part:?} beside {composer:?}"
                );
            }
            // The label keeps one line.
            if let Some(label) = section[0] {
                let line = cx.update(|window, _| {
                    window.pixel_snap(
                        window
                            .text_style()
                            .line_height
                            .to_pixels(appearance::ui_text(11.).into(), window.rem_size()),
                    )
                });
                assert!(
                    label.size.height <= line + slack,
                    "{at}: the label {label:?} keeps one line of {line:?}"
                );
                // "Description" and, where it fits, "· optional", each
                // drawn whole inside the label's line.
                let parts = [
                    ("commit-description-name", "Description", FontWeight::MEDIUM),
                    (
                        "commit-description-optional",
                        "· optional",
                        FontWeight::NORMAL,
                    ),
                ];
                for (selector, text, weight) in parts {
                    let Some(part) = cx.debug_bounds(selector) else {
                        assert!(width < 1000., "{at}: {selector}");
                        continue;
                    };
                    let whole = cx.update(|window, _| {
                        shaped_width(text, appearance::ui_text(11.), weight, window)
                    });
                    assert!(
                        part.size.width + slack >= whole
                            && part.right() <= label.right() + slack
                            && part.size.height <= line + slack,
                        "{at}: {text:?} ({whole:?}) in {part:?}, the label {label:?}"
                    );
                }
            }
        }
    }

    // Tab from the title in the short window reaches the description.
    let (title, description) = app.read_with(cx, |app, cx| {
        (
            app.commit_title.read(cx).focus_handle(cx),
            app.commit_message.read(cx).focus_handle(cx),
        )
    });
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        cx.update(|window, cx| window.focus(&title, cx));
        draw(cx);
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert!(
            cx.update(|window, _| description.is_focused(window)),
            "{text} pt: Tab from the title reaches the description"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where the Working inspector's body cannot hold the file list's floor
/// and the composer with its Description section, as at 18 pt in a
/// 461 × 490 window, the list and the composer scroll together as one
/// area, and Tab from the commit title reaches the description, then,
/// with a file staged, Commit, each revealed whole inside the body: the
/// title's label and field, the Description section's label, field and
/// hint, and Commit, a gap clear of the body's edges; Shift+Tab walks
/// back the same way. With nothing staged Commit is disabled and out of
/// the Tab order, and the hint revealed with the description says why.
/// It once dropped the description from the Tab order there and drew
/// Commit below the window, so Tab went from the title to Main Menu
/// (QA-106). At 13 pt in a 1480 × 973 window nothing scrolls.
#[gpui::test]
async fn a_short_working_body_scrolls_and_reveals_each_composer_stop(cx: &mut TestAppContext) {
    const TITLE: [&str; 2] = ["commit-title-label", "commit-title"];
    const DESCRIPTION: [&str; 3] = [
        "commit-description-label",
        "commit-description",
        "commit-description-hint",
    ];
    let (fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let root = fixture.path().join("narrow");
    let (title, description) = app.read_with(cx, |app, cx| {
        (
            app.commit_title.read(cx).focus_handle(cx),
            app.commit_message.read(cx).focus_handle(cx),
        )
    });
    // Each part of a stop lies whole inside the body's view, at least
    // `margin` clear of its edges: the reveal's gap around a field and
    // its label, the focus ring's room around Commit. Allowed half a
    // pixel, a reveal that left Commit's ring cut at the body's edge
    // passed.
    let assert_whole =
        |cx: &mut VisualTestContext, parts: &[&'static str], margin: Pixels, at: &str| {
            let body = cx.debug_bounds("working-body").expect("the body");
            let slack = px(0.01);
            for selector in parts {
                let part = cx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector} drawn"));
                assert!(
                    part.top() + slack >= body.top() + margin
                        && part.bottom() <= body.bottom() - margin + slack,
                    "{at}: {selector} {part:?} {margin:?} inside the body {body:?}"
                );
            }
        };
    // Each count is read by the status the test asks for; no quiet read
    // replaces it.
    hold_quiet_reads_for_test(&app, cx);
    // With a title, Commit waits only for a staged file.
    cx.update(|window, cx| window.focus(&title, cx));
    cx.simulate_input("Title line");
    draw(cx);
    for staged in [true, false] {
        fixture_git(&root, &["reset", "--quiet"]);
        if staged {
            fixture_git(&root, &["add", "alpha.txt"]);
        }
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        settle(&app, cx).await;
        crate::path_filter::filters_land(&app, cx);
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        draw(cx);
        let at = format!("18 pt in 461 × 490, staged {staged}");
        assert_eq!(
            app.read_with(cx, |app, _| app.working_paths.staged_count),
            usize::from(staged),
            "{at}"
        );
        let max = app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y);
        assert!(max > px(0.), "{at}: the body scrolls");
        let (gap, ring) = cx.update(|window, cx| {
            (
                window.pixel_snap(appearance::ui_size(4.)),
                appearance::button_ring_room(cx),
            )
        });
        // From the title, by the keyboard.
        cx.update(|window, cx| window.focus(&title, cx));
        draw(cx);
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert!(
            cx.update(|window, _| description.is_focused(window)),
            "{at}: Tab from the title reaches the description"
        );
        assert_whole(cx, &DESCRIPTION, gap, &format!("{at}, the description"));
        let commit = app.read_with(cx, |app, cx| app.working_body.focus("commit-staged", cx));
        if staged {
            cx.simulate_keystrokes("tab");
            draw(cx);
            assert!(
                cx.update(|window, _| commit.is_focused(window)),
                "{at}: Tab from the description reaches Commit"
            );
            assert_whole(cx, &["commit-staged"], ring, &format!("{at}, Commit"));
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
            assert!(
                cx.update(|window, _| description.is_focused(window)),
                "{at}: Shift+Tab from Commit returns to the description"
            );
            assert_whole(
                cx,
                &DESCRIPTION,
                gap,
                &format!("{at}, back on the description"),
            );
        } else {
            cx.simulate_keystrokes("tab");
            draw(cx);
            assert!(
                !cx.update(|window, _| commit.is_focused(window)),
                "{at}: Commit disabled is no stop"
            );
            cx.simulate_keystrokes("shift-tab");
            draw(cx);
        }
        cx.simulate_keystrokes("shift-tab");
        draw(cx);
        assert!(
            cx.update(|window, _| title.is_focused(window)),
            "{at}: Shift+Tab from the description returns to the title"
        );
        assert_whole(cx, &TITLE, gap, &format!("{at}, back on the title"));
    }
    // The guard: at 13 pt in 1480 × 973 nothing scrolls; an empty unfocused
    // Description stays compact so Working files keeps room, and focusing the
    // Description expands it cleanly.
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    draw(cx);
    let compact_desc = cx
        .debug_bounds("commit-description")
        .expect("commit-description laid out");
    let compact_working = cx
        .debug_bounds("working-pane")
        .expect("working-pane laid out");
    assert!(
        compact_desc.size.height < px(110.),
        "empty unfocused commit-description stays compact: {compact_desc:?}"
    );
    assert!(
        compact_working.size.height > px(275.),
        "compact empty description returns space to working-pane: {compact_working:?}"
    );
    cx.simulate_click(compact_desc.center(), Modifiers::none());
    draw(cx);
    draw(cx);
    let expanded_desc = cx
        .debug_bounds("commit-description")
        .expect("focused commit-description laid out");
    assert!(
        expanded_desc.size.height > compact_desc.size.height + px(20.),
        "focusing commit-description expands it: compact={compact_desc:?}, expanded={expanded_desc:?}"
    );
}

/// Where the list and the composer scroll together, at 18 pt in a
/// 461 × 490 window, a watcher's refresh that changes the list's rows in number
/// returns the scrolled body to its top, showing the list and its
/// selected file, only while focus is in the list. With focus on the
/// commit title, in the filter or on nothing, the body keeps its offset:
/// a redraw without a focus change scrolls nothing, where a watcher's
/// refresh once moved Commit from under a pointer that had scrolled to it.
#[gpui::test]
async fn a_short_working_body_returns_to_its_top_only_while_the_list_holds_focus(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let root = fixture.path().join("narrow");
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    draw(cx);
    let max = app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y);
    assert!(max > px(0.), "the body scrolls");
    let (list, title, filter) = app.read_with(cx, |app, cx| {
        (
            app.file_focus.clone(),
            app.commit_title.read(cx).focus_handle(cx),
            app.working_filter.read(cx).focus_handle(cx),
        )
    });
    let untracked = root.join("zeta.txt");
    for (focus, at_top) in [
        (Some(list), true),
        (Some(title), false),
        (Some(filter), false),
        (None, false),
    ] {
        let at = match focus {
            Some(_) if at_top => "focus in the list",
            Some(_) => "focus outside the list",
            None => "no focus",
        };
        cx.update(|window, cx| match &focus {
            Some(focus) => window.focus(focus, cx),
            None => window.blur(cx),
        });
        draw(cx);
        if at_top {
            // The list's first file selected.
            let first = app.read_with(cx, |app, _| {
                app.working_rows.iter().find_map(|row| match row {
                    workspace::WorkingRow::File(index, area) => Some((*index, *area)),
                    _ => None,
                })
            });
            let (index, area) = first.expect("a file row");
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.select_working(index, area, window, cx))
            });
            settle(&app, cx).await;
            assert!(app.read_with(cx, |app, _| app.working_selected.is_some()));
        }
        // Scrolled to the body's foot, where Commit is.
        app.read_with(cx, |app, _| {
            app.working_body.scroll().set_offset(point(px(0.), -max))
        });
        draw(cx);
        let rows = app.read_with(cx, |app, _| app.working_rows.len());
        // A file comes or goes in Unstaged: the rows change in number,
        // the list's floor, the Staged heading and its first file, does
        // not.
        if untracked.exists() {
            std::fs::remove_file(&untracked).unwrap();
        } else {
            std::fs::write(&untracked, "zeta\n").unwrap();
        }
        watcher_reload(&app, cx);
        assert_ne!(
            app.read_with(cx, |app, _| app.working_rows.len()),
            rows,
            "{at}: the rows change in number"
        );
        let offset = app.read_with(cx, |app, _| app.working_body.scroll().offset().y);
        let expected = if at_top { px(0.) } else { -max };
        assert!(
            (offset - expected).abs() < px(0.01),
            "{at}: the body at {offset:?}, expected {expected:?}"
        );
        if at_top {
            // The list and its selected file, whole in the body's view.
            let body = cx.debug_bounds("working-body").expect("the body");
            let pane = cx.debug_bounds("working-pane").expect("the list");
            assert!(
                pane.top() >= body.top() - px(0.01) && pane.bottom() <= body.bottom(),
                "{at}: the list {pane:?} in the body {body:?}"
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A composer stop holding focus stays whole as the content around it
/// moves, where the list and the composer scroll together at 18 pt in a
/// 461 × 490 window. With nothing staged, the list's floor is three rows
/// (Staged, Unstaged and the first file); the commit title, revealed by
/// Shift+Tab at the body's top, stays whole, a gap inside the body, in
/// every frame drawn as a watcher's refresh stages a file and the floor gives up a
/// row, where it once kept its offset and cut the title's label at the
/// body's top. Commit, revealed at the body's foot, stays whole in every
/// frame drawn as the draft-save note and its Retry come above it.
#[gpui::test]
async fn a_focused_composer_stop_stays_whole_as_the_content_around_it_moves(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--quiet"]);
    watcher_reload(&app, cx);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    draw(cx);
    assert!(app.read_with(cx, |app, _| matches!(
        app.working_rows[..3],
        [
            workspace::WorkingRow::Heading(..),
            workspace::WorkingRow::Heading(..),
            workspace::WorkingRow::File(..)
        ]
    )));
    let max = app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y);
    assert!(max > px(0.), "the body scrolls");
    let (title, description) = app.read_with(cx, |app, cx| {
        (
            app.commit_title.read(cx).focus_handle(cx),
            app.commit_message.read(cx).focus_handle(cx),
        )
    });
    let (gap, padding) = cx.update(|window, _| {
        (
            window.pixel_snap(appearance::ui_size(4.)),
            window.pixel_snap(window.rem_size() * 0.5),
        )
    });
    let slack = px(0.01);
    // Each part lies whole in the body's view, `margin` inside it.
    let assert_inside =
        |cx: &mut VisualTestContext, parts: &[&'static str], margin: Pixels, at: &str| {
            let body = cx.debug_bounds("working-body").expect("the body");
            for selector in parts {
                let part = cx
                    .debug_bounds(selector)
                    .unwrap_or_else(|| panic!("{at}: {selector} drawn"));
                assert!(
                    part.top() + slack >= body.top() + margin
                        && part.bottom() <= body.bottom() - margin + slack,
                    "{at}: {selector} {part:?} {margin:?} inside the body {body:?}"
                );
            }
        };
    // The title, revealed at the body's top from its foot.
    app.read_with(cx, |app, _| {
        app.working_body.scroll().set_offset(point(px(0.), -max))
    });
    draw(cx);
    cx.update(|window, cx| window.focus(&description, cx));
    draw(cx);
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(cx.update(|window, _| title.is_focused(window)));
    let label = cx.debug_bounds("commit-title-label").expect("the label");
    let body = cx.debug_bounds("working-body").expect("the body");
    assert!(
        (label.top() - gap - body.top()).abs() < px(0.5),
        "the title's label {label:?} at the body's top {body:?}"
    );
    // A refresh stages a file: the floor gives up the Unstaged heading.
    let reveal = app.read_with(cx, |app, _| app.working_body.clone());
    reveal.take_painted();
    fixture_git(&root, &["add", "alpha.txt"]);
    watcher_reload(&app, cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.working_paths.staged_count),
        1
    );
    assert!(app.read_with(cx, |app, _| matches!(
        app.working_rows[..2],
        [
            workspace::WorkingRow::Heading(..),
            workspace::WorkingRow::File(..)
        ]
    )));
    assert!(cx.update(|window, _| title.is_focused(window)));
    assert_inside(
        cx,
        &["commit-title-label", "commit-title"],
        gap,
        "the floor changed",
    );
    let frames = reveal.take_painted();
    assert!(!frames.is_empty(), "the refresh draws the body");
    for (index, frame) in frames.iter().enumerate() {
        let control = frame
            .control
            .unwrap_or_else(|| panic!("frame {index} draws the title"));
        assert!(
            control.top() + slack >= frame.viewport.top() + gap
                && control.bottom() <= frame.viewport.bottom() - gap + slack,
            "frame {index} of {} draws the title {control:?} cut in {:?}",
            frames.len(),
            frame.viewport
        );
    }
    // Commit, enabled by a title, revealed at the body's foot.
    cx.simulate_input("Title line");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    let commit = app.read_with(cx, |app, cx| app.working_body.focus("commit-staged", cx));
    assert!(cx.update(|window, _| commit.is_focused(window)));
    assert_inside(cx, &["commit-staged"], padding, "Commit");
    let button = cx.debug_bounds("commit-staged").expect("Commit");
    let body = cx.debug_bounds("working-body").expect("the body");
    assert!(
        (body.bottom() - padding - button.bottom()).abs() < px(0.5),
        "Commit {button:?} at the body's foot {body:?}"
    );
    // The title typed saves the draft on the preference writer's thread,
    // which drawing does not wait for; the save's success clears the
    // note, so it answers before the note comes. A loaded host once
    // answered in the note's draw, and the composer grew by nothing.
    crate::theme_editor::tests::drain_preference_writer(cx, &app);
    let composer = cx.debug_bounds("commit-composer").expect("the composer");
    // The draft-save note and its Retry come above it: Commit stays
    // whole in every frame drawn, where it once lay below the body's
    // foot for one frame by their height.
    reveal.take_painted();
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.draft_save_error = Some("The disk is full".into());
            cx.notify();
        })
    });
    draw(cx);
    assert!(
        cx.debug_bounds("commit-composer")
            .expect("the composer")
            .size
            .height
            > composer.size.height,
        "the note and Retry come into the composer"
    );
    assert!(cx.update(|window, _| commit.is_focused(window)));
    assert_inside(cx, &["commit-staged"], padding, "the note came");
    let frames = reveal.take_painted();
    assert!(!frames.is_empty(), "the note draws the body");
    for (index, frame) in frames.iter().enumerate() {
        let control = frame
            .control
            .unwrap_or_else(|| panic!("frame {index} draws Commit"));
        assert!(
            control.top() + slack >= frame.viewport.top() + padding
                && control.bottom() <= frame.viewport.bottom() - padding + slack,
            "frame {index} of {} draws Commit {control:?} cut in {:?}",
            frames.len(),
            frame.viewport
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The floor change of
/// `a_focused_composer_stop_stays_whole_as_the_content_around_it_moves`
/// with the commit title focused by a click, which a resize alone would
/// not reveal: at 18 pt in a 461 × 490 window, with the title's label a
/// gap below the body's top, a watcher's refresh that stages a file and
/// gives up the floor's Unstaged heading keeps the title whole in every
/// frame, since the change is no one's input. Revealed only where the
/// keyboard had placed the focus, the title moved a row up and its label
/// was cut at the body's top.
#[gpui::test]
async fn a_clicked_composer_stop_stays_whole_as_the_floor_changes(cx: &mut TestAppContext) {
    let (fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--quiet"]);
    watcher_reload(&app, cx);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    draw(cx);
    let max = app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y);
    assert!(max > px(0.), "the body scrolls");
    let title = app.read_with(cx, |app, cx| app.commit_title.read(cx).focus_handle(cx));
    let gap = cx.update(|window, _| window.pixel_snap(appearance::ui_size(4.)));
    let slack = px(0.01);
    // The title's label a gap below the body's top, where a row's move
    // up cuts it.
    let label = cx.debug_bounds("commit-title-label").expect("the label");
    let body = cx.debug_bounds("working-body").expect("the body");
    let offset = label.top() - gap - body.top();
    assert!(offset > px(0.) && offset < max, "{offset:?} within {max:?}");
    app.read_with(cx, |app, _| {
        app.working_body.scroll().set_offset(point(px(0.), -offset))
    });
    draw(cx);
    let field = cx.debug_bounds("commit-title").expect("the field");
    cx.simulate_click(field.center(), Modifiers::default());
    draw(cx);
    assert!(
        cx.update(|window, _| title.is_focused(window)),
        "the click focuses the title"
    );
    let label = cx.debug_bounds("commit-title-label").expect("the label");
    let body = cx.debug_bounds("working-body").expect("the body");
    assert!(
        (label.top() - gap - body.top()).abs() < px(0.5),
        "the click scrolls nothing: the title's label {label:?} in the body {body:?}"
    );
    // A refresh stages a file: the floor gives up the Unstaged heading.
    let reveal = app.read_with(cx, |app, _| app.working_body.clone());
    reveal.take_painted();
    fixture_git(&root, &["add", "alpha.txt"]);
    watcher_reload(&app, cx);
    assert!(app.read_with(cx, |app, _| matches!(
        app.working_rows[..2],
        [
            workspace::WorkingRow::Heading(..),
            workspace::WorkingRow::File(..)
        ]
    )));
    assert!(cx.update(|window, _| title.is_focused(window)));
    let frames = reveal.take_painted();
    assert!(!frames.is_empty(), "the refresh draws the body");
    for (index, frame) in frames.iter().enumerate() {
        let control = frame
            .control
            .unwrap_or_else(|| panic!("frame {index} draws the title"));
        assert!(
            control.top() + slack >= frame.viewport.top() + gap
                && control.bottom() <= frame.viewport.bottom() - gap + slack,
            "frame {index} of {} draws the title {control:?} cut in {:?}",
            frames.len(),
            frame.viewport
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A focused composer stop stays whole as it grows in place, where the
/// list and the composer scroll together at 18 pt in a 461 × 490
/// window: the commit title, focused with 72 characters at the body's
/// top, gains its long-title note inside its stop, below its field, as a
/// 73rd character is typed, its top where it was and its foot past the
/// body's foot, and every frame drawn shows the stop whole, a gap inside
/// the body, revealed by the least scroll; so again as the note leaves.
/// Revealed from its top's move alone, the stop was drawn past the
/// body's foot for the frame the note came in. The body growing below a
/// stop that keeps its place and its height, as the draft-save note and
/// Retry come below the focused description at the body's foot and
/// leave again, scrolls nothing.
#[gpui::test]
async fn a_focused_composer_stop_stays_whole_as_it_grows_in_place(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
        "the body scrolls"
    );
    let (title, description) = app.read_with(cx, |app, cx| {
        (
            app.commit_title.read(cx).focus_handle(cx),
            app.commit_message.read(cx).focus_handle(cx),
        )
    });
    let gap = cx.update(|window, _| window.pixel_snap(appearance::ui_size(4.)));
    let slack = px(0.01);
    let reveal = app.read_with(cx, |app, _| app.working_body.clone());
    // Every frame drawn since the last call draws the focused stop whole,
    // a gap inside the body; the last of them.
    let whole = |frames: Vec<crate::focus_reveal::tests::Painted>, at: &str| {
        assert!(!frames.is_empty(), "{at}: the body drawn");
        for (index, frame) in frames.iter().enumerate() {
            let control = frame
                .control
                .unwrap_or_else(|| panic!("{at}: frame {index} draws the stop"));
            assert!(
                control.top() + slack >= frame.viewport.top() + gap
                    && control.bottom() <= frame.viewport.bottom() - gap + slack,
                "{at}: frame {index} of {} draws the stop {control:?} cut in {:?}",
                frames.len(),
                frame.viewport
            );
        }
        frames.last().cloned().expect("a frame")
    };
    // The description, its foot a gap above the body's foot.
    cx.update(|window, cx| window.focus(&description, cx));
    draw(cx);
    let frame = reveal.take_painted().pop().expect("a frame");
    let control = frame.control.expect("the description drawn");
    let offset = (frame.offset + frame.viewport.bottom() - gap - control.bottom())
        .clamp(-frame.max_offset, px(0.));
    reveal.scroll().set_offset(point(px(0.), offset));
    draw(cx);
    let before = reveal.take_painted().pop().expect("a frame");
    let foot = before.control.expect("the description drawn").bottom();
    assert!(
        (foot - (before.viewport.bottom() - gap)).abs() < px(0.5),
        "the description's foot {foot:?} at the body's foot {:?}",
        before.viewport
    );
    for (error, at) in [
        (Some("The disk is full"), "the draft-save note came"),
        (None, "the draft-save note left"),
    ] {
        app.update(cx, |app, cx| {
            app.draft_save_error = error.map(Into::into);
            cx.notify();
        });
        draw(cx);
        let last = whole(reveal.take_painted(), at);
        assert_eq!(last.offset, before.offset, "{at}: the body scrolls nothing");
    }
    // The title, 72 characters long, its stop whole at the body's top.
    reveal.scroll().set_offset(point(px(0.), px(0.)));
    cx.update(|window, cx| {
        window.focus(&title, cx);
        app.update(cx, |app, cx| {
            app.commit_title
                .update(cx, |input, cx| input.set_value("x".repeat(72), window, cx))
        })
    });
    draw(cx);
    let before = reveal.take_painted().pop().expect("a frame");
    let stop = before.control.expect("the title drawn");
    assert!(
        stop.bottom() < before.viewport.bottom() - gap,
        "the title's stop {stop:?} above the body's foot {:?}",
        before.viewport
    );
    cx.simulate_input("y");
    draw(cx);
    let last = whole(reveal.take_painted(), "the long-title note came");
    let grown = last.control.expect("the title drawn");
    assert!(
        stop.bottom() + (grown.size.height - stop.size.height) > last.viewport.bottom(),
        "the note {grown:?} reaches past the body's foot {:?} from {stop:?}",
        last.viewport
    );
    assert!(
        (grown.bottom() - (last.viewport.bottom() - gap)).abs() < px(0.5),
        "the title's stop {grown:?} revealed at the body's foot {:?}",
        last.viewport
    );
    cx.simulate_keystrokes("backspace");
    draw(cx);
    whole(reveal.take_painted(), "the long-title note left");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where the list and the composer scroll together, the Working body
/// shows the app's scroll cue (`tags::ScrollCue`), as the other scroll
/// views do: at 13 and 18 pt in a 461 × 490 window and at 18 pt in a
/// 640 × 680 one, its track runs in a gutter at the body's right, the
/// scrollbar's width and the ring's room, where its thumb follows the
/// body's offset, and it lies over no ring. It lies over the rows'
/// trailing inset: the list and the composer keep the body's width, the
/// list's edge 3 px outside the thumb, and their rows' content and their
/// controls end the gutter short of the body's right, as the composer's
/// action and fields do. The list draws no scrollbar of its own in its
/// floor beside it. Where they fit, at 13 and 18 pt in a 1480 × 973
/// window, it draws no scrollbar and keeps no gutter: the composer
/// reaches the body's right edge. The body once scrolled with no cue at
/// all; beside the whole gutter, the list and the composer once ended
/// at the track, their rows another inset in.
#[gpui::test]
async fn a_scrolling_working_body_shows_the_scroll_cue(cx: &mut TestAppContext) {
    use crate::tags::tests::{
        assert_no_scroll_cue, assert_scroll_cue, painted_thumb, set_interface_text_size,
    };
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    let scroll = app.read_with(cx, |app, _| app.working_body.scroll().clone());
    let gutter = crate::tags::ScrollCue::gutter();
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert_scroll_cue(
        cx,
        &app,
        &scroll,
        "working-body",
        Pixels::ZERO,
        &[
            "working-path-1",
            "unstage-all",
            "commit-title",
            "commit-staged",
        ],
    );
    set_interface_text_size(cx, &app, 18);
    cx.simulate_resize(size(px(640.), px(680.)));
    draw(cx);
    assert!(
        scroll.max_offset().y > px(0.),
        "the body scrolls at 18 pt in 640 × 680"
    );
    let body = cx.debug_bounds("working-body").expect("the body");
    let track = Bounds::from_corners(
        point(body.right() - Scrollbar::width(), body.top()),
        body.bottom_right(),
    );
    assert!(
        painted_thumb(cx, track).is_some(),
        "at 18 pt in 640 × 680 a thumb in {track:?}"
    );
    // The list and the composer keep the body's width beneath the track;
    // their rows' content ends the gutter short of the body's right, a
    // file row's, its Stage control last, 1 px inside the list's edge,
    // as at rest.
    for part in ["working-pane", "commit-composer"] {
        let bounds = cx.debug_bounds(part).expect(part);
        assert!(
            (bounds.right() - body.right()).abs() < px(0.01),
            "{part} {bounds:?} reaches the right of {body:?}"
        );
    }
    for (part, edge) in [
        ("commit-staged", px(0.)),
        ("commit-title", px(0.)),
        ("working-stage-1", px(1.)),
    ] {
        let bounds = cx.debug_bounds(part).expect(part);
        assert!(
            (bounds.right() - (body.right() - gutter - edge)).abs() < px(0.5),
            "{part} {bounds:?} ends {edge:?} inside the gutter of {body:?}"
        );
    }
    // The list's edge, its focus ring, lies 3 px outside the thumb.
    let thumb = painted_thumb(cx, track).expect("a thumb");
    assert!(
        body.right() - px(1.) - thumb.right() >= px(3.) - px(0.01),
        "the thumb {thumb:?} 3 px inside the list's edge at {:?}",
        body.right()
    );
    // No thumb of the list's own beside the body's, in its floor.
    let pane = cx.debug_bounds("working-pane").expect("the list");
    let inside = Bounds::from_corners(
        point(pane.right() - Scrollbar::width() - px(1.), pane.top()),
        pane.bottom_right(),
    );
    assert_eq!(
        painted_thumb(cx, inside),
        None,
        "a thumb in the list {pane:?}"
    );
    set_interface_text_size(cx, &app, 13);
    cx.simulate_resize(size(px(1480.), px(973.)));
    draw(cx);
    assert_no_scroll_cue(cx, &app, "working-body", Pixels::ZERO, &["commit-composer"]);
    assert!(
        cx.debug_bounds("working-body-scrollbar").is_none(),
        "no scrollbar where the body fits"
    );
}

/// Beside the short Working body's scroll cue, each ring Tab draws in
/// the body is whole and lies at least 3 px clear of the thumb the
/// track paints, at 13 and 18 pt in a 461 × 490 window and at 18 pt in
/// a 640 × 680 one (`focus_ring::sweep`): the list's ring, its own edge
/// beneath the track, 3 px outside the thumb, and each composer stop's
/// ring beside it. The track lies over the rows' trailing inset, inside
/// the list's edge, so only the rows' trailing room keeps their rings
/// off it.
#[gpui::test]
async fn the_working_bodys_track_stays_clear_of_every_ring(cx: &mut TestAppContext) {
    use crate::focus_ring::sweep;
    let (_fixture, app, cx) = working_window(cx).await;
    sweep::prepare(&app, cx);
    let mut failures = Vec::new();
    let mut clearances = Vec::new();
    for (interface, width, height) in [(13, 461., 490.), (18, 461., 490.), (18, 640., 680.)] {
        sweep::interface_size(cx, interface);
        cx.simulate_resize(size(px(width), px(height)));
        // From the window's root. Without this, a walk begins where the
        // last ended, on a roving control, whose handle is made afresh
        // once its row leaves the frame, so the walk would not recognize
        // its own first stop.
        app.update_in(cx, |app, window, cx| window.focus(&app.app_focus, cx));
        draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
            "the body scrolls at {interface} pt in {width} × {height}"
        );
        let surface = format!("Working Changes at {width} × {height}");
        let mut rings = 0;
        sweep::walk_each(
            &app,
            cx,
            "tab",
            &surface,
            interface,
            &mut failures,
            &mut |cx, at, outlines| {
                let Some(body) = cx.debug_bounds("working-body") else {
                    return;
                };
                let track = Bounds::from_corners(
                    point(body.right() - Scrollbar::width(), body.top()),
                    body.bottom_right(),
                );
                let Some(thumb) = crate::tags::tests::painted_thumb(cx, track) else {
                    clearances.push(format!("{at}: the body paints no thumb"));
                    return;
                };
                for ring in outlines.iter().filter(|ring| ring.bounds.intersects(&body)) {
                    rings += 1;
                    let ring = (ring.bounds, ring.width);
                    // A ring around the thumb, the list's own edge, keeps
                    // its inner edge clear of it; any other lies beside it.
                    let room = if ring.0.left() < thumb.left() && ring.0.right() > thumb.right() {
                        ring.0.right() - ring.1 - thumb.right()
                    } else {
                        thumb.left() - ring.0.right()
                    };
                    if room < px(3.) - px(0.01) {
                        clearances.push(format!(
                            "{at}: the ring {:?} {room:?} from the thumb {thumb:?}",
                            ring.0
                        ));
                    }
                }
            },
        );
        // The list, the title and the Description section at least.
        assert!(
            rings >= 3,
            "{surface} at {interface} pt: {rings} rings in the body"
        );
    }
    sweep::assert_whole(failures);
    assert!(clearances.is_empty(), "{clearances:#?}");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where the list and the composer scroll together, the file list keeps
/// its floor, whole rows through its first file, and scrolls the rest
/// under its own scroll, with no scrollbar of its own beside the body's:
/// at 18 pt in a 461 × 490 window it fades its foot while rows lie below
/// its floor, as the shared cue's fades do, opaque at the edge in the
/// panel its rows lie on, and draws no fade at its top at rest; scrolled
/// to its end it fades its top and draws none at its foot. Its rows past
/// the floor once scrolled into view with nothing to say they were there.
#[gpui::test]
async fn the_working_lists_floor_fades_where_its_rows_continue(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
        "the list and the composer scroll together"
    );
    let handle = app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.clone()
    });
    let list = handle.bounds();
    assert!(
        handle.max_offset().y > px(0.),
        "rows lie below the floor {list:?}"
    );
    let height = appearance::ui_size(crate::tags::EDGE_FADE).min(list.size.height / 4.);
    // The fades painted along the list's top and its bottom, each as
    // wide as the list, in the panel, clear inward.
    let fades = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let surface: Hsla = rgb(palette(cx).panel).into();
            let toward = |angle: f32| {
                linear_gradient(
                    angle,
                    linear_color_stop(surface.opacity(0.), 0.),
                    linear_color_stop(surface, 1.),
                )
            };
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
            let scale = window.scale_factor();
            let (mut top, mut bottom) = (None, None);
            for quad in window.painted_quads() {
                let band = Bounds::from_corners(
                    point(
                        px(quad.bounds.left().as_f32() / scale),
                        px(quad.bounds.top().as_f32() / scale),
                    ),
                    point(
                        px(quad.bounds.right().as_f32() / scale),
                        px(quad.bounds.bottom().as_f32() / scale),
                    ),
                );
                if !near(band.left(), list.left()) || !near(band.right(), list.right()) {
                    continue;
                }
                if quad.background == toward(0.) && near(band.top(), list.top()) {
                    top = Some(band.size.height);
                } else if quad.background == toward(180.) && near(band.bottom(), list.bottom()) {
                    bottom = Some(band.size.height);
                }
            }
            (top, bottom)
        })
    };
    let (top, bottom) = fades(cx);
    assert_eq!(top, None, "no fade along the top of {list:?} at rest");
    assert!(
        bottom.is_some_and(|bottom| (bottom - height).abs() < px(0.5)),
        "a fade {height:?} tall along the foot of {list:?}, not {bottom:?}"
    );
    let last = app.read_with(cx, |app, _| app.working_rows.len() - 1);
    app.update(cx, |app, _| {
        app.working_scroll
            .scroll_to_item(last, ScrollStrategy::Bottom)
    });
    draw(cx);
    assert_eq!(handle.bounds(), list, "the list keeps its floor");
    let (top, bottom) = fades(cx);
    assert!(
        top.is_some_and(|top| (top - height).abs() < px(0.5)),
        "a fade {height:?} tall along the top of {list:?} at its end, not {top:?}"
    );
    assert_eq!(
        bottom, None,
        "no fade along the foot of {list:?} at its end"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A fade at the file list's floor never lies over the ring of the row
/// control holding focus: at 18 pt in a 640 × 680 window, at rest and
/// scrolled to its end, Tab from the list onto each control its rows
/// draw, a file's Stage or Unstage and a heading's Stage all or Unstage
/// all, and no fade the floor paints meets the focused control's ring,
/// where the whole fade at the edge it lies at would reach it, the foot's
/// at rest and the top's at the end; with focus back on the list the
/// fades are whole again. The foot's fade once lay 3 px over alpha.txt's
/// focused Unstage's ring there.
#[gpui::test]
async fn the_working_lists_floor_fades_stop_short_of_a_focused_controls_ring(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = working_window(cx).await;
    cx.update(|_, cx| {
        crate::appearance::ThemeChoice::Midnight.apply(None, cx);
        cx.set_reduce_motion(true);
    });
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(640.), px(680.)));
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_body.scroll().max_offset().y) > px(0.),
        "the list and the composer scroll together"
    );
    let handle = app.read_with(cx, |app, _| {
        app.working_scroll.0.borrow().base_handle.clone()
    });
    assert!(
        handle.max_offset().y > px(0.),
        "rows lie below the floor {:?}",
        handle.bounds()
    );
    // The fades painted over the list: each band as wide as it, in the
    // panel, clear inward, toward its top (0°) or its bottom (180°).
    let fades = |cx: &mut VisualTestContext| -> Vec<Bounds<Pixels>> {
        let list = handle.bounds();
        cx.update(|window, cx| {
            let surface: Hsla = rgb(palette(cx).panel).into();
            let toward = |angle: f32| {
                linear_gradient(
                    angle,
                    linear_color_stop(surface.opacity(0.), 0.),
                    linear_color_stop(surface, 1.),
                )
            };
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
            let scale = window.scale_factor();
            let logical = |value: ScaledPixels| px(value.as_f32() / scale);
            window
                .painted_quads()
                .into_iter()
                .filter(|quad| quad.background == toward(0.) || quad.background == toward(180.))
                .map(|quad| {
                    Bounds::from_corners(
                        point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                        point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                    )
                })
                .filter(|band| near(band.left(), list.left()) && near(band.right(), list.right()))
                .collect()
        })
    };
    let height = appearance::ui_size(crate::tags::EDGE_FADE).min(handle.bounds().size.height / 4.);
    let whole = |bands: &[Bounds<Pixels>]| {
        !bands.is_empty()
            && bands
                .iter()
                .all(|band| (band.size.height - height).abs() < px(0.5))
    };
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let last = app.read_with(cx, |app, _| app.working_rows.len() - 1);
    let mut failures = Vec::new();
    for end in [false, true] {
        let at = if end { "at its end" } else { "at rest" };
        if end {
            app.update(cx, |app, _| {
                app.working_scroll
                    .scroll_to_item(last, ScrollStrategy::Bottom)
            });
            draw(cx);
        }
        assert!(whole(&fades(cx)), "the floor's fades {at}: {:?}", fades(cx));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                window.focus(&app.file_focus, cx);
                app.focus_ring.mark(window);
            })
        });
        draw(cx);
        let (mut controls, mut reached) = (0, 0);
        for step in 1..=16 {
            cx.simulate_keystrokes("tab");
            draw(cx);
            if !cx.update(|window, cx| app.read(cx).working_control_focused(window, cx)) {
                break;
            }
            controls += 1;
            let list = handle.bounds();
            let pane = cx.debug_bounds("working-pane").expect("the list");
            // The focused control's ring, the one accent outline inside
            // the list's edge.
            let rings: Vec<_> = crate::focus_ring::painted_outlines(cx, accent)
                .into_iter()
                .map(|outline| outline.bounds)
                .filter(|ring| ring.intersects(&list) && ring.size.width < pane.size.width - px(1.))
                .collect();
            let [ring] = rings[..] else {
                failures.push(format!(
                    "{at}, Tab {step}: one control's ring in {list:?}, not {rings:?}"
                ));
                continue;
            };
            // Where the floor's fade at its edge would lie whole.
            let band = if end {
                Bounds::new(list.origin, size(list.size.width, height))
            } else {
                Bounds::new(
                    point(list.left(), list.bottom() - height),
                    size(list.size.width, height),
                )
            };
            if ring.intersects(&band) {
                reached += 1;
            }
            for fade in fades(cx) {
                let over = fade.intersect(&ring);
                if over.size.width > px(0.) && over.size.height > px(0.) {
                    failures.push(format!(
                        "{at}, Tab {step}: the fade {fade:?} over the ring {ring:?}"
                    ));
                }
            }
        }
        assert!(
            controls > 1,
            "{at}: Tab reaches the rows' controls: {controls}"
        );
        assert!(
            reached > 0,
            "{at}: a focused control's ring lies where the whole fade would"
        );
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                window.focus(&app.file_focus, cx);
                app.focus_ring.mark(window);
            })
        });
        draw(cx);
        assert!(
            whole(&fades(cx)),
            "{at}: the fades whole once focus leaves: {:?}",
            fades(cx)
        );
    }
    assert!(failures.is_empty(), "{failures:#?}");
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}
