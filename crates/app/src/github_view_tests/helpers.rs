use super::super::*;
use gpui_kit::component::Root;
use std::cell::RefCell;
use std::rc::Rc;

/// The panel over a window showing History, on the offline fixture,
/// signed in as its reviewer with its destination named, as
/// `a_working_read_waits_for_a_github_request_and_says_why` opens it.
pub(super) async fn busy_fixture_panel(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    busy_fixture_panel_from(cx, crate::views::tests::history_script(2, 3)).await
}

/// [`busy_fixture_panel`] over the repository `script` imports.
pub(super) async fn busy_fixture_panel_from(
    cx: &mut TestAppContext,
    script: String,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    let (fixture, app, cx) = crate::views::tests::history_window_from(cx, script).await;
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.review.fixture = true;
            panel.account = Some("offline-reviewer".into());
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
        panel
    });
    settle_panel(&app, cx).await;
    (fixture, app, panel, cx)
}

/// A review comment confirmed for sending.
pub(super) fn confirmed_comment() -> Confirmation {
    let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
    Confirmation {
        action: Action::Comment {
            pull: github::review::fixture_pull(false).capture(repository),
            body: "Looks right.".into(),
        },
        account: "offline-reviewer".into(),
    }
}

/// A PR from the window's first commit to its latest, both local, for
/// its Changes.
pub(super) fn local_pull(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> PullRequest {
    let (base, head) = app.read_with(cx, |app, _| {
        (
            app.commits.last().unwrap().oid.clone(),
            app.commits.first().unwrap().oid.clone(),
        )
    });
    assert_ne!(base, head);
    serde_json::from_value(serde_json::json!({
        "number": 7, "title": "Local", "body": null, "state": "open", "draft": false,
        "user": {"login": "river-chen"},
        "head": {"sha": head, "ref": "feature", "label": "river-chen:feature"},
        "base": {"sha": base, "ref": "main", "label": "gitturtle-fixture:main"}
    }))
    .unwrap()
}

/// Whether `text` names a store Linux does not have, or says the desktop keyring encrypts
/// what it holds, which a keyring without a password does not.
#[cfg(target_os = "linux")]
pub(super) fn misnames_the_linux_store(text: &str) -> bool {
    let lower = text.to_lowercase();
    ["keychain", "encrypt", "secure storage"]
        .iter()
        .any(|word| lower.contains(word))
}

/// How far apart the panel's 12 pt text ([`label`]) draws its lines: GPUI's default line
/// height, the golden ratio of the text size, snapped to a device pixel, as the text
/// element lays its lines out. Not [`Window::line_height`], the root style's, which is the
/// interface size's and rounds to a whole point.
pub(super) fn label_line(cx: &mut VisualTestContext) -> Pixels {
    cx.update(|window, _| {
        let size = appearance::ui_text(12.);
        let line = gpui_kit::phi().to_pixels(size.into(), window.rem_size());
        window.pixel_snap(line)
    })
}

/// The body and the lines drawn in it, each named, with where it lies, after a fresh draw:
/// each line of every text inside the body, read from the accessibility nodes the frame
/// wrote, with its lines at the panel's 12 pt line height (a text of another height counts
/// as one line), and each control of one line in `controls`.
pub(super) fn body_lines(
    cx: &mut VisualTestContext,
    controls: &[&'static str],
) -> (Bounds<Pixels>, Vec<(String, Pixels, Pixels)>) {
    use crate::native_accessibility::written;
    written::forget();
    crate::width_walk::frame(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = label_line(cx);
    let scale = cx.update(|window, _| window.scale_factor());
    let mut lines = Vec::new();
    for id in written::inside("github-panel") {
        let Some(text) = written::get(&id) else {
            continue;
        };
        let (Role::Label, Some(layout)) = (text.node.role(), text.layout) else {
            continue;
        };
        let (top, bottom) = (px(layout.y0 as f32 / scale), px(layout.y1 as f32 / scale));
        let count = (bottom - top) / line;
        if (count - count.round()).abs() < 0.05 && count.round() >= 1. {
            for index in 0..count.round() as usize {
                let at = top + line * index as f32;
                lines.push((format!("{id} line {}", index + 1), at, at + line));
            }
        } else {
            lines.push((id, top, bottom));
        }
    }
    for control in controls {
        if let Some(frame) = cx.debug_bounds(control) {
            lines.push((control.to_string(), frame.top(), frame.bottom()));
        }
    }
    assert!(
        lines
            .iter()
            .any(|(name, ..)| name.starts_with("github-connection-help")),
        "the body draws the connection help"
    );
    (body, lines)
}

/// Presses `keys` until `control` draws its focus ring, drawing three frames after each
/// press, and returns the body's scroll offset before the last press.
pub(super) fn settled_frame(
    cx: &mut VisualTestContext,
    scrolls: &[&ScrollHandle],
    max_extra: usize,
) {
    let mut prev: Vec<_> = scrolls.iter().map(|s| s.offset()).collect();
    crate::width_walk::frame(cx);
    for _ in 0..max_extra {
        let cur: Vec<_> = scrolls.iter().map(|s| s.offset()).collect();
        let scroll_changed = cur != prev;
        prev = cur;
        let redrew = cx.update(|window, cx| {
            let ran = window.simulate_next_frame(cx);
            if ran > 0 || scroll_changed {
                window.draw(cx).clear(cx);
                true
            } else {
                false
            }
        });
        if !redrew {
            break;
        }
        cx.executor().run_until_parked();
    }
}

pub(super) fn tab_onto(
    cx: &mut VisualTestContext,
    scroll: &ScrollHandle,
    keys: &str,
    control: &'static str,
) -> Pixels {
    let mut before = scroll.offset().y;
    let mut stops = 0;
    while !ringed(cx, control) {
        stops += 1;
        assert!(stops <= 12, "{keys} reaches {control}");
        before = scroll.offset().y;
        cx.simulate_keystrokes(keys);
        settled_frame(cx, &[scroll], 2);
    }
    before
}

/// Holds the body to the rule of its reveals once `keys` moved focus onto `control` from
/// the body scrolled to `before` ([`review::clear_of_lines`]), and returns the lines cut
/// at the body's edges, whether it moved or not: the control shows whole with its ring's
/// room, and where the body moved, neither of its edges falls inside a line (the lines of
/// [`body_lines`]; half a pixel either way is layout's rounding), or no place the body's
/// top edge can take keeps the control whole with neither edge inside a line, so the
/// control whole won. Those places are every one the frame drawn offers, not the reveal's
/// own: each line's top and foot (the top edge between two lines), each line's top and
/// foot less the body's height (the bottom edge between two lines), each line's top less
/// the ring's room (where a block a line starts stands with its ring above it) and both
/// ends of the content, where the content lets the body scroll. Where the body did not
/// move, the control was whole there with its ring, which moves nothing. The lines and the
/// places are read from the frame drawn, so the rule holds however the platform's text
/// wraps. The places once were the reveal's own, the lines' tops and feet and the
/// content's ends: at 17 pt in a 440 × 490 window Shift+Tab onto Account options left the
/// help's fifth line cut at the body's foot, where the bottom edge at that line's foot
/// clears every line.
pub(super) fn assert_reveal_rule(
    cx: &mut VisualTestContext,
    scroll: &ScrollHandle,
    before: Pixels,
    (keys, control): (&str, &'static str),
    controls: &[&'static str],
    at: &str,
) -> (Vec<String>, Vec<String>, usize) {
    let (body, lines) = body_lines(cx, controls);
    let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
    let shown = cx.debug_bounds(control).expect(control);
    let slack = px(0.5);
    let (top, bottom) = (shown.top() - ring, shown.bottom() + ring);
    assert!(
        top >= body.top() - slack && bottom <= body.bottom() + slack,
        "{at}: {keys} shows {control} {shown:?} whole with its ring in the body {body:?}"
    );
    let inside = |edge: Pixels, within: Pixels| {
        lines
            .iter()
            .filter(move |(_, top, bottom)| *top < edge - within && *bottom > edge + within)
    };
    let cut: Vec<_> = inside(body.top(), slack)
        .chain(inside(body.bottom(), slack))
        .map(|(name, top, bottom)| format!("{name} {top:?}..{bottom:?}"))
        .collect();
    let offset = scroll.offset().y;
    if !cut.is_empty() && offset != before {
        // Where the body's top edge can stop, in this frame's coordinates, with the control
        // whole and no edge inside a line by more than the reveal's own hundredth of a pixel.
        let height = body.size.height;
        let first = body.top() + offset;
        let last = first + scroll.max_offset().y;
        let within = px(0.01);
        let stops: Vec<Pixels> = lines
            .iter()
            .flat_map(|(_, top, bottom)| {
                [*top, *bottom, *top - height, *bottom - height, *top - ring]
            })
            .chain([first, last])
            .filter(|edge| {
                *edge >= first - slack
                    && *edge <= last + slack
                    && *edge <= top + slack
                    && *edge + height >= bottom - slack
                    && inside(*edge, within).next().is_none()
                    && inside(*edge + height, within).next().is_none()
            })
            .collect();
        assert_eq!(
            stops,
            Vec::<Pixels>::new(),
            "{at}: after {keys} onto {control}, {cut:?} cut at the edges of the body {body:?} \
             where its top edge could stop clear of every line"
        );
    }
    let (whole, help) = whole_lines_from(body, lines);
    (cut, whole, help)
}

/// A step of [`walk_connection_reveals`]: where it was taken, its keys and the control
/// they focused, the lines it left cut at the body's edges, the lines it showed whole and
/// how many lines the connection help took.
pub(super) struct Walked {
    pub(super) at: String,
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "only the Linux-only Shift+Tab test reads it")
    )]
    pub(super) step: (&'static str, &'static str),
    #[cfg_attr(
        not(target_os = "linux"),
        expect(dead_code, reason = "only the Linux-only Shift+Tab test reads it")
    )]
    pub(super) cut: Vec<String>,
    pub(super) whole: Vec<String>,
    pub(super) help: usize,
}

/// The names of the lines of [`body_lines`] the body shows whole, half a pixel either way
/// being layout's rounding, and how many lines the connection help takes.
pub(super) fn whole_lines_from(
    body: Bounds<Pixels>,
    lines: Vec<(String, Pixels, Pixels)>,
) -> (Vec<String>, usize) {
    let slack = px(0.5);
    let help = lines
        .iter()
        .filter(|(name, ..)| name.starts_with("github-connection-help line"))
        .count();
    let whole = lines
        .into_iter()
        .filter(|(_, top, bottom)| *top >= body.top() - slack && *bottom <= body.bottom() + slack)
        .map(|(name, ..)| name)
        .collect();
    (whole, help)
}

/// Opens the panel over a repository with its connection pane open, Connect enabled (no
/// request runs and the panel is no offline fixture), in each of `widths` × 490 windows
/// at each of `sizes`, the body scrolled to its top, and walks Tab onto Connect, on onto
/// Copy sign-in command and Disconnect, and Shift+Tab back onto Account options, holding
/// each to the rule of the body's reveals ([`assert_reveal_rule`]). Returns each step
/// ([`Walked`]).
pub(super) async fn walk_connection_reveals(
    cx: &mut TestAppContext,
    sizes: &[u8],
    widths: impl IntoIterator<Item = f32> + Clone,
) -> Vec<Walked> {
    walk_connection_reveals_with(cx, repository_window, sizes, widths, |_, _, _| {}).await
}

/// [`walk_connection_reveals`] over the repository `window` makes, calling `check` with
/// the place and the repository's path at each place, once the pane is open at the body's
/// top.
pub(super) async fn walk_connection_reveals_with(
    cx: &mut TestAppContext,
    window: fn(
        &mut TestAppContext,
    ) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext),
    sizes: &[u8],
    widths: impl IntoIterator<Item = f32> + Clone,
    check: impl FnMut(&mut VisualTestContext, &str, &std::path::Path),
) -> Vec<Walked> {
    let widths: Vec<f32> = widths.into_iter().collect();
    let plan: Vec<(u8, Vec<f32>)> = sizes.iter().map(|&s| (s, widths.clone())).collect();
    walk_connection_reveals_cases(cx, window, &plan, check).await
}

