use super::*;

#[cfg(test)]
mod paused_refusals_and_reset;
#[cfg(test)]
mod stash_browser_layout;
#[cfg(test)]
mod stash_refresh_and_drop;
#[cfg(test)]
mod stash_restore_review;

/// Stashes opened over `messages` saved in order, the last at the top of
/// the list, with the window's keys bound.
pub(super) fn stashes_saved_app<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    fixture: &std::path::Path,
    messages: &[&str],
) -> (
    GitRepository,
    Entity<GitTurtle>,
    Entity<StashBrowser>,
    &'a mut VisualTestContext,
) {
    use crate::tags::tests::{draw, tagged_repository, window};
    let repo = tagged_repository(fixture);
    for message in messages {
        save_stash(&repo, message);
    }
    let (app, cx) = window(cx, &repo);
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stashes(window, cx)));
    landed(&app, cx, "saved-stash-row-0");
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);
    let browser = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("the Stashes dialog opens");
    (repo, app, browser, cx)
}

/// Stashes opened over `messages` saved in order, the last at the top of
/// the list, with the window's keys bound.
pub(super) fn stashes_saved<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    fixture: &std::path::Path,
    messages: &[&str],
) -> (
    GitRepository,
    Entity<StashBrowser>,
    &'a mut VisualTestContext,
) {
    let (repo, _app, browser, cx) = stashes_saved_app(cx, fixture, messages);
    (repo, browser, cx)
}

/// Saves a stash named `message`, from outside the app, as a terminal does.
pub(super) fn save_stash(repo: &GitRepository, message: &str) {
    std::fs::write(repo.path().join("notes.txt"), message).unwrap();
    crate::tags::tests::git(
        repo.path(),
        &["stash", "push", "--include-untracked", "-m", message],
    );
}

/// Lets every read the open Stashes has started land and draws it, then
/// fails at the caller's line unless `selector` is drawn: the saved
/// stashes and a chosen stash's inspection on its metadata executor,
/// and a chosen file's comparison on its preview worker, threads that
/// `run_until_parked` cannot wait for. Each wait holds the test clock
/// until its thread has answered every read asked of it, and the
/// replies land as the test draws. These tests polled instead, drawing,
/// advancing the clock and sleeping 5 ms until `selector` appeared, for
/// up to 22 s of wall-clock time, and a selector already drawn, as a
/// comparison's frame is before its file's read lands, ended the wait
/// with the read still running.
#[track_caller]
pub(super) fn landed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, selector: &'static str) {
    let browser = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("Stashes is open");
    let reading = |cx: &mut VisualTestContext| {
        browser.read_with(cx, |browser, _| {
            browser.reading().is_some() || browser.preview_task.is_some()
        })
    };
    crate::tags::tests::draw(cx);
    // A read that lands starts no other, so this ends within a round
    // for each kind of read.
    for _ in 0..3 {
        if !reading(cx) {
            break;
        }
        browser.read_with(cx, |browser, _| {
            browser.metadata.drain();
            browser.preview_worker.wait_idle();
        });
        crate::tags::tests::draw(cx);
    }
    assert!(!reading(cx), "Stashes' reads landed");
    assert!(
        cx.debug_bounds(selector).is_some(),
        "{selector} is drawn once Stashes' reads have landed"
    );
}

