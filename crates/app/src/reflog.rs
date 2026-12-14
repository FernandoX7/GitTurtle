//! A local reflog is an expiring Git record, separate from app activity.
use crate::*;
use gpui_kit::component::WindowExt;
use std::rc::Rc;

pub(crate) use gitturtle_recovery_ui::reflog::ReflogBrowser;
#[cfg(test)]
use gitturtle_recovery_ui::reflog::ReflogOpener;
use gitturtle_recovery_ui::reflog::{build_reflog_dialog, prepare_show_reflog};

#[cfg(test)]
impl ReflogOpener for GitTurtle {
    fn open_reflog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ReflogBrowser>> {
        self.open_reflog_browser(window, cx)
    }
}

fn show(browser: Entity<ReflogBrowser>, window: &mut Window, cx: &mut App) {
    let filter = prepare_show_reflog(&browser, cx);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_reflog_dialog(dialog, browser.clone(), window, cx)
    });
    window.focus(&filter, cx);
}

impl GitTurtle {
    /// Opens the browser in its dialog and starts reading HEAD's log on the
    /// browser's own thread. Returns the browser, unless an operation is
    /// running or no repository is open.
    pub(super) fn open_reflog_browser(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ReflogBrowser>> {
        if self.operation_busy.is_some() {
            return None;
        }
        let repo = self.repository.clone()?;
        let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
            Rc::new(crate::recovery::AppRecoveryHost(cx.entity().downgrade()));
        let browser = cx.new(|cx| ReflogBrowser::new(host, repo, window, cx));
        browser.update(cx, |this, cx| this.refresh(window, cx));
        show(browser.clone(), window, cx);
        Some(browser)
    }
}

/// The focus sweep (`focus_ring::sweep`) walks the Reflog, and the layout
/// grid measures it, once its log has landed. The read runs on the browser's
/// own thread, which `run_until_parked` cannot wait for: a walk that started
/// while it ran found the loading row's Cancel focused, and the reply then
/// took that row away, leaving focus on a control no frame drew.
#[cfg(test)]
impl crate::focus_ring::sweep::Opened for Option<Entity<ReflogBrowser>> {
    fn finish(self, cx: &mut VisualTestContext) {
        let Some(browser) = self else {
            return;
        };
        // Every read the browser submitted has answered once its thread
        // drains, and the replies land on this thread when it next runs.
        browser.read_with(cx, |browser, _| browser.drain_reader());
        cx.executor().run_until_parked();
        assert!(
            browser.read_with(cx, |browser, _| !browser.pending),
            "the Reflog's read lands"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::tests::{draw, window};
    use ::core::prelude::v1::test;

    /// Successive frames update one another. It walks each frame through
    /// AccessKit's filter and, on Linux, feeds the AT-SPI adapter frame by
    /// frame, as GPUI's Linux backend does.
    #[gpui::test]
    async fn a_failed_read_landing_on_its_cancel_is_announced_once(cx: &mut TestAppContext) {
        use crate::native_accessibility::{reachable, written};
        use gpui::accesskit::{Live, Node, Rect, Role as A11yRole, TreeUpdate};

        let fixture = tempfile::tempdir().unwrap();
        let repo = pruned_repository(fixture.path());
        let (app, browser, cx) = opened_browser(cx, &repo).await;
        cx.simulate_resize(size(px(461.), px(490.)));
        set_interface_text_size(cx, &app, 18);
        let entry = |index: usize| Some(index);
        let in_list = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| browser.read(cx).focused_index(window, cx))
        };
        // The window's tree as its next frame builds it: the page, hidden
        // beneath the dialog, the window root's announcement beside it, and
        // the dialog holding the Reflog's content, whose wrappers' nodes go
        // in the order they were written, the tree's. The kit's Copy commit
        // ID button writes its own node, after the entry's details: the
        // filter keeps the first child past the content's fold, which the
        // details' last line, partly drawn above the fold, would otherwise
        // make the error.
        let frame = |cx: &mut VisualTestContext| -> TreeUpdate {
            written::forget();
            draw(cx);
            let scale = cx.update(|window, _| f64::from(window.scale_factor()));
            let physical = |bounds: Bounds<Pixels>| Rect {
                x0: f64::from(f32::from(bounds.left())) * scale,
                y0: f64::from(f32::from(bounds.top())) * scale,
                x1: f64::from(f32::from(bounds.right())) * scale,
                y1: f64::from(f32::from(bounds.bottom())) * scale,
            };
            let mut dialog = Node::new(A11yRole::Dialog);
            dialog.set_label("Local reflog and recovery");
            dialog.set_modal();
            let mut tree = written::Assembly::default().written("gitturtle-page", None);
            if let Some((id, text)) = copy_feedback::tests::alerted(cx) {
                let key = id.to_string();
                assert_eq!(
                    written::announced(&key),
                    Some(written::Announced {
                        live: Live::Assertive,
                        atomic: true,
                        busy: false,
                    }),
                    "the alert is assertive"
                );
                let mut node = Node::new(A11yRole::Alert);
                node.set_label(text.clone());
                node.set_value(text);
                node.set_live(Live::Assertive);
                node.set_live_atomic();
                tree = tree.node(&key, node, None);
            }
            tree = tree.node("dialog", dialog, None);
            let mut inside: Vec<(u64, String)> = written::inside("reflog-browser-content")
                .into_iter()
                .filter_map(|id| Some((written::get(&id)?.order, id)))
                .collect();
            inside.sort();
            for (_, id) in inside {
                tree = tree.written(&id, Some("dialog"));
                if id == "reflog-selected-object"
                    && let Some(bounds) = cx.debug_bounds("copy-reflog-oid/rest")
                {
                    let mut copy = Node::new(A11yRole::Button);
                    copy.set_label("Copy commit ID");
                    copy.set_bounds(physical(bounds));
                    tree = tree.node("copy-reflog-oid", copy, Some("reflog-browser-content"));
                }
            }
            let window = Bounds::new(
                point(px(0.), px(0.)),
                cx.update(|window, _| window.viewport_size()),
            );
            tree.tree(physical(window), None)
        };
        // Whether an assistive technology reaches a node named `name` with
        // `role` in `update`'s tree.
        let reaches = |update: &TreeUpdate, role: A11yRole, name: &str| {
            reachable(update.clone())
                .iter()
                .any(|node| node.role == role && node.name.as_deref() == Some(name))
        };
        // What an assistive technology reaches in `update`'s tree, by role,
        // the start of its name and its bounds, for a failure's message.
        let reached = |update: &TreeUpdate| -> Vec<String> {
            reachable(update.clone())
                .iter()
                .map(|node| {
                    let name = node.name.as_deref().unwrap_or_default();
                    let name: String = name.chars().take(24).collect();
                    format!("{:?} {name:?} {:?}", node.role, node.bounds)
                })
                .collect()
        };
        // Down from the first entry reaches the pruned commit, its read held
        // as a slow read is, and Tab past Copy commit ID reaches the read's
        // Cancel, which focus leaves for the entry as the read fails.
        let fail_on_cancel = |cx: &mut VisualTestContext| {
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
            held
        };

        cx.simulate_keystrokes("tab");
        draw(cx);
        assert_eq!(in_list(cx), entry(0), "the keyboard is on the first entry");
        let held = fail_on_cancel(cx);
        #[cfg(target_os = "linux")]
        let mut bus = crate::native_accessibility::atspi_state_tests::Bus::new(frame(cx));
        #[cfg(target_os = "linux")]
        bus.announced();
        drop(held);
        settle_reads(cx, &browser);
        let error = browser
            .read_with(cx, |this, _| this.error.clone())
            .expect("the pruned commit's read fails");
        assert_eq!(in_list(cx), entry(1), "focus moves to the entry");
        let failed = frame(cx);
        let content = rendered(cx, "reflog-browser-content");
        let line = rendered(cx, "reflog-error");
        assert!(
            line.top() >= content.bottom(),
            "the error {line:?} lies wholly past the content {content:?}"
        );
        assert!(
            !reaches(&failed, A11yRole::Label, &error),
            "the filter leaves out the error's line past the fold: {:#?}",
            reached(&failed)
        );
        assert!(
            reaches(&failed, A11yRole::Alert, &error),
            "the alert is in reach: {:#?}",
            reached(&failed)
        );
        assert_eq!(
            written::announced("reflog-error"),
            None,
            "the error's line is no live region"
        );
        let (first, _) = copy_feedback::tests::alerted(cx).expect("the failure is announced");
        #[cfg(target_os = "linux")]
        {
            bus.update(failed);
            assert_eq!(
                bus.announced(),
                std::slice::from_ref(&error),
                "announced once as it fails"
            );
        }

        // The error scrolled into view, out again, and in again.
        for (at, in_view) in [("in", true), ("out", false), ("in again", true)] {
            if in_view {
                content_to_end(cx, &browser);
            } else {
                content_to_top(cx, &browser);
            }
            let scrolled = frame(cx);
            assert_eq!(
                reaches(&scrolled, A11yRole::Label, &error),
                in_view,
                "the error's line is in reach only while scrolled {at}: {:#?}",
                reached(&scrolled)
            );
            #[cfg(target_os = "linux")]
            {
                bus.update(scrolled);
                assert_eq!(
                    bus.announced(),
                    Vec::<String>::new(),
                    "scrolled {at}, the error is not announced again"
                );
            }
        }

        // Up to the entry above, whose commit lands, and the same failure
        // again from its Cancel while the first one's node still stands.
        content_to_top(cx, &browser);
        cx.simulate_keystrokes("up");
        settle_reads(cx, &browser);
        assert_eq!(in_list(cx), entry(0));
        let held = fail_on_cancel(cx);
        let waiting = frame(cx);
        assert_eq!(
            copy_feedback::tests::alerted(cx).map(|(id, _)| id),
            Some(first.clone()),
            "the first failure's node still stands"
        );
        #[cfg(target_os = "linux")]
        {
            bus.update(waiting);
            bus.announced();
        }
        #[cfg(not(target_os = "linux"))]
        drop(waiting);
        drop(held);
        settle_reads(cx, &browser);
        assert_eq!(
            browser.read_with(cx, |this, _| this.error.clone()),
            Some(error.clone()),
            "the second read fails with the same text"
        );
        let again = frame(cx);
        assert!(
            reaches(&again, A11yRole::Alert, &error),
            "the second alert is in reach: {:#?}",
            reached(&again)
        );
        #[cfg(target_os = "linux")]
        {
            bus.update(again);
            assert_eq!(
                bus.announced(),
                std::slice::from_ref(&error),
                "the second failure is announced once"
            );
        }
        let (second, _) = copy_feedback::tests::alerted(cx).expect("the failure is announced");
        assert_ne!(second, first, "each failure is a fresh node");
    }