pub(super) async fn walk_connection_reveals_cases(
    cx: &mut TestAppContext,
    window: fn(
        &mut TestAppContext,
    ) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext),
    plan: &[(u8, Vec<f32>)],
    mut check: impl FnMut(&mut VisualTestContext, &str, &std::path::Path),
) -> Vec<Walked> {
    let mut walked = Vec::new();
    let (_fixture, app, cx) = window(cx);
    let path = app.read_with(cx, |app, _| {
        app.repository.as_ref().unwrap().path().to_path_buf()
    });
    // Tab's bindings, the installed focus ring and motion at rest.
    crate::focus_ring::sweep::prepare(&app, cx);
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| panel.close(window, cx));
        panel
    });
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let controls = [
        "github-destination",
        "github-refresh",
        "github-create",
        "github-account-options",
        "github-connect",
        "github-sign-in-help",
        "github-disconnect",
        "github-list-empty",
        "github-previous",
        "github-next",
        "github-recovery-toggle",
    ];
    for (interface, widths) in plan {
        let interface = *interface;
        for &width in widths {
            let at = format!("{interface} pt in {width} × 490");
            cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
            cx.simulate_resize(size(px(width), px(490.)));
            settled_frame(cx, &[], 2);
            open_panel(&app, cx).await;
            if !panel.read_with(cx, |panel, _| panel.review.connection_open) {
                crate::copy_feedback::tests::click(cx, "github-account-options");
                cx.run_until_parked();
            }
            // Connect is enabled: no request runs and the panel is no offline fixture.
            assert!(
                panel.read_with(cx, |panel, _| !panel.pending && !panel.review.fixture),
                "{at}: Connect is enabled"
            );
            scroll.set_offset(point(px(0.), px(0.)));
            settled_frame(cx, &[&scroll], 2);
            assert!(scroll.max_offset().y > px(0.), "{at}: the body scrolls");
            check(cx, at.as_str(), path.as_path());
            // On through the pane's controls, each a part starting a block, and back up.
            for step in [
                ("tab", "github-connect"),
                ("tab", "github-sign-in-help"),
                ("tab", "github-disconnect"),
                ("shift-tab", "github-account-options"),
            ] {
                let before = tab_onto(cx, &scroll, step.0, step.1);
                let (cut, whole, help) =
                    assert_reveal_rule(cx, &scroll, before, step, &controls, &at);
                walked.push(Walked {
                    at: at.clone(),
                    step,
                    cut,
                    whole,
                    help,
                });
            }
            cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
            settle_panel(&app, cx).await;
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    walked
}

/// The offline fixture's notice, as the panel opens with it.
pub(super) const OFFLINE: &str = "Offline review fixture · fixed sample data; account connection and \
                       network transport are unavailable in this mode.";

/// The notice Move fixture head leaves.
pub(super) const MOVED: &str = "Fixture head moved remotely. This view and its draft retain the \
                     original commit. Submit to verify stale-head refusal, or Refresh PRs \
                     and reopen to inspect the new head.";

/// A window on an empty repository and the panel on the offline fixture, closed and warm
/// with the fixture's notice, for [`open_notice_panel`]. Dialogs open at rest, so a click
/// lands where the last frame drew its button. Keep the returned directory until the test
/// ends.
pub(super) fn notice_panel(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    let (fixture, app, cx) = repository_window(cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.review.fixture = true;
            panel.account = Some("offline-reviewer".into());
            panel.notice = Some(OFFLINE.into());
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.close(window, cx);
        });
        panel
    });
    (fixture, app, panel, cx)
}

/// Opens the warm panel at `interface` pt in a `width` × `height` window, its body at its
/// top.
pub(super) async fn open_notice_panel(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    (interface, width, height): (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
    cx.simulate_resize(size(px(width), px(height)));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(app, cx).await;
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    scroll.set_offset(point(px(0.), px(0.)));
    draw(cx);
    draw(cx);
}

/// The window's scale: one pixel in AccessKit's physical bounds.
pub(super) fn pixel(cx: &mut VisualTestContext) -> f64 {
    f64::from(cx.update(|window, _| window.scale_factor()))
}

/// `bounds` in the physical window pixels of AccessKit's bounds.
pub(super) fn physical_rect(
    cx: &mut VisualTestContext,
    bounds: Bounds<Pixels>,
) -> gpui::accesskit::Rect {
    let scale = pixel(cx);
    let edge = |value: Pixels| f64::from(f32::from(value)) * scale;
    gpui::accesskit::Rect {
        x0: edge(bounds.left()),
        y0: edge(bounds.top()),
        x1: edge(bounds.right()),
        y1: edge(bounds.bottom()),
    }
}

/// The sizes the reveal tests walk: interface size and window, a half tile at the default
/// and the largest size and a wide window.
pub(super) const REVEAL_SIZES: [(u8, f32, f32); 4] = [
    (13, 461., 490.),
    (18, 461., 490.),
    (13, 1480., 800.),
    (18, 1480., 800.),
];

/// A window whose root marks every text run (`width_walk::text_mark`), with the app's key
/// bindings, Midnight and dialogs at rest (`focus_ring::sweep::prepare`), and the panel
/// open on the offline fixture: the destination named, its first PR listed, signed in as
/// the fixture's reviewer, with the first page of that PR's conversations, as the native
/// review loads it. Keep the returned directory until the test ends.
pub(super) async fn fixture_panel(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    PullRequest,
    &mut VisualTestContext,
) {
    let (fixture, app, cx) = crate::views::tests::styled_history_window(
        cx,
        b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 13\nfixture notes\nM 100644 inline notes.txt\ndata 6\nnotes\n\ndone\n",
        |root| root.text_bg(crate::width_walk::text_mark()),
    )
    .await;
    crate::focus_ring::sweep::prepare(&app, cx);
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx))
    });
    app.read_with(cx, |app, _| app.operations.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
    let pull = github::review::fixture_pull(false);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let threads = Client(UiTransport::Fixture { moved: false })
        .review_threads(&captured, None, &OperationControl::default())
        .unwrap();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.rows = vec![pull.clone()];
            panel.review.fixture = true;
            panel.account = Some("offline-reviewer".into());
            panel.receive_threads(threads, None);
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    cx.executor().run_until_parked();
    (fixture, app, panel, pull, cx)
}

/// Shows `pull`'s Overview at `interface` pt in a `width` × `height` window, the body and
/// the conversation list at their tops and focus on the conversations pane, as the panel
/// opens on it.
pub(super) fn show_overview(
    panel: &Entity<Panel>,
    pull: &PullRequest,
    (interface, width, height): (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    crate::focus_ring::sweep::interface_size(cx, interface);
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull.clone());
            panel.review.section = Section::Overview;
            panel.review.show_list = false;
            panel.review.body_scroll.set_offset(point(px(0.), px(0.)));
            panel
                .conversations
                .list_scroll
                .set_offset(point(px(0.), px(0.)));
            panel.focus_visible_section(window, cx);
            cx.notify();
        })
    });
    settled_frame(cx, &[], 2);
}

/// The lines of text the last frame drew inside `container`, a box that clips them, that
/// its top edge cuts: each line's run, marked by the window's root, starts above the edge
/// and ends below it by more than half a pixel.
pub(super) fn lines_cut_at_top(
    cx: &mut VisualTestContext,
    container: Bounds<Pixels>,
) -> Vec<Bounds<Pixels>> {
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    let scale = cx.update(|window, _| window.scale_factor());
    let clip = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
    let slack = px(0.5);
    quads(cx)
        .into_iter()
        .filter(|(line, quad)| {
            let mask = quad.content_mask.bounds;
            quad.background == mark
                && clip(mask.top()) >= container.top() - slack
                && clip(mask.bottom()) <= container.bottom() + slack
                && line.left() >= container.left() - px(1.)
                && line.right() <= container.right() + px(1.)
                && line.top() < container.top() - slack
                && line.bottom() > container.top() + slack
        })
        .map(|(line, _)| line)
        .collect()
}

/// A line the last frame drew in the panel's body ([`frame_lines`]): what it is, where it
/// lies, its place in the body's content (its left edge and its top with the body at its
/// top, in half pixels), which names it from one stop to the next, and whether a list
/// inside the body holds it, whose own scroll moves it.
#[derive(Clone, Debug)]
pub(super) struct FrameLine {
    pub(super) name: String,
    pub(super) top: Pixels,
    pub(super) bottom: Pixels,
    pub(super) place: (i32, i32),
    pub(super) nested: bool,
}

/// The lists and clips inside the panel's body that scroll or cut their own rows.
pub(super) const BODY_LISTS: [&str; 10] = [
    "github-pr-list",
    "github-threads",
    "github-file-rows",
    "github-patch-rows",
    "github-source-text",
    "github-collected-comments",
    "github-confirm-region",
    "github-saved-drafts",
    "github-attempt-list",
    "github-reply-outcome",
];

/// The selector of the part of the body named `part` (`review::revealing`), made once for
/// the whole test run.
/// The selector of the element of the part `part` ([`part_selector`]), or of the one part
/// whose element carries a selector of its own instead, the destination field's, which
/// tests find as the field.
pub(super) fn part_element(part: &str) -> &'static str {
    match part {
        "destination" => "github-destination",
        part => part_selector(part),
    }
}

pub(super) fn part_selector(part: &str) -> &'static str {
    thread_local! {
        static MADE: RefCell<std::collections::HashMap<String, &'static str>> =
            RefCell::default();
    }
    MADE.with(|made| {
        *made
            .borrow_mut()
            .entry(part.to_string())
            .or_insert_with(|| format!("github-part-{part}").leak())
    })
}

