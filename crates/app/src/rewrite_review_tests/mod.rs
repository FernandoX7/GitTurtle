use super::*;

#[cfg(test)]
mod lfs_downloads;
#[cfg(test)]
mod preview_reads_and_errors;
#[cfg(test)]
mod rebase_and_publication;

/// The rewritten series' review, opened with the app's series keys on a
/// disposable repository of three commits whose last two a rebase's
/// start captured, as it captures them, before `rewrite` (Git argument
/// lists, run in order) rewrote them, its series read.
pub(super) async fn rewritten_review<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    rewrite: &[&[&str]],
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<SeriesBrowser>,
    &'a mut gpui::VisualTestContext,
) {
    use crate::focus_ring::sweep::Opened as _;
    use crate::tags::tests::{draw, git};
    use gitturtle_core::{InteractiveRebaseCommand, WriteCommand};
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 2))
            .await;
    // The review opens at rest, so its geometry is read where it stays.
    cx.update(|_, cx| {
        crate::interactive_rebase::init(cx);
        cx.set_reduce_motion(true);
    });
    let repo = app.read_with(cx, |app, _| app.repository.clone().expect("a repository"));
    git(repo.path(), &["reset", "--quiet", "--hard", "main"]);
    let plan = repo.interactive_rebase_plan("main~2").unwrap();
    let steps = plan.steps();
    let command = WriteCommand::InteractiveRebase(Arc::new(InteractiveRebaseCommand::Start {
        plan,
        steps,
        acknowledge_published: false,
    }));
    let mut saved = app
        .update(cx, |app, _| app.prepare_rewrite_capture(&command))
        .expect("a rebase start captures its series");
    app.read_with(cx, |app, _| app.preferences_writer.drain());
    assert!(
        matches!(saved.try_recv(), Ok(Some(Ok(())))),
        "the series is captured"
    );
    for args in rewrite {
        git(repo.path(), args);
    }
    let review =
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_series_review(window, cx)));
    review.clone().finish(cx);
    let review = review.expect("the review opens");
    draw(cx);
    (fixture, app, review, cx)
}

/// A key-down of Enter, not marked held, with no key-up after it: a
/// fresh press, or under X11 each repeat of a held one; with `down`
/// false, its key-up.
pub(super) fn enter(cx: &mut gpui::VisualTestContext, down: bool) {
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    if down {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke,
            is_held: false,
            prefer_character_input: false,
        });
    } else {
        cx.simulate_event(gpui::KeyUpEvent { keystroke });
    }
    crate::tags::tests::draw(cx);
}

/// A `git fast-import` stream on `main`: a base commit and three after
/// it, each adding a file of its own, so a rebase that drops the second
/// replays the third without a conflict. The third adds `large.txt`,
/// `large` bytes of numbered lines, where `large` is not zero.
pub(super) fn series_script(large: usize) -> String {
    let mut input = String::new();
    for commit in 0..4 {
        let (path, content) = if commit == 3 && large > 0 {
            let mut content = String::new();
            let mut line = 0;
            while content.len() < large {
                content.push_str(&format!("line {line}\n"));
                line += 1;
            }
            ("large.txt".to_owned(), content)
        } else {
            (format!("file-{commit}.txt"), format!("file {commit}\n"))
        };
        let message = format!("series commit {commit}");
        input.push_str(&format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\nM 100644 inline {path}\ndata {}\n{content}\n",
            1_700_000_000 + commit,
            message.len(),
            content.len(),
        ));
    }
    input + "done\n"
}

/// The app on [`series_script`]'s repository, checked out, with dialogs
/// opening at rest.
pub(super) async fn series_window(
    cx: &mut gpui_kit::TestAppContext,
    large: usize,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut gpui::VisualTestContext,
) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, series_script(large)).await;
    cx.update(|_, cx| {
        crate::interactive_rebase::init(cx);
        cx.set_reduce_motion(true);
    });
    let repo = app.read_with(cx, |app, _| app.repository.clone().expect("a repository"));
    crate::tags::tests::git(repo.path(), &["reset", "--quiet", "--hard", "main"]);
    crate::views::tests::settle(&app, cx).await;
    (fixture, app, cx)
}

/// `text` pt in a `width` × `height` window.
pub(super) fn size_to(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    text: u8,
    width: f32,
    height: f32,
) {
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings.interface_text_size = text;
            appearance::apply_text_sizes(text, app.settings.code_text_size, window, cx);
            cx.notify();
        })
    });
    crate::tags::tests::draw(cx);
}