/// Lets every quiet read the window has asked for land: each runs on
/// the window's reader, a thread `run_until_parked` cannot wait for.
pub(super) fn quiet_reads_land(app: &Entity<GitTurtle>, cx: &mut gpui::VisualTestContext) {
    for _ in 0..8 {
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            return;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    panic!("a quiet read asked for never ran");
}

/// Reads the working state, as Refresh does, and lets it land: a merge
/// paused outside the app is the window's pause from then on.
pub(super) async fn read_pause(app: &Entity<GitTurtle>, cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(app, cx).await;
    quiet_reads_land(app, cx);
    assert!(
        app.read_with(cx, |app, _| app.integration_state.is_some()),
        "the merge paused"
    );
}

/// Draws a frame without running the window's tasks, so a reply
/// waiting on the reader stays unread.
pub(super) fn frame(cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
}

/// The fixture of Stashes' Review restore… regressions: a repository
/// with two stashes on `main`, "Index only" and the newest, "Layout
/// experiment", and a branch `side` whose merge pauses cleanly, as the
/// native review's `dlg` fixture has. Returns its fixture Git.
pub(super) fn two_stashes(repository: &std::path::Path) -> impl Fn(&[&str]) + '_ {
    let git = move |arguments: &[&str]| {
        let identity = [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ];
        crate::views::tests::fixture_git(repository, &[&identity[..], arguments].concat())
    };
    git(&["reset", "-q", "--hard"]);
    git(&["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "-q", "-m", "side"]);
    git(&["checkout", "-q", "main"]);
    for (name, text) in [("Index only", "first\n"), ("Layout experiment", "second\n")] {
        std::fs::write(repository.join("notes.txt"), text).unwrap();
        git(&["stash", "push", "-q", "-m", name]);
    }
    git
}

/// Lets a recovery action's preparation, which runs on the window's
/// operation executor, answer and draws its outcome.
pub(super) fn recovery_lands(app: &Entity<GitTurtle>, cx: &mut gpui::VisualTestContext) {
    app.read_with(cx, |app, _| app.operations.drain());
    cx.executor().run_until_parked();
    crate::views::tests::draw(cx);
}

/// Moves focus with Tab onto the open Stashes' control `id`, which the
/// stacked detail scrolls into view with its ring.
pub(super) fn tab_to(
    browser: &Entity<StashBrowser>,
    id: &'static str,
    cx: &mut gpui::VisualTestContext,
) {
    for _ in 0..40 {
        cx.simulate_keystrokes("tab");
        crate::views::tests::draw(cx);
        let focused = cx.update(|window, cx| browser.read(cx).detail.focused(window));
        if focused == Some(id.into()) {
            return;
        }
    }
    panic!("Tab never reached {id}");
}

/// A whole press of Space on the focused control: GPUI's keyboard click
/// waits for the key up.
pub(super) fn space(cx: &mut gpui::VisualTestContext) {
    let keystroke = gpui::Keystroke::parse("space").expect("a keystroke");
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
}

/// Moves focus with Tab onto the open Stashes' Review restore…, which
/// the stacked detail scrolls into view, and presses it with Space, as
/// the keyboard does: Enter would confirm the dialog, closing it.
pub(super) fn press_review_restore(
    browser: &Entity<StashBrowser>,
    cx: &mut gpui::VisualTestContext,
) {
    tab_to(browser, "restore-saved-stash", cx);
    space(cx);
}

/// Every node an assistive technology reaches in the window's tree as
/// the next frame writes it, through AccessKit's filter, under the
/// dialog's own node: Stashes' footer note in the detail that clips it,
/// and the window's alert and announcement beside the dialog layer.
pub(super) fn reached(
    cx: &mut gpui::VisualTestContext,
) -> Vec<crate::native_accessibility::Reachable> {
    use crate::native_accessibility::{reachable, written};
    written::forget();
    crate::views::tests::draw(cx);
    let (size, scale) =
        cx.update(|window, _| (window.viewport_size(), f64::from(window.scale_factor())));
    let edge = |value: Pixels| f64::from(f32::from(value)) * scale;
    let mut dialog = gpui::accesskit::Node::new(Role::Dialog);
    dialog.set_modal();
    let window = gpui::accesskit::Rect {
        x0: 0.,
        y0: 0.,
        x1: edge(size.width),
        y1: edge(size.height),
    };
    let tree = written::Assembly::default()
        .node("dialog", dialog, None)
        .everything(Some("dialog"))
        .tree(window, None);
    reachable(tree)
}

/// How many live regions in `found` say `text`, announced as `live`,
/// outside every node that clips its children, as the window's alert
/// and announcement are, wherever Stashes' detail has scrolled.
pub(super) fn said_from_the_window(
    found: &[crate::native_accessibility::Reachable],
    text: &str,
    live: gpui::accesskit::Live,
) -> usize {
    found
        .iter()
        .filter(|node| {
            node.name.as_deref() == Some(text) && node.live == live && node.clip.is_none()
        })
        .count()
}

/// What the window's AT-SPI adapter announces as it is fed the
/// window's frames, as GPUI's Linux backend feeds it; no adapter runs
/// elsewhere.
pub(super) struct Heard {
    #[cfg(target_os = "linux")]
    bus: crate::native_accessibility::atspi_state_tests::Bus,
}

impl Heard {
    /// The adapter as it starts on the window's next frame.
    fn start(cx: &mut gpui::VisualTestContext) -> Self {
        #[cfg(target_os = "linux")]
        {
            use crate::native_accessibility::atspi_state_tests::{Bus, next_frame};
            Self {
                bus: Bus::new(next_frame(cx)),
            }
        }
        #[cfg(not(target_os = "linux"))]
        {
            crate::views::tests::draw(cx);
            Self {}
        }
    }

    /// Feeds the adapter the window's next frame and returns what it
    /// announced since the last on Linux, `None` elsewhere.
    fn next(&mut self, cx: &mut gpui::VisualTestContext) -> Option<Vec<String>> {
        #[cfg(target_os = "linux")]
        {
            use crate::native_accessibility::atspi_state_tests::next_frame;
            self.bus.update(next_frame(cx));
            Some(self.bus.announced())
        }
        #[cfg(not(target_os = "linux"))]
        {
            crate::views::tests::draw(cx);
            None
        }
    }

    /// The list items the adapter reported renamed in the frames fed
    /// since the last call, by the name each reads now, which Orca speaks
    /// for the item it presents, on Linux; `None` elsewhere.
    fn renamed_items(&mut self) -> Option<Vec<String>> {
        #[cfg(target_os = "linux")]
        {
            use accesskit_atspi_common::Role;
            Some(
                self.bus
                    .renamed()
                    .into_iter()
                    .filter(|(role, _)| *role == Role::ListItem)
                    .map(|(_, name)| name)
                    .collect(),
            )
        }
        #[cfg(not(target_os = "linux"))]
        {
            None
        }
    }
}

/// The keyboard ring the last frame painted around `control`: the
/// tightest outline in the accent, at any opacity, that encloses it.
pub(super) fn ring_around(
    cx: &mut gpui::VisualTestContext,
    control: Bounds<Pixels>,
) -> Option<crate::focus_ring::PaintedOutline> {
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    crate::focus_ring::painted_outlines_where(cx, move |color| {
        color.a > 0.
            && Hsla {
                a: accent.a,
                ..color
            } == accent
    })
    .into_iter()
    .filter(|ring| {
        ring.bounds.left() <= control.left()
            && ring.bounds.top() <= control.top()
            && ring.bounds.right() >= control.right()
            && ring.bounds.bottom() >= control.bottom()
    })
    .min_by(|a, b| {
        let area = |ring: &crate::focus_ring::PaintedOutline| {
            f32::from(ring.bounds.size.width) * f32::from(ring.bounds.size.height)
        };
        area(a).total_cmp(&area(b))
    })
}