/// `count` selectors `{prefix}{index}`, each made once for the whole test run.
pub(super) fn indexed(prefix: &'static str, count: usize) -> Vec<&'static str> {
    thread_local! {
        static MADE: RefCell<std::collections::HashMap<(&'static str, usize), &'static str>> =
            RefCell::default();
    }
    (0..count)
        .map(|index| {
            MADE.with(|made| {
                *made
                    .borrow_mut()
                    .entry((prefix, index))
                    .or_insert_with(|| format!("{prefix}{index}").leak())
            })
        })
        .collect()
}

/// The body and the lines the last frame drew in it, after a fresh draw, read from the
/// frame rather than from the body's record of its lines ([`review::Blocks::lines`]), so a
/// surface that reports no lines shows as lines a reveal of the body cuts: each line of
/// text the dialog draws, its run marked by the window's root (`width_walk::text_mark`,
/// [`fixture_panel`]); each control of one line, a labelled Button, a field or a row of the
/// PR, changed-file and patch lists, its frame as it drew it (`review::drawn_one_lines`);
/// and each row of a multi-line editor drawn, Source's among them, read from the editor's
/// layout. What a list or a clip inside the body hides is that list's or clip's, as the
/// body counts it, and of what one of them cuts, the part it shows. Only lines drawn count:
/// what lies out of the body's view is not drawn at all ([`verified_stop`]).
///
/// Read from accessibility nodes and debug selectors alone, as they first were, the lines
/// left out every Button, which writes no node a test reads, and took its label's run,
/// 12 px at 13 pt, for its line; left out the part a list shows of a row it cuts, which the
/// body counts; and counted the History page's text beneath the dialog where its clips lay
/// inside the body.
pub(super) fn frame_lines(
    cx: &mut VisualTestContext,
    panel: &Entity<Panel>,
) -> (Bounds<Pixels>, Vec<FrameLine>) {
    use crate::native_accessibility::written;
    written::forget();
    crate::tags::tests::draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let origin = body.top() + scroll.offset().y;
    let scale = cx.update(|window, _| window.scale_factor());
    let slack = px(0.5);
    let lists: Vec<Bounds<Pixels>> = BODY_LISTS
        .iter()
        .filter_map(|list| cx.debug_bounds(list))
        .collect();
    let mut lines = Vec::new();
    // The part of `line` that `clip`, the clip it is drawn in, shows, but where that clip's
    // edge is the body's own, which a reveal moves; none where the clip lies outside the
    // body or shows less than layout's rounding.
    let visible = |line: Bounds<Pixels>, clip: Bounds<Pixels>| {
        if clip.top() < body.top() - slack
            || clip.bottom() > body.bottom() + slack
            || clip.left() < body.left() - slack
            || clip.right() > body.right() + slack
        {
            return None;
        }
        let top = if clip.top() > body.top() + slack {
            line.top().max(clip.top())
        } else {
            line.top()
        };
        let bottom = if clip.bottom() < body.bottom() - slack {
            line.bottom().min(clip.bottom())
        } else {
            line.bottom()
        };
        (bottom - top > slack)
            .then(|| Bounds::from_corners(point(line.left(), top), point(line.right(), bottom)))
    };
    let mut push = |name: String, bounds: Bounds<Pixels>| {
        let nested = lists.iter().any(|list| list.intersects(&bounds));
        let half = |value: Pixels| (f32::from(value) * 2.).round() as i32;
        lines.push(FrameLine {
            name,
            top: bounds.top(),
            bottom: bounds.bottom(),
            place: (half(bounds.left()), half(bounds.top() - origin)),
            nested,
        });
    };
    // The texts, read from the accessibility nodes the frame wrote, which name the lines
    // in them.
    let nodes: Vec<(String, Bounds<Pixels>)> = written::inside("github-panel")
        .into_iter()
        .filter_map(|id| {
            let text = written::get(&id)?;
            let layout = text.layout?;
            matches!(text.node.role(), Role::Label | Role::Button).then(|| {
                let bounds = Bounds::from_corners(
                    point(px(layout.x0 as f32 / scale), px(layout.y0 as f32 / scale)),
                    point(px(layout.x1 as f32 / scale), px(layout.y1 as f32 / scale)),
                );
                (id, bounds)
            })
        })
        .collect();
    let named = |line: Bounds<Pixels>, otherwise: &str| {
        nodes
            .iter()
            .filter(|(_, bounds)| bounds.contains(&line.center()))
            .min_by(|a, b| {
                let area = |bounds: &Bounds<Pixels>| {
                    f32::from(bounds.size.height) * f32::from(bounds.size.width)
                };
                area(&a.1).total_cmp(&area(&b.1))
            })
            .map_or(otherwise.to_string(), |(id, _)| id.clone())
    };
    // Each line of text the dialog draws above its backdrop, the part of it its clips show.
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
    let beneath = backdrop(cx);
    for (line, quad) in quads(cx) {
        if quad.background != mark || beneath.is_some_and(|backdrop| quad.order < backdrop) {
            continue;
        }
        let mask = quad.content_mask.bounds;
        let clip = Bounds::from_corners(
            point(logical(mask.left()), logical(mask.top())),
            point(logical(mask.right()), logical(mask.bottom())),
        );
        if let Some(shown) = visible(line, clip) {
            let name = format!("{} text at {:?}", named(line, "text"), line.left());
            push(name, shown);
        }
    }
    // Each control of one line, its frame, the part of it its clips show, where they show
    // some, as GPUI draws a quad only where its clip shows some of it: a list's row it has
    // scrolled out of itself, laid out all the same, is none.
    for (frame, clip) in review::drawn_one_lines() {
        if frame.intersects(&clip)
            && let Some(shown) = visible(frame, clip)
        {
            let name = format!("{} control at {:?}", named(frame, "a"), frame.left());
            push(name, shown);
        }
    }
    // Each row of a multi-line editor drawn, as the editor draws it into its padding, the
    // part of it inside its box and the lists and clips it lies in.
    type Layout = (Bounds<Pixels>, Option<Bounds<Pixels>>, Option<Pixels>);
    let editors: Vec<(&str, Layout)> = cx.read(|cx| {
        let panel = panel.read(cx);
        let textarea = |editor: &Entity<TextareaState>| {
            let editor = editor.read(cx);
            (
                editor.input_bounds(),
                editor.text_bounds(),
                editor.line_height(),
            )
        };
        let mut editors = vec![
            ("github-review-summary", textarea(&panel.body)),
            ("github-inline-composer", textarea(&panel.review.input)),
            (
                "github-reply-composer",
                textarea(&panel.conversations.input),
            ),
        ];
        let code = [
            ("github-source-text", panel.review.source.as_ref()),
            ("github-part-description", panel.description.as_ref()),
        ];
        for (drawn, editor) in code {
            if let Some(editor) = editor {
                let editor = editor.read(cx);
                editors.push((
                    drawn,
                    (
                        editor.input_bounds(),
                        editor.text_bounds(),
                        editor.line_height(),
                    ),
                ));
            }
        }
        editors
    });
    for (drawn, (view, text, line)) in editors {
        let (Some(frame), Some(text), Some(line)) = (cx.debug_bounds(drawn), text, line) else {
            continue;
        };
        let mut top = text.top();
        let mut row = 0;
        // The rows it draws, to two past the row at its viewport's foot, that start inside
        // its box, the part of each inside the box.
        while top < frame.bottom().min(view.bottom() + line * 2.) {
            if top + line > view.top() {
                let (shown, ends) = lists
                    .iter()
                    .filter(|list| list.left() < view.right() && list.right() > view.left())
                    .filter(|list| list.top() < top + line && list.bottom() > top)
                    .fold(
                        (top.max(frame.top()), (top + line).min(frame.bottom())),
                        |(shown, ends), list| (shown.max(list.top()), ends.min(list.bottom())),
                    );
                if ends - shown > slack {
                    let part =
                        Bounds::from_corners(point(view.left(), shown), point(view.right(), ends));
                    push(format!("{drawn} row {row}"), part);
                }
            }
            top += line;
            row += 1;
        }
    }
    (body, lines)
}

/// The names of `lines` cut at the edges of `body`: a line an edge falls inside, by more
/// than half a pixel either way, layout's rounding.
pub(super) fn cut_at_edges(body: Bounds<Pixels>, lines: &[FrameLine]) -> Vec<String> {
    cut_at_edges_by(body, lines, px(0.5))
}

/// The names of `lines` cut at the edges of `body` by more than `within` either way.
pub(super) fn cut_at_edges_by(
    body: Bounds<Pixels>,
    lines: &[FrameLine],
    within: Pixels,
) -> Vec<String> {
    lines
        .iter()
        .filter(|line| {
            [body.top(), body.bottom()]
                .into_iter()
                .any(|edge| line.top < edge - within && line.bottom > edge + within)
        })
        .map(|line| format!("{} {:?}..{:?}", line.name, line.top, line.bottom))
        .collect()
}

/// Where the top edge of `body`, scrolled from `first` (its content's top) to `last` (as
/// far as it scrolls), could stop, in this frame's coordinates, keeping `top..bottom` whole
/// with neither edge inside one of `lines` by more than the reveal's hundredth of a pixel:
/// every place the frame offers, each line's top and foot (the top edge between lines),
/// each less the body's height (the bottom edge between lines), each line's top less
/// `ring` (a block a line starts, its ring's room above it) and both ends of the content
/// ([`assert_reveal_rule`]). The ends of the content allow layout's rounding, and
/// `top..bottom`, the focus with its ring, stays whole to the reveal's hundredth: a place
/// half a pixel inside it cuts the ring ([`review::clear_of_lines`]).
pub(super) fn clear_stops(
    body: Bounds<Pixels>,
    lines: &[FrameLine],
    (top, bottom): (Pixels, Pixels),
    ring: Pixels,
    (first, last): (Pixels, Pixels),
) -> Vec<Pixels> {
    let slack = px(0.5);
    let within = px(0.01);
    let height = body.size.height;
    let inside = |edge: Pixels| {
        lines
            .iter()
            .any(|line| line.top < edge - within && line.bottom > edge + within)
    };
    lines
        .iter()
        .flat_map(|line| {
            [
                line.top,
                line.bottom,
                line.top - height,
                line.bottom - height,
                line.top - ring,
            ]
        })
        .chain([first, last])
        .filter(|edge| {
            *edge >= first - slack
                && *edge <= last + slack
                && *edge <= top + within
                && *edge + height >= bottom - within
                && !inside(*edge)
                && !inside(*edge + height)
        })
        .collect()
}

/// What the reveal that brought the body to this frame left cut where it need not have
/// ([`sweep_reveals`]), at the stop named `stop` whose focus drew `ring`: the lines drawn
/// cut at the edges of `body` (`drawn`, [`frame_lines`]), where a place the body's top
/// edge can take keeps the focus whole with its ring, and what the reveal kept whole, the
/// part with its ring's room (`review::Blocks::kept`), and draws no line cut there
/// ([`clear_stops`], [`verified_stop`]). `Err(())` for a part too tall for the body with its
/// ring's room, which keeps the half of the body on the side it shows, as the reveal's own
/// tests hold; `Ok(None)` where nothing is cut or no such place exists. The part was once
/// found by its debug selector, which the PR list's and the destination field's own
/// selectors replace: the sweep held those stops to the focused control's ring alone, and
/// took a reveal that kept the list's room below its last row for a needless cut.
pub(super) fn needless_cut(
    cx: &mut VisualTestContext,
    panel: &Entity<Panel>,
    (body, drawn): (Bounds<Pixels>, &[FrameLine]),
    ring: &[crate::focus_ring::PaintedOutline],
    stop: &str,
) -> Result<Option<String>, ()> {
    let cut = cut_at_edges(body, drawn);
    let Some(mut shown) = ring
        .iter()
        .map(|outline| outline.bounds)
        .reduce(|a, b| a.union(&b))
    else {
        return Ok(None);
    };
    if cut.is_empty() {
        return Ok(None);
    }
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let kept = cx.update(|window, cx| panel.read(cx).review.body_blocks.kept(&scroll, window, cx));
    if let Some((top, bottom)) = kept {
        if bottom - top > body.size.height + px(0.5) {
            return Err(());
        }
        shown = shown.union(&Bounds::from_corners(
            point(shown.left(), top),
            point(shown.right(), bottom),
        ));
    }
    let first = body.top() + scroll.offset().y;
    let last = first + scroll.max_offset().y;
    let stops = clear_stops(
        body,
        drawn,
        (shown.top(), shown.bottom()),
        room,
        (first, last),
    );
    Ok(verified_stop(cx, panel, body, stops).map(|clear| {
        format!(
            "{stop}: {cut:?} cut at the edges of the body {body:?}, the focus {shown:?} \
             whole, where its top edge could stop clear of every line at {clear:?}"
        )
    }))
}

/// Where the reveal that brought the body to the stop named `stop`, whose focus drew `ring`,
/// kept more than that stop shows ([`sweep_reveals`]): what it kept whole
/// (`review::Blocks::kept`) lies inside the focused part, the part's element as its debug
/// selector finds it ([`part_selector`]) with the focused control's ring and the content the
/// part owns (`review::Owned`), all with the ring's room, or the finding names both. A part
/// whose element the sweep cannot find fails the sweep ([`part_element`]): bounded by the
/// control alone, the check rested on a selector that happened to be missing, and the PR
/// list's own selector once stood in for its part's. A part that holds other parts, as a
/// list holds its rows, groups none of them with the control, and the control with its
/// ring's room bounds it, unless the part rings itself on its edge, as the connection pane
/// does (`review::PARTS_DRAWN`). A row of the PR list, which scrolls its rows
/// itself, is bounded by name, whatever parts and selectors lie around it: its title with
/// its ring's room, which is all the body may show for it (`review::Panel::pull_part`).
/// [`needless_cut`] holds a stop to what its reveal kept, so it could not
/// tell a reveal kept too much: revealed as the PR list, the row's reveal kept the list's
/// room below the row's context line, and the sweep passed it at 17 pt in a 461 × 490
/// window, where that room left Previous PR page cut at the body's foot.
pub(super) fn over_wide(
    cx: &mut VisualTestContext,
    panel: &Entity<Panel>,
    ring: &[crate::focus_ring::PaintedOutline],
    stop: &str,
) -> Option<String> {
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let (top, bottom) =
        cx.update(|window, cx| panel.read(cx).review.body_blocks.kept(&scroll, window, cx))?;
    let ring = ring
        .iter()
        .map(|outline| outline.bounds)
        .reduce(|a, b| a.union(&b))?;
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let part = cx.update(|window, _| {
        window
            .context_stack()
            .iter()
            .rev()
            .find_map(|context| context.get(review::PART).cloned())
    });
    let row = cx.update(|window, _| {
        window
            .context_stack()
            .iter()
            .any(|context| context.contains(review::PULL))
    });
    let grouped = part.as_ref().filter(|_| !row).map(|part| {
        cx.debug_bounds(part_element(part)).unwrap_or_else(|| {
            panic!(
                "{stop}: the sweep finds no element for the focused part {part:?}; \
                 a debug selector of the element's own replaced its part's"
            )
        })
    });
    let focused = cx.update(|window, cx| window.focused(cx));
    let drawn = review::PARTS_DRAWN.with(|parts| parts.borrow().clone());
    let mut holds_parts = |element: &Bounds<Pixels>, part: &str| {
        let rings_itself = drawn
            .iter()
            .any(|(name, edge)| name.as_ref() == part && edge.is_some() && *edge == focused);
        !rings_itself
            && drawn.iter().any(|(other, _)| {
                other.as_ref() != part
                    && cx.debug_bounds(part_selector(other)).is_some_and(|inner| {
                        inner.top() >= element.top()
                            && inner.bottom() <= element.bottom()
                            && inner.left() >= element.left()
                            && inner.right() <= element.right()
                    })
            })
    };
    let mut bound = match (grouped, part.as_deref()) {
        (Some(element), Some(part)) if !holds_parts(&element, part) => element.union(&ring),
        _ => ring,
    };
    if part.as_deref() == Some("section-2")
        && let Some((first, last)) = cx.read(|cx| panel.read(cx).review.identities.content())
    {
        let offset = scroll.offset().y;
        bound = bound.union(&Bounds::from_corners(
            point(bound.left(), first + offset),
            point(bound.right(), last + offset),
        ));
    }
    let bound = bound.dilate(room);
    let slack = px(0.5);
    (top < bound.top() - slack || bottom > bound.bottom() + slack).then(|| {
        format!(
            "{stop}: the reveal kept {top:?}..{bottom:?}, beyond the focused part {part:?} \
             with its ring's room {:?}..{:?}",
            bound.top(),
            bound.bottom()
        )
    })
}

/// The scene order of the open dialog's backdrop in the last frame, the fill in the kit's
/// overlay colour over the whole window, as the focus sweep reads it (`focus_ring::sweep`):
/// what the page beneath the dialog paints lies below it. None with no backdrop drawn.
pub(super) fn backdrop(cx: &mut VisualTestContext) -> Option<u32> {
    let overlay = cx.read(|cx| {
        gpui_kit::Background::from(gpui_kit::component::Theme::global(cx).colors.overlay)
    });
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let viewport = window.viewport_size();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                !overlay.is_transparent()
                    && quad.background == overlay
                    && quad.bounds.size.width.as_f32() >= viewport.width.as_f32() * scale - 1.
                    && quad.bounds.size.height.as_f32() >= viewport.height.as_f32() * scale - 1.
            })
            .map(|quad| quad.order)
            .max()
    })
}

