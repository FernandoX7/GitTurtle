use super::*;
use ::core::prelude::v1::test;

/// The stash inspector's unified patch keeps its decorations for the editor's life, and
/// its preview figure counts them along with the presentation they were built from.
#[gpui_kit::test]
async fn stash_patch_preview_counts_its_decorations_and_presentation(
    cx: &mut gpui_kit::TestAppContext,
) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repository = GitRepository::init(fixture.path().join("repository"), "main").unwrap();
    cx.update(gpui_kit::init);
    let captured: std::rc::Rc<std::cell::RefCell<Option<Entity<StashBrowser>>>> =
        Default::default();
    let output = captured.clone();
    let host = TestRecoveryHost::rc(Some(repository.clone()));
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let browser = cx.new(|cx| StashBrowser::new(host, repository, window, cx));
        *output.borrow_mut() = Some(browser.clone());
        gpui_kit::component::Root::new(browser, window, cx)
    });
    cx.run_until_parked();
    let browser = captured.borrow().as_ref().unwrap().clone();
    cx.update(|window, cx| {
        browser.update(cx, |browser, cx| {
            browser.content = Some(Arc::new(decorated_patch_content()));
            browser.text_mode = 0;
            browser.ensure_editor(window, cx);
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

            browser.decoration = Some(decoration);
            browser.clear_preview();
            assert!(browser.decoration.is_none());
            assert_eq!(browser.preview_retained_bytes(), 0);
        })
    });
}

#[test]
fn stash_list_navigation_bounds_empty_and_changed_pages() {
    assert_eq!(list_key_selection("down", None, 0), None);
    assert_eq!(list_key_selection("down", None, 4), Some(0));
    assert_eq!(list_key_selection("up", Some(0), 4), Some(0));
    assert_eq!(list_key_selection("down", Some(3), 4), Some(3));
    assert_eq!(list_key_selection("up", Some(39), 4), Some(3));
    assert_eq!(list_key_selection("end", None, 4), Some(3));
    assert_eq!(list_key_selection("home", Some(3), 4), Some(0));
    assert_eq!(list_key_selection("escape", Some(3), 4), None);
}

/// Stashes has one default button: with a stash selected, Review
/// restore… is the filled primary, and the footer's Close takes Cancel's
/// bordered style, the dialog's edge on its `subtle` fill, at Review
/// restore…'s 28 px, in a dark and a light palette. Close drew a second
/// filled primary beside it.
#[gpui_kit::test]
async fn stashes_close_is_bordered_beside_the_filled_restore(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
    git(
        repo.path(),
        &[
            "stash",
            "push",
            "--include-untracked",
            "-m",
            "kept for later",
        ],
    );
    let (_host, _root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    // The saved stashes, then the selected stash's inspection, are read
    // on the browser's own threads.
    let browser = open_stash_browser(&_host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    cx.simulate_keystrokes("home");
    landed(&browser, cx, "restore-saved-stash");
    let palettes: Vec<_> = appearance::test_palettes()
        .into_iter()
        .filter(|(name, _)| ["Midnight", "Braden"].contains(&name.as_str()))
        .collect();
    assert_eq!(palettes.len(), 2);
    for (name, palette) in palettes {
        cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
        draw(cx);
        draw(cx);
        let accent = gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(palette.accent)));
        assert!(
            painted_fills(cx, "restore-saved-stash").contains(&accent),
            "{name}: Review restore… is the filled primary"
        );
        let close = "dialog-ok: Close";
        let fills = painted_fills(cx, close);
        assert!(
            !fills.contains(&accent),
            "{name}: Close is not a second filled primary: {fills:?}"
        );
        assert_eq!(
            painted_edges(cx, close),
            vec![gpui_kit::Hsla::from(rgb(palette.dialog_edge()))],
            "{name}: Close draws the dialog's edge, as Cancel does"
        );
        let (close, restore) = (
            cx.debug_bounds(close).expect("Close"),
            cx.debug_bounds("restore-saved-stash")
                .expect("Review restore…"),
        );
        assert!(
            (close.size.height - restore.size.height).abs() < px(0.01),
            "{name}: Close keeps the compact frame's height: {close:?} beside {restore:?}"
        );
    }
}

