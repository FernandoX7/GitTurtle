#[cfg(test)]
mod lfs_downloads;
#[cfg(test)]
mod preview_reads_and_errors;
#[cfg(test)]
mod series_inspection_and_focus;

pub(crate) use crate::host::{RecoveryHost, ReviewContent, preview_targets};
pub(crate) type Content = ReviewContent;
pub(crate) use crate::rewrite_review::{
    CHOOSE_FILE, ENDED_LINE_COLOR, FILES_FAILURE_MOST, FILES_UNAVAILABLE, LINKED, NO_DIAGRAMS,
    NO_FILE_TO_PREVIEW, NO_LFS_OBJECT, NO_LFS_TEXT, NO_TEXT, NOT_DIAGRAMS, PREVIEW_UNAVAILABLE,
    READING_FILES, READING_PREVIEW, SeriesBrowser, TEXT_MODES, build_series_dialog, content_room,
    rows_shown, series_row_height,
};
pub(crate) use crate::test_support::{
    TestRecoveryHost, TestWindowRoot, decorated_patch_content, draw, git, init_window,
    painted_fills, rendered, set_interface_text_size, sha256_hex, tagged_repository,
};
#[cfg(target_os = "linux")]
pub(crate) use crate::test_support::{assert_the_canvas_keeps_its_ring, scroll_down};
pub(crate) use gitturtle_core::{FileChange, GitRepository, RewriteReview};
pub(crate) use gitturtle_diff_ui::text;
pub(crate) use gitturtle_prefs::recovery_drafts;
#[cfg(target_os = "linux")]
pub(crate) use gitturtle_preview_ui::pdf_view;
pub(crate) use gitturtle_preview_ui::{lfs_download, system_preview};
pub(crate) use gitturtle_ui::{
    a11y::written,
    appearance::{self, ThemeChoice, ThemeChoiceExt as _, palette},
    controls::{CANCELLING_PROGRESS, COMPACT_LABELS, CONTROL_TOOLTIPS},
    copy_feedback::{
        self,
        test_probes::{alerted, announced, click, wait},
    },
    empty_state,
    focus_ring::{PaintedOutline, painted_outlines},
    test_support::sweep,
    text_layout::{comparison_floor, laid_out_text_width, line_widths, status_bar_top},
};
pub(crate) use gpui_kit::{accesskit::Role, component::WindowExt as _, *};
pub(crate) use std::{collections::HashMap, rc::Rc, sync::Arc};

pub(crate) const BUSY_LOOK_DELAY: std::time::Duration = std::time::Duration::from_millis(200);

pub(super) fn window<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    repo: &GitRepository,
) -> (
    Rc<TestRecoveryHost>,
    Entity<TestWindowRoot>,
    &'a mut VisualTestContext,
) {
    let (root, cx) = init_window(cx);
    let host = TestRecoveryHost::rc(Some(repo.clone()));
    let (ring, active) = root.read_with(cx, |root, _| {
        (root.focus_ring.clone(), Rc::clone(&root.active_stashes))
    });
    {
        let mut state = host.state.borrow_mut();
        state.focus_ring = Some(ring);
        state.active_stashes = active;
    }
    (host, root, cx)
}

pub(super) fn sweep_walk_each(
    root: &Entity<TestWindowRoot>,
    cx: &mut VisualTestContext,
    key: &str,
    surface: &str,
    interface: u8,
    failures: &mut Vec<String>,
    each: &mut dyn FnMut(&mut VisualTestContext, &str, &[PaintedOutline]),
) -> Vec<Bounds<Pixels>> {
    let focus = root.read_with(cx, |root, _| root.focus.clone());
    sweep::walk_root_each(&focus, cx, key, surface, interface, failures, each)
}

pub(super) fn open_series_dialog(
    browser: Entity<SeriesBrowser>,
    window: &mut Window,
    cx: &mut App,
) {
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        build_series_dialog(dialog, browser.clone(), window, cx)
    });
}