/// The first of `stops`, places for the top edge of `body` in this frame's coordinates
/// ([`clear_stops`]), nearest first, where the body scrolled there draws no line cut at
/// either of its edges by more than the reveal's hundredth of a pixel ([`frame_lines`],
/// [`review::clear_of_lines`]), the body drawn again where it stood afterwards: a place on
/// the half-pixel grid the frame lays lines out on moves each line by as much, so where it
/// meets a line's edge it meets it exactly. Allowed half a pixel, as a reveal's landing is,
/// a place cut the second line of Drafts stay on this computer by half a pixel at 13 pt in
/// Overview. The lines a place is chosen by are those this frame drew, and a frame
/// draws nothing out of the body's view: a place clear of them can cut a line the body
/// scrolled there shows, as the sweep's places once did, at 18 pt in a 461 × 490 window,
/// where the top edge stopping 26 px above the review summary in Review would have cut
/// the review's choices above it.
pub(super) fn verified_stop(
    cx: &mut VisualTestContext,
    panel: &Entity<Panel>,
    body: Bounds<Pixels>,
    mut stops: Vec<Pixels>,
) -> Option<Pixels> {
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let stood = scroll.offset();
    stops.sort_by(|a, b| {
        (*a - body.top())
            .abs()
            .as_f32()
            .total_cmp(&(*b - body.top()).abs().as_f32())
    });
    stops.dedup_by(|a, b| (*a - *b).abs() < px(0.01));
    let slack = px(0.5);
    let found = stops.into_iter().find(|at| {
        let offset = stood.y - (*at - body.top());
        scroll.set_offset(point(stood.x, offset));
        let (there, lines) = frame_lines(cx, panel);
        (scroll.offset().y - offset).abs() <= slack
            && cut_at_edges_by(there, &lines, px(0.01)).is_empty()
    });
    scroll.set_offset(stood);
    crate::tags::tests::draw(cx);
    found
}

/// The conversation list and the lines drawn in it, each named, with where it lies, after
/// a fresh draw: each line of every text in it and each of its labelled Buttons, read from
/// the accessibility nodes the frame wrote, the rows it has scrolled out of itself among
/// them, since its own scroll can bring them into view. A text whose box is more than a
/// whole number of lines, as a conversation's status, padded inside its surface the same
/// above and below, counts its lines where its text draws them, that padding inside its
/// box: a status 369.5..395 draws its text 372.5..392 at 13 pt, where the list counts its
/// line too, and counted as its box it took the list's foot at the text's top for a cut.
pub(super) fn list_lines(
    cx: &mut VisualTestContext,
) -> (Bounds<Pixels>, Vec<(String, Pixels, Pixels)>) {
    use crate::native_accessibility::written;
    written::forget();
    crate::tags::tests::draw(cx);
    let list = cx.debug_bounds("github-threads").expect("the list");
    let line = label_line(cx);
    let scale = cx.update(|window, _| window.scale_factor());
    let mut lines = Vec::new();
    for id in written::inside("github-threads") {
        let Some(text) = written::get(&id) else {
            continue;
        };
        let Some(layout) = text.layout else {
            continue;
        };
        let (top, bottom) = (px(layout.y0 as f32 / scale), px(layout.y1 as f32 / scale));
        match text.node.role() {
            Role::Button => lines.push((id, top, bottom)),
            Role::Label => {
                let count = ((bottom - top) / line + 0.05).floor();
                if count < 1. {
                    lines.push((id, top, bottom));
                    continue;
                }
                // What the lines leave of the box, its padding, half above them.
                let padding = ((bottom - top) - line * count) / 2.;
                for index in 0..count as usize {
                    let at = top + padding + line * index as f32;
                    lines.push((format!("{id} line {}", index + 1), at, at + line));
                }
            }
            _ => {}
        }
    }
    (list, lines)
}

/// The text sizes and window sizes the conversation list's reveals are walked at
/// ([`conversation_reveals_leave_no_line_cut_at_the_lists_edges_at`]), in the order one
/// test walked them: at 13 pt in windows 430 to 500 px wide, every 10 px, and 490 px
/// tall, then the same windows at 17 pt and at 18 pt, eight a text size. Each part of the
/// walk runs its own slice of this list, below, and one test the rows either side of each
/// change of text size.
pub(super) fn list_edge_sizes() -> Vec<(u8, f32, f32)> {
    [13, 17, 18]
        .into_iter()
        .flat_map(|size| {
            [430., 461., 480., 500.]
                .into_iter()
                .map(move |width| (size, width, 490.))
        })
        .collect()
}

/// Tab down through a PR's conversations on the offline fixture, at 13, 17 and 18 pt in
/// windows 430 to 500 px wide, every 10 px, and 490 px tall, where the conversation list is
/// shorter than its conversations: wherever Tab scrolls the list onto a conversation's actions,
/// neither of the list's edges falls inside a line drawn in it (each line of its text and
/// each labelled Button; half a pixel either way is layout's rounding), unless no place
/// the list's top edge can take keeps the actions whole with their ring's room and both
/// edges clear: each line's top and foot, each less the list's height, each line's top less
/// the ring's room and both ends of the list's content. A conversation's status counts its
/// line where its text draws, inside its padding ([`list_lines`]). The list's reveals once
/// collected no lines of their own (FU15-D's review): they stopped wherever the block
/// starts put them, and at 13 pt in a 480 × 490 window Tab onto the third conversation's
/// actions left its permissions line, 274.5..294, cut at the list's foot, 279.5.
///
/// Walked at `sizes`, rows of [`list_edge_sizes`] in the list's order, on a panel of its
/// own: one test a text size, since the twenty-four walks in one test took 57.5 s on a
/// hosted runner, against the 120 s at which nextest ends a test. Each test's own walks
/// scroll the list onto actions once at least, which the one test asked of the
/// twenty-four together.
pub(super) async fn conversation_reveals_leave_no_line_cut_at_the_lists_edges_at(
    sizes: &[(u8, f32, f32)],
    cx: &mut TestAppContext,
) {
    let (_fixture, _app, panel, pull, cx) = fixture_panel(cx).await;
    let list_scroll = cx.read(|cx| panel.read(cx).conversations.list_scroll.clone());
    // The selectors of the first conversations' actions, made once for the whole test.
    let names: Vec<&'static str> = (0..16)
        .map(|index| &*format!("github-thread-actions-{index}").leak())
        .collect();
    let mut moves = 0;
    for sizes in sizes.iter().copied() {
        let at = format!("{} pt in {} × {}", sizes.0, sizes.1, sizes.2);
        show_overview(&panel, &pull, sizes, cx);
        let ring = cx.update(|_, cx| appearance::button_ring_room(cx));
        let mut offset = list_scroll.offset().y;
        for stop in 0..60 {
            cx.simulate_keystrokes("tab");
            settled_frame(cx, &[&list_scroll], 2);
            let part = cx.update(|window, _| {
                window
                    .context_stack()
                    .iter()
                    .rev()
                    .find_map(|context| context.get(review::PART).cloned())
            });
            if part.as_ref().is_some_and(|part| part.as_ref() == "banner") {
                break;
            }
            let now = list_scroll.offset().y;
            let moved = now != offset;
            offset = now;
            // At the list's top, a reveal keeps the box's top (`review::clear_of_lines`).
            if !moved || now == px(0.) {
                continue;
            }
            let actions = names.iter().enumerate().find_map(|(index, name)| {
                let actions = cx.debug_bounds(name)?;
                let focused = cx.update(|window, _| {
                    window.context_stack().iter().any(|context| {
                        context.get("GitTurtleGithubConversation")
                            == Some(&index.to_string().into())
                    })
                });
                focused.then_some(actions)
            });
            let Some(actions) = actions else {
                continue;
            };
            moves += 1;
            let here = format!("{at}, stop {stop}");
            let (list, lines) = list_lines(cx);
            let (top, bottom) = (actions.top() - ring, actions.bottom() + ring);
            let slack = px(0.5);
            assert!(
                top >= list.top() - slack && bottom <= list.bottom() + slack,
                "{here}: Tab shows the actions {actions:?} whole in the list {list:?}"
            );
            let inside = |edge: Pixels, within: Pixels| {
                lines
                    .iter()
                    .filter(move |(_, top, bottom)| *top < edge - within && *bottom > edge + within)
            };
            let cut: Vec<_> = inside(list.top(), slack)
                .chain(inside(list.bottom(), slack))
                .map(|(name, top, bottom)| format!("{name} {top:?}..{bottom:?}"))
                .collect();
            if cut.is_empty() {
                continue;
            }
            let height = list.size.height;
            let first = list.top() + now;
            let last = first + list_scroll.max_offset().y;
            let within = px(0.01);
            let stops: Vec<Pixels> = lines
                .iter()
                .flat_map(|(_, top, bottom)| {
                    [*top, *bottom, *top - height, *bottom - height, *top - ring]
                })
                .chain([first, last])
                .filter(|edge| {
                    *edge >= first - slack
                        && *edge <= last + slack
                        && *edge <= top + slack
                        && *edge + height >= bottom - slack
                        && inside(*edge, within).next().is_none()
                        && inside(*edge + height, within).next().is_none()
                })
                .collect();
            assert_eq!(
                stops,
                Vec::<Pixels>::new(),
                "{here}: {cut:?} cut at the edges of the list {list:?} where its top edge \
                 could stop clear of every line"
            );
        }
    }
    assert!(moves > 0, "Tab scrolls the conversation list onto actions");
}