/// At 18 pt in a 1000 × 680 window the Stashes detail shows Restore
/// staged state, Drop… and Review restore… whole as a stash is selected,
/// without scrolling, and keeps them there, its footer, as a chosen
/// file's comparison takes its floor and the detail scrolls: they lay
/// below the scrolling detail's fold, as the empty comparison kept the
/// floor a file's takes. Until a file is chosen the comparison keeps its
/// prompt's height. Stacked in a 461 × 490 window, where the detail is a
/// few lines tall, the actions scroll with the rest.
#[gpui_kit::test]
async fn the_stash_actions_stay_in_view_beside_the_list(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
    git(
        repo.path(),
        &[
            "stash",
            "push",
            "--include-untracked",
            "-m",
            "kept for later",
        ],
    );
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("no {selector}"))
    };
    let slack = px(0.5);
    for (width, height, pinned) in [(1000., 680., true), (461., 490., false)] {
        let at = format!("18 pt in {width} × {height}");
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let stash_browser = open_stash_browser(&host, &repo, cx);
        landed(&stash_browser, cx, "saved-stash-row-0");
        let row = bounds(cx, "saved-stash-row-0");
        cx.simulate_click(row.center(), Modifiers::none());
        landed(&stash_browser, cx, "stash-actions");
        // Until a file is chosen, the comparison is its prompt's height.
        let comparison = bounds(cx, "stash-comparison");
        let floor = appearance::ui_size(STASH_CONTENT_FLOOR);
        // Layout snaps the floor to whole pixels.
        assert!(
            comparison.size.height < floor - px(1.),
            "{at}: the empty comparison {comparison:?} keeps a file's floor"
        );
        let browser = bounds(cx, "stash-browser");
        let detail = bounds(cx, "stash-detail");
        let viewport = cx.update(|window, _| window.viewport_size());
        let whole = |actions: Bounds<Pixels>| {
            actions.top() >= detail.top() - slack
                && actions.bottom() <= browser.bottom().min(viewport.height) + slack
        };
        let actions = bounds(cx, "stash-actions");
        assert_eq!(whole(actions), pinned, "{at}: the actions {actions:?}");
        if pinned {
            // The footer, below the detail's scrolling part.
            assert!(
                actions.top() >= detail.bottom(),
                "{at}: {actions:?} in {detail:?}"
            );
            let file = bounds(cx, "stash-file-0");
            cx.simulate_click(file.center(), Modifiers::none());
            landed(&stash_browser, cx, "stash-comparison");
            let comparison = bounds(cx, "stash-comparison");
            assert!(
                comparison.size.height >= floor - slack,
                "{at}: the chosen file's comparison {comparison:?}"
            );
        }
        // Scrolled to its end, the detail moves its actions only where
        // they are not its footer.
        let before = bounds(cx, "stash-actions");
        let delta = ScrollDelta::Pixels(point(px(0.), px(-10_000.)));
        let middle = bounds(cx, "stash-detail").center();
        scroll_down(cx, middle, delta);
        draw(cx);
        let after = bounds(cx, "stash-actions");
        assert_eq!(after == before, pinned, "{at}: {before:?}, then {after:?}");
        if pinned {
            assert!(whole(after), "{at}: the scrolled actions {after:?}");
        }
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A stashed document's comparison, at the floor the Stashes dialog keeps
/// it (a scaled 120 px), says why a click on Open in default app opened
/// nothing on one whole line beneath its header's controls, its whole
/// answer in the line's tooltip, and the page beneath gives way below its
/// minimum for it: at 18 pt in a 1000 × 680 window, the detail scrolled
/// to the comparison, the room beneath the header held no line above that
/// minimum, so the line drew none and the click changed nothing on screen.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_document_says_why_on_one_whole_line(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    std::fs::write(&document, pdf("first")).unwrap();
    git(repo.path(), &["add", "document.pdf"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add a document"]);
    std::fs::write(&document, pdf("second")).unwrap();
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, root, cx) = window(cx, &repo);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stashes(window, cx)));
    landed(&browser, cx, "saved-stash-row-0");
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let file = cx.debug_bounds("stash-file-0").unwrap();
    cx.simulate_click(file.center(), Modifiers::none());
    landed(&browser, cx, "system-preview-1");
    // The detail scrolls; at its end the comparison is in view.
    let middle = cx.debug_bounds("stash-detail").unwrap().center();
    scroll_down(cx, middle, ScrollDelta::Pixels(point(px(0.), px(-10_000.))));
    draw(cx);
    system_preview::test_support::a_failed_open_answers_on_one_line(
        cx,
        "the Stashes dialog at 18 pt in 1000 × 680",
        [
            "system-preview-1",
            "system-preview-1/note",
            "rich-sides/body",
        ],
        &["stash-comparison", "stash-detail"],
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A stashed image's sides offer the open control Compare's image
/// captions offer, by the same rule, and it is one of the Stashes
/// detail's controls, as a stashed document's is: stacked beneath the
/// list in a 461 × 490 window at 13 and 18 pt, with focus on Before's
/// control and the detail scrolled to its top, away from the
/// comparison, Tab onto After's control shows it whole with its ring in
/// the detail's view in every frame drawn after the key, the first
/// included, its ring unclipped, and the detail holds focus. A click
/// that opens nothing says why on the line beneath After's caption.
/// Stashes once drew a stashed image's sides with no open control.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_image_side_offers_its_open_control_in_the_detail(
    cx: &mut gpui_kit::TestAppContext,
) {
    use system_preview::test_support::{latest_note, png, queue, seen_as_svg};
    let fixture = tempfile::tempdir().unwrap();
    let picture = ("picture.png", png(Some(b"first")), png(Some(b"second")));
    let (_host, _root, browser, cx) = stashed(
        cx,
        fixture.path(),
        &[picture],
        (461., 490., 13),
        (0, "image-system-preview-1"),
    );
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    let after = "image-system-preview-1";
    let slack = px(0.01);
    for size in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(size, 12, window, cx));
        draw(cx);
        let room = cx.read(appearance::button_ring_room);
        let whole = |control: Bounds<Pixels>, view: Bounds<Pixels>| {
            let ring = control.dilate(room);
            ring.top() + slack >= view.top() && ring.bottom() <= view.bottom() + slack
        };
        cx.update(|window, cx| {
            detail
                .focus(("image-system-preview", 0_usize), cx)
                .focus(window, cx)
        });
        draw(cx);
        cx.update(|window, _| {
            detail.scroll().set_offset(point(px(0.), px(0.)));
            window.refresh();
        });
        draw(cx);
        assert!(
            !whole(rendered(cx, after), rendered(cx, "stash-detail")),
            "{size} pt: at its top the detail does not show After's open control whole"
        );
        detail.take_painted();
        cx.simulate_keystrokes("tab");
        draw(cx);
        assert_eq!(
            cx.update(|window, _| detail.focused(window)),
            Some(("image-system-preview", 1_usize).into()),
            "{size} pt: Tab moves from Before's open control onto After's"
        );
        assert!(
            cx.update(|window, cx| detail.holds_focus(window, cx)),
            "{size} pt: the detail holds focus"
        );
        // The key's change of input modality draws a frame before focus
        // moves, with Before's control focused in the comparison's left
        // half; the frames after it hold After's.
        let middle = rendered(cx, "stash-comparison").center().x;
        let frames: Vec<_> = detail
            .take_painted()
            .into_iter()
            .skip_while(|frame| frame.control.is_some_and(|control| control.left() < middle))
            .collect();
        assert!(!frames.is_empty(), "{size} pt: Tab paints the detail");
        for (index, frame) in frames.iter().enumerate() {
            let control = frame
                .control
                .unwrap_or_else(|| panic!("{size} pt: frame {index} draws After's control"));
            assert!(
                whole(control, frame.viewport),
                "{size} pt: frame {index} of {} paints After's control {control:?} with its \
                 ring outside the detail {:?}",
                frames.len(),
                frame.viewport
            );
        }
        let (ring, mask) = (rendered(cx, after).dilate(room), content_mask(cx, after));
        assert!(
            holds(mask, ring),
            "{size} pt: After's ring {ring:?} is clipped to {mask:?}"
        );
    }
    // A click that opens nothing says why beneath After's caption.
    queue(Err(seen_as_svg("a PNG image")));
    let center = rendered(cx, after).center();
    cx.simulate_click(center, Modifiers::none());
    cx.run_until_parked();
    draw(cx);
    let (answer, failed) = cx.read(latest_note).expect("a line says why");
    assert!(
        failed && answer.starts_with("Could not open After."),
        "the answer {answer:?}"
    );
    let line = rendered(cx, "image-system-preview-1/note");
    let (control, comparison) = (rendered(cx, after), rendered(cx, "stash-comparison"));
    assert!(
        line.top() >= control.bottom() - slack
            && line.left() >= comparison.center().x - slack
            && line.right() <= comparison.right() + slack,
        "the line {line:?} lies beneath After's control {control:?}, in After's half of \
         {comparison:?}"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Where a stashed image's comparison draws each side's open control,
/// its name and its image, from the comparison's top left corner.
#[cfg(target_os = "linux")]
struct StashedImage {
    opens: [Option<Bounds<Pixels>>; 2],
    names: [Bounds<Pixels>; 2],
    images: [Bounds<Pixels>; 2],
}

/// A stash of `picture.png` with `sides` in Stashes, once `present`, an
/// open control's selector, is drawn.
#[cfg(target_os = "linux")]
fn stashed_image<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    fixture: &std::path::Path,
    sides: (Option<Vec<u8>>, Option<Vec<u8>>),
    present: &'static str,
) -> &'a mut VisualTestContext {
    stashed_sides(
        cx,
        fixture,
        &[("picture.png", sides.0, sides.1)],
        (461., 490., 13),
        (0, present),
    )
    .1
}