/// Runs a rebase through Edit local commits as a person does: the form
/// opened on `base`, Load commits pressed, the second commit dropped
/// with Down and D, Review rebase… pressed and the alert's Start rebase
/// pressed; returns once the rebase and the series' capture before it
/// have landed.
pub(super) async fn rebase_dropping_the_second(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    base: &str,
) {
    use crate::tags::tests::draw;
    let head = |cx: &mut gpui::VisualTestContext| {
        let repo = app.read_with(cx, |app, _| app.repository.clone().expect("a repository"));
        let output = std::process::Command::new("git")
            .args(["rev-parse", "main"])
            .current_dir(repo.path())
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let before = head(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_interactive_rebase(Some(base.into()), window, cx)
        })
    });
    draw(cx);
    let load = cx
        .debug_bounds("load-rebase-commits")
        .expect("Load commits");
    cx.simulate_click(load.center(), Modifiers::none());
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(app, cx).await;
    cx.simulate_keystrokes("down d");
    draw(cx);
    let review = cx
        .debug_bounds("review-interactive-rebase")
        .expect("Review rebase…");
    cx.simulate_click(review.center(), Modifiers::none());
    draw(cx);
    let start = cx
        .debug_bounds("dialog-ok: Start rebase")
        .expect("the alert's Start rebase");
    cx.simulate_click(start.center(), Modifiers::none());
    // The operation waits for the capture, saved on the preferences
    // thread, before Git starts.
    for _ in 0..4 {
        app.read_with(cx, |app, _| {
            app.preferences_writer.drain();
            app.operations.drain();
        });
        crate::views::tests::settle(app, cx).await;
    }
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()),
        "the rebase has ended"
    );
    assert_ne!(head(cx), before, "the rebase rewrote main");
}

/// The review the palette's Review rewritten branch series… opens, its
/// read landed.
pub(super) fn review_from_palette(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
) -> Entity<SeriesBrowser> {
    use crate::tags::tests::draw;
    let _ = take_opened();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_command_palette(window, cx)));
    draw(cx);
    cx.simulate_input("Review rewritten branch series");
    draw(cx);
    // Its Return goes down and comes up, as a person's does: the
    // review it opens takes no Return until that key-up.
    enter(cx, true);
    enter(cx, false);
    let review = take_opened().expect("the palette opens the review");
    lands(&review, cx);
    review
}

/// Lands the review's read.
pub(super) fn lands(review: &Entity<SeriesBrowser>, cx: &mut gpui::VisualTestContext) {
    use crate::focus_ring::sweep::Opened as _;
    Some(review.clone()).finish(cx);
    crate::tags::tests::draw(cx);
}

/// Whether `inner` lies whole inside `outer`, to a quarter pixel.
pub(super) fn lies_in(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let slack = px(0.25);
    inner.left() >= outer.left() - slack
        && inner.top() >= outer.top() - slack
        && inner.right() <= outer.right() + slack
        && inner.bottom() <= outer.bottom() + slack
}

/// What the review says with no series to show: its line, its title
/// where it has one, and whether Edit local commits… stands beside it.
pub(super) struct Says<'a> {
    pub(super) line: &'a str,
    pub(super) title: Option<&'a str>,
    pub(super) edit: bool,
}

impl Says<'_> {
    /// The whole state, as its accessible description reads it.
    fn description(&self) -> String {
        self.title.map_or_else(
            || self.line.to_owned(),
            |title| format!("{title}. {}", self.line),
        )
    }
}

/// No rebase captured a series.
pub(super) const UNCAPTURED: Says<'static> = Says {
    line: recovery_drafts::NO_CAPTURE,
    title: None,
    edit: true,
};