/// `part`, with its ring's room, is whole inside `view`, or, where it is taller than `view`,
/// shows its top edge there.
pub(super) fn revealed_whole(part: Bounds<Pixels>, view: Bounds<Pixels>, room: Pixels) -> bool {
    if part.size.height + room * 2. > view.size.height {
        part.top() - room >= view.top() - px(0.5) && part.top() < view.bottom()
    } else {
        part.top() - room >= view.top() - px(0.5) && part.bottom() + room <= view.bottom() + px(0.5)
    }
}

/// A confirmation a test opens, by what it confirms, how it is made, and at what text size
/// and window size.
pub(super) type Opening = (&'static str, fn() -> Confirmation, (u8, f32, f32));

/// A surface of the panel the reveal sweep walks ([`sweep_reveals`]) on the offline
/// fixture: the connection pane above the PR list, the PR list, a PR's Overview with its
/// Conversations pane, its Review, and Files in Changes, Source and Threads, the file's
/// Conversations pane.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Surface {
    Connection,
    Pulls,
    Overview,
    Review,
    Changes,
    Source,
    Threads,
}

/// Surfaces the reveal sweep walks at one size, an interface size and a window's width and
/// height ([`sweep_reveals`]).
pub(super) type Walk<'a> = ((u8, f32, f32), &'a [Surface]);

/// The keys the reveal sweep walks each surface with, in turn ([`sweep_reveals`]): Tab
/// through every stop, then Shift+Tab, which reveals each from the other side.
pub(super) const BOTH_WAYS: [&str; 2] = ["tab", "shift-tab"];

/// What the reveal sweep found ([`sweep_reveals`]), each finding named by its surface,
/// size and stop.
#[derive(Default)]
pub(super) struct Swept {
    /// Reveals that left a line cut at an edge of the body where a place clears every line
    /// with the focused control whole with its ring, and reveals that kept more than the
    /// focused part with its ring's room ([`over_wide`]).
    pub(super) cuts: Vec<String>,
    /// Stops that show no whole ring (`focus_ring::sweep::walk_each`), but for a control
    /// too tall for the body with its ring's room, which shows the ring's top edge.
    pub(super) rings: Vec<String>,
    /// Lines outside the lists inside the body that no stop of a surface's walks shows
    /// whole, and texts and Buttons part of which no stop shows at all.
    pub(super) unseen: Vec<String>,
    /// How many stops the walks took, how many of them moved the body, and how many of
    /// those revealed a part too tall for the body, whose cuts the sweep leaves alone.
    pub(super) stops: usize,
    pub(super) moves: usize,
    pub(super) tall: usize,
}

/// Shows `surface` on the offline fixture at `interface` pt in a `width` × `height`
/// window, with `files` listed in Files and the first selected, the body and the
/// conversation list at their tops and focus where the surface opens it.
pub(super) async fn show_surface(
    (app, panel, pull, files): (
        &Entity<GitTurtle>,
        &Entity<Panel>,
        &PullRequest,
        &[crate::github::review::PullFile],
    ),
    surface: Surface,
    (interface, width, height): (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    crate::focus_ring::sweep::interface_size(cx, interface);
    cx.simulate_resize(size(px(width), px(height)));
    let (pull, files) = (pull.clone(), files.to_vec());
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            let listed = matches!(surface, Surface::Connection | Surface::Pulls);
            panel.review.connection_open = surface == Surface::Connection;
            panel.pull = (!listed).then_some(pull);
            panel.review.show_list = listed;
            panel.review.section = match surface {
                Surface::Review => Section::Review,
                Surface::Changes | Surface::Source | Surface::Threads => Section::Files,
                _ => Section::Overview,
            };
            panel.review.files = files;
            panel.review.selected_file = None;
            panel.select_review_file(0, window, cx);
        })
    });
    settle_panel(app, cx).await;
    let mode = match surface {
        Surface::Source => 1,
        Surface::Threads => 2,
        _ => 0,
    };
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            if mode > 0 {
                panel.review_source(mode, window, cx);
            }
            panel.review.body_scroll.set_offset(point(px(0.), px(0.)));
            panel
                .conversations
                .list_scroll
                .set_offset(point(px(0.), px(0.)));
            panel.focus_visible_section(window, cx);
            cx.notify();
        })
    });
    settle_panel(app, cx).await;
    settled_frame(cx, &[], 2);
}

/// Walks each of `walks`' surfaces on the offline fixture at its size (an interface size
/// and a window's width and height), through every stop with each of `keys` in turn, Tab
/// and Shift+Tab ([`BOTH_WAYS`]) or one of them, each walk from the surface opened at the
/// body's top (`focus_ring::sweep::walk_each`), and returns what it found ([`Swept`]):
/// every stop's ring that is not whole; every reveal that left a line drawn in the frame
/// ([`frame_lines`]) cut at an edge of the body where a place the body's top edge can take
/// keeps the focused control whole with its ring and, drawn there, cuts no line
/// ([`needless_cut`]), but at the content's top, which a reveal keeps
/// ([`review::clear_of_lines`]); and every line outside the lists inside the body that no
/// stop of the surface's walks shows whole, with every text and Button outside them part
/// of which no stop shows at all.
pub(super) async fn sweep_reveals(
    cx: &mut TestAppContext,
    walks: &[Walk<'_>],
    keys: &[&str],
) -> Swept {
    use crate::native_accessibility::written;
    let (_fixture, app, panel, pull, cx) = fixture_panel(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let room = cx.update(|_, cx| appearance::button_ring_room(cx));
    let slack = px(0.5);
    let mut swept = Swept::default();
    for &((interface, width, height), surfaces) in walks {
        for &surface in surfaces {
            let at = format!("{surface:?} at {interface} pt in {width} × {height}");
            // Each line outside the lists by its place, and whether a stop showed it whole;
            // each text and Button outside them by its place and extent in the content; and
            // the extent of the content each stop showed.
            let mut lines: std::collections::BTreeMap<(i32, i32), (String, bool)> =
                Default::default();
            let mut boxes: std::collections::BTreeMap<(i32, i32), (String, Pixels, Pixels)> =
                Default::default();
            let mut views: Vec<(Pixels, Pixels)> = Vec::new();
            for &key in keys {
                show_surface(
                    (&app, &panel, &pull, &files),
                    surface,
                    (interface, width, height),
                    cx,
                )
                .await;
                let mut before = scroll.offset().y;
                let mut each =
                    |cx: &mut VisualTestContext,
                     stop: &str,
                     ring: &[crate::focus_ring::PaintedOutline]| {
                        let now = scroll.offset().y;
                        let (body, drawn) = frame_lines(cx, &panel);
                        swept.stops += 1;
                        let origin = body.top() + now;
                        views.push((body.top() - origin, body.bottom() - origin));
                        for line in drawn.iter().filter(|line| !line.nested) {
                            let whole = line.top >= body.top() - slack
                                && line.bottom <= body.bottom() + slack;
                            let seen = lines
                                .entry(line.place)
                                .or_insert_with(|| (line.name.clone(), false));
                            seen.1 |= whole;
                        }
                        let lists: Vec<Bounds<Pixels>> = BODY_LISTS
                            .iter()
                            .filter_map(|list| cx.debug_bounds(list))
                            .collect();
                        let scale = cx.update(|window, _| window.scale_factor());
                        // What a list inside the body holds is the list's to show, where
                        // its own scroll has taken it too: the conversation list's rows
                        // below its foot once counted as text no stop of the body showed.
                        let listed: Vec<String> = BODY_LISTS
                            .iter()
                            .flat_map(|list| written::inside(list))
                            .collect();
                        for id in written::inside("github-panel") {
                            if listed.contains(&id) {
                                continue;
                            }
                            let Some(text) = written::get(&id) else {
                                continue;
                            };
                            let (Role::Label | Role::Button, Some(layout)) =
                                (text.node.role(), text.layout)
                            else {
                                continue;
                            };
                            let bounds = Bounds::from_corners(
                                point(px(layout.x0 as f32 / scale), px(layout.y0 as f32 / scale)),
                                point(px(layout.x1 as f32 / scale), px(layout.y1 as f32 / scale)),
                            );
                            if bounds.size.height <= px(0.)
                                || lists.iter().any(|list| list.intersects(&bounds))
                            {
                                continue;
                            }
                            let half = |value: Pixels| (f32::from(value) * 2.).round() as i32;
                            boxes
                                .entry((half(bounds.left()), half(bounds.top() - origin)))
                                .or_insert((id, bounds.top() - origin, bounds.bottom() - origin));
                        }
                        // A ring a clip cuts: a control that cannot fit the body with its ring's
                        // room shows its top, the ring's top edge drawn, as the Conversations
                        // pane does; any other ring is whole.
                        for outline in ring.iter().filter(|outline| !outline.whole) {
                            let tall =
                                outline.bounds.size.height + room * 2. > body.size.height + slack;
                            if !tall || !outline.sides[0] {
                                swept.rings.push(format!(
                                    "{stop}: a clip cuts its ring {:?}, sides whole {:?}, in the \
                                 body {body:?}",
                                    outline.bounds, outline.sides
                                ));
                            }
                        }
                        if let Some(finding) = over_wide(cx, &panel, ring, stop) {
                            swept.cuts.push(finding);
                        }
                        let moved = now != before;
                        before = now;
                        if !moved {
                            return;
                        }
                        swept.moves += 1;
                        if now == px(0.) {
                            return;
                        }
                        match needless_cut(cx, &panel, (body, &drawn), ring, stop) {
                            Err(()) => swept.tall += 1,
                            Ok(Some(finding)) => swept.cuts.push(finding),
                            Ok(None) => {}
                        }
                    };
                // The walk's own findings but its clipped rings, which `each` reads above.
                let mut walked = Vec::new();
                crate::focus_ring::sweep::walk_each(
                    &app,
                    cx,
                    key,
                    &at,
                    interface,
                    &mut walked,
                    &mut each,
                );
                swept.rings.extend(
                    walked
                        .into_iter()
                        .filter(|failure| !failure.contains(": a clip cuts the ")),
                );
            }
            swept.unseen.extend(
                lines
                    .iter()
                    .filter(|(_, (_, whole))| !whole)
                    .map(|(place, (name, _))| format!("{at}: {name} at {place:?} is never whole")),
            );
            // What of each text and Button no stop showed at all.
            views.sort_by(|a, b| a.0.as_f32().total_cmp(&b.0.as_f32()));
            for (name, top, bottom) in boxes.values() {
                let mut reach = *top;
                for (shown, ends) in &views {
                    if *shown > reach + slack {
                        break;
                    }
                    reach = reach.max(*ends);
                }
                if reach < *bottom - slack {
                    swept.unseen.push(format!(
                        "{at}: no stop shows {name} {top:?}..{bottom:?} below {reach:?}"
                    ));
                }
            }
        }
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    swept
}

/// Escape, the frame after the dialog closes, and the app's repair of
/// modal focus 300 ms later.
pub(super) fn escape(cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("escape");
    crate::tags::tests::draw(cx);
    crate::copy_feedback::tests::wait(cx, Duration::from_millis(400));
    crate::tags::tests::draw(cx);
}

/// The last frame's quads with their bounds in logical pixels.
pub(super) fn quads(cx: &mut VisualTestContext) -> Vec<(Bounds<Pixels>, gpui_kit::Quad)> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .map(|quad| {
                let b = quad.bounds;
                let bounds = Bounds::from_corners(
                    point(px(b.left().as_f32() / scale), px(b.top().as_f32() / scale)),
                    point(
                        px(b.right().as_f32() / scale),
                        px(b.bottom().as_f32() / scale),
                    ),
                );
                (bounds, quad)
            })
            .collect()
    })
}