/// The stashed image's comparison as drawn at `text` pt in a `width` ×
/// `height` window.
#[cfg(target_os = "linux")]
fn stashed_image_at(
    cx: &mut VisualTestContext,
    (text, width, height): (u8, f32, f32),
) -> StashedImage {
    cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    let corner = cx
        .debug_bounds("stash-comparison")
        .expect("the comparison")
        .origin;
    let mut drawn = |selector: &'static str| {
        cx.debug_bounds(selector).map(|bounds| Bounds {
            origin: point(bounds.left() - corner.x, bounds.top() - corner.y),
            size: bounds.size,
        })
    };
    StashedImage {
        opens: ["image-system-preview-0", "image-system-preview-1"].map(&mut drawn),
        names: ["stash-image-name-0", "stash-image-name-1"]
            .map(|selector| drawn(selector).expect(selector)),
        images: ["stash-image-0", "stash-image-1"].map(|selector| drawn(selector).expect(selector)),
    }
}

/// A stashed image's open controls take one form and one place by
/// Compare's rule (`image_compare::open_place`), every caption counted
/// whether or not its side offers one, so an added or a deleted image's
/// one control stands where a changed image's control of its side
/// does. At 13 and 18 pt in 461 × 490 and 1000 × 680 windows, and at
/// each pair of widths a pixel apart, found between 461 and 1,480 px,
/// where a changed image's controls leave the names' line or become
/// their icons, the present side's control has the changed image's
/// bounds for its side, the absent side offers none, and each side's
/// image starts where the changed image's does, no shorter. Chosen from
/// the offering sides' captions alone, an added image's After control,
/// beside the shorter name, kept the form and the line a changed
/// image's two had left within a few pixels of each change.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_added_or_deleted_image_s_open_control_stands_where_a_changed_one_s_do(
    cx: &mut gpui_kit::TestAppContext,
) {
    use system_preview::test_support::png;
    let (first, second) = (png(Some(b"first")), png(Some(b"second")));
    let slack = px(0.5);
    let fixture = tempfile::tempdir().unwrap();
    let mut sizes = vec![
        (13, 461., 490.),
        (18, 461., 490.),
        (13, 1000., 680.),
        (18, 1000., 680.),
    ];
    let changed = {
        let cx = stashed_image(
            cx,
            fixture.path(),
            (Some(first.clone()), Some(second.clone())),
            "image-system-preview-1",
        );
        // Where the controls leave the names' line, and where they
        // become their icons, as the window narrows.
        let inline = |drawn: &StashedImage| {
            drawn
                .opens
                .iter()
                .flatten()
                .all(|open| open.top() < drawn.names[0].bottom())
        };
        let labelled = |drawn: &StashedImage| {
            drawn
                .opens
                .iter()
                .flatten()
                .all(|open| open.size.width > open.size.height + slack)
        };
        for text in [13, 18] {
            for form in [&inline as &dyn Fn(&StashedImage) -> bool, &labelled] {
                let mut at = |width: f32| form(&stashed_image_at(cx, (text, width, 680.)));
                let (mut narrow, mut wide) = (461., 1480.);
                let narrowest = at(narrow);
                if narrowest == at(wide) {
                    continue;
                }
                while wide - narrow > 1. {
                    let middle = ((narrow + wide) / 2.).floor();
                    if at(middle) == narrowest {
                        narrow = middle;
                    } else {
                        wide = middle;
                    }
                }
                sizes.extend([(text, narrow, 680.), (text, wide, 680.)]);
            }
        }
        sizes
            .iter()
            .map(|&size| stashed_image_at(cx, size))
            .collect::<Vec<_>>()
    };
    assert!(
        sizes.len() > 4,
        "between 461 and 1,480 px a changed image's controls change form or line"
    );
    for (what, present, sides, selector) in [
        ("added", 1, (None, Some(second)), "image-system-preview-1"),
        ("deleted", 0, (Some(first), None), "image-system-preview-0"),
    ] {
        let fixture = tempfile::tempdir().unwrap();
        let cx = stashed_image(cx, fixture.path(), sides, selector);
        for ((text, width, height), changed) in sizes.iter().zip(&changed) {
            let one = stashed_image_at(cx, (*text, *width, *height));
            let at = format!("{what} at {text} pt in {width} × {height}");
            let control = one.opens[present]
                .unwrap_or_else(|| panic!("{at}: the present side offers its control"));
            assert!(
                one.opens[1 - present].is_none(),
                "{at}: the absent side offers none"
            );
            let theirs = changed.opens[present].expect("a changed image offers both");
            assert!(
                (control.left() - theirs.left()).abs() <= slack
                    && (control.top() - theirs.top()).abs() <= slack
                    && (control.size.width - theirs.size.width).abs() <= slack,
                "{at}: the control {control:?} stands where the changed image's {theirs:?} \
                 does, in its form"
            );
            for side in 0..2 {
                let (image, theirs) = (one.images[side], changed.images[side]);
                assert!(
                    (image.top() - theirs.top()).abs() <= slack
                        && image.size.height >= theirs.size.height - slack,
                    "{at}: side {side}'s image {image:?} starts where the changed image's \
                     {theirs:?} does, no shorter"
                );
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }
}

/// A stashed document's comparison takes its open controls' form from
/// its box's width in the frame it is drawn ([`crate::in_frame`]): every
/// frame drawn as the window narrows and widens between 461 and 1,481 px
/// at 13 and 18 pt lays the comparison out as the frame it settles in,
/// and the walk meets After's control labelled and as its icon. Built
/// from the box's width a frame before, the first frame after a resize
/// drew the form of the width before.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_comparison_takes_its_form_in_the_frame_it_is_drawn(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    std::fs::write(&document, pdf("first")).unwrap();
    git(repo.path(), &["add", "document.pdf"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add a document"]);
    std::fs::write(&document, pdf("second")).unwrap();
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1481.), px(980.)));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stashes(window, cx)));
    landed(&browser, cx, "saved-stash-row-0");
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let file = cx.debug_bounds("stash-file-0").unwrap();
    cx.simulate_click(file.center(), Modifiers::none());
    landed(&browser, cx, "system-preview-1");
    let met = system_preview::test_support::open_controls_take_their_form_in_the_frame(
        cx,
        "the Stashes dialog",
        "stash-comparison",
    );
    assert_eq!(
        met.into_iter().collect::<Vec<_>>(),
        ["icon", "labelled"],
        "the walk meets both forms"
    );
}

