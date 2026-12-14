use crate::host::RecoveryHost;
use crate::reflog::{
    CutEntries, DIALOG_FOOTER_GAP, REPEAT_PAUSE, ReflogBrowser, TEXT_INSET, entry_button,
    file_rows_shown,
};
use crate::test_a11y::reachable;
use crate::test_support::{
    REPEATS, TestRecoveryHost, TestWindowRoot, assert_rings_whole, assert_room_for_rings,
    assert_scroll_cue, draw, enter_key as enter, fixture_repository, hovered_tooltips, init_window,
    kit_dialog_footer_gap, rendered, set_interface_text_size, show_reflog_browser,
    tagged_repository,
};
use ::core::prelude::v1::test;
use gitturtle_core::{GitRepository, ReflogEntry};
use gitturtle_ui::{
    a11y::written,
    appearance::{self, palette},
    copy_feedback::test_probes::alerted,
};
use gpui_kit::{
    accesskit::Live,
    base::Selectable as _,
    component::{WindowExt as _, button::Button, scroll::Scrollbar},
    *,
};
use std::rc::Rc;

fn window<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    &'a mut VisualTestContext,
) {
    let (root, cx) = init_window(cx);
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    (host, root, cx)
}

#[gpui_kit::test]
fn dialog_footer_gap_is_the_kits(cx: &mut TestAppContext) {
    assert_eq!(kit_dialog_footer_gap(cx), DIALOG_FOOTER_GAP);
}

fn fills_inside(cx: &mut VisualTestContext, area: Bounds<Pixels>) -> Vec<Bounds<Pixels>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| !quad.background.is_transparent())
            .map(|quad| {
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
            })
            .filter(|fill| shows_whole(area, *fill))
            .collect()
    })
}

/// The scrollbar thumb painted in `track`: the filled quad inside it that
/// is shorter than the track, which a track's own fill is not.
fn thumb(cx: &mut VisualTestContext, track: Bounds<Pixels>) -> Option<Bounds<Pixels>> {
    let thumbs: Vec<_> = fills_inside(cx, track)
        .into_iter()
        .filter(|fill| fill.size.height < track.size.height - px(0.5))
        .collect();
    assert!(thumbs.len() <= 1, "one thumb in {track:?}, not {thumbs:?}");
    thumbs.first().copied()
}

/// Scrolls the element at `selector` by a wheel step far past its end.
fn scroll_to_end(cx: &mut VisualTestContext, selector: &'static str) {
    let position = rendered(cx, selector).center();
    cx.simulate_mouse_move(position, None, Modifiers::default());
    draw(cx);
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    draw(cx);
    park_pointer(cx);
}

/// Scrolls the content to its end through its handle, wherever the
/// pointer would land.
fn content_to_end(cx: &mut VisualTestContext, browser: &Entity<ReflogBrowser>) {
    browser.update(cx, |this, _| {
        let end = this.content.scroll().max_offset().y;
        this.content.scroll().set_offset(point(px(0.), -end));
    });
    cx.update(|window, _| window.refresh());
    draw(cx);
}

/// The accessibility nodes the kit's Button writes for `entries`, read as
/// `worktrees`' row test reads them: the test platform never builds a
/// window's tree, so a probe renders each entry, while it is prepainted,
/// to the base Button element that writes its node.
fn entry_nodes(cx: &mut VisualTestContext, entries: Vec<Button>) -> Vec<accesskit::Node> {
    use gpui_kit::gpui::Element as _;
    type Nodes = std::rc::Rc<std::cell::RefCell<Vec<accesskit::Node>>>;
    /// `element`, if it is of `witness`'s type.
    fn of_type<'a, E: gpui_kit::gpui::Element>(
        _witness: &E,
        element: &'a mut AnyElement,
    ) -> Option<&'a mut E> {
        element.downcast_mut()
    }
    fn node(entry: Button, window: &mut Window, cx: &mut App) -> accesskit::Node {
        let mut outer = RenderOnce::render(entry, window, cx).into_element();
        let (_, mut layout) = outer.request_layout(None, None, window, cx);
        let mut base = (&mut layout as &mut dyn std::any::Any)
            .downcast_mut::<Option<AnyElement>>()
            .and_then(Option::take)
            .expect("the kit's Button renders a base Button");
        let witness = RenderOnce::render(
            gpui_kit::base::Button::new("entry-node-witness"),
            window,
            cx,
        )
        .into_element();
        let element = of_type(&witness, &mut base)
            .expect("a base Button renders the element that writes its node");
        let mut node = accesskit::Node::new(element.a11y_role().expect("the entry has a role"));
        element.write_a11y_info(&mut node);
        node
    }
    struct Probe {
        entries: Vec<Button>,
        nodes: Nodes,
    }
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let entries = std::mem::take(&mut self.entries);
            let nodes = self.nodes.clone();
            canvas(
                move |_, window, cx| {
                    let rendered = entries.into_iter().map(|entry| node(entry, window, cx));
                    nodes.borrow_mut().extend(rendered);
                },
                |_, _, _, _| {},
            )
            .size_full()
        }
    }
    let nodes = Nodes::default();
    let (_, probe) = cx.add_window_view({
        let nodes = nodes.clone();
        move |_, _| Probe { entries, nodes }
    });
    probe.update(|window, cx| window.draw(cx).clear(cx));
    nodes.take()
}

/// The reflog's content and its list both scroll, so GPUI clips each to
/// its bounds on both axes. Read log, at the content's side, and the
/// first and last entries keep their rings whole, and nothing moves.
#[gpui_kit::test]
async fn reflog_browser_keeps_room_for_every_focus_ring(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, root, cx) = window(cx, &repo);
    let browser = cx.update(|window, cx| {
        let browser = cx.new(|cx| {
            ReflogBrowser::new(
                host.clone() as Rc<dyn RecoveryHost>,
                repo.clone(),
                window,
                cx,
            )
        });
        browser.update(cx, |this, cx| this.refresh(window, cx));
        show_reflog_browser(browser.clone(), window, cx);
        browser
    });
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the log is read").await;
    draw(cx);
    assert_room_for_rings(
        cx,
        &host,
        &root,
        &["refresh-reflog", "reflog-entry-0", "reflog-entry-2"],
        &[
            "reflog-title",
            "reflog-explanation",
            "reflog-scope-summary",
            "reflog-entry-1",
        ],
    );
}

/// The Reflog opens with focus in its filter field, which draws its focus
/// whole: the field's 1 px accent edge and the Button's ring in the 3 px
/// around it, every side inside the dialog's clips. It opened with focus
/// on the dialog's shell, which draws nothing. Escape still closes it and
/// returns focus to the History list that opened it.
#[gpui_kit::test]
async fn the_reflog_opens_with_its_filter_focused_and_ringed(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    let opener = root.read_with(cx, |root, _| root.focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    let browser = cx.update(|window, cx| {
        let browser = cx.new(|cx| {
            ReflogBrowser::new(
                host.clone() as Rc<dyn RecoveryHost>,
                repo.clone(),
                window,
                cx,
            )
        });
        browser.update(cx, |this, cx| this.refresh(window, cx));
        show_reflog_browser(browser.clone(), window, cx);
        browser
    });
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the log is read").await;
    draw(cx);
    park_pointer(cx);

    let (filter, text) = cx.read(|cx| {
        let query = browser.read(cx).query.read(cx);
        (query.focus_handle(cx), query.input_bounds())
    });
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "the filter holds focus as the Reflog opens"
    );
    gitturtle_ui::test_support::assert_input_ringed(cx, text, "the Reflog's filter");

    cx.simulate_keystrokes("escape");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    draw(cx);
    assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "Escape returns focus to the opener"
    );
}

/// A read that answers while keyboard focus is on its loading row's
/// Cancel takes the row away and hands focus to the filter, which draws
/// its ring whole, and Escape still closes the Reflog. Focus stayed on
/// the Cancel no frame drew, where Escape reached nothing.
#[gpui_kit::test]
async fn a_read_landing_while_its_cancel_holds_focus_leaves_focus_on_the_filter(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let (host, root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    let opener = root.read_with(cx, |root, _| root.focus.clone());
    cx.update(|window, cx| window.focus(&opener, cx));
    draw(cx);
    let browser = cx.update(|window, cx| {
        let browser = cx.new(|cx| {
            ReflogBrowser::new(
                host.clone() as Rc<dyn RecoveryHost>,
                repo.clone(),
                window,
                cx,
            )
        });
        browser.update(cx, |this, cx| this.refresh(window, cx));
        show_reflog_browser(browser.clone(), window, cx);
        browser
    });
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the log is read").await;
    draw(cx);

    // Read log again while the browser's thread is held, as by a slow
    // read, and Tab from the filter to the loading row's Cancel.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.update(|window, cx| browser.update(cx, |this, cx| this.refresh(window, cx)));
    draw(cx);
    let cancel = browser.read_with(cx, |this, _| this.cancel_read_handle().clone());
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, _| cancel.is_focused(window)),
        "Tab moves from the filter to the loading row's Cancel"
    );
    assert!(cx.debug_bounds("cancel-reflog-read").is_some());

    drop(held);
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the log is read again").await;
    draw(cx);
    park_pointer(cx);
    assert!(
        cx.debug_bounds("cancel-reflog-read").is_none(),
        "the reply takes the loading row away"
    );
    let (filter, text) = cx.read(|cx| {
        let query = browser.read(cx).query.read(cx);
        (query.focus_handle(cx), query.input_bounds())
    });
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "focus moves from the Cancel to the filter"
    );
    assert!(
        !cx.update(|window, _| window.context_stack().is_empty()),
        "the frame draws the stop that holds focus"
    );
    gitturtle_ui::test_support::assert_input_ringed(cx, text, "the Reflog's filter");

    cx.simulate_keystrokes("escape");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes the Reflog"
    );
    assert!(
        cx.update(|window, _| opener.is_focused(window)),
        "Escape returns focus to the opener"
    );
}