/// The open panel's dialog frame as the last frame painted it, the smallest edged quad
/// around the body and the footer, with its cap's foot: [`DIALOG_MARGIN`] above the
/// status bar's top edge, where [`appearance::dialog_max_height`] ends a dialog.
///
/// [`DIALOG_MARGIN`]: appearance::DIALOG_MARGIN
pub(crate) fn dialog_frame(cx: &mut VisualTestContext) -> (Bounds<Pixels>, Pixels) {
    let body = cx.debug_bounds("github-panel").expect("the body");
    let close = cx.debug_bounds("github-close").expect("Back to repository");
    let foot = cx.update(|window, _| {
        crate::theme_editor::status_bar_top(window) - appearance::DIALOG_MARGIN
    });
    let dialog = quads(cx)
        .into_iter()
        .filter(|(bounds, quad)| {
            let widths = quad.border_widths;
            [widths.top, widths.right, widths.bottom, widths.left]
                .iter()
                .all(|width| width.as_f32() > 0.)
                && bounds.top() < body.top()
                && bounds.bottom() > close.bottom()
                && bounds.left() < body.left()
                && bounds.right() > body.right()
        })
        .map(|(bounds, _)| bounds)
        .min_by(|a, b| a.size.height.partial_cmp(&b.size.height).unwrap())
        .expect("the dialog's frame");
    (dialog, foot)
}

pub(super) fn near(a: Bounds<Pixels>, b: Bounds<Pixels>) -> bool {
    [
        (a.left(), b.left()),
        (a.top(), b.top()),
        (a.right(), b.right()),
        (a.bottom(), b.bottom()),
    ]
    .into_iter()
    .all(|(a, b)| (a - b).abs() < px(0.01))
}

/// The window painted the installed Button focus ring around `selector`.
pub(super) fn ringed(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let control = cx.debug_bounds(selector).expect(selector);
    let (ring, color, scale) = cx.update(|window, cx| {
        let theme = gpui_kit::component::Theme::global(cx);
        let ring = theme.button_focus_ring;
        (ring, theme.ring.alpha(ring.opacity), window.scale_factor())
    });
    assert_eq!(ring, appearance::BUTTON_FOCUS_RING);
    let around = control.dilate(ring.gap + ring.width);
    quads(cx).into_iter().any(|(bounds, quad)| {
        quad.background.is_transparent()
            && quad.border_color == color
            && quad.border_widths.top.as_f32() == ring.width.as_f32() * scale
            && near(bounds, around)
    })
}

/// `selector` painted its 1 px keyboard-focus outline in the accent.
pub(super) fn outlined(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let pane = cx.debug_bounds(selector).expect(selector);
    let (accent, scale) =
        cx.update(|window, cx| (Hsla::from(rgb(palette(cx).accent)), window.scale_factor()));
    quads(cx).into_iter().any(|(bounds, quad)| {
        quad.border_color == accent
            && quad.border_widths.top.as_f32() == scale
            && near(bounds, pane)
    })
}

/// The panel opened from the active repository's update, as command
/// palette activation opens it, with its local reads drained.
pub(super) async fn open_panel(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        // This is the same parent-entity update boundary as command-palette
        // activation. The previous constructor synchronously reborrowed it.
        app.update(cx, |app, cx| app.open_github(window, cx));
        assert!(window.has_active_dialog(cx));
    });
    settle_panel(app, cx).await;
}

/// A closed panel whose local read has yet to run, for tests that reopen it.
pub(super) fn closed_panel(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Entity<Panel> {
    cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| panel.close(window, cx));
        panel
    })
}

/// A pull request `fixture/repo` lists: `number`, open, from `head` (`owner:branch`) onto
/// `base`.
pub(super) fn listed_pull(number: u64, head: &str, base: &str) -> PullRequest {
    let branch = head.split_once(':').map_or(head, |(_, branch)| branch);
    serde_json::from_value(serde_json::json!({
        "number": number, "title": format!("Listed pull request {number}"), "state": "open",
        "draft": false, "user": {"login": "fixture-author"},
        "head": {"sha": "1".repeat(40), "ref": branch, "label": head},
        "base": {"sha": "2".repeat(40), "ref": base, "label": format!("fixture:{base}")},
    }))
    .expect("a listed pull request")
}

/// A window on an empty repository and the panel over it, signed in as the script's
/// account with `rows` listed for `fixture/repo` and its New pull request form filled for
/// `head` onto `main`: closed and warm, for [`send_creation`], with the draft its close
/// saved in the store. The window's writer saves it on a thread of its own, and a save
/// reads the store and replaces it whole ([`drafts::save_batch`]), so the panel is handed
/// back once that save has landed: a test may then write the store itself
/// ([`drafts::save`]). Handed back sooner, a test that saved three drafts next lost the
/// second to the close's save, which had read the store before that draft was in it and
/// replaced the store after: once among some hundred runs beside the other creation
/// tests, whose load alone made the writer's thread that late. Every request it sends is
/// answered from the returned script, never by GitHub. Keep the directory until the test
/// ends.
pub(super) fn creation_panel<'a>(
    cx: &'a mut TestAppContext,
    rows: Vec<PullRequest>,
    head: &str,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    github::Scripted,
    &'a mut VisualTestContext,
) {
    let (fixture, app, cx) = repository_window(cx);
    let script = github::Scripted::default();
    let scripted = script.clone();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(scripted);
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            // Listed by Refresh PRs, as rows are.
            panel.listed = (!rows.is_empty()).then(|| Repository::parse("fixture/repo").unwrap());
            panel.rows = rows;
            panel.create = true;
            for (input, value) in [
                (&panel.destination, "fixture/repo"),
                (&panel.title, "Keep the review's place"),
                (&panel.head, head),
                (&panel.base, "main"),
            ] {
                input.update(cx, |input, cx| input.set_value(value, window, cx));
            }
            panel.body.update(cx, |input, cx| {
                input.set_value("Typed description", window, cx)
            });
            panel.close(window, cx);
        });
        panel
    });
    // The store is at rest: the close's save has landed.
    app.read_with(cx, |app, _| app.preferences_writer.drain());
    (fixture, app, panel, script, cx)
}

/// Return going down and coming up on whatever holds focus.
pub(super) fn press_return(cx: &mut VisualTestContext) {
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
}

/// Opens [`creation_panel`]'s panel in a `width` × `height` window at `interface` pt, the
/// window resized first, and sends its form by its own presses: Return on Review
/// submission…, the script answering the head's and the base's identities, then Return on
/// Send to GitHub, the script answering the two rechecks and then the creation with `body`
/// under `status`.
pub(super) async fn send_creation(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    at: (u8, f32, f32),
    answer: (u16, &str),
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    let send = review_creation(app, panel, script, at, answer, false, cx).await;
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    press_return(cx);
    settle_panel(app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
}

/// The first part of [`send_creation`], up to the confirmation, with the script holding
/// the answers Send to GitHub then gets; Send's focus handle. With `by_click`, Review
/// submission… is pressed by a click, so the test's next Return is the window's first.
pub(super) async fn review_creation(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    (interface, width, height): (u8, f32, f32),
    (status, body): (u16, &str),
    by_click: bool,
    cx: &mut VisualTestContext,
) -> FocusHandle {
    use crate::tags::tests::draw;
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
    draw(cx);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2., "the test window's scale");
        assert_eq!(window.viewport_size(), size(px(width), px(height)));
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(app, cx).await;
    draw(cx);
    let identities = |script: &github::Scripted| {
        script.answer(200, format!(r#"{{"sha":"{}"}}"#, "1".repeat(40)));
        script.answer(200, format!(r#"{{"sha":"{}"}}"#, "2".repeat(40)));
    };
    identities(script);
    let review = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-review-submit")
        })
        .expect("Review submission…");
    if by_click {
        let review = whole_in_body(cx, "github-review-submit", "Review submission…");
        cx.simulate_click(review.center(), Modifiers::none());
    } else {
        cx.update(|window, cx| review.focus(window, cx));
        draw(cx);
        press_return(cx);
    }
    settle_panel(app, cx).await;
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some()),
        "the creation is reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    identities(script);
    script.answer(status, body);
    panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub")
}

/// `selector`'s bounds, drawn whole inside the body's view.
pub(super) fn whole_in_body(
    cx: &mut VisualTestContext,
    selector: &'static str,
    at: &str,
) -> Bounds<Pixels> {
    let body = cx.debug_bounds("github-panel").expect("the body");
    let drawn = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{at}: {selector} is drawn"));
    assert!(
        drawn.size.width > px(0.)
            && drawn.size.height > px(0.)
            && drawn.top() >= body.top()
            && drawn.bottom() <= body.bottom()
            && drawn.left() >= body.left()
            && drawn.right() <= body.right(),
        "{at}: {selector} at {drawn:?} is whole in the body's view {body:?}"
    );
    drawn
}

/// What the New pull request form holds: its title, its description and whether Draft is
/// chosen.
pub(super) fn form(panel: &Entity<Panel>, cx: &mut VisualTestContext) -> (String, String, bool) {
    panel.read_with(cx, |panel, cx| {
        (
            panel.title.read(cx).value().to_string(),
            panel.body.read(cx).value().to_string(),
            panel.draft,
        )
    })
}

/// The draft a store holds for `head` onto `main` in `repository`: Ready, its title and
/// its description naming both, so a test tells whose text a form or a key holds.
pub(super) fn keyed(repository: &str, head: &str) -> Draft {
    let (title, body, draft) = shows(repository, head);
    Draft::Pull(NewPull {
        repository: Repository::parse(repository).unwrap(),
        title,
        body,
        head: head.into(),
        base: "main".into(),
        draft,
        expected_head: None,
        expected_base: None,
    })
}

/// What [`form`] gives for a form that shows [`keyed`]'s draft whole.
pub(super) fn shows(repository: &str, head: &str) -> (String, String, bool) {
    (
        format!("Title of {head} in {repository}"),
        format!("Description of {head} in {repository}"),
        false,
    )
}

/// The creation drafts `saved` holds, each as its key, title, description and Draft, in
/// the keys' order.
pub(super) fn by_key(saved: &[Draft]) -> Vec<(String, String, String, bool)> {
    let mut kept: Vec<_> = saved
        .iter()
        .filter_map(|draft| match draft {
            Draft::Pull(pull) => Some((
                draft.key(),
                pull.title.clone(),
                pull.body.clone(),
                pull.draft,
            )),
            _ => None,
        })
        .collect();
    kept.sort();
    kept
}

/// One of [`by_key`]'s entries: `text`, as [`form`] gives it, kept for `head` onto `main`
/// in `repository`.
pub(super) fn under(
    repository: &str,
    head: &str,
    (title, body, draft): (String, String, bool),
) -> (String, String, String, bool) {
    (
        format!("create:{repository}:{head}:main"),
        title,
        body,
        draft,
    )
}

/// What the form's save status reads.
pub(super) fn status(panel: &Entity<Panel>, cx: &mut VisualTestContext) -> String {
    panel.read_with(cx, |panel, _| panel.save_status.to_string())
}

/// The script's answers to opening pull request 7: the pull request, its reviews, checks
/// and statuses, and its files with the pull request read again beside them. Its
/// conversations go unanswered, which Overview says.
pub(super) fn answer_opening(script: &github::Scripted) {
    let pull = serde_json::to_string(&listed_pull(7, "fixture:feature", "main")).unwrap();
    for body in [pull.as_str(), "[]", "{}", "{}", "[]", pull.as_str()] {
        script.answer(200, body);
    }
}

/// The loaded page as a refused creation of `feature` onto `main` finds it: the pull
/// request it was refused for, #7, among a fork's same-named branch and the same head onto
/// another base.
pub(super) fn rows_holding_seven() -> Vec<PullRequest> {
    vec![
        listed_pull(8, "other:feature", "main"),
        listed_pull(9, "fixture:feature", "release"),
        listed_pull(7, "fixture:feature", "main"),
    ]
}

/// GitHub's answer to the creation of `feature` onto `main`: pull request 203, a draft or
/// ready, as a list entry is.
pub(super) fn made(draft: bool) -> serde_json::Value {
    let mut made = serde_json::to_value(listed_pull(203, "fixture:feature", "main")).unwrap();
    made["draft"] = draft.into();
    made["title"] = "Keep the review's place".into();
    made
}

/// The script's answers to opening pull request 203 ([`answer_opening`]).
pub(super) fn answer_opening_made(script: &github::Scripted, draft: bool) {
    let pull = made(draft).to_string();
    for body in [pull.as_str(), "[]", "{}", "{}", "[]", pull.as_str()] {
        script.answer(200, body);
    }
}

/// `key` going down on whatever holds focus, as the platform sends it, with no idle pass
/// after it; `held` marks a repeat as macOS and Wayland mark theirs.
pub(super) fn key_goes_down(cx: &mut VisualTestContext, key: &str, held: bool) {
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os())
                    .unwrap(),
                is_held: held,
                prefer_character_input: false,
            }),
            cx,
        );
    });
}