    /// Return in the recovery branch name reviews once per press: while a
    /// review has answered, review nothing more, and after the key-up a new
    /// press reviews again, with focus in the name throughout. A name free
    /// to take opens the review's confirmation in the Reflog's place, which
    /// the held key's repeats leave unconfirmed, the branch unwritten. The
    /// name had no Return of its own, so the dialog's default action, Done,
    /// took the press and closed the Reflog, the name typed in it lost.
    #[gpui::test]
    async fn return_in_the_recovery_name_reviews_once_per_press(cx: &mut TestAppContext) {
        use crate::branch_actions::tests::{REPEATS, enter};
        let fixture = tempfile::tempdir().unwrap();
        let repo = changed_repository(fixture.path(), 1);
        git(repo.path(), &["branch", "recovery/taken"]);
        let (app, browser, cx) = opened_browser(cx, &repo).await;
        ReflogBrowser::select_newest(&browser, cx);
        let name = browser.read_with(cx, |this, _| this.name.clone());
        cx.update(|window, cx| {
            name.update(cx, |input, cx| {
                input.set_value("recovery/taken", window, cx)
            });
            name.read(cx).focus_handle(cx).focus(window, cx);
        });
        draw(cx);
        let submitted =
            |cx: &mut VisualTestContext| browser.read_with(cx, |this, _| this.submitted);
        let held = |cx: &mut VisualTestContext, at: &str| {
            assert!(
                cx.debug_bounds("reflog-title").is_some(),
                "{at}: the Reflog stays open"
            );
            assert!(
                cx.update(|window, cx| name.read(cx).focus_handle(cx).is_focused(window)),
                "{at}: focus stays in the name"
            );
            let error = browser.read_with(cx, |this, _| this.error.clone());
            assert!(
                error.is_some_and(|error| error.contains("already exists")),
                "{at}: the review fails"
            );
        };
        for press in ["the first press", "a new press after the key-up"] {
            let after = submitted(cx) + 1;
            enter(cx, Some(false));
            settle_reads(cx, &browser);
            assert_eq!(submitted(cx), after, "{press}: one review");
            held(cx, press);
            for (repeat, events) in REPEATS {
                for down in events {
                    enter(cx, *down);
                }
                settle_reads(cx, &browser);
                let at = format!("{press}, {repeat}");
                assert_eq!(submitted(cx), after, "{at}: no other review");
                held(cx, &at);
            }
            enter(cx, None);
            draw(cx);
        }

        cx.update(|window, cx| {
            name.update(cx, |input, cx| input.set_value("recovery/free", window, cx));
        });
        draw(cx);
        let after = submitted(cx) + 1;
        enter(cx, Some(false));
        settle_reads(cx, &browser);
        assert_eq!(submitted(cx), after, "a free name: one review");
        let confirming = |cx: &mut VisualTestContext, at: &str| {
            assert!(
                cx.debug_bounds("reflog-title").is_none()
                    && cx.debug_bounds("operation-consequences").is_some(),
                "{at}: the review's confirmation stands in the Reflog's place"
            );
            assert!(
                app.read_with(cx, |app, _| app.operation_busy.is_none()),
                "{at}: no write runs"
            );
        };
        confirming(cx, "the review lands");
        for (repeat, events) in REPEATS {
            for down in events {
                enter(cx, *down);
            }
            draw(cx);
            confirming(cx, repeat);
        }
        enter(cx, None);
        draw(cx);
        cx.executor().run_until_parked();
        assert_eq!(
            git(repo.path(), &["branch", "--list", "recovery/free"]),
            "",
            "the held key writes no branch"
        );
    }