/// The entry list is one Tab stop, as History's list is: Tab from the
/// filter reaches the first entry, Space selects it as before, and Tab
/// from the selected entry reaches Copy commit ID next, Shift+Tab the
/// entry and then the filter; every entry was a stop, so from a selected
/// entry of a 40-entry log Copy commit ID took 41 presses. Down selects
/// the next entry and moves focus, its ring whole, onto it, and End the
/// last, shown inside the list, from where Tab again reaches Copy commit
/// ID. While a selected entry's commit is read, its loading row and
/// Cancel stand below the list, which stays where it was; the row stood
/// above the list and moved it down until each read landed.
#[gpui_kit::test]
async fn the_entry_list_is_one_tab_stop_with_arrow_keys(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let entry = |index: usize| Some(index);
    let in_list = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| browser.read(cx).focused_index(window, cx))
    };
    let in_content = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| browser.read(cx).content.focused(window))
    };
    let filter_focused = |cx: &mut VisualTestContext| {
        let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
        cx.update(|window, _| filter.is_focused(window))
    };
    let selected = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| {
            let page = this.page.as_ref().expect("the log loaded");
            this.selected
                .as_ref()
                .and_then(|chosen| page.entries.iter().position(|entry| entry == chosen))
        })
    };
    let landed = async |cx: &mut VisualTestContext| {
        let read = browser.update(cx, |this, _| this.task.take());
        read.expect("the commit is read").await;
        draw(cx);
    };
    let copy = Some(ElementId::from("copy-reflog-oid"));
    assert!(filter_focused(cx), "the filter holds focus as it opens");

    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_list(cx), entry(0), "Tab reaches the first entry");
    // A focused Button acts on Space as the key comes up.
    let keystroke = Keystroke::parse("space").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    landed(cx).await;
    assert_eq!(selected(cx), Some(0), "Space selects it");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_content(cx), copy, "Tab from the selected entry");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert_eq!(in_list(cx), entry(0), "Shift+Tab returns to the entry");
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert!(filter_focused(cx), "and then to the filter");
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_list(cx), entry(0), "the selected entry is the stop");

    // Down, with the commit's read held as a slow read is.
    let list = rendered(cx, "reflog-list");
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.simulate_keystrokes("down");
    draw(cx);
    assert_eq!(in_list(cx), entry(1), "Down moves focus");
    assert_eq!(selected(cx), Some(1), "and selects the entry");
    assert_rings_whole(cx, &["reflog-entry-1"]);
    assert_eq!(rendered(cx, "reflog-list"), list, "the list stays put");
    let loading = rendered(cx, "cancel-reflog-read");
    assert!(
        loading.top() >= list.bottom(),
        "the entry's loading row {loading:?} stands below the list {list:?}"
    );
    // Its Cancel follows Copy commit ID, and focus it holds when the read
    // lands returns to the entry, the stop above the row.
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    let cancel = browser.read_with(cx, |this, _| this.cancel_read_handle().clone());
    assert!(
        cx.update(|window, _| cancel.is_focused(window)),
        "Tab reaches the entry's Cancel past Copy commit ID"
    );
    drop(held);
    landed(cx).await;
    assert!(cx.debug_bounds("cancel-reflog-read").is_none());
    assert_eq!(in_list(cx), entry(1), "focus returns to the entry");

    cx.simulate_keystrokes("end");
    landed(cx).await;
    assert_eq!(in_list(cx), entry(11), "End moves focus to the last entry");
    assert_eq!(selected(cx), Some(11));
    let list = rendered(cx, "reflog-list");
    assert!(
        shows_whole(list, rendered(cx, "reflog-entry-11")),
        "the last entry is shown inside the list"
    );
    assert_rings_whole(cx, &["reflog-entry-11"]);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_content(cx), copy, "Tab from the last entry");
}

/// An entry whose commit has been pruned since Git logged it shows its
/// read's error in the details below the list, where the read's loading
/// row stood, and the list keeps its place in the content, focus on the
/// entry; the error stood above the list, which moved down by its height
/// with each entry whose read failed. The next entry's read takes it
/// away.
#[gpui_kit::test]
async fn a_pruned_commits_error_stands_below_the_entry_list(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = pruned_repository(fixture.path());
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let entry = |index: usize| Some(index);
    cx.simulate_keystrokes("tab");
    draw(cx);
    let list = in_content(cx, &browser, "reflog-list");

    cx.simulate_keystrokes("down");
    settle_reads(cx, &browser);
    let error = browser
        .read_with(cx, |this, _| this.error.clone())
        .expect("the pruned commit's read fails");
    assert!(error.contains("unavailable locally"), "{error}");
    assert_eq!(
        in_content(cx, &browser, "reflog-list"),
        list,
        "the list keeps its place"
    );
    let shown = in_content(cx, &browser, "reflog-error");
    let details = in_content(cx, &browser, "reflog-selected-object");
    assert!(
        shown.top() >= details.bottom() && details.top() >= list.bottom(),
        "the error {shown:?} stands below the entry's details {details:?}, \
             below the list {list:?}"
    );
    assert_eq!(
        cx.update(|window, cx| browser.read(cx).focused_index(window, cx)),
        entry(1),
        "focus stays on the entry"
    );

    cx.simulate_keystrokes("down");
    settle_reads(cx, &browser);
    assert!(cx.debug_bounds("reflog-error").is_none(), "the next read");
    assert!(browser.read_with(cx, |this, _| this.commit.is_some()));
    assert_eq!(
        in_content(cx, &browser, "reflog-list"),
        list,
        "the list keeps its place"
    );
}

/// At 18 pt in a 461 × 490 half tile an entry's read error stands below
/// the content's fold. As it lands, the content scrolls by the least
/// amount that shows it, focus staying on the entry, even in a frame
/// whose focus reveal is due, as when a quick reply lands before the
/// frame that draws the key's move of focus; a later scroll stays where
/// it takes the content. Focus that leaves the read's Cancel for the
/// entry as the error lands is shown instead, the entry's ring whole,
/// and the error stays below the fold, announced instead
/// (`a_failed_read_landing_on_its_cancel_is_announced_once`). The
/// error lay out of view, focus on the entry, and nothing in view said
/// the read had failed.
#[gpui_kit::test]
async fn an_entry_read_error_scrolls_into_view(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = pruned_repository(fixture.path());
    let (_host, root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    set_interface_text_size(cx, &root, 18);
    let entry = |index: usize| Some(index);
    let in_list = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| browser.read(cx).focused_index(window, cx))
    };
    let offset = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| this.content.scroll().offset().y)
    };
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_list(cx), entry(0), "the keyboard is on the first entry");

    // Down reaches the pruned commit, its read held as a slow read is.
    // The frame its error lands in has the content's focus reveal due,
    // as a reply landing before the frame that draws the key's move of
    // focus has it; the harness draws after every update, so a key's
    // move of focus is always drawn before a reply can land.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.simulate_keystrokes("down");
    draw(cx);
    browser.read_with(cx, |this, _| this.content.reveal_next_focus());
    drop(held);
    settle_reads(cx, &browser);
    assert!(
        browser.read_with(cx, |this, _| this.error.is_some()),
        "the pruned commit's read fails"
    );
    let content = rendered(cx, "reflog-browser-content");
    let error = rendered(cx, "reflog-error");
    assert!(
        shows_whole(content, error),
        "the content {content:?} shows the error {error:?}"
    );
    assert_eq!(in_list(cx), entry(1), "focus stays on the entry");

    // A wheel over the error scrolls the content back to its start, where
    // it stays.
    cx.simulate_mouse_move(error.center(), None, Modifiers::default());
    draw(cx);
    cx.simulate_event(ScrollEvent {
        position: error.center(),
        delta: ScrollDelta::Pixels(point(px(0.), px(2000.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    draw(cx);
    park_pointer(cx);
    assert_eq!(offset(cx), px(0.), "the later scroll stays");

    // Up to the entry above, whose commit lands, then Down again with the
    // read held, and Tab past Copy commit ID to the read's Cancel.
    cx.simulate_keystrokes("up");
    settle_reads(cx, &browser);
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.simulate_keystrokes("down");
    draw(cx);
    cx.simulate_keystrokes("tab tab");
    draw(cx);
    let cancel = browser.read_with(cx, |this, _| this.cancel_read_handle().clone());
    assert!(
        cx.update(|window, _| cancel.is_focused(window)),
        "Tab reaches the read's Cancel"
    );
    drop(held);
    settle_reads(cx, &browser);
    assert!(browser.read_with(cx, |this, _| this.error.is_some()));
    assert_eq!(
        in_list(cx),
        entry(1),
        "focus moves from Cancel to the entry"
    );
    assert_rings_whole(cx, &["reflog-entry-1"]);
    // The content shows the entry, its error below the fold.
    let content = rendered(cx, "reflog-browser-content");
    let error = rendered(cx, "reflog-error");
    assert!(
        !shows_whole(content, error),
        "the error {error:?} lies past the content {content:?}"
    );
}

/// An entry's read that fails while keyboard focus is on its loading
/// row's Cancel is announced once, at once, as it fails, at 18 pt in a
/// 461 × 490 half tile, where focus moves to the entry, which the content
/// shows, and the error lies past the fold: from the window root's alert
/// node, beside the page and the dialog, which AccessKit's filter keeps
/// wherever the content scrolls. Scrolling the error into view and out
/// again announces nothing more, and the error's line is no live region.
/// A second failure with the same text, while the first one's node still
/// stands, is announced again from a fresh node. The error's line was
/// the live region: the filter leaves out a child of the clipping
/// content that lies wholly past its clip beside neighbours past it too,
/// so the line was announced only once scrolled in, and again at each
/// scroll back in.
///
/// The test platform builds no accessibility tree, so the test builds
/// what GPUI would: the nodes the wrappers wrote, the dialog's own node
/// beside the page holding what the dialog layer drew, and the window
/// root's announcement node, each keyed by its element ID, so that
/// successive frames update one another. It walks each frame through
/// AccessKit's filter and, on Linux, feeds the AT-SPI adapter frame by
/// frame, as GPUI's Linux backend does.
#[gpui_kit::test]
async fn every_failed_read_is_announced(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = pruned_repository(fixture.path());
    git(repo.path(), &["branch", "recovery/taken"]);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    // The alert the last frame drew, which says the failure the browser
    // shows, at once, from a node other than `previous`.
    let alerted = |cx: &mut VisualTestContext, read: &str, previous: Option<&ElementId>| {
        let error = browser
            .read_with(cx, |this, _| this.error.clone())
            .unwrap_or_else(|| panic!("{read} fails"));
        assert!(
            cx.debug_bounds("reflog-error").is_some(),
            "{read}: the failure's line stands in place"
        );
        let (id, said) = alerted(cx).unwrap_or_else(|| panic!("{read}: the failure is announced"));
        assert_eq!(said, error, "{read}: the alert says the failure");
        assert_eq!(
            written::announced(&id.to_string()),
            Some(written::Announced {
                live: Live::Assertive,
                atomic: true,
                busy: false,
            }),
            "{read}: announced at once"
        );
        assert_ne!(Some(&id), previous, "{read}: a fresh node");
        id
    };

    cx.simulate_keystrokes("tab");
    draw(cx);
    cx.simulate_keystrokes("down");
    settle_reads(cx, &browser);
    let entry = alerted(cx, "the pruned entry's read", None);

    cx.simulate_keystrokes("up");
    settle_reads(cx, &browser);
    assert!(browser.read_with(cx, |this, _| this.commit.is_some()));
    cx.update(|window, cx| {
        browser.update(cx, |this, cx| {
            this.name.update(cx, |input, cx| {
                input.set_value("recovery/taken", window, cx);
            });
            this.recover(window, cx);
        });
    });
    settle_reads(cx, &browser);
    let review = alerted(cx, "the recovery review", Some(&entry));

    cx.update(|window, cx| {
        browser.update(cx, |this, cx| {
            this.scope.update(cx, |input, cx| {
                input.set_value("bad..name", window, cx);
            });
            this.refresh(window, cx);
        });
    });
    settle_reads(cx, &browser);
    alerted(cx, "the log's read", Some(&review));
}

/// Return in the scope field reads its log, and in the filter selects
/// the first entry it matches and reads that entry's commit, once per
/// press, under X11 too, and neither closes the Reflog: the key's
/// repeats (`REPEATS`), each waited out until any read has answered,
/// read nothing, and after the key-up a new press reads again, with
/// the Reflog open and focus in the field throughout. Each field acted
/// on its own `PressEnter`, which it sends for every Enter key-down, so
/// each repeat read again, and the dialog's default action, Done, took
/// the first press too and closed the Reflog.
#[gpui_kit::test]
async fn return_in_a_field_reads_once_per_press_and_keeps_the_reflog_open(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let fields = browser.read_with(cx, |this, _| {
        [
            (this.scope.clone(), "the scope"),
            (this.query.clone(), "the filter"),
        ]
    });
    let submitted = |cx: &mut VisualTestContext| browser.read_with(cx, |this, _| this.submitted);
    for (field, which) in fields {
        cx.update(|window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
        draw(cx);
        let held = |cx: &mut VisualTestContext, at: &str| {
            cx.update(|window, cx| {
                assert!(window.has_active_dialog(cx), "{at}: the Reflog stays open");
                assert!(
                    field.read(cx).focus_handle(cx).is_focused(window),
                    "{at}: focus stays in the field"
                );
            });
        };
        for press in ["the first press", "a new press after the key-up"] {
            let at = format!("{which}, {press}");
            let after = submitted(cx) + 1;
            enter(cx, Some(false));
            settle_reads(cx, &browser);
            assert_eq!(submitted(cx), after, "{at}: one read");
            held(cx, &at);
            for (repeat, events) in REPEATS {
                for down in events {
                    enter(cx, *down);
                }
                settle_reads(cx, &browser);
                let at = format!("{at}, {repeat}");
                assert_eq!(submitted(cx), after, "{at}: no other read");
                held(cx, &at);
            }
            enter(cx, None);
            draw(cx);
        }
    }
    let selected = browser.read_with(cx, |this, _| this.selected.is_some());
    assert!(selected, "the filter's press selects its first match");
}

/// A click on Done with focus in the scope, the filter or the recovery
/// branch's name is Done's: the Reflog closes, reading and reviewing
/// nothing. Done's click sends the dialog's Confirm to the field focus
/// stays in, since a Button takes no focus on a press, and the field
/// took it for its own Return: it read the log or the first match, or
/// reviewed the name, and left the Reflog open.
#[gpui_kit::test]
async fn done_clicked_with_focus_in_a_field_closes_the_reflog(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    for which in ["the scope", "the filter", "the name"] {
        let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
        if which == "the name" {
            ReflogBrowser::select_newest(&browser, cx);
        }
        let field = browser.read_with(cx, |this, _| match which {
            "the scope" => this.scope.clone(),
            "the filter" => this.query.clone(),
            _ => this.name.clone(),
        });
        cx.update(|window, cx| field.read(cx).focus_handle(cx).focus(window, cx));
        draw(cx);
        let before = browser.read_with(cx, |this, _| this.submitted);
        let done = cx.debug_bounds("dialog-ok: Done").expect("Done");
        cx.simulate_click(done.center(), Modifiers::default());
        settle_reads(cx, &browser);
        assert_eq!(
            browser.read_with(cx, |this, _| this.submitted),
            before,
            "{which}: Done reads and reviews nothing"
        );
        assert!(
            !cx.update(|window, cx| window.has_active_dialog(cx)),
            "{which}: Done closes the Reflog"
        );
    }
}

/// Return in the recovery branch's name reviews that branch, as Review
/// recovery branch… does, once per press, under X11 too, and leaves the
/// Reflog open until a review lands: a name already taken fails the
/// review, the key's repeats (`REPEATS`), each waited out until any
/// review has answered, review nothing more, and after the key-up a new
/// press reviews again, with focus in the name throughout. A name free
/// to take opens the review's confirmation in the Reflog's place, which
/// the held key's repeats leave unconfirmed, the branch unwritten. The
/// name had no Return of its own, so the dialog's default action, Done,
#[gpui_kit::test]
async fn held_arrows_wait_for_a_slow_read(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_keystrokes("tab");
    draw(cx);

    // The reader's thread is held, as by a slow read, while Down repeats
    // sixteen times through the twelve entries.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let down = Keystroke::parse("down").unwrap();
    for repeat in 0..16 {
        cx.simulate_event(KeyDownEvent {
            keystroke: down.clone(),
            is_held: repeat > 0,
            prefer_character_input: false,
        });
        draw(cx);
    }
    cx.simulate_event(KeyUpEvent { keystroke: down });
    draw(cx);
    let last = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the log loaded").entries[11].clone()
    });
    assert_eq!(
        cx.update(|window, cx| browser.read(cx).focused_index(window, cx)),
        Some(11),
        "focus moves with every press"
    );
    let (selected, pending, error) = browser.read_with(cx, |this, _| {
        (this.selected.clone(), this.pending, this.error.clone())
    });
    assert_eq!(selected.as_ref(), Some(&last), "and so does the selection");
    assert_eq!(error, None, "no press is refused");
    assert!(pending, "the last entry's read waits");
    assert!(cx.debug_bounds("reflog-error").is_none());
    assert!(cx.debug_bounds("cancel-reflog-read").is_some());

    drop(held);
    settle_reads(cx, &browser);
    let (commit, error) =
        browser.read_with(cx, |this, _| (this.commit.clone(), this.error.clone()));
    assert_eq!(error, None);
    assert_eq!(
        commit.map(|commit| commit.oid),
        Some(last.oid),
        "the last entry's commit lands"
    );
}

/// Held, an arrow key selects each entry its repeats reach but starts no
/// read until it stops. The press reads at once, its first repeat
/// cancels that read, and the key's release, or 150 ms without a repeat
/// where no release arrives, starts one read, of the entry it rests on,
/// even when the slow read answers while the key still repeats. Each
/// reply started the latest entry's read while the key repeated, and the
/// next repeat cancelled it: one Git process started and stopped per
/// repeat.
#[gpui_kit::test]
async fn held_arrows_read_once_they_stop(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    let entries = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the log loaded").entries.clone()
    });
    let submitted = |cx: &mut VisualTestContext| browser.read_with(cx, |this, _| this.submitted);
    let state = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| {
            (
                this.selected.as_ref().map(|entry| entry.oid.clone()),
                this.commit.as_ref().map(|commit| commit.oid.clone()),
            )
        })
    };
    // Entry `index` selected, with its commit landed.
    let landed = |index: usize| {
        let oid = Some(entries[index].oid.clone());
        (oid.clone(), oid)
    };
    let key = |cx: &mut VisualTestContext, key: &str, is_held: bool| {
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse_with_os(key, gitturtle_ui::shortcuts::host_os()).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let answer = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| this.drain_reader());
        cx.executor().run_until_parked();
        draw(cx);
    };
    // The gap between repeats at 25 a second.
    let gap = std::time::Duration::from_millis(40);

    // Down pressed and held, its read slow, which answers while the key
    // still repeats.
    let mut held = Some(browser.read_with(cx, |this, _| this.hold_reader()));
    let start = submitted(cx);
    key(cx, "down", false);
    assert_eq!(submitted(cx), start + 1, "the press reads at once");
    let pressed = browser.read_with(cx, |this, _| this.cancellation.clone());
    for repeat in 1..=8 {
        cx.executor().advance_clock(gap);
        key(cx, "down", true);
        if repeat == 3 {
            drop(held.take());
            answer(cx);
        }
        assert_eq!(submitted(cx), start + 1, "repeat {repeat} starts no read");
    }
    assert!(pressed.is_cancelled(), "a repeat cancels the press's read");
    cx.simulate_event(KeyUpEvent {
        keystroke: Keystroke::parse("down").unwrap(),
    });
    draw(cx);
    assert_eq!(submitted(cx), start + 2, "the release starts one read");
    settle_reads(cx, &browser);
    answer(cx);
    assert_eq!(state(cx), landed(9), "the entry the key rests on lands");
    assert_eq!(submitted(cx), start + 2, "and no other read starts");

    // Up pressed and held with no release, as when its key-up reaches
    // another window: 150 ms after its last repeat, the read starts.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let start = submitted(cx);
    key(cx, "up", false);
    for _ in 0..3 {
        cx.executor().advance_clock(gap);
        key(cx, "up", true);
    }
    drop(held);
    answer(cx);
    cx.executor().advance_clock(REPEAT_PAUSE - gap);
    draw(cx);
    assert_eq!(submitted(cx), start + 1, "no read starts before the pause");
    cx.executor().advance_clock(gap);
    draw(cx);
    assert_eq!(submitted(cx), start + 2, "the pause starts one read");
    settle_reads(cx, &browser);
    answer(cx);
    assert_eq!(state(cx), landed(5), "the entry the key rests on lands");
}