/// `key` coming up on whatever holds focus, with no idle pass after it.
pub(super) fn key_comes_up(cx: &mut VisualTestContext, key: &str) {
    cx.update(|window, cx| {
        window.dispatch_event(
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os())
                    .unwrap(),
            }),
            cx,
        );
    });
}

/// A held key's repeat as GPUI's X11 client hands it on where the release and the press
/// reach it in two batches of events: `key` coming up, an idle pass, and `key` going down
/// unmarked; then the frame drawn before the next repeat. (In one batch the client drops
/// the release, and the repeat is the key going down alone.)
pub(super) fn x11_repeat(cx: &mut VisualTestContext, key: &str) {
    key_comes_up(cx, key);
    cx.executor().run_until_parked();
    key_goes_down(cx, key, false);
    crate::tags::tests::draw(cx);
}

/// The control a creation's landing gives focus: the new pull request's row, or, refused
/// for an existing pull request, the line's Open #7 where the loaded list holds it and
/// Refresh PRs where it does not.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Landed {
    Row,
    Open,
    Refresh,
}

impl Landed {
    /// The rows listed before the creation is sent.
    pub(super) fn rows(self) -> Vec<PullRequest> {
        match self {
            Self::Row => vec![listed_pull(7, "fixture:other", "main")],
            Self::Open => rows_holding_seven(),
            Self::Refresh => Vec::new(),
        }
    }

    /// GitHub's answer to the creation.
    pub(super) fn answer(self) -> (u16, String) {
        match self {
            Self::Row => (201, made(true).to_string()),
            Self::Open | Self::Refresh => (422, github::EXISTS.into()),
        }
    }

    /// The control's selector.
    pub(super) fn selector(self) -> &'static str {
        match self {
            Self::Row => "github-pr-203",
            Self::Open => "github-open-existing",
            Self::Refresh => "github-refresh",
        }
    }

    /// The control's focus handle, once a frame has drawn it.
    pub(super) fn focus(self, panel: &Entity<Panel>, cx: &mut VisualTestContext) -> FocusHandle {
        let id: ElementId = match self {
            Self::Row => ("github-pr", 203u64).into(),
            Self::Open => "github-open-existing".into(),
            Self::Refresh => "github-refresh".into(),
        };
        panel
            .read_with(cx, |panel, _| panel.review.buttons.kept(id))
            .unwrap_or_else(|| panic!("{self:?} is drawn"))
    }

    /// Scripts the answers to the control's press.
    pub(super) fn answer_press(self, script: &github::Scripted) {
        match self {
            Self::Row => answer_opening_made(script, true),
            Self::Open => answer_opening(script),
            Self::Refresh => script.answer(200, "[]"),
        }
    }

    /// Asserts that the control's press acted, once, since `sent` requests of the panel.
    pub(super) fn assert_pressed_once(
        self,
        panel: &Entity<Panel>,
        script: &github::Scripted,
        sent: u64,
        cx: &mut VisualTestContext,
    ) {
        panel.read_with(cx, |panel, _| {
            assert_eq!(
                panel.request_generation,
                sent.wrapping_add(1),
                "{self:?}: one press, one request: {:?}",
                panel.error
            );
            assert!(!panel.pending, "{self:?}");
            let opened = panel.pull.as_ref().map(|pull| pull.number);
            match self {
                Self::Row => assert_eq!(opened, Some(203)),
                Self::Open => assert_eq!(opened, Some(7)),
                Self::Refresh => {
                    assert_eq!(opened, None);
                    assert!(panel.error.is_none() && panel.rows.is_empty());
                }
            }
        });
        let read = script.requests.lock().unwrap().len() - 5;
        assert_eq!(
            read,
            if self == Self::Refresh { 1 } else { 6 },
            "{self:?}: the press's own reads"
        );
        assert_eq!(script.asked("POST", "/pulls"), 1, "nothing was sent again");
    }
}

/// Lets the held send answer and land, and returns the focus handle of the control the
/// landing gave focus, `landed`, with the number of the panel's requests so far.
pub(super) async fn land<H>(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    landed: Landed,
    sending: H,
    cx: &mut VisualTestContext,
) -> (FocusHandle, u64) {
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "the creation is being sent"
    );
    drop(sending);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(app, cx).await;
    crate::tags::tests::draw(cx);
    assert_eq!(script.asked("POST", "/pulls"), 1, "one creation was sent");
    assert_eq!(script.requests.lock().unwrap().len(), 5);
    let focus = landed.focus(panel, cx);
    assert!(
        cx.update(|window, _| focus.is_focused(window)),
        "{landed:?} takes focus as the answer lands"
    );
    let sent = panel.read_with(cx, |panel, _| panel.request_generation);
    (focus, sent)
}

/// Asserts that the last frame draws a focused Button's ring whole around `control`: 2 px
/// of the accent, 1 px outside its edge, every side inside the clips around it.
pub(super) fn assert_ringed_whole(cx: &mut VisualTestContext, control: Bounds<Pixels>, at: &str) {
    let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let outlines = crate::focus_ring::painted_outlines_where(cx, move |color| {
        color.a > 0.
            && gpui::Hsla {
                a: accent.a,
                ..color
            } == accent
    });
    let around = |ring: Bounds<Pixels>| {
        let (wider, taller) = (
            ring.size.width - control.size.width,
            ring.size.height - control.size.height,
        );
        (px(5.99)..=px(6.01)).contains(&wider)
            && (px(5.99)..=px(6.01)).contains(&taller)
            && (ring.center().x - control.center().x).abs() < px(0.5)
            && (ring.center().y - control.center().y).abs() < px(0.5)
    };
    let rings: Vec<_> = outlines.iter().filter(|ring| around(ring.bounds)).collect();
    assert!(
        rings.len() == 1 && rings[0].drawn && rings[0].whole && rings[0].width == px(2.),
        "{at}: one ring, whole, around {control:?}: {rings:?} among {outlines:?}"
    );
}

/// What a send that fails was written in: the review body, sent as a review or as a
/// comment on the pull request, or a conversation's reply.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Composed {
    Review,
    Comment,
    Reply,
}

impl Composed {
    /// The text of the composer the draft was written in.
    pub(super) fn text(self, panel: &Entity<Panel>, cx: &mut VisualTestContext) -> String {
        panel.read_with(cx, |panel, cx| {
            let input = match self {
                Self::Reply => &panel.conversations.input,
                _ => &panel.body,
            };
            input.read(cx).value().to_string()
        })
    }

    /// Whether that composer holds focus.
    pub(super) fn focused(self, panel: &Entity<Panel>, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| {
            let panel = panel.read(cx);
            let input = match self {
                Self::Reply => &panel.conversations.input,
                _ => &panel.body,
            };
            input.read(cx).focus_handle(cx).is_focused(window)
        })
    }

    /// How many times the script was asked for what fails the send: the review's or the
    /// comment's own POST, refused, or a reply's first read, which finds no connection.
    pub(super) fn failed(self, script: &github::Scripted) -> usize {
        match self {
            Self::Review => script.asked("POST", "/reviews"),
            Self::Comment => script.asked("POST", "/comments"),
            Self::Reply => script.requests.lock().unwrap().len(),
        }
    }
}

/// The draft a failing send keeps: two lines, so one more typed into it shows.
pub(super) const TYPED: &str = "Looks right.\nOne more line.";

/// A held Return's repeats after its first key-down, as each platform delivers them
/// (`branch_actions::tests::REPEATS`): X11's fresh presses with no key-up, a release and
/// its press together, and a repeat marked held, each followed by the frames drawn before
/// the next, where `unchanged` asserts that nothing was typed.
pub(super) fn hold_return(
    cx: &mut VisualTestContext,
    when: &str,
    unchanged: impl Fn(&mut VisualTestContext, &str),
) {
    use crate::branch_actions::tests::{REPEATS, enter};
    for (repeat, events) in REPEATS {
        for down in events {
            enter(cx, *down);
        }
        crate::tags::tests::draw(cx);
        unchanged(cx, &format!("{when}, {repeat}"));
    }
}

/// A send whose Send to GitHub hands focus to a text field: a creation, to its title, and
/// what was written in a composer, to that composer, refused by GitHub or, with `true`,
/// accepted.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Handed {
    Creation,
    Wrote(Composed, bool),
}

impl Handed {
    /// The text of the field Send hands focus to.
    pub(super) fn text(self, panel: &Entity<Panel>, cx: &mut VisualTestContext) -> String {
        panel.read_with(cx, |panel, cx| match self {
            Self::Creation => panel.title.read(cx).value().to_string(),
            Self::Wrote(composed, _) => {
                composed_input(panel, composed).read(cx).value().to_string()
            }
        })
    }

    /// That field's focus handle.
    pub(super) fn focus(self, panel: &Entity<Panel>, cx: &mut VisualTestContext) -> FocusHandle {
        cx.update(|_, cx| {
            let panel = panel.read(cx);
            match self {
                Self::Creation => panel.title.read(cx).focus_handle(cx),
                Self::Wrote(composed, _) => {
                    composed_input(panel, composed).read(cx).focus_handle(cx)
                }
            }
        })
    }

    /// Whether the send is accepted.
    pub(super) fn sent(self) -> bool {
        matches!(self, Self::Wrote(_, true))
    }

    /// Whether the send's failure takes focus to its line on the panel's top line
    /// (`Panel::focus_failure`): a reply's is drawn in its composer, where focus stays.
    pub(super) fn rests_on_line(self) -> bool {
        !self.sent() && self != Self::Wrote(Composed::Reply, false)
    }
}

/// Whether the failure's line on the panel's top line holds focus.
pub(super) fn on_failure_stop(panel: &Entity<Panel>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| panel.read(cx).review.failure_focus.is_focused(window))
}

/// Whether `field` holds focus.
pub(super) fn field_holds(field: &FocusHandle, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, _| field.is_focused(window))
}

/// The composer `composed` is written in: a conversation's reply, or the review body.
pub(super) fn composed_input(panel: &Panel, composed: Composed) -> &Entity<TextareaState> {
    match composed {
        Composed::Reply => &panel.conversations.input,
        _ => &panel.body,
    }
}

/// The panel open at 13 pt in an active 1,480 × 973 window with `handed`'s submission
/// reviewed and Send to GitHub holding focus, the script holding the send's answers.
pub(super) async fn handing_panel(
    cx: &mut TestAppContext,
    handed: Handed,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    let Handed::Wrote(composed, sent) = handed else {
        let (fixture, app, panel, script, cx) = creation_panel(cx, Vec::new(), "feature");
        let refused = (422, r#"{"message":"Validation Failed"}"#);
        let at = (13, 1480., 973.);
        let send = review_creation(&app, &panel, &script, at, refused, true, cx).await;
        cx.update(|window, cx| {
            window.activate_window();
            send.focus(window, cx)
        });
        draw(cx);
        return (fixture, app, panel, cx);
    };
    let (fixture, app, cx) = repository_window(cx);
    let script = github::Scripted::default();
    let scripted = script.clone();
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let pull = github::review::fixture_pull(false);
    let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
    let mut threads = Client(UiTransport::Fixture { moved: false })
        .review_threads(
            &pull.capture(repository),
            None,
            &OperationControl::default(),
        )
        .unwrap();
    for thread in &mut threads.items {
        thread.target.account = github::Scripted::LOGIN.into();
    }
    // The pull request read again before the write, then the write's answer; a reply's
    // first read finds the script empty, as a lost connection answers nothing.
    if composed != Composed::Reply {
        script.answer(200, serde_json::to_string(&pull).unwrap());
        if sent {
            script.answer(201, r#"{"id":1}"#);
        } else {
            script.answer(422, r#"{"message":"Validation Failed"}"#);
        }
    }
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.scripted = Some(scripted);
            panel.account = Some(github::Scripted::LOGIN.into());
            panel.notice = None;
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Review;
            panel.discussion = composed == Composed::Comment;
            if composed == Composed::Reply {
                panel.receive_threads(threads, None);
            }
            panel.close(window, cx);
        });
        panel
    });
    cx.simulate_resize(size(px(1480.), px(973.)));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    draw(cx);
    cx.update(|window, cx| {
        window.activate_window();
        app.update(cx, |app, cx| app.open_github(window, cx))
    });
    settle_panel(&app, cx).await;
    draw(cx);
    // The draft written, then its submission reviewed: an edit takes a confirmation away.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            if composed == Composed::Reply {
                let target = panel.conversations.threads[0].target.clone();
                panel.begin_reply(target, window, cx);
            }
            composed_input(panel, composed)
                .clone()
                .update(cx, |input, cx| input.set_value(TYPED, window, cx));
        })
    });
    draw(cx);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            if composed == Composed::Reply {
                panel.review_reply(window, cx);
            } else {
                panel.review_submission(window, cx);
            }
        })
    });
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some()),
        "{handed:?}: the submission is reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    let send = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub");
    cx.update(|window, cx| send.focus(window, cx));
    draw(cx);
    (fixture, app, panel, cx)
}