/// The review, with no series to show, says why in the list's place,
/// as `says` gives it: drawn as a designed empty state whole in the
/// list and in view once Tab moves onto the list, a failure's title
/// above its line, and read whole as the list's accessible description
/// and each disabled action's; Edit local commits… stands below the
/// line where no rebase captured a series, and Refresh series is
/// offered, Tab moving onto each in turn from the list. Returns with
/// Refresh series focused.
pub(super) fn says_why(
    review: &Entity<SeriesBrowser>,
    cx: &mut gpui::VisualTestContext,
    says: &Says,
    at: &str,
) {
    let reason = says.line;
    let described = says.description();
    let described = described.as_str();
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    assert!(
        review.read_with(cx, |review, _| review
            .review
            .as_ref()
            .is_none_or(|review| review.rows.is_empty())),
        "{at}: no series to show"
    );
    // From the dialog's shell as it opens, Tab moves onto the list.
    if !cx.update(|window, cx| review.read(cx).focus.is_focused(window)) {
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    assert!(
        cx.update(|window, cx| review.read(cx).focus.is_focused(window)),
        "{at}: Tab moves onto the list"
    );
    assert_eq!(
        crate::empty_state::shown("series-empty").as_deref(),
        Some(reason),
        "{at}: the list's place says why"
    );
    let line = cx
        .debug_bounds("series-empty-line")
        .unwrap_or_else(|| panic!("{at}: the reason is drawn"));
    let list = cx
        .debug_bounds("series-focus-list")
        .unwrap_or_else(|| panic!("{at}: the list is drawn"));
    let body = cx
        .debug_bounds("rewrite-review-body")
        .unwrap_or_else(|| panic!("{at}: the body is drawn"));
    assert!(line.size.height > px(0.), "{at}: the reason has a line");
    assert!(
        lies_in(line, list),
        "{at}: the reason at {line:?} lies whole in the list, {list:?}"
    );
    assert!(
        lies_in(list, body),
        "{at}: the focused list at {list:?} lies whole in the body's view, {body:?}"
    );
    let title = cx.debug_bounds("series-empty-title");
    match says.title {
        Some(_) => {
            let title = title.unwrap_or_else(|| panic!("{at}: the failure's title is drawn"));
            assert!(
                lies_in(title, list) && title.bottom() <= line.top(),
                "{at}: the title at {title:?} lies in the list, {list:?}, above its line, \
                 {line:?}"
            );
            // Drawn as the app's title-and-explanation panes draw theirs
            // (`main::empty`): one 14 px line, its fixed `gap_2` above
            // its line.
            let (title_line, gap) = cx.update(|window, _| {
                let text = appearance::ui_text(crate::empty_state::TITLE_TEXT);
                (
                    window
                        .text_style()
                        .line_height
                        .to_pixels(text.into(), window.rem_size()),
                    window.rem_size() * 0.5,
                )
            });
            let near = |a: Pixels, b: Pixels| (a - b).abs() < px(0.5);
            assert!(
                near(title.size.height, title_line),
                "{at}: the title, {title:?}, is one 14 px line, {title_line:?} tall"
            );
            assert!(
                near(line.top() - title.bottom(), gap),
                "{at}: the title, {title:?}, stands {gap:?} above its line, {line:?}"
            );
        }
        None => assert!(title.is_none(), "{at}: the state has no title"),
    }
    let edit = cx.debug_bounds("series-edit-commits");
    assert_eq!(
        edit.is_some_and(|edit| lies_in(edit, list) && edit.top() >= line.bottom()),
        says.edit,
        "{at}: Edit local commits… stands below the line where no rebase captured a series: \
         {edit:?}"
    );
    let list_node = written::get("series-focus-list")
        .unwrap_or_else(|| panic!("{at}: the list's node is written"))
        .node;
    assert_eq!(
        list_node.description(),
        Some(described),
        "{at}: the list's accessible description is the reason"
    );
    for id in [
        "inspect-series-messages",
        "inspect-original-commit",
        "inspect-rewritten-commit",
        "inspect-publication-remote",
    ] {
        let node = written::get(id)
            .unwrap_or_else(|| panic!("{at}: {id}'s node is written"))
            .node;
        assert!(node.is_disabled(), "{at}: {id} waits for a series");
        assert_eq!(
            node.description(),
            Some(described),
            "{at}: {id} says why it is unavailable"
        );
    }
    if says.edit {
        let node = written::get("series-edit-commits")
            .unwrap_or_else(|| panic!("{at}: Edit local commits…' node is written"))
            .node;
        assert!(!node.is_disabled(), "{at}: Edit local commits… is offered");
        cx.simulate_keystrokes("tab");
        draw(cx);
        let edit_focus = cx.update(|_, cx| review.read(cx).body.focus("series-edit-commits", cx));
        assert!(
            cx.update(|window, _| edit_focus.is_focused(window)),
            "{at}: Tab moves from the list onto Edit local commits…"
        );
        // Its ring whole inside every clip around it, and in the body's
        // view.
        crate::tags::tests::assert_rings_whole(cx, &["series-edit-commits"]);
        let edit = cx
            .debug_bounds("series-edit-commits")
            .unwrap_or_else(|| panic!("{at}: Edit local commits… is drawn"));
        assert!(
            lies_in(edit, body),
            "{at}: Edit local commits… at {edit:?} lies in the body's view, {body:?}"
        );
    }
    let reload = written::get("reload-series")
        .unwrap_or_else(|| panic!("{at}: Refresh series' node is written"))
        .node;
    assert!(!reload.is_disabled(), "{at}: Refresh series is offered");
    assert_eq!(
        reload.description(),
        None,
        "{at}: Refresh series is offered"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        cx.update(|window, cx| {
            let review = review.read(cx);
            review.body.focus("reload-series", cx).is_focused(window)
        }),
        "{at}: Tab moves from the list onto Refresh series"
    );
}

/// Presses Refresh series with Return, as [`says_why`] leaves it
/// focused, and lands the read it starts, which the review's thread
/// holds for a frame: while it reads, and once it has read, Refresh
/// series stays where it was, the state keeping its height. It keeps
/// focus, and Shift+Tab, past the Buttons that wait for a series and
/// Edit local commits… where `says` offers it, moves back onto the list.
pub(super) fn refresh(
    review: &Entity<SeriesBrowser>,
    cx: &mut gpui::VisualTestContext,
    says: &Says,
    at: &str,
) {
    let read = review.read_with(cx, |review, _| review.generation);
    let place = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("reload-series")
            .unwrap_or_else(|| panic!("{at}: Refresh series is drawn"))
            .top()
    };
    let before = place(cx);
    let state = |cx: &mut gpui::VisualTestContext| {
        cx.debug_bounds("series-focus-list")
            .unwrap_or_else(|| panic!("{at}: the list is drawn"))
            .size
            .height
    };
    let kept = state(cx);
    let (release, held) = std::sync::mpsc::channel::<()>();
    review.read_with(cx, |review, _| {
        drop(review.metadata.submit(move || {
            let _ = held.recv();
            Ok(())
        }))
    });
    enter(cx, true);
    enter(cx, false);
    assert!(
        review.read_with(cx, |review, _| review.pending),
        "{at}: Return on Refresh series reads the capture again"
    );
    assert_eq!(
        crate::empty_state::shown("series-empty").as_deref(),
        Some(READING),
        "{at}: the list's place says the read is under way"
    );
    assert_eq!(
        state(cx),
        kept,
        "{at}: the state keeps the height it took at rest while it reads"
    );
    assert_eq!(
        place(cx),
        before,
        "{at}: Refresh series stays put while it reads"
    );
    drop(release);
    lands(review, cx);
    assert_ne!(
        review.read_with(cx, |review, _| review.generation),
        read,
        "{at}: Refresh series reads the capture again"
    );
    assert_eq!(
        place(cx),
        before,
        "{at}: Refresh series stays put once read"
    );
    cx.simulate_keystrokes(if says.edit {
        "shift-tab shift-tab"
    } else {
        "shift-tab"
    });
    crate::tags::tests::draw(cx);
}