/// Only the held arrow's own key-up ends its repeat. A key held since
/// before Down was pressed and released while Down repeats, which
/// GPUI's Wayland backend goes on repeating, starts no read, and Down's
/// release then starts one, of the entry it rests on. Any key-up ended
/// the repeat, so that release started the entry's read and Down's next
/// repeat cancelled it: one Git read started and stopped.
#[gpui_kit::test]
async fn only_the_held_arrows_key_up_ends_its_repeat(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    let entries = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the log loaded").entries.clone()
    });
    let submitted = |cx: &mut VisualTestContext| browser.read_with(cx, |this, _| this.submitted);
    let down = |cx: &mut VisualTestContext, is_held: bool| {
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(40));
        cx.simulate_event(KeyDownEvent {
            keystroke: Keystroke::parse("down").unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let up = |cx: &mut VisualTestContext, key: &str| {
        cx.simulate_event(KeyUpEvent {
            keystroke: Keystroke::parse_with_os(key, gitturtle_ui::shortcuts::host_os()).unwrap(),
        });
        draw(cx);
    };

    // Down pressed, its read answered, and held: its repeats read
    // nothing.
    let start = submitted(cx);
    down(cx, false);
    settle_reads(cx, &browser);
    assert_eq!(submitted(cx), start + 1, "the press reads at once");
    for _ in 0..3 {
        down(cx, true);
    }
    assert_eq!(submitted(cx), start + 1, "the repeats read nothing");

    // A key held since before Down comes up while Down repeats on.
    up(cx, "a");
    assert_eq!(
        submitted(cx),
        start + 1,
        "another key's release reads nothing"
    );
    for _ in 0..2 {
        down(cx, true);
    }
    assert_eq!(submitted(cx), start + 1, "and Down repeats on");

    up(cx, "down");
    assert_eq!(submitted(cx), start + 2, "Down's release starts one read");
    settle_reads(cx, &browser);
    browser.read_with(cx, |this, _| this.drain_reader());
    cx.executor().run_until_parked();
    draw(cx);
    let landed = browser.read_with(cx, |this, _| {
        (
            this.selected.as_ref().map(|entry| entry.oid.clone()),
            this.commit.as_ref().map(|commit| commit.oid.clone()),
        )
    });
    let rest = Some(entries[6].oid.clone());
    assert_eq!(
        landed,
        (rest.clone(), rest),
        "the entry Down rests on lands"
    );
    assert_eq!(submitted(cx), start + 2, "and no other read starts");
}

/// While a commit's read runs, the next press cancels it, so its Git
/// work stops: the read answers that it was cancelled, and the entry the
/// press reached is read after it. Cancel, clicked while one entry's read
/// runs and another's waits behind it, drops both: neither commit lands,
/// and the next entry selected is read at once and its own commit lands.
/// No test cancelled a read with a later one waiting, so Cancel could
/// leave the browser reading forever, or start the read it dropped once
/// the next one answered and land that entry's commit under another.
#[gpui_kit::test]
async fn cancel_drops_the_running_and_the_waiting_read(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    // Tall enough to show the entry's loading row, to click its Cancel.
    cx.simulate_resize(size(px(1000.), px(980.)));
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    let entries = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the log loaded").entries.clone()
    });
    let state = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| {
            (
                this.selected.as_ref().map(|entry| entry.oid.clone()),
                this.commit.as_ref().map(|commit| commit.oid.clone()),
                this.error.clone(),
            )
        })
    };
    // Entry `index` selected, with its commit landed and no error.
    let landed = |index: usize| {
        let oid = Some(entries[index].oid.clone());
        (oid.clone(), oid, None)
    };

    // Down twice while the reader is held, as by a slow read: the first
    // entry's read runs, and the second press cancels it and waits.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.simulate_keystrokes("down");
    draw(cx);
    let running = browser.read_with(cx, |this, _| this.cancellation.clone());
    cx.simulate_keystrokes("down");
    draw(cx);
    assert!(
        running.is_cancelled(),
        "the next press cancels the running read"
    );
    drop(held);
    settle_reads(cx, &browser);
    assert_eq!(
        browser.read_with(cx, |this, _| this.superseded.clone()),
        [Some("Repository inspection cancelled".to_owned())],
        "the cancelled read answers that it was cancelled"
    );
    assert_eq!(
        state(cx),
        landed(2),
        "the entry the second press reached is read after it"
    );

    // Again, and click Cancel while the third entry's read runs and the
    // fourth's waits.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.simulate_keystrokes("down down");
    draw(cx);
    let cancel = rendered(cx, "cancel-reflog-read");
    let content = rendered(cx, "reflog-browser-content");
    assert!(shows_whole(content, cancel), "{cancel:?} in {content:?}");
    cx.simulate_click(cancel.center(), Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("cancel-reflog-read").is_none());
    assert!(!browser.read_with(cx, |this, _| this.pending));
    drop(held);
    browser.read_with(cx, |this, _| this.drain_reader());
    cx.executor().run_until_parked();
    draw(cx);
    assert_eq!(
        state(cx),
        (Some(entries[4].oid.clone()), None, None),
        "neither dropped read lands"
    );

    // Down selects again: its read starts at once, and only its commit
    // lands, after every read the reader has answered.
    cx.simulate_keystrokes("down");
    settle_reads(cx, &browser);
    browser.read_with(cx, |this, _| this.drain_reader());
    cx.executor().run_until_parked();
    draw(cx);
    assert_eq!(
        state(cx),
        landed(5),
        "the entry selected after Cancel is read, and no other commit lands"
    );
}