/// `key` going down as GPUI's X11 window hands a key-down on (`x11/window.rs`,
/// `handle_input`): the event and then, where nothing stopped it, the character it types
/// into the field with focus. Return carries none there, a control character: a field
/// types its line from the key's binding.
pub(super) fn x11_key_down(cx: &mut VisualTestContext, key: &str) {
    if key == "enter" {
        key_goes_down(cx, key, false);
    } else {
        cx.update(|window, cx| {
            window.dispatch_keystroke(
                gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
                cx,
            );
        });
    }
}

/// [`x11_repeat`] with the character its press types ([`x11_key_down`]): the held key's
/// release and press as they reach GPUI's X11 client in two batches of events.
pub(super) fn x11_split_repeat(cx: &mut VisualTestContext, key: &str) {
    key_comes_up(cx, key);
    cx.executor().run_until_parked();
    x11_key_down(cx, key);
    crate::tags::tests::draw(cx);
}

/// How focus comes back to a text field from the line of a failed send while the key that
/// sent is still down.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Back {
    /// The line goes, as it does when the next request starts, and the panel hands the
    /// focus it held to the content it shows (`Panel::hand_off_lost_pane_focus`).
    LineGoes,
    /// Tab, from the line on through the stops below it.
    Tab,
}

/// The ways a creation fails that are no refusal for an existing pull request, each as the
/// script answers the creation itself, with a status or, with none, with no answer at all,
/// as a lost connection and a timeout leave the transport, and the sentence the panel's
/// top line then reads, word for word.
pub(super) const FAILED_CREATIONS: [(&str, Option<u16>, &str); 6] = [
    (
        "a 403",
        Some(403),
        "GitHub refused this action. Check repository access, organization authorization, and review permissions. No automatic retry was made. Check GitHub before resubmitting.",
    ),
    (
        "a 404",
        Some(404),
        "GitHub repository or pull request is unavailable to this account. No automatic retry was made. Check GitHub before resubmitting.",
    ),
    (
        "a 422 of another form",
        Some(422),
        "GitHub rejected the reviewed target or content. Refresh and review the branches, permissions, and diff positions. No automatic retry was made. Check GitHub before resubmitting.",
    ),
    (
        "a rate limit",
        Some(429),
        "GitHub rate limit reached. No automatic retry was made. Check GitHub before resubmitting.",
    ),
    (
        "a 502",
        Some(502),
        "GitHub returned HTTP 502. The remote outcome may be uncertain. Check GitHub before resubmitting; this action was not replayed.",
    ),
    (
        "a lost connection",
        None,
        "The script holds no further answer. The GitHub outcome may be uncertain. Check the destination before resubmitting; no automatic retry was made.",
    ),
];

/// Opens [`creation_panel`]'s panel in a `width` × `height` window at `interface` pt, the
/// window resized first.
pub(super) async fn open_creation(
    app: &Entity<GitTurtle>,
    (interface, width, height): (u8, f32, f32),
    cx: &mut VisualTestContext,
) {
    use crate::tags::tests::draw;
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
    draw(cx);
    cx.update(|window, _| {
        assert_eq!(window.scale_factor(), 2., "the test window's scale");
        assert_eq!(window.viewport_size(), size(px(width), px(height)));
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    settle_panel(app, cx).await;
    draw(cx);
}

/// Reviews the open form's creation, by Return on Review submission…, and leaves the
/// script holding what Send to GitHub then gets: the two rechecks and the creation's
/// answer under `status`, or, with none, nothing for the creation. Send's focus handle.
pub(super) async fn review_failing_creation(
    app: &Entity<GitTurtle>,
    panel: &Entity<Panel>,
    script: &github::Scripted,
    status: Option<u16>,
    cx: &mut VisualTestContext,
) -> FocusHandle {
    use crate::tags::tests::draw;
    let identities = |script: &github::Scripted| {
        script.answer(200, format!(r#"{{"sha":"{}"}}"#, "1".repeat(40)));
        script.answer(200, format!(r#"{{"sha":"{}"}}"#, "2".repeat(40)));
    };
    identities(script);
    let review = panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-review-submit")
        })
        .expect("Review submission…");
    cx.update(|window, cx| review.focus(window, cx));
    draw(cx);
    press_return(cx);
    settle_panel(app, cx).await;
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some()),
        "the creation is reviewed: {:?}",
        panel.read_with(cx, |panel, _| panel.error.clone())
    );
    identities(script);
    if let Some(status) = status {
        script.answer(status, "{}");
    }
    panel
        .read_with(cx, |panel, _| {
            panel.review.buttons.kept("github-confirm-send")
        })
        .expect("Send to GitHub")
}

/// The accent outlines the last frame painted on `stop`'s own edge: the ring a stop that
/// holds focus draws there.
pub(super) fn rings_on(
    cx: &mut VisualTestContext,
    stop: Bounds<Pixels>,
) -> Vec<crate::focus_ring::PaintedOutline> {
    let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    crate::focus_ring::painted_outlines(cx, accent)
        .into_iter()
        .filter(|ring| {
            [
                ring.bounds.left() - stop.left(),
                ring.bounds.top() - stop.top(),
                ring.bounds.right() - stop.right(),
                ring.bounds.bottom() - stop.bottom(),
            ]
            .into_iter()
            .all(|apart| apart.abs() <= px(0.5))
        })
        .collect()
}

/// Whether the last frame drew the failure's line as a stop holding focus: its ring, 1 px
/// of the accent, on the stop's own edge.
pub(super) fn on_failure_line(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("github-part-failure")
        .is_some_and(|stop| !rings_on(cx, stop).is_empty())
}

/// The open panel with its local reads drained.
pub(super) async fn settle_panel(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    let (operations_done, preferences_done) = app.read_with(cx, |app, _| {
        (
            app.operations.submit_read(|| Ok(())),
            app.preferences_writer.submit_read(|| Ok(())),
        )
    });
    operations_done.await.unwrap().unwrap();
    preferences_done.await.unwrap().unwrap();
    cx.executor().run_until_parked();
}

/// Asserts that the [`phrases`] label `selector`, drawing `text` at `size`,
/// breaks its lines only between phrases, and returns how many it drew.
/// Each line the last frame drew there is as wide as a run of whole
/// phrases shaped in one line, give or take a separator's trailing space.
/// The window's root marks every text run with `width_walk::text_mark`.
pub(crate) fn assert_phrases_whole(
    cx: &mut VisualTestContext,
    selector: &'static str,
    text: &str,
    size: Pixels,
    at: &str,
) -> usize {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{at}: {selector}"));
    let mark = gpui_kit::Background::from(crate::width_walk::text_mark());
    let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
    let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
    // Each line's top, left and right.
    let mut lines: Vec<(Pixels, Pixels, Pixels)> = Vec::new();
    for quad in quads.iter().filter(|quad| quad.background == mark) {
        let (left, top) = (logical(quad.bounds.left()), logical(quad.bounds.top()));
        let (right, bottom) = (logical(quad.bounds.right()), logical(quad.bounds.bottom()));
        if left < bounds.left() - px(0.5)
            || right > bounds.right() + px(0.5)
            || top < bounds.top() - px(0.5)
            || bottom > bounds.bottom() + px(0.5)
        {
            continue;
        }
        match lines.iter_mut().find(|line| (line.0 - top).abs() < px(0.5)) {
            Some(line) => {
                line.1 = line.1.min(left);
                line.2 = line.2.max(right);
            }
            None => lines.push((top, left, right)),
        }
    }
    assert!(!lines.is_empty(), "{at}: {selector} drew no text");
    let parts: Vec<&str> = text.split(" · ").collect();
    let runs: Vec<(String, Pixels)> = cx.update(|window, _| {
        let mut runs = Vec::new();
        for start in 0..parts.len() {
            for end in start..parts.len() {
                let mut run = parts[start..=end].join(" · ");
                if end + 1 < parts.len() {
                    run.push_str(" ·");
                }
                for run in [run.clone(), format!("{run} ")] {
                    let width = crate::views::shaped_width(&run, size, FontWeight::NORMAL, window);
                    runs.push((run, width));
                }
            }
        }
        runs
    });
    // Layout puts each phrase's edges on device pixels, so a line of several phrases can
    // be a pixel or two wider than its run shaped whole; runs that differ by a word differ
    // by far more than this.
    let slack = size / 4.;
    for &(top, left, right) in &lines {
        let width = right - left;
        assert!(
            runs.iter().any(|(_, run)| (width - *run).abs() < slack),
            "{at}: {selector}'s line at {top:?} is {width:?} wide, which no run of whole \
             phrases is: it breaks inside a phrase. Lines {lines:?}, runs {runs:?}"
        );
    }
    lines.len()
}

/// A window on an empty repository, on the Repository page. Keep the
/// returned directory until the test ends.
///
/// The repository is made in /tmp, so its path, which the connection
/// pane's "Local worktree:" line shows above the help, is short on every
/// host (`/tmp/.tmp…` on Linux, `/private/tmp/.tmp…` on macOS), as
/// `worktrees::ring_room_tests::short_fixture`'s is, and the line shows it
/// whole. The line keeps to one line whatever the path's length, eliding
/// it in its middle ([`long_path_window`]).
pub(super) fn repository_window(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let fixture = tempfile::tempdir_in("/tmp").unwrap();
    let path = fixture.path().to_path_buf();
    repository_window_at(cx, fixture, &path)
}

/// A [`repository_window`] on a repository whose path is about 120 characters long, made
/// in a directory of its own under /tmp, outside any work tree, its last component
/// "compact": `/tmp/.tmp…/gitturtle-github-connection-pane/a-local-worktree-…/compact`,
/// 118 characters on Linux, whatever TMPDIR's length.
pub(super) fn long_path_window(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let fixture = tempfile::tempdir_in("/tmp").unwrap();
    let path = fixture
        .path()
        .join("gitturtle-github-connection-pane")
        .join("a-local-worktree-path-long-enough-to-wrap-at-every-text-size")
        .join("compact");
    std::fs::create_dir_all(&path).unwrap();
    repository_window_at(cx, fixture, &path)
}

/// A [`repository_window`] on an empty repository made at `path`, inside `fixture`.
pub(super) fn repository_window_at<'a>(
    cx: &'a mut TestAppContext,
    fixture: tempfile::TempDir,
    path: &std::path::Path,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &'a mut VisualTestContext,
) {
    // This full app integration test intentionally performs local reads on
    // the real serial executors. GPUI's supported I/O mode accepts their
    // cross-thread wakes; the barriers in `open_panel` drain them before
    // teardown.
    cx.executor().allow_parking();
    crate::test_support::git_fixture::init_fixture_repo(path).unwrap();
    let repo = GitRepository::open(path).unwrap();
    let view: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let captured = view.clone();
    crate::views::tests::init_app(cx);
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.page = AppPage::Repository;
            app.repository = Some(repo);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = view.borrow().as_ref().unwrap().clone();
    (fixture, app, cx)
}