/// The saved-work list is one Tab stop, in 461 × 490 and 1480 × 980
/// windows at 13 and 18 pt: Tab reaches it, it draws its keyboard ring
/// whole on its own edge, and Down moves the selection to the second of
/// two stashes, which the list scrolls whole into its view, clear of the
/// Previous/More pager beneath it. Its heading counts the stashes
/// ("Saved work · 2"), and while its rows overflow it, as the stacked
/// list's one row does in a half tile, it shows its scrollbar. The list
/// was never a Tab stop, its focus handle not one, and the stacked list
/// showed one stash with nothing saying a second lay below it, under the
/// pager.
#[gpui_kit::test]
async fn the_stash_list_is_one_stop_that_counts_and_cues_its_stashes(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    for (name, text) in [("Index only", "first\n"), ("Layout experiment", "second\n")] {
        std::fs::write(repo.path().join("notes.txt"), text).unwrap();
        git(
            repo.path(),
            &["stash", "push", "--include-untracked", "-m", name],
        );
    }
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let slack = px(0.5);
    for (width, height) in [(461., 490.), (1480., 980.)] {
        for interface in [13, 18] {
            let at = format!("{interface} pt in {width} × {height}");
            cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let browser = open_stash_browser(&host, &repo, cx);
            landed(&browser, cx, "saved-stash-row-0");
            assert_eq!(
                written::get("stash-list-heading")
                    .and_then(|heading| heading.node.value().map(str::to_owned)),
                Some("Saved work · 2".to_owned()),
                "{at}: the heading counts the stashes"
            );
            let list = cx.debug_bounds("stash-list").expect("the list");
            let pager = cx.debug_bounds("stash-pager").expect("the pager");
            let row = appearance::ui_size(58.);
            let overflows = row * 2. > list.size.height + slack;
            assert_eq!(
                overflows,
                width < 800.,
                "{at}: the stacked list holds one row, the list beside the detail both"
            );
            assert_eq!(
                cx.debug_bounds("saved-stashes-scrollbar").is_some(),
                overflows,
                "{at}: the scrollbar shows while the rows overflow {list:?}"
            );
            // Tab reaches the list.
            let stop = browser.read_with(cx, |browser, _| browser.stash_focus.clone());
            let mut reached = false;
            for _ in 0..12 {
                cx.simulate_keystrokes("tab");
                draw(cx);
                if cx.update(|window, _| stop.is_focused(window)) {
                    reached = true;
                    break;
                }
            }
            assert!(reached, "{at}: Tab reaches the saved-work list");
            let ring = painted_outlines(cx, accent)
                .into_iter()
                .find(|outline| outline.bounds == list)
                .unwrap_or_else(|| panic!("{at}: the list {list:?} draws no ring"));
            assert!(ring.whole, "{at}: the list's ring {ring:?} is whole");
            // Down twice selects the second stash and shows it whole.
            cx.simulate_keystrokes("down");
            draw(cx);
            cx.simulate_keystrokes("down");
            draw(cx);
            assert_eq!(
                browser.read_with(cx, |browser, _| browser.selected),
                Some(1),
                "{at}: Down reaches the second stash"
            );
            let second = cx
                .debug_bounds("saved-stash-row-1")
                .expect("the second stash's row");
            assert!(
                second.top() >= list.top() - slack
                    && second.bottom() <= list.bottom() + slack
                    && second.bottom() <= pager.top() + slack,
                "{at}: the second stash {second:?} lies whole in the list {list:?}, above the pager {pager:?}"
            );
            assert!(
                cx.update(|window, _| stop.is_focused(window)),
                "{at}: the list keeps focus"
            );
            drop(browser);
            cx.simulate_keystrokes("escape");
            draw(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The saved files are one Tab stop, with the arrow keys inside, at 13
/// pt in a 1480 × 980 window and at 18 pt in a 461 × 490 one: Tab
/// reaches them, and they draw the keyboard ring whole on their own edge
/// in the detail's view; Down moves the selection to the first and then
/// the second of four files and End to the last, each whole in the list,
/// which keeps focus. Stacked beneath the saved-work list at 18 pt, where
/// the detail is about 60 px tall, they are no taller than it holds with
/// their ring. Their focus handle was no Tab stop, so Tab passed them by,
/// and at 85 px in that detail no reveal showed them whole: its clip cut
/// their ring.
#[gpui_kit::test]
async fn the_saved_files_are_one_stop_whole_in_the_detail(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    for name in ["alpha.txt", "beta.txt", "delta.txt", "gamma.txt"] {
        std::fs::write(repo.path().join(name), format!("{name}\n")).unwrap();
    }
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["stash", "push", "-m", "four files"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| ThemeChoice::Midnight.apply(Some(window), cx));
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let slack = px(0.5);
    let inside = |inner: Bounds<Pixels>, outer: Bounds<Pixels>| {
        inner.left() >= outer.left() - slack
            && inner.right() <= outer.right() + slack
            && inner.top() >= outer.top() - slack
            && inner.bottom() <= outer.bottom() + slack
    };
    let bounds = |cx: &mut VisualTestContext, name: &'static str| {
        cx.debug_bounds(name).unwrap_or_else(|| panic!("no {name}"))
    };
    for (width, height, interface) in [(1480., 980., 13), (461., 490., 18)] {
        let at = format!("{interface} pt in {width} × {height}");
        cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
        cx.simulate_resize(size(px(width), px(height)));
        draw(cx);
        let stashes = open_selected_stash(&host, &repo, cx).await;
        assert_eq!(
            stashes.read_with(cx, |stashes, _| (stashes.area, stashes.files().len())),
            (StashArea::Staged, 4),
            "{at}: four saved files"
        );
        // Tab reaches the saved files, from the stash list.
        let files = stashes.read_with(cx, |stashes, _| stashes.file_focus.clone());
        let focused = |cx: &mut VisualTestContext| cx.update(|window, _| files.is_focused(window));
        let mut reached = false;
        for _ in 0..12 {
            cx.simulate_keystrokes("tab");
            draw(cx);
            if focused(cx) {
                reached = true;
                break;
            }
        }
        assert!(reached, "{at}: Tab reaches the saved files");
        draw(cx);
        let [list, view] = [bounds(cx, "stash-files"), bounds(cx, "stash-detail")];
        assert!(
            inside(list, view),
            "{at}: the saved files {list:?} lie whole in the detail's view {view:?}"
        );
        let ring = painted_outlines(cx, accent)
            .into_iter()
            .find(|outline| outline.bounds == list)
            .unwrap_or_else(|| panic!("{at}: the saved files {list:?} draw no ring"));
        assert!(ring.whole, "{at}: their ring {ring:?} is whole");
        // The arrow keys move the selection inside them.
        for (key, index, row) in [
            ("down", 0, "stash-file-0"),
            ("down", 1, "stash-file-1"),
            ("end", 3, "stash-file-3"),
        ] {
            cx.simulate_keystrokes(key);
            draw(cx);
            assert_eq!(
                stashes.read_with(cx, |stashes, _| stashes.selected_file),
                Some(index),
                "{at}: {key} selects file {index}"
            );
            let [row, list] = [bounds(cx, row), bounds(cx, "stash-files")];
            assert!(
                inside(row, list),
                "{at}: {key} shows file {index} {row:?} whole in the list {list:?}"
            );
            assert!(focused(cx), "{at}: the saved files keep focus after {key}");
        }
        drop(stashes);
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Stacked beneath the list at 18 pt in a 461 × 490 window, the detail
/// holds Review restore… and a line of its note together before anything
/// scrolls: as Stashes opens, its view is already as tall as Review
/// restore…'s frame, the note's `gap_2` and line beneath it and the
/// ring's room at either edge, taken from the list panel's spare height
/// and the gap above the detail; the note lies `gap_2` beneath the
/// actions at 13 and 18 pt, as beside the list; and once Review
/// restore…, pressed from the keyboard with a merge paused, is refused,
/// the refusal lies on its own line beneath it, both whole in that view,
/// and only the detail has scrolled, the list and the gap above it where
/// they were drawn. The detail kept 57.5 px there, too short for the
/// frame and the line, and the note once lay `gap_1` beneath the actions
/// in every narrow window, 3.5 px higher at 13 pt than beside the list.
/// At 13 pt the list and the gap keep their heights.
#[gpui_kit::test]
async fn the_stacked_detail_holds_review_restore_and_its_note(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    two_stashes(repo.path());
    let (host, _root, cx) = window(cx, &repo);
    // Stashes otherwise slides in on a wall-clock animation, which moves
    // the whole dialog between the frames compared below.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.simulate_resize(size(px(461.), px(490.)));
    let slack = px(0.5);
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        git_identity(
            repo.path(),
            &["merge", "-q", "--no-commit", "--no-ff", "side"],
        );
        let browser = open_selected_stash(&host, &repo, cx).await;
        draw(cx);
        let scroll = browser.read_with(cx, |browser, _| browser.detail.scroll().clone());
        assert_eq!(
            scroll.offset(),
            Point::default(),
            "{text} pt: nothing scrolled"
        );
        let (room, line, rem) = cx.update(|window, cx| {
            (
                appearance::button_ring_room(cx),
                image_compare::text_line(appearance::ui_text(10.), window),
                window.rem_size(),
            )
        });
        let [list, gap, view, actions, note] = [
            "stash-list-panel",
            "stash-stack-gap",
            "stash-detail",
            "stash-actions",
            "stash-restore-note",
        ]
        .map(|name| cx.debug_bounds(name).expect(name));
        let held = room * 2. + appearance::ui_size(28.) + rem * 0.5 + line;
        assert!(
            view.size.height >= held - slack,
            "{text} pt: the detail's view {view:?} holds Review restore… and its line, {held:?}"
        );
        let beneath = cx.update(|window, _| window.pixel_snap(rem * 0.5));
        assert!(
            (note.top() - actions.bottom() - beneath).abs() < slack,
            "{text} pt: the note {note:?} lies gap_2, {beneath:?}, beneath the actions \
             {actions:?}, as beside the list"
        );
        if text == 13 {
            assert!(
                (list.size.height - appearance::ui_size(140.)).abs() < slack
                    && (gap.size.height - rem * 0.75).abs() < slack,
                "13 pt: the list {list:?} and the gap {gap:?} keep their heights"
            );
        } else {
            assert!(
                list.size.height < appearance::ui_size(140.) - slack
                    && list.size.height >= StashBrowser::stacked_list_minimum() - slack
                    && gap.size.height >= rem * 0.25 - slack,
                "18 pt: the room comes from the list's spare height {list:?} and the gap {gap:?}"
            );
        }
        // Refused for the paused merge, from the keyboard: the refusal
        // takes the note's place, revealed with Review restore…. Only
        // the detail scrolls, as Tab brings Review restore… into its
        // view and the refusal follows: the dialog's content, the list
        // above it and the gap stay where they were drawn.
        press_review_restore(&browser, cx);
        recovery_lands(&host, cx);
        assert_eq!(
            ["stash-list-panel", "stash-stack-gap"].map(|name| cx.debug_bounds(name)),
            [Some(list), Some(gap)],
            "{text} pt: nothing but the detail scrolled"
        );
        let [restore, note, view] = [
            "restore-saved-stash",
            "stash-restore-refusal",
            "stash-detail",
        ]
        .map(|name| cx.debug_bounds(name).expect(name));
        assert!(
            note.top() >= restore.bottom(),
            "{text} pt: the refusal {note:?} lies on its own line beneath Review restore… {restore:?}"
        );
        assert!(
            restore.top() - room >= view.top() - slack
                && note.top() + line <= view.bottom() - room + slack,
            "{text} pt: Review restore… {restore:?} and the refusal's first line {note:?} \
             lie whole in the detail's view {view:?}"
        );
        cx.update(|window, cx| window.close_all_dialogs(cx));
        draw(cx);
        git_identity(repo.path(), &["merge", "--abort"]);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// In a 461 × 490 half tile, at 13 and 18 pt, with a stash selected,
/// every Tab stop of the Stashes dialog draws its ring whole and in view:
/// the detail scrolls the control the keyboard moves onto into view with
/// its ring, as the dialogs' lists do. Its group, mode and restore
/// controls once stayed below the detail's fold, drawing no ring.
#[gpui_kit::test]
async fn a_narrow_stash_detail_shows_every_stop_whole(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "edited\n").unwrap();
    git(
        repo.path(),
        &[
            "stash",
            "push",
            "--include-untracked",
            "-m",
            "kept for later",
        ],
    );
    let (host, root, cx) = window(cx, &repo);
    gitturtle_ui::test_support::sweep::prepare_window(cx);
    cx.simulate_resize(size(px(461.), px(490.)));
    let focus = root.read_with(cx, |root, _| root.focus.clone());
    let mut failures = Vec::new();
    for interface in gitturtle_ui::test_support::sweep::SIZES {
        gitturtle_ui::test_support::sweep::interface_size(cx, interface);
        let browser = open_stash_browser(&host, &repo, cx);
        let row = cx
            .debug_bounds("saved-stash-row-0")
            .expect("the saved stash is drawn");
        // A click focuses the list; Home selects the stash from the
        // keyboard, as a person walking it with keys would.
        cx.simulate_click(row.center(), Modifiers::none());
        cx.simulate_keystrokes("home");
        StashBrowser::lands(&browser, cx);
        assert!(
            cx.debug_bounds("stash-area-0").is_some(),
            "the selected stash's inspection is drawn"
        );
        drop(browser);
        gitturtle_ui::test_support::sweep::walk_root(
            &focus,
            cx,
            "Stashes",
            interface,
            &mut failures,
        );
        gitturtle_ui::test_support::sweep::close_dialogs(cx, "Stashes", interface, &mut failures);
    }
    gitturtle_ui::test_support::sweep::assert_whole(failures);
}

/// Stashes' footer buttons stand on the compact frame (`button_frame`),
/// as Drop… beside Review restore… does: Review restore…, Drop… and the
/// dialog's Close are each the frame's 28 px at the interface size, at 13
/// and 18 pt, beside the list and stacked beneath it. Review restore…, a
/// small kit Button, stood 19.5 px beside Drop…'s 28 at 13 pt, and Close,
/// the kit's own, 26 px.
#[gpui_kit::test]
async fn the_footer_buttons_stand_on_the_compact_frame(cx: &mut gpui::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    two_stashes(repo.path());
    let (host, _root, cx) = window(cx, &repo);
    let mut failures = Vec::new();
    for (width, height) in [(1480., 980.), (461., 490.)] {
        cx.simulate_resize(size(px(width), px(height)));
        for text in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
            let stashes = open_stash_browser(&host, &repo, cx);
            landed(&stashes, cx, "saved-stash-row-0");
            let row = cx.debug_bounds("saved-stash-row-0").expect("first stash");
            cx.simulate_click(row.center(), Modifiers::none());
            landed(&stashes, cx, "restore-saved-stash");
            draw(cx);
            let frame = appearance::ui_size(28.);
            for control in [
                "restore-saved-stash",
                "drop-saved-stash",
                "dialog-ok: Close",
            ] {
                let at = format!("{control} at {text} pt in {width} × {height}");
                match cx.debug_bounds(control) {
                    None => failures.push(format!("{at}: not drawn")),
                    // Snapped to the test window's 2× device pixels.
                    Some(drawn) if (drawn.size.height - frame).abs() > px(0.5) => {
                        failures.push(format!(
                            "{at}: {:?} tall, not the frame's {frame:?}",
                            drawn.size.height
                        ))
                    }
                    Some(_) => {}
                }
            }
            drop(stashes);
            cx.update(|window, cx| window.close_all_dialogs(cx));
            draw(cx);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    assert!(failures.is_empty(), "{failures:#?}");
}