/// Read log takes away the entries and the selected entry's details until
/// the log lands. Pressed with the pointer while the keyboard is on an
/// entry, or on Copy commit ID below the list, it moves focus to the
/// filter, which the frame draws with its ring, and Escape still closes
/// the Reflog. Focus stayed on the sixth entry, which no frame drew, and
/// keys and Escape reached nothing.
#[gpui_kit::test]
async fn read_log_moves_focus_off_what_it_takes_away(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_keystrokes("tab");
    draw(cx);
    for _ in 0..5 {
        cx.simulate_keystrokes("down");
        settle_reads(cx, &browser);
    }
    assert_eq!(
        cx.update(|window, cx| browser.read(cx).focused_index(window, cx)),
        Some(5),
        "the keyboard is on the sixth entry"
    );
    let held = press_read_log(cx, &browser);
    assert!(
        cx.debug_bounds("reflog-entry-5").is_none(),
        "Read log takes the entries away"
    );
    assert_filter_holds_drawn_focus(cx, &browser, "from the entry");
    drop(held);
    settle_reads(cx, &browser);

    cx.simulate_keystrokes("tab down");
    settle_reads(cx, &browser);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        cx.update(|window, cx| browser.read(cx).content.focused(window)),
        Some(ElementId::from("copy-reflog-oid")),
        "the keyboard is on Copy commit ID"
    );
    let held = press_read_log(cx, &browser);
    assert!(
        cx.debug_bounds("reflog-selected-object").is_none(),
        "Read log takes the selected entry's details away"
    );
    assert_filter_holds_drawn_focus(cx, &browser, "from Copy commit ID");

    cx.simulate_keystrokes("escape");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes the Reflog while its log is read"
    );
    drop(held);
}

/// Presses Read log with the pointer, whose press moves no focus, while
/// the browser's thread is held, as by a slow read, so the log's read
/// stays in progress until the returned hold drops.
fn press_read_log(
    cx: &mut VisualTestContext,
    browser: &Entity<ReflogBrowser>,
) -> gitturtle_ui::operations::Held {
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let read_log = rendered(cx, "refresh-reflog");
    cx.simulate_click(read_log.center(), Modifiers::default());
    draw(cx);
    assert!(
        browser.read_with(cx, |this, _| this.pending),
        "the log is read"
    );
    held
}

/// The Reflog's filter holds focus, `from` where it was, and the frame
/// draws it: keys dispatch from it, and its ring is whole.
fn assert_filter_holds_drawn_focus(
    cx: &mut VisualTestContext,
    browser: &Entity<ReflogBrowser>,
    from: &str,
) {
    let (filter, text) = cx.read(|cx| {
        let query = browser.read(cx).query.read(cx);
        (query.focus_handle(cx), query.input_bounds())
    });
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "focus moves to the filter {from}"
    );
    assert!(
        !cx.update(|window, _| window.context_stack().is_empty()),
        "the frame draws the stop that holds focus, {from}"
    );
    gitturtle_ui::test_support::assert_input_ringed(cx, text, "the Reflog's filter");
}

/// Read log pressed while the recovery review reads opens no recovery
/// plan, even where the review's read has answered with its plan before
/// the press comes up: the press cancels the review's read and waits for
/// it, whose reply, superseded, starts the log's read and lands nothing.
/// The Reflog stays open on the log, read again with no entry selected.
/// A superseded reply that landed would close the Reflog and ask to
/// confirm a recovery branch for the entry Read log took away.
#[gpui_kit::test]
async fn read_log_during_the_recovery_review_opens_no_plan(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    let content = rendered(cx, "reflog-browser-content");

    // Review, at the content's end, its read held as a slow read is.
    content_to_end(cx, &browser);
    let review = rendered(cx, "review-reflog-recovery");
    assert!(shows_whole(content, review), "{review:?} in {content:?}");
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    cx.simulate_click(review.center(), Modifiers::default());
    draw(cx);
    assert!(
        browser.read_with(cx, |this, _| this.pending),
        "the review reads"
    );

    // Read log, at the content's start, goes down while the review reads
    // and comes up once its read has answered with the plan, before that
    // reply lands.
    content_to_top(cx, &browser);
    let read_log = rendered(cx, "refresh-reflog");
    assert!(
        shows_whole(content, read_log),
        "{read_log:?} in {content:?}"
    );
    cx.simulate_event(MouseDownEvent {
        position: read_log.center(),
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 1,
        first_mouse: false,
    });
    drop(held);
    browser.read_with(cx, |this, _| this.drain_reader());
    cx.simulate_event(MouseUpEvent {
        position: read_log.center(),
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 1,
    });
    settle_reads(cx, &browser);

    // What a person sees first, so that a plan that opens fails here
    // whatever the bookkeeping says.
    assert!(
        cx.debug_bounds("operation-consequences").is_none(),
        "no recovery plan opens"
    );
    assert!(
        cx.debug_bounds("reflog-browser-content").is_some(),
        "the Reflog stays open"
    );
    assert_eq!(
        browser.read_with(cx, |this, _| this.superseded.clone()),
        [None],
        "the review's read answered with its plan, which Read log superseded"
    );
    let (page, selected) =
        browser.read_with(cx, |this, _| (this.page.is_some(), this.selected.is_some()));
    assert!(
        page && !selected,
        "on the log, read again with no entry selected"
    );
}

/// A recovery review that fails while keyboard focus is on its loading
/// row's Cancel takes the row away and hands focus to Review recovery
/// branch…, the stop above the row, which draws its ring whole with the
/// error in view below it, and Escape still closes the Reflog. No test
/// held focus on the review's Cancel, so its focus could have gone
/// anywhere, such as to the filter far above the review.
#[gpui_kit::test]
async fn a_recovery_review_landing_on_its_cancel_returns_focus_to_review(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    git(repo.path(), &["branch", "recovery/taken"]);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_resize(size(px(1000.), px(980.)));
    draw(cx);
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    let name = cx.update(|window, cx| {
        browser.update(cx, |this, cx| {
            this.name.update(cx, |input, cx| {
                input.set_value("recovery/taken", window, cx);
            });
            this.name.read(cx).focus_handle(cx)
        })
    });
    let in_content = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| browser.read(cx).content.focused(window))
    };
    let review = Some(ElementId::from("review-reflog-recovery"));

    // From the name, Tab reaches Review recovery branch…, Space reviews,
    // its read held as a slow read is, and Tab reaches the review's
    // Cancel below it.
    cx.update(|window, cx| window.focus(&name, cx));
    draw(cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_content(cx), review, "Tab from the name");
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let space = Keystroke::parse("space").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke: space });
    draw(cx);
    assert!(
        browser.read_with(cx, |this, _| this.pending),
        "Space reviews"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    let cancel = browser.read_with(cx, |this, _| this.cancel_read_handle().clone());
    assert!(
        cx.update(|window, _| cancel.is_focused(window)),
        "Tab reaches the review's Cancel"
    );

    drop(held);
    settle_reads(cx, &browser);
    park_pointer(cx);
    let error = browser
        .read_with(cx, |this, _| this.error.clone())
        .expect("the review fails");
    assert!(error.contains("already exists"), "{error}");
    assert!(
        cx.debug_bounds("cancel-reflog-read").is_none(),
        "the reply takes the loading row away"
    );
    assert_eq!(in_content(cx), review, "focus moves from Cancel to Review");
    assert_rings_whole(cx, &["review-reflog-recovery"]);
    let content = rendered(cx, "reflog-browser-content");
    let shown = rendered(cx, "reflog-error");
    assert!(shows_whole(content, shown), "{shown:?} in {content:?}");

    cx.simulate_keystrokes("escape");
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(400));
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes the Reflog"
    );
}

/// Read log takes away the selected entry's commit as well as its
/// details: its message, the recovery branch's name and Review recovery
/// branch…. Pressed with the pointer while the keyboard is on any of
/// them it moves focus to the filter, which the frame draws with its
/// ring. No test pressed it from them, so focus could have stayed on a
/// control no frame drew, where keys and Escape reached nothing.
#[gpui_kit::test]
async fn read_log_moves_focus_off_the_selected_commit(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let focused = |cx: &mut VisualTestContext, on: &str| {
        cx.update(|window, cx| {
            let this = browser.read(cx);
            match on {
                "message" => this
                    .message
                    .as_ref()
                    .is_some_and(|message| message.read(cx).focus_handle(cx).is_focused(window)),
                "name" => this.name.read(cx).focus_handle(cx).is_focused(window),
                _ => {
                    this.content.focused(window) == Some(ElementId::from("review-reflog-recovery"))
                }
            }
        })
    };
    for (tabs, on) in [
        ("tab tab", "message"),
        ("tab tab tab", "name"),
        ("tab tab tab tab", "review"),
    ] {
        // From the filter, Tab and Down select the second entry, whose
        // commit lands, and Tab goes on past Copy commit ID.
        cx.simulate_keystrokes("tab down");
        settle_reads(cx, &browser);
        cx.simulate_keystrokes(tabs);
        draw(cx);
        assert!(focused(cx, on), "the keyboard is on the commit's {on}");
        content_to_top(cx, &browser);
        let held = press_read_log(cx, &browser);
        assert!(
            cx.debug_bounds("review-reflog-recovery").is_none(),
            "Read log takes the commit away"
        );
        assert_filter_holds_drawn_focus(cx, &browser, &format!("from the {on}"));
        drop(held);
        settle_reads(cx, &browser);
    }
}

/// A click on an entry takes the keyboard's place with it. From the
/// first entry, a click on the fourth selects it and moves focus onto
/// it, so Down goes on to the fifth; a Button takes no focus on a press,
/// so focus stayed on the first entry and Down selected the second. From
/// the selected entry's commit message, which the selection takes away,
/// focus moves to the clicked entry too, which the frame draws; from the
/// filter it stays, so typing still narrows the entries.
#[gpui_kit::test]
async fn a_click_on_an_entry_moves_the_keyboards_place(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let entry = |index: usize| Some(index);
    let in_list = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| browser.read(cx).focused_index(window, cx))
    };
    let selected = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| {
            let page = this.page.as_ref().expect("the log loaded");
            this.selected
                .as_ref()
                .and_then(|chosen| page.entries.iter().position(|entry| entry == chosen))
        })
    };
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(in_list(cx), entry(0), "the keyboard is on the first entry");

    click_entry(cx, &browser, 3);
    assert_eq!(selected(cx), Some(3), "the click selects the entry");
    assert_eq!(in_list(cx), entry(3), "and moves focus onto it");
    cx.simulate_keystrokes("down");
    settle_reads(cx, &browser);
    assert_eq!(selected(cx), Some(4), "Down goes on from the clicked entry");
    assert_eq!(in_list(cx), entry(4));

    cx.simulate_keystrokes("tab tab");
    draw(cx);
    let message = browser.read_with(cx, |this, cx| {
        let message = this.message.as_ref().expect("the commit's message");
        message.read(cx).focus_handle(cx)
    });
    assert!(
        cx.update(|window, _| message.is_focused(window)),
        "Tab reaches the commit's message past Copy commit ID"
    );
    content_to_top(cx, &browser);
    click_entry(cx, &browser, 2);
    assert_eq!(selected(cx), Some(2));
    assert_eq!(
        in_list(cx),
        entry(2),
        "focus moves from the message to the clicked entry"
    );
    assert!(
        !cx.update(|window, _| window.context_stack().is_empty()),
        "the frame draws the stop that holds focus"
    );

    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
    assert!(cx.update(|window, _| filter.is_focused(window)));
    click_entry(cx, &browser, 1);
    assert_eq!(selected(cx), Some(1));
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "focus in the filter stays"
    );
}