/// The rows of `rows` the series list draws inside its border in the
/// last frame painted, each with whether it lies whole there.
pub(super) fn rows_seen(cx: &mut gpui::VisualTestContext, rows: usize) -> Vec<(usize, bool)> {
    let border = cx.update(|window, _| window.pixel_snap(px(1.)));
    let list = crate::tags::tests::rendered(cx, "series-focus-list");
    let inside = Bounds::from_corners(
        list.origin + point(border, border),
        list.bottom_right() - point(border, border),
    );
    let slack = px(0.05);
    (0..rows)
        .filter_map(|index| {
            let selector: &'static str = format!("series-row-{index}").leak();
            let bounds = cx.debug_bounds(selector)?;
            let seen =
                bounds.top() < inside.bottom() - slack && bounds.bottom() > inside.top() + slack;
            let whole =
                bounds.top() >= inside.top() - slack && bounds.bottom() <= inside.bottom() + slack;
            seen.then_some((index, whole))
        })
        .collect()
}

/// Whether the series list draws row `row` whole inside its border, and
/// no other row, in the last frame painted.
pub(super) fn shows_only(cx: &mut gpui::VisualTestContext, row: usize, rows: usize) -> bool {
    rows_seen(cx, rows) == [(row, true)]
}

/// A review in `app`'s window, its read landed, inspecting `files` as
/// a commit's, with none chosen.
pub(super) fn inspecting(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    files: &[FileChange],
) -> Entity<SeriesBrowser> {
    let browser = cx.update(|window, cx| {
        let repo = app
            .read(cx)
            .repository
            .clone()
            .expect("the window's repository");
        let host: Rc<dyn gitturtle_recovery_ui::RecoveryHost> =
            Rc::new(crate::recovery::AppRecoveryHost(app.downgrade()));
        let browser =
            cx.new(|cx| SeriesBrowser::new(host, repo, "origin".into(), "main".into(), window, cx));
        open_series_dialog(browser.clone(), window, cx);
        browser
    });
    lands(&browser, cx);
    cx.update(|_, cx| {
        browser.update(cx, |browser, cx| {
            browser.inspecting = true;
            browser.inspect_label = "Rewritten".into();
            browser.files = files.to_vec();
            cx.notify();
        })
    });
    crate::tags::tests::draw(cx);
    browser
}

