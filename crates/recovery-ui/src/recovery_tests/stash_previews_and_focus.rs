use super::*;
use ::core::prelude::v1::test;

/// The control `open` of a stashed side, its open control or another of
/// its header's, lies in the side's own header, `list` drawn as
/// `region`, and in the Stashes detail around it, `detail`
/// (`system_preview::SideHeader::within`). With the
/// detail scrolled to its top, away from the comparison, focus moves
/// onto the control: through the header's list with the region showing
/// the control, or, where `next` names the control after it, by
/// Shift+Tab from that control with the region scrolled to its end,
/// away from the open control, and the detail away from the region, so
/// both containers scroll. The detail then holds focus, and in every
/// frame painted after focus moves, the first included, the control lies
/// whole with its ring in the detail's view and in the region's.
#[cfg(target_os = "linux")]
fn assert_the_detail_reveals_an_open_control(
    cx: &mut VisualTestContext,
    at: &str,
    (detail, list): (&FocusReveal, &FocusReveal),
    region: &'static str,
    (id, open): &Control,
    next: Option<&Control>,
) {
    let room = cx.read(appearance::button_ring_room);
    let slack = px(0.01);
    let within = |ring: Bounds<Pixels>, view: Bounds<Pixels>| {
        ring.top() + slack >= view.top() && ring.bottom() <= view.bottom() + slack
    };
    let whole = |cx: &mut VisualTestContext, container: &'static str| {
        within(rendered(cx, open).dilate(room), rendered(cx, container))
    };
    list.reveal_next_focus();
    let first = next.map_or(id, |(next, _)| next);
    cx.update(|window, cx| list.focus(first.clone(), cx).focus(window, cx));
    draw(cx);
    cx.update(|window, cx| {
        if next.is_none() {
            window.blur(cx);
        }
        detail.scroll().set_offset(point(px(0.), px(0.)));
        window.refresh();
    });
    draw(cx);
    if next.is_some() {
        // The region scrolls to its end, away from the control. The
        // detail's scroll above moved the region whole and revealed
        // nothing in it, so the order of the two scrolls does not
        // matter (`focus_reveal`'s `Observation`).
        cx.update(|window, _| {
            let end = list.scroll().max_offset().y;
            list.scroll().set_offset(point(px(0.), -end));
            window.refresh();
        });
        draw(cx);
        // The region's scroll moves the control, which it clips, so the
        // detail is away from the region itself.
        let away = !within(rendered(cx, region), rendered(cx, "stash-detail"));
        assert!(
            !whole(cx, region) && away,
            "{at}: {region} does not show {open} whole, and at its top the detail does not \
             show {region} whole"
        );
    } else {
        assert!(
            !whole(cx, "stash-detail") && whole(cx, region),
            "{at}: at its top, the detail does not show {open} whole, and {region} does"
        );
    }
    detail.take_painted();
    list.take_painted();
    if next.is_some() {
        cx.simulate_keystrokes("shift-tab");
    } else {
        detail.reveal_next_focus();
        list.reveal_next_focus();
        cx.update(|window, cx| list.focus(id.clone(), cx).focus(window, cx));
    }
    draw(cx);
    assert_eq!(
        cx.update(|window, _| list.focused(window)).as_ref(),
        Some(id),
        "{at}: focus is on {open}"
    );
    assert!(
        cx.update(|window, cx| detail.holds_focus(window, cx)),
        "{at}: the detail holds focus on {open}"
    );
    for (container, name) in [(detail, "stash-detail"), (list, region)] {
        let frames = container.take_painted();
        assert!(!frames.is_empty(), "{at}: {name} paints");
        for (index, frame) in frames.iter().enumerate() {
            let ring = frame
                .control
                .unwrap_or_else(|| panic!("{at}: frame {index} of {name} draws {open}"))
                .dilate(room);
            assert!(
                within(ring, frame.viewport),
                "{at}: frame {index} of {} paints {open} with its ring, {ring:?}, \
                 outside {name}, {:?}",
                frames.len(),
                frame.viewport
            );
        }
        assert!(whole(cx, name), "{at}: {name} shows {open} whole");
    }
}