/// Clicks entry `index`, shown whole in the entry list, and lets its
/// commit's read land.
fn click_entry(cx: &mut VisualTestContext, browser: &Entity<ReflogBrowser>, index: usize) {
    let selector: &'static str = format!("reflog-entry-{index}").leak();
    let entry = rendered(cx, selector);
    let list = rendered(cx, "reflog-list");
    assert!(shows_whole(list, entry), "{selector} {entry:?} in {list:?}");
    cx.simulate_click(entry.center(), Modifiers::default());
    settle_reads(cx, browser);
}

/// Scrolls the Reflog's content to its start.
fn content_to_top(cx: &mut VisualTestContext, browser: &Entity<ReflogBrowser>) {
    browser.update(cx, |this, _| {
        this.content.scroll().set_offset(point(px(0.), px(0.)));
    });
    cx.update(|window, _| window.refresh());
    draw(cx);
}

/// A click on an entry from the filter, with the content scrolled past
/// the filter to the entry list, moves nothing as the entry's commit
/// lands, at 18 pt in a 461 × 490 half tile: the content keeps its
/// offset, the clicked entry stays under the pointer and focus stays in
/// the filter. Only the log's read, which adds the scope's summary above
/// the filter, scrolls back to it; an entry's landing did too, so the
/// content scrolled back up to the filter and the list moved down from
/// under the pointer.
#[gpui_kit::test]
async fn a_click_from_the_filter_moves_nothing_as_its_entry_lands(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    set_interface_text_size(cx, &root, 18);
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
    let filter_text =
        |cx: &mut VisualTestContext| cx.read(|cx| browser.read(cx).query.read(cx).input_bounds());
    let offset = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, _| this.content.scroll().offset().y)
    };
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "the filter holds focus"
    );

    // The content scrolled until the entry list starts at its top, the
    // filter above it, out of view.
    let content = rendered(cx, "reflog-browser-content");
    let list = in_content(cx, &browser, "reflog-list");
    let scrolled = content.top() - list.top();
    browser.update(cx, |this, _| {
        this.content.scroll().set_offset(point(px(0.), scrolled));
    });
    cx.update(|window, _| window.refresh());
    draw(cx);
    assert_eq!(offset(cx), scrolled, "the content scrolls to the list");
    assert!(
        filter_text(cx).bottom() <= content.top(),
        "the filter {:?} lies above the content {content:?}",
        filter_text(cx)
    );
    let entry = rendered(cx, "reflog-entry-2");
    assert!(shows_whole(content, entry), "{entry:?} in {content:?}");

    click_entry(cx, &browser, 2);
    let selected = browser.read_with(cx, |this, _| {
        let page = this.page.as_ref().expect("the log loaded");
        (
            this.selected.clone(),
            this.commit.as_ref().map(|commit| commit.oid.clone()),
        ) == (
            Some(page.entries[2].clone()),
            Some(page.entries[2].oid.clone()),
        )
    });
    assert!(selected, "the click selects the entry and its commit lands");
    assert_eq!(offset(cx), scrolled, "the content keeps its offset");
    assert_eq!(
        rendered(cx, "reflog-entry-2"),
        entry,
        "the clicked entry stays under the pointer"
    );
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "focus stays in the filter"
    );
}

/// Selecting another entry keeps the last entry's details drawn where
/// they are, faded behind the read's loading row, until the new entry's
/// commit lands and swaps in within one frame, with the content scrolled
/// until the entry list starts at its top: the list's rows and the
/// details stand where they stood before the click, in the frame after
/// it and in the frame the commit lands in. Nothing acts on the kept
/// details: Review recovery branch… reviews nothing while the read runs,
/// and Cancel drops them rather than leave the last commit under the new
/// entry's heading. The selection cleared the details at once, so the
/// content shrank, its scroll moved the list down, and everything below
/// it moved again as the commit landed.
#[gpui_kit::test]
async fn a_selection_keeps_the_details_in_place_until_its_commit_lands(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    // Entries 1 to 3 are empty commits, whose details take the same room.
    click_entry(cx, &browser, 1);
    let content = rendered(cx, "reflog-browser-content");
    let list = in_content(cx, &browser, "reflog-list");
    let scrolled = content.top() - list.top();
    browser.update(cx, |this, _| {
        assert!(this.content.scroll().max_offset().y > -scrolled);
        this.content.scroll().set_offset(point(px(0.), scrolled));
    });
    cx.update(|window, _| window.refresh());
    draw(cx);
    let places = |cx: &mut VisualTestContext| -> Vec<(&'static str, Bounds<Pixels>)> {
        [
            "reflog-list",
            "reflog-entry-0",
            "reflog-entry-1",
            "reflog-entry-2",
            "reflog-entry-3",
            "reflog-selected-object",
            "reflog-commit-metadata",
            "reflog-commit-message",
            "review-reflog-recovery",
        ]
        .into_iter()
        .map(|selector| (selector, rendered(cx, selector)))
        .collect()
    };
    let submitted = |cx: &mut VisualTestContext| browser.read_with(cx, |this, _| this.submitted);
    let review = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| browser.update(cx, |this, cx| this.recover(window, cx)));
    };
    let before = places(cx);

    // Entry 2, its read held as a slow read is.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let entry = rendered(cx, "reflog-entry-2");
    cx.simulate_click(entry.center(), Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds("cancel-reflog-read").is_some(),
        "the read shows its loading row"
    );
    assert_eq!(
        places(cx),
        before,
        "the frame after the click moves nothing"
    );
    let reads = submitted(cx);
    review(cx);
    assert_eq!(
        submitted(cx),
        reads,
        "Review reviews nothing while the read runs"
    );
    drop(held);
    settle_reads(cx, &browser);
    assert_eq!(
        places(cx),
        before,
        "the frame the entry lands in moves nothing"
    );
    browser.read_with(cx, |this, _| {
        let page = this.page.as_ref().expect("the log loaded");
        assert_eq!(
            this.commit.as_ref().map(|landed| landed.oid.clone()),
            Some(page.entries[2].oid.clone()),
            "entry 2's details swapped in"
        );
    });

    // Entry 3, its read cancelled: the kept details go with it.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let entry = rendered(cx, "reflog-entry-3");
    cx.simulate_click(entry.center(), Modifiers::default());
    draw(cx);
    assert_eq!(places(cx), before, "the next click moves nothing");
    cx.update(|window, cx| {
        browser.update(cx, |this, cx| {
            this.cancel();
            this.leave_loading_row(window, cx);
            cx.notify();
        })
    });
    drop(held);
    settle_reads(cx, &browser);
    assert!(
        cx.debug_bounds("reflog-commit-metadata").is_none(),
        "no details stand under entry 3's heading"
    );
    let reads = submitted(cx);
    review(cx);
    assert_eq!(
        submitted(cx),
        reads,
        "Review reviews nothing without its details"
    );
}

/// While an entry's read runs over the last entry's details, kept drawn
/// and faded, an assistive technology reaches none of that entry's
/// text, its metadata, message or changed files, and Tab from the read's
/// Cancel passes over the kept message to the recovery branch's name;
/// once the entry's own details land, they are what it reaches, and the
/// message is a Tab stop again. `invisible` hid the kept metadata from
/// sight only, GPUI writing a node as an element prepaints, and the
/// message, still a Tab stop, and the changed files were read under the
/// new entry's heading as its own.
///
/// The test platform builds no accessibility tree, so the test builds
/// what GPUI would: the dialog's own node, the nodes the wrappers wrote
/// in the Reflog's content, each where it was drawn, and the message
/// editor's, which the kit writes itself, under the nearest of them
/// around it, walked through AccessKit's filter.
#[gpui_kit::test]
async fn kept_details_are_out_of_reach_until_their_entry_lands(cx: &mut TestAppContext) {
    use accesskit::{Node, Rect, Role as A11yRole};

    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    // Entry 0 changes file-0.txt; entry 1, an empty commit, none.
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    content_to_end(cx, &browser);
    let reached = |cx: &mut VisualTestContext| -> Vec<String> {
        written::forget();
        draw(cx);
        let scale = cx.update(|window, _| f64::from(window.scale_factor()));
        let size = cx.update(|window, _| window.viewport_size());
        let window = Rect {
            x0: 0.,
            y0: 0.,
            x1: f64::from(f32::from(size.width)) * scale,
            y1: f64::from(f32::from(size.height)) * scale,
        };
        let mut tree =
            written::Assembly::default().node("dialog", Node::new(A11yRole::Dialog), None);
        let mut inside: Vec<(u64, String)> = written::inside("reflog-browser-content")
            .into_iter()
            .filter_map(|id| Some((written::get(&id)?.order, id)))
            .collect();
        inside.sort();
        for (_, id) in inside {
            tree = tree.written(&id, Some("dialog"));
        }
        if cx.debug_bounds("reflog-commit-message").is_some() {
            let around = ["reflog-commit-message", "reflog-browser-content"]
                .into_iter()
                .find(|id| written::get(id).is_some());
            let mut editor = Node::new(A11yRole::MultilineTextInput);
            editor.set_label("Reflog commit message");
            tree = tree.node("reflog-commit-message-editor", editor, around);
        }
        reachable(tree.tree(window, None))
            .into_iter()
            .filter_map(|node| node.name)
            .collect()
    };
    let metadata = || {
        written::get("reflog-commit-metadata")
            .and_then(|written| written.node.value().map(str::to_owned))
    };
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let this = browser.read(cx);
            let message = this
                .message
                .as_ref()
                .map(|message| message.read(cx).focus_handle(cx));
            (
                message.is_some_and(|message| message.is_focused(window)),
                this.name.read(cx).focus_handle(cx).is_focused(window),
            )
        })
    };
    const MESSAGE: &str = "Reflog commit message";

    let landed = reached(cx);
    let first = metadata().expect("entry 0's metadata is a node");
    for name in [first.as_str(), "file-0.txt", MESSAGE] {
        assert!(
            landed.iter().any(|reached| reached.contains(name)),
            "entry 0's {name:?} is reached: {landed:?}"
        );
    }

    // Entry 1, its read held as a slow read is.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let entry = browser.read_with(cx, |this, _| this.page.as_ref().unwrap().entries[1].clone());
    cx.update(|window, cx| browser.update(cx, |this, cx| this.select(entry, window, cx)));
    let reading = reached(cx);
    assert!(
        browser.read_with(cx, |this, _| this.reading_over_details()),
        "entry 0's details are kept while entry 1's read runs"
    );
    assert_eq!(metadata(), None, "the kept metadata writes no node");
    for name in [first.as_str(), "file-0.txt", MESSAGE] {
        assert!(
            !reading.iter().any(|reached| reached.contains(name)),
            "entry 0's {name:?} is out of reach under entry 1's heading: {reading:?}"
        );
    }
    let cancel = browser.read_with(cx, |this, _| this.cancel_read_handle().clone());
    cx.update(|window, cx| window.focus(&cancel, cx));
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        focused(cx),
        (false, true),
        "Tab from Cancel passes over the kept message to the branch name"
    );

    drop(held);
    settle_reads(cx, &browser);
    let second = reached(cx);
    let own = metadata().expect("entry 1's metadata is a node");
    assert_ne!(own, first, "entry 1's metadata swapped in");
    assert!(
        second.contains(&own),
        "entry 1's metadata is reached: {second:?}"
    );
    assert!(
        second.iter().any(|reached| reached == MESSAGE),
        "entry 1's message is reached: {second:?}"
    );
    assert!(
        !second.iter().any(|reached| reached.contains("file-0.txt")),
        "entry 1 changes no file: {second:?}"
    );
    let copy = browser.update(cx, |this, cx| this.content.focus("copy-reflog-oid", cx));
    cx.update(|window, cx| window.focus(&copy, cx));
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        focused(cx),
        (true, false),
        "Tab from Copy commit ID reaches entry 1's message"
    );
}