pub(super) fn outlines_in(
    cx: &mut VisualTestContext,
    color: impl Fn(&appearance::Palette) -> u32,
) -> Vec<Bounds<Pixels>> {
    let color: Hsla = cx.read(|cx| rgb(color(&palette(cx))).into());
    painted_outlines(cx, color)
        .into_iter()
        .map(|outline| outline.bounds)
        .collect()
}

pub(super) async fn rewritten_review<'a>(
    cx: &'a mut gpui_kit::TestAppContext,
    rewrite: &[&[&str]],
) -> (
    tempfile::TempDir,
    Rc<TestRecoveryHost>,
    Entity<SeriesBrowser>,
    &'a mut VisualTestContext,
) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let git_identity = |args: &[&str]| {
        let identity = [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ];
        git(repo.path(), &[&identity[..], args].concat());
    };
    git_identity(&["reset", "-q", "--hard", "main"]);
    for n in 1..=2 {
        std::fs::write(repo.path().join("notes.txt"), format!("line {n}\n")).unwrap();
        git_identity(&["add", "notes.txt"]);
        git_identity(&["commit", "-q", "-m", &format!("fixture notes {n}")]);
    }
    let plan = repo.interactive_rebase_plan("main~2").unwrap();
    let key = recovery_drafts::Key {
        worktree: recovery_drafts::path_bytes(&plan.root),
        file: vec![],
        kind: recovery_drafts::Kind::RewriteSeries,
        source: plan.review_identity(),
    };
    let capture = recovery_drafts::SavedRewrite {
        branch: plan.branch.clone(),
        base: plan.base.clone(),
        original: plan.head,
    };
    let text = format!(
        r#"{{"branch":"{}","base":"{}","original":"{}"}}"#,
        capture.branch, capture.base, capture.original
    );
    let draft = recovery_drafts::Draft {
        key: key.clone(),
        text,
        updated: 1,
    };
    let (host, _root, cx) = window(cx, &repo);
    recovery_drafts::save_at(
        &HashMap::from([(key, Some(draft))]),
        &recovery_drafts::store_path().unwrap(),
    )
    .unwrap();
    for args in rewrite {
        git_identity(args);
    }
    let review = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| {
            SeriesBrowser::new(
                dyn_host,
                repo.clone(),
                "origin".into(),
                "main".into(),
                window,
                cx,
            )
        });
        open_series_dialog(browser.clone(), window, cx);
        browser
    });
    lands(&review, cx);
    draw(cx);
    (fixture, host, review, cx)
}

pub(super) fn enter(cx: &mut VisualTestContext, down: bool) {
    let keystroke = gpui_kit::Keystroke::parse("enter").unwrap();
    if down {
        cx.simulate_event(gpui_kit::KeyDownEvent {
            keystroke,
            is_held: false,
            prefer_character_input: false,
        });
    } else {
        cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
    }
    draw(cx);
}

pub(super) fn size_to(cx: &mut VisualTestContext, text: u8, width: f32, height: f32) {
    cx.simulate_resize(size(px(width), px(height)));
    cx.update(|window, cx| {
        appearance::apply_text_sizes(text, appearance::DEFAULT_CODE_TEXT_SIZE, window, cx);
    });
    draw(cx);
}

pub(super) fn lands(review: &Entity<SeriesBrowser>, cx: &mut VisualTestContext) {
    review.read_with(cx, |review, _| {
        review.drain_metadata();
        review.worker.wait_idle();
    });
    cx.executor().run_until_parked();
    draw(cx);
}

pub(super) fn lies_in(inner: Bounds<Pixels>, outer: Bounds<Pixels>) -> bool {
    let slack = px(0.25);
    inner.left() >= outer.left() - slack
        && inner.top() >= outer.top() - slack
        && inner.right() <= outer.right() + slack
        && inner.bottom() <= outer.bottom() + slack
}