    /// Scrolls the Reflog's content to its start.
    fn content_to_top(cx: &mut VisualTestContext, browser: &Entity<ReflogBrowser>) {
        browser.update(cx, |this, _| {
            this.content.scroll().set_offset(point(px(0.), px(0.)));
        });
        cx.update(|window, _| window.refresh());
        draw(cx);
    }

    /// A narrow Reflog (461 × 490) shows every stop whole, its focus ring
    /// uncut by any container clip, and each entry's ring whole as arrows
    /// walk the entry list.
    #[gpui::test]
    async fn a_narrow_reflog_shows_every_stop_whole(cx: &mut TestAppContext) {
        use crate::focus_ring::sweep;
        let fixture = tempfile::tempdir().unwrap();
        let repo = changed_repository(fixture.path(), 3);
        let (app, cx) = window(cx, &repo);
        sweep::prepare(&app, cx);
        cx.simulate_resize(size(px(461.), px(490.)));
        let mut failures = Vec::new();
        for interface in sweep::SIZES {
            sweep::interface_size(cx, interface);
            for selected in [false, true] {
                let surface = if selected {
                    "the Reflog with an entry selected"
                } else {
                    "the Reflog"
                };
                let browser = std::rc::Rc::new(std::cell::RefCell::new(None));
                let opened = browser.clone();
                sweep::open_dialog(&app, cx, surface, move |app, window, cx| {
                    let browser = app.open_reflog_browser(window, cx);
                    *opened.borrow_mut() = browser.clone();
                    browser
                })
                .await;
                let browser = browser.borrow().clone().expect("the Reflog opens");
                if selected {
                    ReflogBrowser::select_newest(&browser, cx);
                    park_pointer(cx);
                    let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
                    cx.update(|window, cx| window.focus(&filter, cx));
                    draw(cx);
                }
                sweep::walk(&app, cx, surface, interface, &mut failures);
                // The walk reaches the one entry the list's stop stands on;
                // the arrows reach the others, from the filter's next stop.
                let filter = browser.read_with(cx, |this, cx| this.filter_focus(cx));
                cx.update(|window, cx| window.focus(&filter, cx));
                draw(cx);
                let at = format!("{surface} at {interface} pt");
                key_to_entry(cx, &browser, "tab", 0, &at, &mut failures);
                for index in 1..12 {
                    key_to_entry(cx, &browser, "down", index, &at, &mut failures);
                }
                key_to_entry(cx, &browser, "home", 0, &at, &mut failures);
                key_to_entry(cx, &browser, "end", 11, &at, &mut failures);
                sweep::close_dialogs(cx, surface, interface, &mut failures);
            }
        }
        sweep::assert_whole(failures);
    }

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
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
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
        let rings: Vec<_> = crate::focus_ring::painted_outlines_where(cx, |color| {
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
        let repo = crate::views::tests::fixture_repository(directory.join("repository"));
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
        Entity<GitTurtle>,
        Entity<ReflogBrowser>,
        &'a mut VisualTestContext,
    ) {
        let (app, cx) = window(cx, repo);
        cx.simulate_resize(size(px(1000.), px(680.)));
        draw(cx);
        let browser = cx.update(|window, cx| {
            let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
                Rc::new(crate::recovery::AppRecoveryHost(app.downgrade()));
            let browser = cx.new(|cx| ReflogBrowser::new(host, repo.clone(), window, cx));
            browser.update(cx, |this, cx| this.refresh(window, cx));
            show(browser.clone(), window, cx);
            browser
        });
        let read = browser.update(cx, |this, _| this.task.take());
        read.expect("the log is read").await;
        draw(cx);
        park_pointer(cx);
        (app, browser, cx)
    }

    fn park_pointer(cx: &mut VisualTestContext) {
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Modifiers::default());
        draw(cx);
    }