/// A read that fails over kept details takes them with it: with the
/// newest entry's commit landed, the pruned commit's entry selected
/// keeps that commit drawn, faded, while its read runs, and as the read
/// fails no commit stands under the pruned entry's heading, no loading
/// row stays, and the error stands in the details' place, where their
/// metadata began.
#[gpui_kit::test]
async fn a_failed_read_over_kept_details_leaves_its_error_in_their_place(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = pruned_repository(fixture.path());
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let entries = browser.read_with(cx, |this, _| this.page.as_ref().unwrap().entries.clone());
    let select = |cx: &mut VisualTestContext, entry: &ReflogEntry| {
        let entry = entry.clone();
        cx.update(|window, cx| browser.update(cx, |this, cx| this.select(entry, window, cx)));
        draw(cx);
    };
    select(cx, &entries[0]);
    settle_reads(cx, &browser);
    let metadata = in_content(cx, &browser, "reflog-commit-metadata");

    // HEAD@{1}, the pruned commit, its read held as a slow read is.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    select(cx, &entries[1]);
    assert!(
        browser.read_with(cx, |this, _| this.reading_over_details()),
        "the newest entry's details are kept while the read runs"
    );
    assert_eq!(
        in_content(cx, &browser, "reflog-commit-metadata"),
        metadata,
        "the kept details stand where they stood"
    );
    drop(held);
    settle_reads(cx, &browser);
    for selector in [
        "reflog-commit-metadata",
        "reflog-commit-message",
        "reflog-commit-files",
        "reflog-loading",
    ] {
        assert!(
            cx.debug_bounds(selector).is_none(),
            "{selector} is gone as the read fails"
        );
    }
    assert!(
        browser.read_with(cx, |this, _| this.commit.is_none()
            && this.message.is_none()),
        "no commit stands under the pruned entry's heading"
    );
    let error = in_content(cx, &browser, "reflog-error");
    assert!(
        (error.top() - metadata.top()).abs() <= px(0.5),
        "the error {error:?} stands where the metadata began, {metadata:?}"
    );
}

/// A recovery branch name already taken fails the recovery review, whose
/// error stands below Review recovery branch…, the button that asked for
/// it, as its loading row does while it reads, and the content, scrolled
/// down to the button, scrolls on to show the error whole. The entry
/// list keeps its place in the content, and the filter, which
/// the pointer's presses left holding focus, is not scrolled back into
/// view. The error stood above the list, which moved down by its height,
/// far from the button and out of the content's view.
#[gpui_kit::test]
async fn a_recovery_reviews_error_stands_below_its_button(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    git(repo.path(), &["branch", "recovery/taken"]);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    cx.update(|window, cx| {
        browser.update(cx, |this, cx| {
            this.name.update(cx, |input, cx| {
                input.set_value("recovery/taken", window, cx);
            });
        });
    });
    content_to_end(cx, &browser);
    let list = in_content(cx, &browser, "reflog-list");
    let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
    assert!(cx.update(|window, _| filter.is_focused(window)));

    // Review, its read held as a slow read is.
    let held = browser.read_with(cx, |this, _| this.hold_reader());
    let review = rendered(cx, "review-reflog-recovery");
    cx.simulate_click(review.center(), Modifiers::default());
    draw(cx);
    let loading = rendered(cx, "cancel-reflog-read");
    assert!(
        loading.top() >= review.bottom(),
        "the review's loading row {loading:?} stands below Review {review:?}"
    );
    assert_eq!(in_content(cx, &browser, "reflog-list"), list);

    drop(held);
    settle_reads(cx, &browser);
    let error = browser
        .read_with(cx, |this, _| this.error.clone())
        .expect("the review fails");
    assert!(error.contains("already exists"), "{error}");
    let review = rendered(cx, "review-reflog-recovery");
    let shown = rendered(cx, "reflog-error");
    assert!(
        shown.top() >= review.bottom(),
        "the error {shown:?} stands below Review {review:?}"
    );
    let content = rendered(cx, "reflog-browser-content");
    assert!(
        shows_whole(content, shown) && shows_whole(content, review),
        "the content {content:?} shows the error {shown:?} and Review {review:?}"
    );
    assert_eq!(
        in_content(cx, &browser, "reflog-list"),
        list,
        "the list keeps its place"
    );
    assert!(
        cx.update(|window, _| filter.is_focused(window)),
        "the filter keeps focus"
    );
    assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
}

/// Where `selector` lies in the Reflog's content at offset zero: its
/// place in the content, which scrolling the content leaves.
fn in_content(
    cx: &mut VisualTestContext,
    browser: &Entity<ReflogBrowser>,
    selector: &'static str,
) -> Bounds<Pixels> {
    let offset = browser.read_with(cx, |this, _| this.content.scroll().offset());
    rendered(cx, selector) - point(px(0.), offset.y)
}

/// In a 461 × 490 half tile, at 13 and 18 pt, every Tab stop of the
/// Reflog draws its ring whole and in view while the pointer moves, with
/// the log alone and with an entry selected, whose form lies below the
/// content's fold, and so does every entry the arrow keys move focus onto
/// in the entry list, which is one Tab stop: Down through all twelve from
/// the first, past the list's fold and the content's, then Home and End.
/// Focus moved onto an entry once stayed where the entry lay, past the
/// list's or the content's fold, the first cut by the fold and the rest
/// drawing no ring, and the read-only commit message drew no ring at any
/// size.
#[gpui_kit::test]
async fn entry_list_cues_entries_beyond_its_edge(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_resize(size(px(1000.), px(980.)));
    draw(cx);
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let scroll = browser.read_with(cx, |this, _| this.entries.scroll().clone());
    let rows: Vec<&'static str> = (0..12)
        .map(|index| &*format!("reflog-entry-{index}").leak())
        .collect();
    assert_scroll_cue(cx, &root, &scroll, "reflog-list", room, &rows);
}

/// Tab from the filter onto the entry list scrolls the Reflog's content
/// to the list's own box, which keeps the ring's room around its
/// entries, and no further, at 18 pt in a 461 × 490 half tile with an
/// entry selected, the list past the content's fold: the box ends at the content's
/// foot, or starts at its top where it is the taller, as when the list's
/// cue lay in a column of its own around it. The list is the node its
/// group reveal reads since the cue draws over it (`tags::Cued`), so the
/// reveal keeps no room of its own: revealed with the ring's room again
/// around that box, the content scrolled 3 px further than it had.
#[gpui_kit::test]
async fn tab_onto_the_entries_scrolls_the_content_to_the_list_alone(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 3);
    let (_host, root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_resize(size(px(461.), px(490.)));
    set_interface_text_size(cx, &root, 18);
    // With an entry selected, its details stand below the list, so the
    // content reaches past the list's box and stops the reveal nowhere.
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
    cx.update(|window, cx| window.focus(&filter, cx));
    draw(cx);
    let content = browser.read_with(cx, |this, _| this.content.scroll().clone());
    content.set_offset(point(px(0.), px(0.)));
    draw(cx);
    let before = content.offset().y;
    let folded = rendered(cx, "reflog-list");
    assert!(
        folded.bottom() > content.bounds().bottom(),
        "the list {folded:?} lies past the content's fold, {:?}",
        content.bounds()
    );
    cx.simulate_keystrokes("tab");
    settle_reads(cx, &browser);
    draw(cx);
    let focused = cx.update(|window, cx| browser.read(cx).focused_index(window, cx));
    assert_eq!(focused, Some(0), "Tab moves focus onto the first entry");
    let (list, viewport) = (rendered(cx, "reflog-list"), content.bounds());
    let after = content.offset().y;
    assert!(
        after < before && -after < content.max_offset().y - px(0.5),
        "the content scrolls to the list, {before:?} to {after:?}, short of its reach, {:?}",
        content.max_offset().y
    );
    let edge = if list.size.height > viewport.size.height {
        list.top() - viewport.top()
    } else {
        list.bottom() - viewport.bottom()
    };
    assert!(
        edge.abs() < px(0.5),
        "the list's box {list:?} meets the content's edge, {viewport:?}, scrolled from \
             {before:?} to {after:?}: {edge:?} past it"
    );
}

/// The dialog's text starts at one inset at 1480 × 980: the title, the
/// explanation, the entries' text and the scope and filter fields' text
/// started at three (the content edge, 8 px and 11 px in). An entry
/// whose text is whole there shows no tooltip, which covered the entry
/// above; in a narrow tile, where the entry cuts its text, it does.
#[gpui_kit::test]
async fn the_reflog_text_starts_at_one_inset_and_only_cut_entries_have_tooltips(
    cx: &mut TestAppContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 3);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let content = rendered(cx, "reflog-browser-content");
    let (scope, query) = cx.read(|cx| {
        let this = browser.read(cx);
        (
            this.scope.read(cx).input_bounds().left(),
            this.query.read(cx).input_bounds().left(),
        )
    });
    let starts = [
        ("title", rendered(cx, "reflog-title").left()),
        ("explanation", rendered(cx, "reflog-explanation").left()),
        ("summary", rendered(cx, "reflog-scope-summary").left()),
        ("entry", rendered(cx, "reflog-entry-text-0").left()),
        ("scope field", scope),
        ("filter", query),
    ];
    // The content keeps the focus ring's room inside its edge.
    let edge = content.left() + cx.update(|_, cx| appearance::button_ring_room(cx));
    for (name, start) in starts {
        assert_eq!(start, edge + TEXT_INSET, "{name}: {starts:?}");
    }
    let whole = rendered(cx, "reflog-entry-text-0");
    assert!(whole.size.width > px(400.), "{whole:?}");
    assert_eq!(hovered_tooltips(cx, "reflog-entry-0"), 0, "a whole entry");

    cx.simulate_resize(size(px(461.), px(700.)));
    draw(cx);
    assert_eq!(hovered_tooltips(cx, "reflog-entry-0"), 1, "a cut entry");
}