/// A stashed 3D model's header controls, the camera's, the views' and
/// the link, are the Stashes detail's controls too, as its open control
/// is: stacked beneath the list at 18 pt in a 461 × 490 window, with
/// the detail scrolled to its top, away from the comparison, focus moved
/// onto each shows it whole with its ring in the detail and in the
/// header's region from the first frame, the detail holding focus
/// ([`assert_the_detail_reveals_an_open_control`]). Only the open
/// control was the detail's, so focus on the others left the detail
/// where it was, the control below its fold.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_models_controls_are_the_details(cx: &mut gpui_kit::TestAppContext) {
    use control;
    let fixture = tempfile::tempdir().unwrap();
    let model = |scale: &str| format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n");
    let shape = (
        "shape.obj",
        model("2").into_bytes(),
        model("1").into_bytes(),
    );
    let (_host, _root, browser, cx) = stashed(
        cx,
        fixture.path(),
        &[shape],
        (461., 490., 18),
        (0, "model-side-1/header"),
    );
    let view = browser.entity_id();
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    let list = cx
        .update(|_, cx| system_preview::side_header(view, "model-side-1", cx))
        .expect("After's header");
    for camera in [
        control("model-camera", 5),
        control("model-camera", 9),
        control("model-views", 1),
        control("model-link", 1),
    ] {
        assert_the_detail_reveals_an_open_control(
            cx,
            &format!("{} at 18 pt in 461 × 490", camera.1),
            (&detail, &list),
            "model-side-1/header",
            &camera,
            None,
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Focus on a stashed 3D model's canvas, which the comparison draws with
/// a focus handle of its own that the detail's reveal does not know,
/// moves to the stash list as Refresh clears the inspection, as it does
/// from any of the inspection's controls
/// ([`StashBrowser::release_inspection_focus`]). The release once asked
/// only the controls the detail and the footer listed, so focus stayed
/// on a canvas no frame drew again.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_cleared_inspection_takes_focus_off_a_stashed_models_canvas(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let model = |scale: &str| format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n");
    let shape = (
        "shape.obj",
        model("2").into_bytes(),
        model("1").into_bytes(),
    );
    let (_host, _root, browser, cx) = stashed(
        cx,
        fixture.path(),
        &[shape],
        (1480., 980., 13),
        (0, "model-canvas-1"),
    );
    let canvas = cx
        .debug_bounds("model-canvas-1")
        .expect("the model's canvas is drawn");
    cx.simulate_click(canvas.center(), Modifiers::none());
    draw(cx);
    let (list, files, detail) = browser.read_with(cx, |this, _| {
        (
            this.stash_focus.clone(),
            this.file_focus.clone(),
            this.detail.clone(),
        )
    });
    let (focused, listed) =
        cx.update(|window, cx| (window.focused(cx), detail.holds_focus(window, cx)));
    assert!(
        focused
            .as_ref()
            .is_some_and(|focus| *focus != list && *focus != files)
            && !listed,
        "the click focuses the canvas, a control the detail does not list"
    );
    let held = browser.read_with(cx, |this, _| this.metadata.hold());
    cx.update(|window, cx| browser.update(cx, |this, cx| this.load_page(0, window, cx)));
    draw(cx);
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "the list takes focus from the canvas while it is read"
    );
    drop(held);
    StashBrowser::lands(&browser, cx);
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "and keeps it once the list lands"
    );
}

/// A stashed 3D model's canvas, focused from the keyboard, keeps its
/// accent ring while the pointer moves over it and away, at 13 pt in a
/// 1,480 × 980 window, as Compare's does: the detail's opener carries the
/// window's focus ring (`Opener::ringed_by`), which the canvas asks.
/// Without it, the canvas drew no ring at all in Stashes.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_models_canvas_keeps_its_ring_while_the_pointer_moves(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let model = |scale: &str| format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n");
    let shape = (
        "shape.obj",
        model("2").into_bytes(),
        model("1").into_bytes(),
    );
    let (_host, _root, browser, cx) = stashed(
        cx,
        fixture.path(),
        &[shape],
        (1480., 980., 13),
        (0, "model-canvas-1"),
    );
    let app = browser
        .read_with(cx, |browser, _| browser.owner.upgrade())
        .expect("the window's app");
    gitturtle_ui::test_support::sweep::prepare(&app, cx);
    assert_the_canvas_keeps_its_ring(cx, "model-canvas-1", "Stashes");
}