pub(super) fn dialog_frame(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    let body = cx.debug_bounds("rewrite-review-body").expect("the body");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let logical = |value: gpui_kit::ScaledPixels| px(value.as_f32() / scale);
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| {
                let widths = quad.border_widths;
                [widths.top, widths.right, widths.bottom, widths.left]
                    .iter()
                    .all(|width| width.as_f32() > 0.)
            })
            .map(|quad| {
                Bounds::from_corners(
                    point(logical(quad.bounds.left()), logical(quad.bounds.top())),
                    point(logical(quad.bounds.right()), logical(quad.bounds.bottom())),
                )
            })
            .filter(|frame| {
                frame.top() < body.top()
                    && frame.bottom() > body.bottom()
                    && frame.left() < body.left()
                    && frame.right() > body.right()
            })
            .min_by(|a, b| a.size.height.partial_cmp(&b.size.height).unwrap())
            .expect("the dialog's frame")
    })
}

pub(super) fn rows_seen(cx: &mut VisualTestContext, rows: usize) -> Vec<(usize, bool)> {
    let border = cx.update(|window, _| window.pixel_snap(px(1.)));
    let list = rendered(cx, "series-focus-list");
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

pub(super) fn shows_only(cx: &mut VisualTestContext, row: usize, rows: usize) -> bool {
    rows_seen(cx, rows) == [(row, true)]
}

pub(super) fn inspecting(
    host: &Rc<TestRecoveryHost>,
    repo: &GitRepository,
    cx: &mut VisualTestContext,
    files: &[FileChange],
) -> Entity<SeriesBrowser> {
    let browser = cx.update(|window, cx| {
        let dyn_host: Rc<dyn RecoveryHost> = host.clone();
        let browser = cx.new(|cx| {
            SeriesBrowser::new(
                dyn_host,
                repo.clone(),
                "origin".into(),
                "main".into(),
                window,
                cx,
            )
        });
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
    draw(cx);
    browser
}

pub(super) fn choose(browser: &Entity<SeriesBrowser>, cx: &mut VisualTestContext, index: usize) {
    cx.update(|window, cx| browser.update(cx, |browser, cx| browser.file(index, window, cx)));
    browser.read_with(cx, |browser, _| browser.worker.wait_idle());
    draw(cx);
}

pub(super) fn last_commit_files(repo: &GitRepository) -> Vec<FileChange> {
    let head = std::fs::read_to_string(repo.path().join(".git/refs/heads/main")).unwrap();
    repo.changes_with_renames(head.trim(), 0).unwrap()
}

pub(super) fn file_index(files: &[FileChange], path: &str) -> usize {
    files
        .iter()
        .position(|file| file.path() == std::path::Path::new(path))
        .unwrap_or_else(|| panic!("{path} changed"))
}

pub(super) fn selected_modes(cx: &mut VisualTestContext) -> Vec<usize> {
    (0..4)
        .filter(|mode| {
            let key = TEXT_MODES[*mode].1;
            !painted_fills(cx, key).is_empty()
        })
        .collect()
}

pub(super) fn failure_focused(browser: &Entity<SeriesBrowser>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| browser.read(cx).failure_focus.is_focused(window))
}

pub(super) fn missing_before() -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    missing_before_with(&[])
}

pub(super) fn missing_before_with(
    others: &[&str],
) -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    missing_before_of(&["flow.mmd"], others)
}

pub(super) fn missing_before_of(
    lost: &[&str],
    others: &[&str],
) -> (tempfile::TempDir, GitRepository, Vec<FileChange>) {
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let pointer = |text: &str| {
        format!(
            "version https://git-lfs.github.com/spec/v1\noid sha256:{}\nsize {}\n",
            sha256_hex(text.as_bytes()),
            text.len()
        )
    };
    let diagram = "flowchart LR\n  A --> B\n";
    let oid = sha256_hex(diagram.as_bytes());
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

pub(super) fn hover_shows(cx: &mut VisualTestContext, id: &'static str, text: &str) -> bool {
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