/// Runs Git in `path` with no configuration beyond the fixture identity,
/// returning its output without the trailing newline.
fn git(path: &std::path::Path, args: &[&str]) -> String {
    let output = std::process::Command::new("git")
        .args([
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "core.hooksPath=/dev/null",
        ])
        .args(args)
        .current_dir(path)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env(
            gitturtle_core::test_fixture::FSYNC_NONE_ENV.0,
            gitturtle_core::test_fixture::FSYNC_NONE_ENV.1,
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap().trim_end().into()
}

/// [`changed_repository`] with HEAD moved on to one more commit and back,
/// that commit's object then removed as pruning removes it: HEAD@{1}
/// names a commit no longer available locally.
fn pruned_repository(directory: &std::path::Path) -> GitRepository {
    let repo = changed_repository(directory, 1);
    git(
        repo.path(),
        &["commit", "--quiet", "--allow-empty", "-m", "Pruned"],
    );
    let oid = git(repo.path(), &["rev-parse", "HEAD"]);
    git(repo.path(), &["reset", "--quiet", "--hard", "HEAD~1"]);
    let objects = repo.path().join(".git/objects");
    std::fs::remove_file(objects.join(&oid[..2]).join(&oid[2..])).unwrap();
    repo
}

/// Focus belongs to the entry it is on, not to its place: with the
/// filter narrowed to "commit 1", the keyboard on its second entry,
/// "Commit 1", then the filter emptied under it, which lets nine
/// entries in above it, focus stays on "Commit 1", now eleventh, and
/// the list's one Tab stop goes with it. Keyed by place, focus passed
/// to "Commit 10", the entry that moved into the second place. Among
/// three identical lines, focus stays on the one it is on as the filter
/// lets in its look-alike above it; counted by the lines like it above
/// it, focus passed to that one. A fourth written at the top leaves
/// every entry below it its ID.
#[gpui_kit::test]
async fn focus_stays_on_its_entry_as_entries_come_in_above_it(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 1);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let filter = |text: &'static str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let query = browser.read(cx).query.clone();
            query.update(cx, |input, cx| input.set_value(text, window, cx));
        });
        draw(cx);
    };
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let this = browser.read(cx);
            let index = this.focused_index(window, cx)?;
            Some((index, this.matches(cx)[index].message.clone()))
        })
    };
    filter("commit 1", cx);
    cx.simulate_keystrokes("tab down");
    settle_reads(cx, &browser);
    draw(cx);
    assert_eq!(
        focused(cx),
        Some((1, "commit: Commit 1".to_owned())),
        "the keyboard is on the narrowed list's second entry"
    );

    filter("", cx);
    assert_eq!(
        focused(cx),
        Some((10, "commit: Commit 1".to_owned())),
        "focus stays on its entry, now eleventh"
    );
    assert!(cx.debug_bounds("reflog-entry-10").is_some(), "and is drawn");

    // Identical lines: one line written three times in one second, as a
    // script repeating a command writes it, read again. With the filter
    // narrowed to "@{1", which lets in HEAD@{1} but neither HEAD@{0}
    // above it nor HEAD@{2} below it, the keyboard on HEAD@{1}, then the
    // filter emptied, focus stays on HEAD@{1}, now second. Counted by the
    // lines like it above it among the entries the filter let in, focus
    // passed to HEAD@{0}; counted by those below it, to HEAD@{2}.
    let tip = git(repo.path(), &["rev-parse", "HEAD"]);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let line = format!(
        "{tip} {tip} Fixture <fixture@example.invalid> {now} +0000\treset: moving to HEAD\n"
    );
    let log = repo.path().join(".git/logs/HEAD");
    let mut written = std::fs::read_to_string(&log).unwrap();
    written.push_str(&line.repeat(3));
    std::fs::write(&log, written).unwrap();
    cx.update(|window, cx| browser.update(cx, |this, cx| this.refresh(window, cx)));
    settle_reads(cx, &browser);
    let selector = |index: usize, cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, cx| this.matches(cx)[index].selector.clone())
    };
    filter("@{1", cx);
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_eq!(
        focused(cx),
        Some((0, "reset: moving to HEAD".to_owned())),
        "the keyboard is on the narrowed list's first entry"
    );
    assert_eq!(selector(0, cx), "HEAD@{1}");

    filter("", cx);
    assert_eq!(
        focused(cx),
        Some((1, "reset: moving to HEAD".to_owned())),
        "focus stays on its look-alike entry, now second"
    );
    assert_eq!(selector(1, cx), "HEAD@{1}");
    assert!(cx.debug_bounds("reflog-entry-1").is_some(), "and is drawn");

    // A fourth look-alike written at the top, and the log read again,
    // leaves every entry below it the ID, and focus key, it had.
    let ids = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |this, cx| this.entry_keys(&this.matches(cx)))
    };
    let before = ids(cx);
    let mut written = std::fs::read_to_string(&log).unwrap();
    written.push_str(&line);
    std::fs::write(&log, written).unwrap();
    cx.update(|window, cx| browser.update(cx, |this, cx| this.refresh(window, cx)));
    settle_reads(cx, &browser);
    let after = ids(cx);
    assert_eq!(after.len(), before.len() + 1, "{after:?}");
    assert_eq!(after[1..], before[..], "the entries below keep their IDs");
}

/// Lets every read the browser started land, and any read a landing
/// reply starts: its reader answers on its own thread, which
/// `run_until_parked` cannot wait for.
fn settle_reads(cx: &mut VisualTestContext, browser: &Entity<ReflogBrowser>) {
    for _ in 0..4 {
        browser.read_with(cx, |this, _| this.drain_reader());
        cx.executor().run_until_parked();
        if !browser.read_with(cx, |this, _| this.pending) {
            draw(cx);
            return;
        }
    }
    panic!("the Reflog's reads land");
}

/// Presses `key` on the Reflog, lets the read it starts land and adds to
/// `failures`, named by `at`, unless focus moves to entry `index`, whose
/// Button draws its ring whole, every side inside the list's and the
/// content's clips, while the pointer moves: an entry left past either
/// fold is cut by it or draws no ring at all.
#[expect(dead_code, reason = "Used by app-side narrow reflog sweep helper")]
fn key_to_entry(
    cx: &mut VisualTestContext,
    browser: &Entity<ReflogBrowser>,
    key: &str,
    index: usize,
    at: &str,
    failures: &mut Vec<String>,
) {
    cx.simulate_keystrokes(key);
    settle_reads(cx, browser);
    draw(cx);
    cx.simulate_mouse_move(point(px(2.), px(2.)), None, Modifiers::default());
    draw(cx);
    let at = format!("{at}, {key} to entry {index}");
    let focused = cx.update(|window, cx| browser.read(cx).focused_index(window, cx));
    if focused != Some(index) {
        failures.push(format!("{at}: focus is on {focused:?}"));
        return;
    }
    let selector: &'static str = format!("reflog-entry-{index}").leak();
    let entry = rendered(cx, selector);
    let ring =
        entry.dilate(appearance::BUTTON_FOCUS_RING.gap + appearance::BUTTON_FOCUS_RING.width);
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let rings: Vec<_> = gitturtle_ui::focus_ring::painted_outlines_where(cx, |color| {
        color.a > 0.
            && Hsla {
                a: accent.a,
                ..color
            } == accent
    })
    .into_iter()
    .filter(|outline| {
        outline.drawn
            && [
                (outline.bounds.left(), ring.left()),
                (outline.bounds.top(), ring.top()),
                (outline.bounds.right(), ring.right()),
                (outline.bounds.bottom(), ring.bottom()),
            ]
            .into_iter()
            .all(|(drawn, expected)| (drawn - expected).abs() <= px(0.5))
    })
    .collect();
    if rings.is_empty() {
        failures.push(format!(
            "{at}: the entry at {entry:?} paints no ring in view"
        ));
    }
    for outline in rings.iter().filter(|outline| !outline.whole) {
        failures.push(format!(
            "{at}: a clip cuts its ring at {:?}, sides {:?}",
            outline.bounds, outline.sides
        ));
    }
}

/// Twelve HEAD reflog entries, as on the native fixture, so the entry list
/// fills its height; the newest commit changes `files` files.
fn changed_repository(directory: &std::path::Path, files: usize) -> GitRepository {
    let repo = fixture_repository(directory.join("repository"));
    for index in 0..11 {
        let message = format!("Commit {index}");
        git(
            repo.path(),
            &["commit", "--quiet", "--allow-empty", "-m", &message],
        );
    }
    for index in 0..files {
        let name = format!("file-{index}.txt");
        std::fs::write(repo.path().join(&name), format!("{name}\n")).unwrap();
    }
    git(repo.path(), &["add", "--all"]);
    git(
        repo.path(),
        &["commit", "--quiet", "-m", "Add files\n\nWith a body."],
    );
    repo
}

/// The application at 1000x680 with the Reflog browser open on `repo`'s
/// HEAD log, read and drawn.
async fn opened_browser<'a>(
    cx: &'a mut TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    Entity<ReflogBrowser>,
    &'a mut VisualTestContext,
) {
    let (host, root, cx) = window(cx, repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let browser = cx.update(|window, cx| {
        let browser = cx.new(|cx| {
            ReflogBrowser::new(
                host.clone() as Rc<dyn RecoveryHost>,
                repo.clone(),
                window,
                cx,
            )
        });
        browser.update(cx, |this, cx| this.refresh(window, cx));
        show_reflog_browser(browser.clone(), window, cx);
        browser
    });
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the log is read").await;
    draw(cx);
    park_pointer(cx);
    (host, root, browser, cx)
}

fn park_pointer(cx: &mut VisualTestContext) {
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);
}

/// `inner` lies whole inside `outer`, within float error, and has height.
fn shows_whole(outer: Bounds<Pixels>, inner: Bounds<Pixels>) -> bool {
    let slack = px(0.01);
    inner.size.height > px(0.)
        && outer.left() <= inner.left() + slack
        && outer.top() <= inner.top() + slack
        && outer.right() + slack >= inner.right()
        && outer.bottom() + slack >= inner.bottom()
}

/// At 1000x680 and the default text size, a selected entry whose commit
/// changes three files takes the content past its height bound. The
/// content scrolls to reach the branch form, and none of its children
/// shrinks to make room: the entry list shows whole entries, the
/// changed-file list whole rows and the message editor its 110 px, each
/// below the one before.
#[gpui_kit::test]
async fn selected_entry_keeps_lists_and_message_whole(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 3);
    let (host, _root, cx) = window(cx, &repo);
    cx.simulate_resize(size(px(1000.), px(680.)));
    draw(cx);
    let browser = cx.update(|window, cx| {
        let browser = cx.new(|cx| {
            ReflogBrowser::new(
                host.clone() as Rc<dyn RecoveryHost>,
                repo.clone(),
                window,
                cx,
            )
        });
        browser.update(cx, |this, cx| this.refresh(window, cx));
        show_reflog_browser(browser.clone(), window, cx);
        browser
    });
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the log is read").await;
    let entry = browser.read_with(cx, |this, _| {
        let page = this.page.as_ref().expect("the log loaded");
        assert_eq!(page.entries.len(), 12);
        page.entries[0].clone()
    });
    cx.update(|window, cx| browser.update(cx, |this, cx| this.select(entry, window, cx)));
    let read = browser.update(cx, |this, _| this.task.take());
    read.expect("the commit is read").await;
    assert_eq!(browser.read_with(cx, |this, _| this.changes.len()), 3);
    draw(cx);
    cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
    draw(cx);

    let content = rendered(cx, "reflog-browser-content");
    let list = rendered(cx, "reflog-list");
    let entry = rendered(cx, "reflog-entry-0");
    assert!(
        shows_whole(list, entry) && shows_whole(content, entry),
        "the first entry {entry:?} lies whole in the list {list:?} and the content {content:?}"
    );
    let files = rendered(cx, "reflog-commit-files");
    let file = rendered(cx, "reflog-commit-file-0");
    assert!(
        shows_whole(files, file),
        "the first changed file {file:?} lies whole in its list {files:?}"
    );
    let message = rendered(cx, "reflog-commit-message");
    assert_eq!(
        message.size.height,
        px(110.),
        "the message editor {message:?}"
    );

    let stack = [
        "reflog-entries",
        "reflog-commit-metadata",
        "reflog-commit-message",
        "reflog-commit-files",
        "reflog-recovery-name-label",
    ];
    for pair in stack.windows(2) {
        let (above, below) = (rendered(cx, pair[0]), rendered(cx, pair[1]));
        assert!(
            above.bottom() <= below.top() + px(0.01),
            "{} {above:?} overlaps {} {below:?}",
            pair[0],
            pair[1]
        );
    }

    let form = rendered(cx, "review-reflog-recovery");
    assert!(
        form.bottom() > content.bottom(),
        "the content {content:?} needs no scrolling to show the branch form {form:?}"
    );
    let position = rendered(cx, "reflog-explanation").center();
    cx.simulate_mouse_move(position, None, Modifiers::default());
    draw(cx);
    cx.simulate_event(ScrollEvent {
        position,
        delta: ScrollDelta::Pixels(point(px(0.), px(-2000.))),
        modifiers: Modifiers::default(),
        touch_phase: TouchPhase::Moved,
        source: Default::default(),
    });
    draw(cx);
    assert_eq!(rendered(cx, "reflog-browser-content"), content);
    let form = rendered(cx, "review-reflog-recovery");
    assert!(
        shows_whole(content, form),
        "scrolled to its end, the content {content:?} shows the branch form {form:?}"
    );
    let label = rendered(cx, "reflog-recovery-name-label");
    assert!(
        shows_whole(content, label),
        "scrolled to its end, the content {content:?} shows the branch name label {label:?}"
    );
}