/// A stashed PDF's page arrows and page number are the Stashes detail's
/// controls too, as its open control is: stacked beneath the list at
/// 18 pt in a 461 × 490 window, with the detail scrolled to its top,
/// away from the comparison, focus moved onto each of either side's
/// shows it whole with its ring in the detail and in the header's region
/// from the first frame, the detail holding focus
/// ([`assert_the_detail_reveals_an_open_control`]). Only the open
/// control was the detail's, so focus on the others left the detail
/// where it was, the control below its fold.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_pdfs_page_controls_are_the_details(cx: &mut gpui_kit::TestAppContext) {
    use control;
    use draw;
    let fixture = tempfile::tempdir().unwrap();
    let pdf = |text: &str| {
        format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n").into_bytes()
    };
    let document = ("document.pdf", pdf("first"), pdf("second"));
    let (_host, _root, browser, cx) = stashed(
        cx,
        fixture.path(),
        &[document],
        (461., 490., 18),
        (0, "system-preview-1"),
    );
    // The second of three pages, so both arrows step.
    browser.update(cx, |browser, cx| {
        let Some(crate::host::ReviewContent::Rich(preview)) = browser.content.as_deref() else {
            panic!("a changed PDF is a document comparison");
        };
        browser.content = Some(Arc::new(pdf_view::test_support::paged_comparison_at(
            preview, 3, 1,
        )));
        cx.notify();
    });
    draw(cx);
    pdf_view::test_support::drain_pages();
    draw(cx);
    let view = browser.entity_id();
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    for (side, name) in [(0, "pdf-side-0"), (1, "pdf-side-1")] {
        let list = cx
            .update(|_, cx| system_preview::side_header(view, name, cx))
            .expect("the side's header");
        let region: &'static str = format!("{name}/header").leak();
        for page in ["pdf-back", "pdf-forward", "pdf-page-number"] {
            let page = control(page, side);
            assert_the_detail_reveals_an_open_control(
                cx,
                &format!("{} at 18 pt in 461 × 490", page.1),
                (&detail, &list),
                region,
                &page,
                None,
            );
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A side header's region keeps where the person scrolled it when the
/// Stashes detail around it scrolls after a key input: stacked beneath
/// the list at 18 pt in a 461 × 490 window, with Tab on one of a
/// stashed model's header controls and the region scrolled away from
/// it, scrolling the detail, which moves the region but changes neither
/// focus nor the region's size, leaves the region where it was: whether
/// the region shows the control cut or whole with its ring's room cut,
/// which a frame counts as shown and a resize would reveal. Judged by
/// where the region lay in the window, which the detail's scroll moves,
/// the region scrolled back to its focused control, since GPUI keeps
/// the keyboard as the last input through a trackpad's scroll.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_side_header_keeps_its_scroll_as_the_detail_scrolls(cx: &mut gpui_kit::TestAppContext) {
    use control;

    let fixture = tempfile::tempdir().unwrap();
    let model = |scale: &str| format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n");
    let shape = (
        "shape.obj",
        model("2").into_bytes(),
        model("1").into_bytes(),
    );
    let (_host, _root, browser, cx) = stashed(
        cx,
        fixture.path(),
        &[shape],
        (461., 490., 18),
        (0, "model-side-1/header"),
    );
    let view = browser.entity_id();
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    let list = cx
        .update(|_, cx| system_preview::side_header(view, "model-side-1", cx))
        .expect("After's header");
    let region = "model-side-1/header";
    let room = cx.read(appearance::button_ring_room);
    let (before, (id, camera)) = (control("model-camera", 5), control("model-camera", 6));
    // Tab onto the camera's second control, from its first.
    list.reveal_next_focus();
    cx.update(|window, cx| list.focus(before.0.clone(), cx).focus(window, cx));
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        cx.update(|window, _| list.focused(window)),
        Some(id),
        "Tab moves onto {camera}"
    );
    let slack = px(0.01);
    let whole = |cx: &mut VisualTestContext| {
        let (ring, view) = (rendered(cx, camera).dilate(room), rendered(cx, region));
        ring.top() + slack >= view.top() && ring.bottom() <= view.bottom() + slack
    };
    assert!(whole(cx), "Tab reveals {camera} in {region}");
    // The person scrolls the region away from the focused control.
    let end = list.scroll().max_offset().y;
    assert!(end > px(0.), "{region} scrolls at 18 pt in 461 × 490");
    for offset in [px(0.), -end] {
        cx.update(|window, _| {
            list.scroll().set_offset(point(px(0.), offset));
            window.refresh();
        });
        draw(cx);
        if !whole(cx) {
            break;
        }
    }
    assert!(!whole(cx), "{region} is scrolled away from {camera}");
    let away = list.scroll().offset();
    // The detail scrolls without a key or the pointer moving.
    let scroll_detail = |cx: &mut VisualTestContext| {
        let at = rendered(cx, region).origin;
        let shown = detail.scroll().offset().y;
        let reach = detail.scroll().max_offset().y;
        let step = if shown < -reach / 2. {
            px(20.)
        } else {
            px(-20.)
        };
        cx.update(|window, _| {
            detail.scroll().set_offset(point(px(0.), shown + step));
            window.refresh();
        });
        draw(cx);
        assert_ne!(
            rendered(cx, region).origin,
            at,
            "the detail's scroll moves {region}"
        );
        assert!(
            cx.update(|window, _| window.last_input_was_keyboard()),
            "the last input is still Tab"
        );
    };
    scroll_detail(cx);
    assert_eq!(
        list.scroll().offset(),
        away,
        "{region} stays where it was scrolled"
    );

    // Scrolled by less than its ring's room, the control still lies
    // whole in the region, so the frame counts it as shown, and only
    // the region's unchanged size keeps the detail's scroll from
    // revealing it: judged by where the region lay, that scroll moved
    // the region back by the rest of the ring's room.
    let (control, view) = (rendered(cx, camera), rendered(cx, region));
    let offset = list.scroll().offset().y;
    let near = [
        offset + (view.top() + room / 2. - control.top()),
        offset + (view.bottom() - room / 2. - control.bottom()),
    ]
    .into_iter()
    .find(|near| *near <= px(0.) && *near >= -end)
    .unwrap_or_else(|| panic!("{region} scrolls {camera} within its ring's room of an edge"));
    cx.update(|window, _| {
        list.scroll().set_offset(point(px(0.), near));
        window.refresh();
    });
    draw(cx);
    let (control, view) = (rendered(cx, camera), rendered(cx, region));
    assert!(
        control.top() + slack >= view.top()
            && control.bottom() <= view.bottom() + slack
            && !whole(cx),
        "{camera} {control:?} lies whole in {region} {view:?}, its ring's room cut"
    );
    let near = list.scroll().offset();
    scroll_detail(cx);
    assert_eq!(
        list.scroll().offset(),
        near,
        "{region} stays where it was scrolled, {camera} whole in it"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A window shrunk until the Stashes detail cuts the control the
/// keyboard left focus on shows it whole again in the frames after the
/// resize: stacked beneath the list at 18 pt, with Tab on Review
/// restore… at the detail's foot in a 461 × 640 window and the pointer
/// since moved, as it is to drag the window's edge, the window shrunk
/// to 461 × 490 shows it whole with its ring. A control the person had
/// scrolled out of view is left there: only a cut the resize makes is
/// revealed. Judged only on a key being the last input, a resize after
/// the pointer moved left the focused control cut.
#[gpui_kit::test]
async fn a_resize_that_cuts_the_focused_control_reveals_it(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "first\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
    std::fs::write(repo.path().join("notes.txt"), "second\n").unwrap();
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(640.)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    let room = cx.read(appearance::button_ring_room);
    let slack = px(0.01);
    let whole = |cx: &mut VisualTestContext| {
        let ring = rendered(cx, "restore-saved-stash").dilate(room);
        let view = rendered(cx, "stash-detail");
        ring.top() + slack >= view.top() && ring.bottom() <= view.bottom() + slack
    };
    let pointer_moves = |cx: &mut VisualTestContext| {
        let list = rendered(cx, "stash-list").center();
        cx.simulate_mouse_move(list, None, Modifiers::default());
        draw(cx);
    };
    tab_to(&browser, "restore-saved-stash", cx);
    draw(cx);
    assert!(whole(cx), "Tab reveals Review restore…");

    // Scrolled out of view by the person, it stays out of view.
    pointer_moves(cx);
    cx.update(|window, _| {
        detail.scroll().set_offset(point(px(0.), px(0.)));
        window.refresh();
    });
    draw(cx);
    assert!(
        !whole(cx),
        "at its top the detail does not show Review restore… whole"
    );
    cx.simulate_resize(size(px(461.), px(600.)));
    draw(cx);
    assert_eq!(
        detail.scroll().offset().y,
        px(0.),
        "a resize leaves a control the person scrolled away from where it is"
    );

    // Shown whole, it is shown whole again once a resize cuts it.
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        cx.update(|window, _| detail.focused(window)),
        Some("restore-saved-stash".into()),
        "Tab returns to Review restore…"
    );
    assert!(whole(cx), "Tab reveals Review restore… again");
    pointer_moves(cx);
    let foot = rendered(cx, "restore-saved-stash").bottom();
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    assert!(
        rendered(cx, "stash-detail").bottom() < foot,
        "the smaller window's detail ends above where Review restore… lay"
    );
    assert_eq!(
        cx.update(|window, _| detail.focused(window)),
        Some("restore-saved-stash".into()),
        "focus stays on Review restore…"
    );
    assert!(
        whole(cx),
        "the resize reveals Review restore… whole with its ring"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A window whose edge is dragged keeps the focused control whole
/// through every step of the drag, not only its first: stacked beneath
/// the list at 18 pt, with Tab on Review restore… at the foot of the
/// Stashes detail and the pointer since moved, the window shrinks from
/// 461 × 640 to 461 × 490 in 15 px steps, each step's next resize laid
/// out before the frame that shows that step's reveal is drawn. Judged
/// at the offset its frame was painted at, before the reveal it
/// requested had applied, the step counted Review restore… as cut, so
/// the next resize revealed nothing and left it cut for the rest of the
/// drag.
///
/// GPUI's test build draws a dirty window as soon as its effects are
/// flushed, so a resize's reveal is always drawn before the next resize
/// arrives. Each step is sequenced by hand instead: one update resizes
/// the window and draws that frame, which requests its reveal, and
/// queues the next resize behind the reveal, so the next frame is laid
/// out at the smaller size with the reveal applied but never drawn at
/// the size it was made for. The test shows that the reveal holds
/// across such frames; it cannot show how a platform paces a real
/// drag's resizes against its frames, which a native drag settles.
#[gpui_kit::test]
async fn a_dragged_window_keeps_the_focused_control_whole_at_every_step(
    cx: &mut gpui_kit::TestAppContext,
) {
    use Painted;
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "first\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
    std::fs::write(repo.path().join("notes.txt"), "second\n").unwrap();
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(640.)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    let room = cx.read(appearance::button_ring_room);
    let slack = px(0.01);
    let whole = move |control: Bounds<Pixels>, view: Bounds<Pixels>| {
        let ring = control.dilate(room);
        ring.top() + slack >= view.top() && ring.bottom() <= view.bottom() + slack
    };
    let cut = |frame: &Painted| {
        !frame
            .control
            .is_some_and(|control| whole(control, frame.viewport))
    };
    tab_to(&browser, "restore-saved-stash", cx);
    draw(cx);
    assert!(
        whole(
            rendered(cx, "restore-saved-stash"),
            rendered(cx, "stash-detail")
        ),
        "Tab reveals Review restore…"
    );
    // The pointer moves, as it does to drag the window's edge.
    let list = rendered(cx, "stash-list").center();
    cx.simulate_mouse_move(list, None, Modifiers::default());
    draw(cx);
    let mut height: f32 = 640.;
    let mut held = 0;
    while height > 490. {
        let (step, next) = (height - 15., (height - 30.).max(490.));
        detail.take_painted();
        cx.update(|window, cx| {
            window.resize(size(px(461.), px(step)));
            window.bounds_changed(cx);
            window.draw(cx).clear(cx);
            window.defer(cx, move |window, cx| {
                window.resize(size(px(461.), px(next)));
                window.bounds_changed(cx);
            });
        });
        draw(cx);
        let frames = detail.take_painted();
        // The step's frame cut Review restore…, and the next resize cut
        // it again before the step's reveal was drawn.
        if let [stepped, resized, ..] = frames.as_slice()
            && cut(stepped)
            && cut(resized)
            && resized.viewport.size.height < stepped.viewport.size.height
        {
            held += 1;
        }
        assert_eq!(
            cx.update(|window, _| detail.focused(window)),
            Some("restore-saved-stash".into()),
            "at 461 × {next} focus stays on Review restore…"
        );
        assert!(
            whole(
                rendered(cx, "restore-saved-stash"),
                rendered(cx, "stash-detail")
            ),
            "dragged to 461 × {next}, the window shows Review restore… whole with its \
             ring: {frames:?}"
        );
        height = next;
    }
    assert!(
        held > 0,
        "a step's next resize cut Review restore… before the step's reveal was drawn"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The Stashes detail's fades never lie over the ring of the control
/// focus is on, as every cue whose controls a reveal scrolls into view
/// (`tags::ScrollCue::revealing`): stacked beneath the list at 13 and
/// 18 pt, in a 461 px wide window at the height where the detail is too
/// short for a thumb that moves (461 × 490 at 18 pt), so it fades the
/// edges its content continues past, Tab through the detail's controls
/// reveals each, some at an edge where a whole fade would lie, and no
/// frame paints a fade band over the focused control's ring. The
/// detail's cue once took no notice of focus, and its fade lay over the
/// ring of a control the keyboard had just revealed at its edge.
#[gpui_kit::test]
async fn the_stashes_detail_fades_stop_short_of_the_focused_ring(
    cx: &mut gpui_kit::TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    std::fs::write(repo.path().join("notes.txt"), "first\n").unwrap();
    git(repo.path(), &["add", "notes.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
    std::fs::write(repo.path().join("notes.txt"), "second\n").unwrap();
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, _root, cx) = window(cx, &repo);
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let file = cx.debug_bounds("stash-file-0").unwrap();
    cx.simulate_click(file.center(), Modifiers::none());
    landed(&browser, cx, "stash-comparison");
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    let slack = px(0.01);
    for text in [13, 18] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        let room = cx.read(appearance::button_ring_room);
        // The tallest window, from 461 × 490 down, whose detail fades.
        let floor = (0..20)
            .map(|step| 490. - 10. * step as f32)
            .find(|height| {
                cx.simulate_resize(size(px(461.), px(*height)));
                draw(cx);
                let list = detail.scroll().bounds();
                list.size.height - room * 2. < SHORTEST_SCROLL_TRACK
                    && detail.scroll().max_offset().y > px(0.)
            })
            .unwrap_or_else(|| panic!("{text} pt: the detail fades in a window 461 px wide"));
        let at = format!("{text} pt in 461 × {floor}");
        let fade = cx
            .update(|_, _| appearance::ui_size(8.))
            .min(detail.scroll().bounds().size.height / 4.);
        cx.update(|window, cx| {
            let list = browser.read(cx).stash_focus.clone();
            window.focus(&list, cx);
        });
        draw(cx);
        let mut at_edge = 0;
        for step in 0..16 {
            cx.simulate_keystrokes("tab");
            draw(cx);
            let Some(control) = cx.update(|window, cx| detail.focused_bounds(window, cx)) else {
                continue;
            };
            let ring = control.dilate(room);
            let list = detail.scroll().bounds();
            let scrolled = -detail.scroll().offset().y;
            let reach = detail.scroll().max_offset().y;
            if (scrolled > px(0.5) && ring.top() < list.top() + fade)
                || (scrolled < reach - px(0.5) && ring.bottom() > list.bottom() - fade)
            {
                at_edge += 1;
            }
            let (top, bottom) = painted_fades(cx, list);
            assert!(
                top.is_none_or(|top| {
                    list.top() + top <= ring.top() + slack || ring.bottom() <= list.top()
                }) && bottom.is_none_or(|bottom| {
                    list.bottom() - bottom >= ring.bottom() - slack || ring.top() >= list.bottom()
                }),
                "{at}, Tab {step}: the fades {top:?} and {bottom:?} of the detail {list:?} \
                 lie over the focused control's ring {ring:?}"
            );
        }
        assert!(
            at_edge > 0,
            "{at}: Tab reveals a control within a fade's height of an edge"
        );
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The saved files cue their overflow as the detail around them does
/// (`tags::ScrollCue`): at 13 and 18 pt in a 1000 × 680 window, each
/// size applied as Settings applies it (`assert_scroll_cue`,
/// `assert_no_scroll_cue` and the gutter's check below each call
/// `tags::tests::set_interface_text_size` for both), eleven
/// unstaged files overflow their box, which shows a scrollbar in a
/// gutter at the rows' right, its thumb following their scroll and
/// covering no row, and the one staged file fits, drawing none, its row
/// keeping the box's whole width. Eleven files once had only a row cut
/// at the box's foot to say more lay below. The files' scroll reaches
/// exactly into the cue's gutter (`ScrollCue::gutter`), so the track
/// runs along its right edge and each row ends where the gutter begins:
/// the list once copied the gutter's sum, which could drift from the
/// cue's.
#[gpui_kit::test]
async fn the_saved_files_cue_their_overflow(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let names: Vec<_> = (0..12)
        .map(|index| format!("file-{index:02}.txt"))
        .collect();
    for name in &names {
        std::fs::write(repo.path().join(name), "first\n").unwrap();
        git(repo.path(), &["add", name]);
    }
    git(repo.path(), &["commit", "--quiet", "-m", "Add them"]);
    for name in &names {
        std::fs::write(repo.path().join(name), "second\n").unwrap();
    }
    git(repo.path(), &["add", &names[0]]);
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let scroll = browser.read_with(cx, |browser, _| {
        browser.file_scroll.0.borrow().base_handle.clone()
    });
    browser.update(cx, |browser, cx| {
        browser.choose_area(StashArea::Unstaged, cx)
    });
    draw(cx);
    assert_eq!(
        browser.read_with(cx, |browser, _| browser.files().len()),
        11,
        "eleven unstaged files"
    );
    assert_scroll_cue(
        cx,
        &root,
        &scroll,
        "stash-file-rows",
        px(0.),
        &["stash-file-0", "stash-file-1", "stash-file-2"],
    );
    let gutter = ScrollCue::gutter();
    for size in [13, 18] {
        set_interface_text_size(cx, &root, size);
        assert!(
            scroll.max_offset().y > px(0.),
            "at {size} pt the eleven files overflow their box"
        );
        let (list, rows) = (scroll.bounds(), rendered(cx, "stash-file-rows"));
        let row = rendered(cx, "stash-file-0");
        assert!(
            (list.right() - rows.right()).abs() < px(0.01)
                && (rows.right() - gutter - row.right()).abs() < px(0.01),
            "at {size} pt the files' scroll {list:?} spans the cue's {gutter:?} gutter \
             in {rows:?}, beside the row {row:?}"
        );
    }
    set_interface_text_size(cx, &root, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
    browser.update(cx, |browser, cx| browser.choose_area(StashArea::Staged, cx));
    draw(cx);
    assert_no_scroll_cue(cx, &root, "stash-file-rows", px(0.), &["stash-file-0"]);
}

/// A stashed 3D model and PDF, at the floor the Stashes dialog keeps
/// its comparison (a scaled 120 px), keep each side's own header at its
/// floor, one control whole with the larger of its ring's room and the
/// header's padding above and below, beneath which the model or page
/// gives way, and Tab reveals each of the header's controls whole with
/// its ring there, at 13 and 18 pt in a 1000 × 560 window with the
/// detail scrolled to the comparison; the PDF's sides take the narrowest
/// form, which at 13 pt fits whole on one 34 px line beneath that floor
/// and is shown unscrolled. The floor once counted the ring's
/// room and the padding together, about 6 px more than either needed.
/// Each side's open control is the detail's too: with the detail
/// scrolled away from the comparison, stacked in a 461 × 490 window and,
/// for the model, in the wide one, focus moved onto it through its
/// header, and at 18 pt Shift+Tab onto it with the header's region
/// scrolled away from it, shows it whole in both from the first frame,
/// the detail holding focus
/// ([`assert_the_detail_reveals_an_open_control`]). The detail once
/// revealed it where the last frame drew it, before the region scrolled,
/// so that first frame painted it below the detail's edge.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_stashed_side_header_keeps_its_floor(cx: &mut gpui_kit::TestAppContext) {
    use system_preview::test_support::{Shown, assert_a_header_keeps_its_floor};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pdf =
        |text: &str| format!("%PDF-1.4\n% {text}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n");
    let document = repo.path().join("document.pdf");
    let model = repo.path().join("shape.obj");
    for (text, scale) in [("first", "2"), ("second", "1")] {
        std::fs::write(&document, pdf(text)).unwrap();
        std::fs::write(
            &model,
            format!("v 0 0 0\nv {scale} 0 0\nv 0 {scale} 0\nf 1 2 3\n"),
        )
        .unwrap();
        if text == "first" {
            git(repo.path(), &["add", "document.pdf", "shape.obj"]);
            git(repo.path(), &["commit", "--quiet", "-m", "Add them"]);
        }
    }
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, root, cx) = window(cx, &repo);
    cx.update(|_, cx| appearance::ThemeChoice::Midnight.apply(None, cx));
    cx.simulate_resize(size(px(1000.), px(560.)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-1");
    // The detail scrolls; at its end the comparison is in view.
    let to_the_comparison = |cx: &mut VisualTestContext| {
        let middle = cx.debug_bounds("stash-detail").unwrap().center();
        scroll_down(cx, middle, ScrollDelta::Pixels(point(px(0.), px(-10_000.))));
        draw(cx);
    };
    let view = browser.entity_id();
    let detail = browser.read_with(cx, |browser, _| browser.detail.clone());
    // Each side's open control with the detail scrolled away from the
    // comparison, in each of `windows` where the detail's top leaves it
    // out of view: as the window is, and stacked in a narrow one. At
    // 18 pt, where the header's region scrolls, also by Shift+Tab from
    // `next` with the region scrolled away from it.
    let in_the_detail = |cx: &mut VisualTestContext,
                         text: u8,
                         windows: &[(f32, f32)],
                         name: &'static str,
                         (open, next): (&Control, &Control)| {
        let list = cx
            .update(|_, cx| system_preview::side_header(view, name, cx))
            .expect("the side's header");
        let region: &'static str = format!("{name}/header").leak();
        for &(width, height) in windows {
            cx.simulate_resize(size(px(width), px(height)));
            draw(cx);
            let at = format!("{} in {width} × {height} at {text} pt", open.1);
            assert_the_detail_reveals_an_open_control(
                cx,
                &at,
                (&detail, &list),
                region,
                open,
                None,
            );
            if text == 18 {
                assert_the_detail_reveals_an_open_control(
                    cx,
                    &format!("Shift+Tab onto {at}"),
                    (&detail, &list),
                    region,
                    open,
                    Some(next),
                );
            }
        }
        cx.simulate_resize(size(px(1000.), px(560.)));
        draw(cx);
    };
    let mut cameras = vec![control("model-external", 1)];
    cameras.extend((5..10).map(|index| control("model-camera", index)));
    cameras.extend([control("model-views", 1), control("model-link", 1)]);
    // The stash's files in path order: the document, then the model.
    let file = cx.debug_bounds("stash-file-1").unwrap();
    cx.simulate_click(file.center(), Modifiers::none());
    landed(&browser, cx, "model-side-1/header");
    for (text, floor) in [(13, 34.), (18, 48.)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        to_the_comparison(cx);
        assert_a_header_keeps_its_floor(
            cx,
            &format!("the stashed model's After at {text} pt"),
            (view, "model-side-1"),
            (px(floor), Shown::Floor),
            &control("model-source", 1),
            &cameras,
        );
        let windows = [(1000., 560.), (461., 490.)];
        let open = (&cameras[0], &cameras[1]);
        in_the_detail(cx, text, &windows, "model-side-1", open);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    let middle = cx.debug_bounds("stash-detail").unwrap().center();
    scroll_down(cx, middle, ScrollDelta::Pixels(point(px(0.), px(10_000.))));
    draw(cx);
    let file = cx.debug_bounds("stash-file-0").unwrap();
    cx.simulate_click(file.center(), Modifiers::none());
    landed(&browser, cx, "system-preview-1");
    browser.update(cx, |browser, cx| {
        let Some(crate::host::ReviewContent::Rich(preview)) = browser.content.as_deref() else {
            panic!("a changed PDF is a document comparison");
        };
        browser.content = Some(Arc::new(pdf_view::test_support::paged_comparison(preview)));
        cx.notify();
    });
    draw(cx);
    pdf_view::test_support::drain_pages();
    draw(cx);
    // At 13 pt the narrowest form, its heading and its run on one line a
    // quarter rem from its edges, 34 px, fits whole beneath the 41 px
    // floor; at 18 pt its run takes a line beneath its heading and it
    // scrolls at its floor.
    for (text, floor, shown) in [(13, 41., Shown::Whole), (18, 57., Shown::FloorOneLine)] {
        cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
        draw(cx);
        to_the_comparison(cx);
        for side in [0, 1] {
            // The narrowest header a narrow box's side takes, from the
            // page number (Previous is unavailable on the first page).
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
                Some(crate::pdf_view::HeaderForm::Narrowest),
                "the stashed {name} at {text} pt"
            );
            assert_a_header_keeps_its_floor(
                cx,
                &format!("the stashed {name} at {text} pt"),
                (view, name),
                (px(floor), shown),
                &control("pdf-page-number", side),
                &controls,
            );
        }
        // The wide window's detail shows a PDF's open controls at its top.
        for (side, name) in [(0, "pdf-side-0"), (1, "pdf-side-1")] {
            let windows = [(461., 490.)];
            // The narrowest header's first control and the next.
            let open = (
                &control("pdf-page-number", side),
                &control("pdf-forward", side),
            );
            in_the_detail(cx, text, &windows, name, open);
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The side headers the Stashes dialog draws for a stashed 3D model go
/// with the dialog: their scroll and focus state, held by the view that
/// draws them, once stayed in an application-wide table after the
/// dialog closed, a model's two sides for every dialog opened.
#[cfg(target_os = "linux")]
#[gpui_kit::test]
async fn a_closed_stash_dialog_takes_its_side_headers(cx: &mut gpui_kit::TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let model = repo.path().join("shape.obj");
    std::fs::write(&model, b"v 0 0 0\nv 2 0 0\nv 0 2 0\nf 1 2 3\n").unwrap();
    git(repo.path(), &["add", "shape.obj"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Add a model"]);
    std::fs::write(&model, b"v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n").unwrap();
    git(repo.path(), &["stash", "push", "-m", "kept for later"]);
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let browser = open_stash_browser(&host, &repo, cx);
    landed(&browser, cx, "saved-stash-row-0");
    let row = cx.debug_bounds("saved-stash-row-0").unwrap();
    cx.simulate_click(row.center(), Modifiers::none());
    landed(&browser, cx, "stash-file-0");
    let file = cx.debug_bounds("stash-file-0").unwrap();
    cx.simulate_click(file.center(), Modifiers::none());
    landed(&browser, cx, "model-side-1/header");
    let view = browser.entity_id();
    let held = |cx: &mut VisualTestContext| {
        ["model-side-0", "model-side-1"]
            .into_iter()
            .filter(|name| {
                cx.update(|_, cx| system_preview::side_header(view, name, cx))
                    .is_some()
            })
            .count()
    };
    assert_eq!(held(cx), 2, "the dialog draws the model's two side headers");
    let weak = browser.downgrade();
    drop(browser);
    cx.update(|window, cx| window.close_dialog(cx));
    draw(cx);
    assert!(
        weak.upgrade().is_none(),
        "the closed dialog's view is released"
    );
    assert_eq!(held(cx), 0, "the closed dialog's side headers go with it");
}