/// Chooses the inspected commit's file `index` and lands its preview.
pub(super) fn choose(
    browser: &Entity<SeriesBrowser>,
    cx: &mut gpui::VisualTestContext,
    index: usize,
) {
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.file(index, window, cx)));
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    crate::tags::tests::draw(cx);
}

/// The changed files of `repo`'s last commit, and a lookup of each by
/// its path.
pub(super) fn last_commit_files(repo: &GitRepository) -> Vec<FileChange> {
    // A fresh repository keeps its branch as a loose reference.
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    repo.changes_with_renames(head.trim(), 0).unwrap()
}

pub(super) fn file_index(files: &[FileChange], path: &str) -> usize {
    files
        .iter()
        .position(|file| file.path() == std::path::Path::new(path))
        .unwrap_or_else(|| panic!("{path} changed"))
}

/// A Git LFS fixture whose `flow.mmd` lost only its old object, its new
/// object in the local store, with the changed files of its last commit.
pub(super) fn missing_before() -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    missing_before_with(&[])
}

/// [`missing_before`], its last commit also adding each of `others`, a
/// text file, so the review can show another file of that commit.
pub(super) fn missing_before_with(
    others: &[&str],
) -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    missing_before_of(&["flow.mmd"], others)
}

/// [`missing_before_with`] where each of `lost` is a pointer like
/// `flow.mmd`'s, each having lost its own old object.
pub(super) fn missing_before_of(
    lost: &[&str],
    others: &[&str],
) -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    use crate::tags::tests::{git, tagged_repository};
    use sha2::{Digest, Sha256};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pointer = |text: &str| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            gitturtle_core::lower_hex(Sha256::digest(text)),
            text.len()
        )
    };
    let diagram = "flowchart LR\n  A --> B\n";
    let oid = gitturtle_core::lower_hex(Sha256::digest(diagram));
    let directory = repo
        .path()
        .join(".git/lfs/objects")
        .join(&oid[..2])
        .join(&oid[2..4]);
    std::fs::create_dir_all(&directory).unwrap();
    std::fs::write(directory.join(&oid), diagram).unwrap();
    for (index, name) in lost.iter().enumerate() {
        let gone = format!("flowchart LR\n  One --> Gone{}\n", " again".repeat(index));
        std::fs::write(repo.path().join(name), pointer(&gone)).unwrap();
    }
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "Before"]);
    for name in lost {
        std::fs::write(repo.path().join(name), pointer(diagram)).unwrap();
    }
    for other in others {
        std::fs::write(repo.path().join(other), "Notes\n").unwrap();
    }
    git(repo.path(), &["add", "."]);
    git(repo.path(), &["commit", "--quiet", "-m", "After"]);
    let files = last_commit_files(&repo);
    (fixture, repo, files)
}

/// Whether the pointer resting on action `id` shows the tooltip `text`,
/// as the window draws it under the pointer; the pointer then leaves the
/// window until the tooltip has gone. It leaves first, so an action it
/// rests on already, as after a press, is entered again.
pub(super) fn hover_shows(cx: &mut gpui::VisualTestContext, id: &'static str, text: &str) -> bool {
    use crate::tags::tests::draw;
    const SHOW_DELAY: std::time::Duration = std::time::Duration::from_millis(600);
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    draw(cx);
    let action = cx.debug_bounds(id).expect("the action is drawn");
    cx.simulate_mouse_move(action.center(), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    let shown = cx
        .debug_bounds(format!("{id}/tooltip/{text}").leak())
        .is_some();
    cx.simulate_mouse_move(point(px(-1.), px(-1.)), None, Modifiers::default());
    cx.executor().advance_clock(SHOW_DELAY);
    draw(cx);
    shown
}