/// At 18 pt in a 1,480 × 800 window the Reflog, its newest entry
/// selected, takes what its dialog's cap leaves it and scrolls the rest:
/// Tab reaches every stop, Review recovery branch… among them, and each
/// draws its whole ring, which no clip cuts. In the dialog's own
/// scrolling body the content took the window's height less 240 px, more
/// than the title and footer leave at 18 pt, and the dialog cut the
/// rings of the selected entry's message, the recovery branch's name and
/// Review recovery branch… at its foot.
#[gpui_kit::test]
async fn selected_entry_paints_the_selected_surface(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 3);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);

    let p = cx.update(|_, cx| palette(cx));
    let selected = gpui_kit::Background::from(Hsla::from(rgb(p.selected)));
    let entry = rendered(cx, "reflog-entry-0");
    let (fills, _) = appearance::painted_button(cx, entry);
    assert_eq!(fills, [selected], "the selected entry paints {fills:?}");
    let other = rendered(cx, "reflog-entry-1");
    let (fills, _) = appearance::painted_button(cx, other);
    assert!(fills.is_empty(), "an unselected entry paints {fills:?}");

    assert!(
        entry_button(
            0,
            "first".into(),
            "entry".into(),
            true,
            &CutEntries::default(),
            WeakEntity::new_invalid(),
            p
        )
        .is_selected()
    );
    assert!(
        !entry_button(
            1,
            "second".into(),
            "entry".into(),
            false,
            &CutEntries::default(),
            WeakEntity::new_invalid(),
            p
        )
        .is_selected()
    );
    let nodes = entry_nodes(
        cx,
        vec![
            entry_button(
                0,
                "first".into(),
                "selected entry".into(),
                true,
                &CutEntries::default(),
                WeakEntity::new_invalid(),
                p,
            ),
            entry_button(
                1,
                "second".into(),
                "other entry".into(),
                false,
                &CutEntries::default(),
                WeakEntity::new_invalid(),
                p,
            ),
        ],
    );
    let [selected, other] = nodes.as_slice() else {
        panic!("two nodes, not {nodes:?}");
    };
    assert_eq!(selected.role(), Role::Button);
    assert_eq!(selected.label(), Some("selected entry"));
    assert_eq!(selected.toggled(), Some(accesskit::Toggled::True));
    assert_eq!(other.toggled(), Some(accesskit::Toggled::False));
}

/// In a 461 px tile the dialog keeps inside the window, and at every
/// width each entry's text starts at the same inset inside the list,
/// whatever its length: never centred in its entry, and so never left
/// of the entry, the list or the window.
#[gpui_kit::test]
async fn entry_text_starts_inside_the_list_at_every_width(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 3);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let entries = browser.read_with(cx, |this, _| {
        this.page.as_ref().expect("the log loaded").entries.len()
    });
    assert_eq!(entries, 12);
    let mut inset = None;
    for width in [461., 1000.] {
        cx.simulate_resize(size(px(width), px(680.)));
        draw(cx);
        let list = rendered(cx, "reflog-list");
        assert!(
            list.left() >= px(0.) && list.right() <= px(width),
            "the list {list:?} in a {width} px window"
        );
        for index in 0..entries {
            let entry = rendered(cx, format!("reflog-entry-{index}").leak());
            let text = rendered(cx, format!("reflog-entry-text-{index}").leak());
            assert!(
                text.left() >= list.left() && text.right() <= entry.right(),
                "entry {index} at {width}: text {text:?} in {entry:?}, list {list:?}"
            );
            let offset = text.left() - entry.left();
            assert_eq!(
                offset,
                *inset.get_or_insert(offset),
                "entry {index}'s text inset at {width}"
            );
        }
    }
}

/// At 1000x680 the content's scrollbar paints beside it, in the dialog's
/// side padding, only while the content overflows: not for the log
/// alone, which fits, and at rest once a commit with eight changed files
/// takes the branch form below the fold. Its track starts beside the
/// content's ring room, where it once painted over the right side of a
/// focused entry's ring. Scrolled to its end, the thumb moves down.
#[gpui_kit::test]
async fn content_scrollbar_cues_the_fold(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 8);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    let track = rendered(cx, "reflog-browser-scrollbar");
    assert!(
        fills_inside(cx, track).is_empty(),
        "the content fits, yet its track {track:?} paints {:?}",
        fills_inside(cx, track)
    );

    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    assert_eq!(browser.read_with(cx, |this, _| this.changes.len()), 8);
    let content = rendered(cx, "reflog-browser-content");
    let track = rendered(cx, "reflog-browser-scrollbar");
    assert!(
        rendered(cx, "review-reflog-recovery").bottom() > content.bottom(),
        "the content {content:?} overflows"
    );
    let resting = thumb(cx, track).expect("a thumb at rest");
    assert!(
        resting.left() >= content.right(),
        "the thumb {resting:?} lies beside the content {content:?}"
    );
    // The content's right edge is the body's plus the ring room. The
    // track starts beyond it, so its fill covers no control's ring, as it
    // covered the right side of a focused entry's; its thumb stays in the
    // dialog's side padding, the kit's 16 px beyond the body.
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    assert!(
        track.left() >= content.right() - px(0.01),
        "the track {track:?} starts beside the content and its ring room {content:?}"
    );
    assert!(
        resting.right() <= content.right() - room + DIALOG_FOOTER_GAP + px(0.01),
        "the thumb {resting:?} stays inside the dialog's side padding"
    );
    // The kit insets its thumb 4 px from the track's ends.
    let inset = px(4.5);
    assert!(
        (resting.top() - content.top()).abs() < inset,
        "at the top of its scroll the thumb {resting:?} starts with the content {content:?}"
    );

    scroll_to_end(cx, "reflog-explanation");
    let form = rendered(cx, "review-reflog-recovery");
    assert!(shows_whole(content, form), "scrolled to its end, {form:?}");
    let scrolled = thumb(cx, track).expect("a thumb at the end");
    assert!(
        scrolled.top() > resting.top() + px(1.),
        "the thumb moves from {resting:?} to {scrolled:?}"
    );
    assert!(
        (scrolled.bottom() - content.bottom()).abs() < inset,
        "at its end the thumb {scrolled:?} ends with the content {content:?}"
    );
}

/// The selectors of the changed-file rows the tests read.
const FILE_ROWS: [&str; 8] = [
    "reflog-commit-file-0",
    "reflog-commit-file-1",
    "reflog-commit-file-2",
    "reflog-commit-file-3",
    "reflog-commit-file-4",
    "reflog-commit-file-5",
    "reflog-commit-file-6",
    "reflog-commit-file-7",
];

/// The changed-file list of `total` files is `rows` rows tall and shows
/// whole rows: its last visible row ends whole with it, and any next row
/// begins below it.
fn assert_whole_rows(cx: &mut VisualTestContext, rows: usize, total: usize, size: u8) {
    let list = rendered(cx, "reflog-commit-files");
    let first = rendered(cx, "reflog-commit-file-0");
    let row = first.size.height;
    assert!(
        (list.size.height - row * rows as f32).abs() < px(0.01),
        "at {size} pt the list {list:?} is {rows} rows of {row:?}"
    );
    let last = rendered(cx, FILE_ROWS[rows - 1]);
    assert!(
        shows_whole(list, last) && (last.bottom() - list.bottom()).abs() < px(0.01),
        "at {size} pt the last visible row {last:?} ends whole with the list {list:?}"
    );
    if rows < total {
        let next = rendered(cx, FILE_ROWS[rows]);
        assert!(
            next.top() >= list.bottom() - px(0.01),
            "at {size} pt the next row {next:?} begins below the list {list:?}"
        );
    }
}

/// At 11, 13 and 18 pt a commit with eight changed files shows the
/// number of whole rows that fits in 110 px at 13 pt, and a thumb beside
/// rows that keep clear of it.
#[gpui_kit::test]
async fn changed_files_show_whole_rows(cx: &mut TestAppContext) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), 8);
    let (_host, root, browser, cx) = opened_browser(cx, &repo).await;
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    let row = rendered(cx, "reflog-commit-file-0").size.height;
    let shown = (110. / row.as_f32()).floor() as usize;
    assert!(
        shown < 8,
        "{shown} rows of {row:?} leave eight files to scroll"
    );
    assert_eq!(shown, file_rows_shown());

    let mut heights = Vec::new();
    for size in [11_u8, 13, 18] {
        set_interface_text_size(cx, &root, size);
        // The list lies below the content's fold; bring it into view.
        content_to_end(cx, &browser);
        let list = rendered(cx, "reflog-commit-files");
        let content = rendered(cx, "reflog-browser-content");
        assert!(
            shows_whole(content, list),
            "at {size} pt {list:?} is in view"
        );
        assert_whole_rows(cx, shown, 8, size);
        let strip = Bounds::from_corners(
            point(list.right() - Scrollbar::width(), list.top()),
            list.bottom_right(),
        );
        let thumb = thumb(cx, strip)
            .unwrap_or_else(|| panic!("at {size} pt the list {list:?} paints a thumb"));
        for selector in &FILE_ROWS[..shown] {
            let text = rendered(cx, selector);
            assert!(
                text.right() <= strip.left() + px(0.01),
                "at {size} pt {selector} {text:?} keeps clear of the thumb {thumb:?}"
            );
        }
        heights.push(rendered(cx, "reflog-commit-file-0").size.height);
    }
    assert!(
        heights[0] < heights[1] && heights[1] < heights[2],
        "the rows follow the text size: {heights:?}"
    );
    set_interface_text_size(cx, &root, appearance::DEFAULT_INTERFACE_TEXT_SIZE);
}

/// With as many files as it shows, the changed-file list is as tall as its
/// rows and paints no thumb.
#[gpui_kit::test]
async fn changed_files_that_fit_paint_no_thumb(cx: &mut TestAppContext) {
    let shown = file_rows_shown();
    let fixture = tempfile::tempdir().unwrap();
    let repo = changed_repository(fixture.path(), shown);
    let (_host, _root, browser, cx) = opened_browser(cx, &repo).await;
    ReflogBrowser::select_newest(&browser, cx);
    park_pointer(cx);
    assert_eq!(browser.read_with(cx, |this, _| this.changes.len()), shown);
    assert_whole_rows(cx, shown, shown, 13);
    content_to_end(cx, &browser);
    let list = rendered(cx, "reflog-commit-files");
    let content = rendered(cx, "reflog-browser-content");
    assert!(shows_whole(content, list), "{list:?} is in view");
    assert!(
        fills_inside(cx, list).is_empty(),
        "a list of {shown} files {list:?} paints {:?}",
        fills_inside(cx, list)
    );
}
