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
        let panel = cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        });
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

/// The offline fixture's notice, as the panel opens with it.
pub(super) const OFFLINE: &str = "Offline review fixture · fixed sample data; account connection and \
                       network transport are unavailable in this mode.";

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
        let panel = cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        });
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
        cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        })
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
        let panel = cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        });
        panel.update(cx, |panel, cx| panel.close(window, cx));
        panel
    })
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