    fn rendered(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("rendered {selector}"))
    }

    /// Tab reaches every stop, Review recovery branch… among them, and each
    /// draws its whole ring, which no clip cuts. In the dialog's own
    /// scrolling body the content took the window's height less 240 px, more
    /// than the title and footer leave at 18 pt, and the dialog cut the
    /// rings of the selected entry's message, the recovery branch's name and
    /// Review recovery branch… at its foot.
    #[gpui::test]
    async fn selected_entry_stops_draw_whole_rings_at_18_pt(cx: &mut TestAppContext) {
        use crate::focus_ring::sweep;
        let (_fixture, app, cx, _) =
            crate::width_walk::open(crate::width_walk::Page::History, cx).await;
        sweep::prepare(&app, cx);
        cx.simulate_resize(size(px(1480.), px(800.)));
        sweep::interface_size(cx, 18);
        let browser = std::rc::Rc::new(std::cell::RefCell::new(None));
        let opened = browser.clone();
        sweep::open_dialog(&app, cx, "the Reflog", move |app, window, cx| {
            let browser = app.open_reflog_browser(window, cx);
            *opened.borrow_mut() = browser.clone();
            browser
        })
        .await;
        let browser = browser.borrow().clone().expect("the Reflog opens");
        ReflogBrowser::select_newest(&browser, cx);
        crate::views::tests::settle(&app, cx).await;
        let ring_room = cx.update(|_, cx| appearance::button_ring_room(cx));
        let mut findings = Vec::new();
        let mut reached = false;
        sweep::walk_each(
            &app,
            cx,
            "tab",
            "the Reflog at 18 pt in 1,480 × 800",
            18,
            &mut findings,
            &mut |cx, _, rings| {
                let Some(review) = cx.debug_bounds("review-reflog-recovery") else {
                    return;
                };
                let around = review.dilate(ring_room);
                reached |= rings.iter().any(|ring| {
                    (ring.bounds.left() - around.left()).abs() <= px(0.5)
                        && (ring.bounds.top() - around.top()).abs() <= px(0.5)
                        && (ring.bounds.right() - around.right()).abs() <= px(0.5)
                        && (ring.bounds.bottom() - around.bottom()).abs() <= px(0.5)
                });
            },
        );
        assert!(findings.is_empty(), "{}", findings.join("\n"));
        assert!(reached, "Tab draws Review recovery branch…'s ring");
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

    /// Applies `interface` as the interface text size, as Settings does.
    fn set_interface_text_size(cx: &mut VisualTestContext, app: &Entity<GitTurtle>, interface: u8) {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.interface_text_size = interface;
                let code = app.settings.code_text_size;
                appearance::apply_text_sizes(interface, code, window, cx);
                cx.notify();
            })
        });
        draw(cx);
        park_pointer(cx);
    }

    #[cfg(target_os = "linux")]
    #[gpui::test]
    async fn assistive_technology_reaches_only_the_entries_drawn(cx: &mut TestAppContext) {
        use crate::native_accessibility::{
            atspi_state_tests::reached, beyond_a_corner, clipping_node,
        };
        use accesskit_atspi_common::State;
        use gpui::accesskit::{Node, NodeId, Rect, Role as A11yRole, Tree, TreeId, TreeUpdate};

        let fixture = tempfile::tempdir().unwrap();
        let repo = changed_repository(fixture.path(), 1);
        let (_app, browser, cx) = opened_browser(cx, &repo).await;
        let count = browser.read_with(cx, |this, _| this.page.as_ref().unwrap().entries.len());
        assert_eq!(count, 12);
        let selectors: Vec<&'static str> = (0..count)
            .map(|index| &*Box::leak(format!("reflog-entry-{index}").into_boxed_str()))
            .collect();
        let scale = cx.update(|window, _| f64::from(window.scale_factor()));
        let physical = |bounds: Bounds<Pixels>| Rect {
            x0: f64::from(f32::from(bounds.left())) * scale,
            y0: f64::from(f32::from(bounds.top())) * scale,
            x1: f64::from(f32::from(bounds.right())) * scale,
            y1: f64::from(f32::from(bounds.bottom())) * scale,
        };

        // The height at which the list starts on the content's fold
        // follows the text's metrics, and how fast the gap closes with it
        // follows the layout: the fold moves with the window's foot and the
        // list with the dialog's centre, about half as far. So it is found by
        // bisection, from 640 × 400, where the list lies below the fold, to
        // the tallest height at which it still does, where it starts on the
        // fold to within a fraction of a device pixel.
        let gap = |cx: &mut VisualTestContext, height: f32| {
            cx.simulate_resize(size(px(640.), px(height)));
            draw(cx);
            f32::from(
                rendered(cx, "reflog-list").top() - rendered(cx, "reflog-browser-content").bottom(),
            )
        };
        let mut below = 400.;
        let start = gap(cx, below);
        assert!(
            start > 0.,
            "at 640 × 400 the list lies {start} px below the content's fold"
        );
        // A height at which the list reaches over the fold.
        let mut over = below + 2. * start + 8.;
        for tries in 0.. {
            if gap(cx, over) < 0. {
                break;
            }
            assert!(
                tries < 8,
                "at 640 × {over} the list still lies below the content's fold"
            );
            (below, over) = (over, over + 2. * (over - below));
        }
        while over - below > 1. / 64. {
            let middle = (below + over) / 2.;
            if gap(cx, middle) >= 0. {
                below = middle;
            } else {
                over = middle;
            }
        }
        let on_fold = below;
        let rest = gap(cx, on_fold);
        assert!(
            rest < 0.25 / scale as f32,
            "at 640 × {on_fold} the list starts {rest} px below the content's fold, not on it"
        );

        for height in [680., 490., 400., on_fold] {
            crate::native_accessibility::forget_clipping_nodes();
            cx.simulate_resize(size(px(640.), px(height)));
            draw(cx);
            park_pointer(cx);
            let window = Bounds::new(
                point(px(0.), px(0.)),
                cx.update(|window, _| window.viewport_size()),
            );
            let list = rendered(cx, "reflog-list");
            let content = rendered(cx, "reflog-browser-content");
            let filter = cx.read(|cx| browser.read(cx).query.read(cx).input_bounds());
            let entries: Vec<Rect> = selectors
                .iter()
                .map(|selector| physical(rendered(cx, selector)))
                .collect();
            // Where the window draws entries: inside the list, the content
            // and the window, measured from layout alone.
            let drawn_area = physical(list.intersect(&content).intersect(&window));
            let drawn: Vec<bool> = entries
                .iter()
                .map(|entry| !entry.intersect(drawn_area).is_empty())
                .collect();
            // AccessKit's rule: a drawn entry, or the first one past an edge.
            let offered: Vec<bool> = (0..count)
                .map(|index| {
                    drawn[index]
                        || (index > 0 && drawn[index - 1])
                        || drawn.get(index + 1).copied().unwrap_or(false)
                })
                .collect();
            assert!(
                offered.contains(&false),
                "at 640 × {height} some entry is out of reach: {drawn:?}"
            );
            if height < 680. {
                assert!(
                    (0..count).any(|index| !offered[index]
                        && !entries[index].intersect(physical(list)).is_empty()
                        && entries[index].intersect(physical(content)).is_empty()),
                    "at 640 × {height} the dialog's edge cuts the list: {list:?} in {content:?}"
                );
            }
            let hidden = physical(list).intersect(physical(content)).is_empty();
            let filter_drawn = !physical(filter).intersect(physical(content)).is_empty();
            if height == on_fold {
                assert!(
                    hidden && filter_drawn,
                    "at 640 × {height} the content draws the filter {filter:?} and none of \
                     the list {list:?} on its fold {content:?}"
                );
            }
            // With `filter_node`, the content holds the filter before the
            // list.
            let tree = |focus: Option<usize>, filter_node: bool| {
                let mut nodes = Vec::new();
                let mut children: Vec<NodeId> = entries
                    .iter()
                    .enumerate()
                    .map(|(index, bounds)| {
                        let id = NodeId(100 + index as u64);
                        let mut node = Node::new(A11yRole::Button);
                        node.set_label(format!("entry {index}"));
                        node.set_bounds(*bounds);
                        nodes.push((id, node));
                        id
                    })
                    .collect();
                for (id, element) in [(2, "reflog-list"), (1, "reflog-browser-content")] {
                    if let Some(mut node) = clipping_node(element) {
                        if id == 1 && filter_node {
                            let mut input = Node::new(A11yRole::TextInput);
                            input.set_label("Filter loaded reflog entries");
                            input.set_bounds(physical(filter));
                            nodes.push((NodeId(3), input));
                            children.insert(0, NodeId(3));
                        }
                        node.set_children(children);
                        nodes.push((NodeId(id), node));
                        children = vec![NodeId(id)];
                    }
                }
                let mut root = Node::new(A11yRole::Window);
                root.set_bounds(physical(window));
                root.set_children(children);
                nodes.push((NodeId(0), root));
                TreeUpdate {
                    nodes,
                    tree: Some(Tree::new(NodeId(0))),
                    tree_id: TreeId::ROOT,
                    focus: focus.map_or(NodeId(0), |index| NodeId(100 + index as u64)),
                }
            };

            let inside = |inner: accesskit_atspi_common::Rect,
                          outer: accesskit_atspi_common::Rect| {
                inner.x >= outer.x
                    && inner.y >= outer.y
                    && inner.x + inner.width <= outer.x + outer.width
                    && inner.y + inner.height <= outer.y + outer.height
            };
            for filter_node in [false, true] {
                let at = format!(
                    "at 640 × {height} {} the filter",
                    if filter_node { "with" } else { "without" }
                );
                let found = reached(tree(None, filter_node));
                for index in 0..count {
                    let name = format!("entry {index}");
                    let entry = found.iter().find(|node| node.name == name);
                    assert_eq!(
                        entry.is_some(),
                        offered[index],
                        "{at}, {name} at {:?} is reached: {}, drawn in {drawn_area:?}: {}",
                        entries[index],
                        entry.is_some(),
                        drawn[index]
                    );
                    // An entry the list draws shows; the one past an edge is
                    // visible but off screen.
                    if let Some(entry) = entry {
                        assert_eq!(
                            (
                                entry.state.contains(State::Visible),
                                entry.state.contains(State::Showing)
                            ),
                            (true, drawn[index]),
                            "{name}: {entry:?}"
                        );
                    }
                }
                let panels: Vec<_> = found
                    .iter()
                    .filter(|node| node.role == accesskit_atspi_common::Role::Panel)
                    .collect();
                // AccessKit keeps the list where the content draws some of
                // it, or as the child past the fold, beside the filter the
                // content draws before it.
                let kept = !hidden || (filter_node && filter_drawn);
                match (&panels[..], kept) {
                    ([content_node, list_node], true) if !hidden => assert!(
                        inside(list_node.extents, content_node.extents)
                            && inside(content_node.extents, found[0].extents),
                        "{at} the list {:?} lies in the content {:?} in the window {:?}",
                        list_node.extents,
                        content_node.extents,
                        found[0].extents
                    ),
                    ([content_node, list_node], true) => {
                        assert!(
                            !inside(list_node.extents, content_node.extents)
                                && list_node.state.contains(State::Visible)
                                && !list_node.state.contains(State::Showing),
                            "{at} the list is kept past the content's fold, visible but not \
                             showing: {list_node:?} in {content_node:?}"
                        );
                        assert!(
                            !found.iter().any(|node| node.name.starts_with("entry ")),
                            "{at} the kept list holds no entry: {found:?}"
                        );
                    }
                    ([content_node], false) => {
                        assert!(inside(content_node.extents, found[0].extents));
                    }
                    _ => panic!(
                        "{at} the content and, kept: {kept}, the list are scroll views: {found:?}"
                    ),
                }

                // Focus keeps an entry reachable wherever it lies in a list
                // AccessKit keeps, showing only where the list draws it.
                let last = count - 1;
                let found = reached(tree(Some(last), filter_node));
                let focused = found
                    .iter()
                    .find(|node| node.name == format!("entry {last}"));
                match focused {
                    Some(focused) => assert!(
                        kept && focused.state.contains(State::Visible | State::Focused)
                            && focused.state.contains(State::Showing) == drawn[last],
                        "{at}: {focused:?}"
                    ),
                    None => assert!(!kept, "{at} the focused entry {last} is reached"),
                }
            }

            // The list reports the part of itself the dialog shows, and where
            // it shows none of it, a pixel beyond a corner, past the content's
            // fold: outside itself and the content, which leaves every entry
            // outside it, those it runs on with past its foot included.
            if hidden {
                let reported = clipping_node("reflog-list")
                    .and_then(|node| node.bounds())
                    .expect("the list clips its entries");
                let (layout, content) = (physical(list), physical(content));
                assert!(
                    beyond_a_corner(reported, layout, scale)
                        && reported.intersect(content).is_empty(),
                    "at 640 × {height} the list {layout:?} the content draws none of, below \
                     {content:?}, reports {reported:?}, not a pixel beyond a corner, outside \
                     the content"
                );
                assert!(
                    entries.iter().any(|entry| entry.y0 >= layout.y1),
                    "at 640 × {height} the list runs on past its foot: {entries:?}"
                );
                assert!(
                    entries
                        .iter()
                        .all(|entry| entry.intersect(reported).is_empty()),
                    "at 640 × {height} every entry lies outside the list's {reported:?}"
                );
            }
        }
    }

    /// While the Reflog is open, an assistive technology reaches the dialog
    /// and nothing of the page it covers. AT-SPI reached History's commit
    /// list and its rows beside the dialog, so a screen reader could browse
    /// and activate commits the dialog covers. Escape still closes the Reflog
    /// and returns focus to the History list that opened it, and History is
    /// in reach again.
    ///
    /// The test platform builds no accessibility tree, so the test builds the
    /// part GPUI would: the page's and the scrolling regions' nodes as their
    /// wrappers wrote them, each in the wrapper it was drawn in, the dialog's
    /// own node as its focus trap writes it, beside the page, and the rows
    /// at their bounds in their lists. It walks the tree through AccessKit's
    /// own filter, and on Linux through the AT-SPI adapter too.
    #[gpui::test]
    async fn an_open_reflog_leaves_the_page_it_covers_out_of_reach(cx: &mut TestAppContext) {
        use crate::native_accessibility::{reachable, written};
        use crate::views::tests::{bounds_of, history_script, history_window_from, settle};
        use gpui::accesskit::{Node, Rect, Role as A11yRole, TreeUpdate};

        let (_fixture, app, cx) = history_window_from(cx, &history_script(40, 3)).await;
        // A dialog otherwise slides in on a wall-clock animation.
        cx.update(|_, cx| cx.set_reduce_motion(true));
        cx.simulate_resize(size(px(1000.), px(680.)));
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
        settle(&app, cx).await;
        let opener = app.read_with(cx, |app, _| app.focus.clone());
        cx.update(|window, cx| window.focus(&opener, cx));
        draw(cx);

        let physical = |cx: &mut VisualTestContext, bounds: Bounds<Pixels>| {
            let scale = cx.update(|window, _| f64::from(window.scale_factor()));
            Rect {
                x0: f64::from(f32::from(bounds.left())) * scale,
                y0: f64::from(f32::from(bounds.top())) * scale,
                x1: f64::from(f32::from(bounds.right())) * scale,
                y1: f64::from(f32::from(bounds.bottom())) * scale,
            }
        };
        // The window's tree as the next frame builds it.
        let tree = |cx: &mut VisualTestContext| -> TreeUpdate {
            written::forget();
            draw(cx);
            let mut tree = written::Assembly::default()
                .written("gitturtle-page", None)
                .written("history-pane", None)
                .written("files-pane", None);
            for index in 0..40 {
                if let Some(bounds) = bounds_of(cx, format!("history-row-{index}")) {
                    let mut row = Node::new(A11yRole::ListBoxOption);
                    row.set_label(format!("History commit {index}"));
                    row.set_bounds(physical(cx, bounds));
                    tree = tree.node(&format!("history-row-{index}"), row, Some("history-pane"));
                }
            }
            if cx.update(|window, cx| window.has_active_dialog(cx)) {
                let mut dialog = Node::new(A11yRole::Dialog);
                dialog.set_label("Reflog");
                dialog.set_modal();
                tree = tree
                    .node("dialog", dialog, None)
                    .written("reflog-browser-content", Some("dialog"))
                    .written("reflog-list", Some("dialog"));
                for index in 0..100 {
                    if let Some(bounds) = bounds_of(cx, format!("reflog-entry-{index}")) {
                        let mut entry = Node::new(A11yRole::Button);
                        entry.set_label(format!("Reflog entry {index}"));
                        entry.set_bounds(physical(cx, bounds));
                        tree =
                            tree.node(&format!("reflog-entry-{index}"), entry, Some("reflog-list"));
                    }
                }
            }
            let window = Bounds::new(
                point(px(0.), px(0.)),
                cx.update(|window, _| window.viewport_size()),
            );
            tree.tree(physical(cx, window), None)
        };
        // The names an assistive technology reaches in `update`, the dialog's
        // with its role.
        let names = |update: TreeUpdate| -> Vec<String> {
            #[cfg(target_os = "linux")]
            let atspi: Vec<String> =
                crate::native_accessibility::atspi_state_tests::reached(update.clone())
                    .into_iter()
                    .map(|node| match node.role {
                        accesskit_atspi_common::Role::Dialog => format!("{} dialog", node.name),
                        _ => node.name,
                    })
                    .collect();
            let names: Vec<String> = reachable(update)
                .into_iter()
                .filter_map(|node| match node.role {
                    A11yRole::Dialog => node.label.map(|label| format!("{label} dialog")),
                    _ => node.label,
                })
                .collect();
            #[cfg(target_os = "linux")]
            assert_eq!(
                atspi
                    .iter()
                    .filter(|name| !name.is_empty())
                    .collect::<Vec<_>>(),
                names
                    .iter()
                    .filter(|name| !name.is_empty())
                    .collect::<Vec<_>>(),
                "AT-SPI reaches what AccessKit's filter keeps"
            );
            names
        };
        let history = |names: &[String]| {
            names
                .iter()
                .filter(|name| name.starts_with("History commit"))
                .count()
        };

        let reached = names(tree(cx));
        assert!(history(&reached) > 2, "History is in reach: {reached:?}");

        let browser = cx.update(|window, cx| {
            let repo = app.read(cx).repository.clone().expect("a repository");
            let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
                Rc::new(crate::recovery::AppRecoveryHost(app.downgrade()));
            let browser = cx.new(|cx| ReflogBrowser::new(host, repo, window, cx));
            browser.update(cx, |this, cx| this.refresh(window, cx));
            show(browser.clone(), window, cx);
            browser
        });
        let read = browser.update(cx, |this, _| this.task.take());
        read.expect("the log is read").await;
        let reached = names(tree(cx));
        assert_eq!(
            history(&reached),
            0,
            "nothing of the page is in reach while the Reflog is open: {reached:?}"
        );
        assert!(
            reached.iter().any(|name| name == "Reflog dialog")
                && reached.iter().any(|name| name.starts_with("Reflog entry")),
            "the Reflog and its entries are in reach: {reached:?}"
        );
        // The page holds History's list, the dialog does not lie in it, and
        // it is hidden only while the dialog is open.
        let page = written::get("gitturtle-page").expect("the page writes a node");
        assert!(page.parent.is_none() && page.node.is_hidden(), "{page:?}");
        assert!(
            written::lies_in("history-pane", "gitturtle-page"),
            "History's list lies in the page"
        );
        assert!(
            written::get("reflog-browser-content").is_some()
                && !written::lies_in("reflog-browser-content", "gitturtle-page"),
            "the Reflog is drawn beside the page"
        );

        cx.simulate_keystrokes("escape");
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(400));
        draw(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            cx.update(|window, _| opener.is_focused(window)),
            "Escape returns focus to the opener"
        );
        let reached = names(tree(cx));
        assert!(
            history(&reached) > 2,
            "History is in reach again: {reached:?}"
        );
        let page = written::get("gitturtle-page").expect("the page writes a node");
        assert!(!page.node.is_hidden(), "{page:?}");
    }
}
