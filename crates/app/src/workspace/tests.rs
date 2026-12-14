use super::{
    commit_composer_height, display_remote_url, remote_defaults, retained_area, working_row_id,
};
use core::prelude::v1::test;
use gitturtle_core::ChangeArea;
use gpui_kit::gpui;

/// Until an Open's status is read, the composer claims nothing that read
/// decides: it draws no staged count, and its heading, branch line and
/// Commit's detail name the branch the accepted snapshot found checked
/// out, or, where it found none, claim no branch and no detached HEAD,
/// "Create a commit", "Reading…" and "Reading the working tree…", which
/// Commit's label says too. It said "Commit to detached HEAD" with
/// "0 staged" while the branch picker named the branch. Once the read
/// lands, the composer names the branch read and counts.
#[gpui::test]
async fn the_composer_claims_nothing_until_an_open_s_status_is_read(cx: &mut gpui::TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    // Tall enough for the composer's full form, with its branch line.
    cx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(1200.)));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let topic = fixture_repository(fixture.path().join("topic"));
    fixture_git(
        topic.path(),
        &["commit", "-q", "--allow-empty", "-m", "Topic"],
    );
    fixture_git(topic.path(), &["switch", "-q", "-c", "topic"]);
    let detached = fixture_repository(fixture.path().join("detached"));
    fixture_git(
        detached.path(),
        &["commit", "-q", "--allow-empty", "-m", "One"],
    );
    fixture_git(detached.path(), &["switch", "-q", "--detach"]);
    let heading = || {
        crate::views::CONTROL_TOOLTIPS
            .with(|tooltips| tooltips.borrow().get("commit-composer-heading").cloned())
    };
    let detail = || super::refusals::waiting("commit-staged").and_then(|(_, tooltip)| tooltip);
    let line = |cx: &mut gpui::VisualTestContext, line: &str| {
        cx.debug_bounds(format!("commit-composer-branch/{line}").leak())
            .is_some()
    };
    let reading = super::READING_WORKING_TREE;
    for (repository, unread, read) in [
        (
            &topic,
            ["Commit to topic", "topic", "Commit staged changes to topic"],
            ["Commit to topic", "topic"],
        ),
        (
            &detached,
            ["Create a commit", crate::branch_actions::READING, reading],
            ["Commit to detached HEAD", "detached HEAD"],
        ),
    ] {
        let [heading_unread, line_unread, detail_unread] = unread;
        let held = app.read_with(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_repository_tab(repository.path().to_owned(), window, cx)
            })
        });
        for _ in 0..16 {
            let installed = app.read_with(cx, |app, _| {
                app.repository.as_ref().map(|repo| repo.git_dir()) == Some(repository.git_dir())
            });
            if installed {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        assert!(
            app.read_with(cx, |app, _| app.working_status_unread()),
            "{line_unread}: its status read waits"
        );
        assert_eq!(heading().as_deref(), Some(heading_unread), "the heading");
        assert!(line(cx, line_unread), "{line_unread}: the branch line");
        assert!(
            cx.debug_bounds("commit-staged-count").is_none(),
            "{line_unread}: no staged count"
        );
        assert_eq!(
            app.read_with(cx, |app, cx| app.commit_action_label(cx)),
            reading,
            "{line_unread}: Commit's label"
        );
        assert_eq!(
            detail().as_deref(),
            Some(detail_unread),
            "{line_unread}: Commit's detail"
        );

        drop(held);
        settle(&app, cx).await;
        let [heading_read, line_read] = read;
        assert_eq!(heading().as_deref(), Some(heading_read), "once read");
        assert!(
            line(cx, line_read),
            "{line_read}: the branch line once read"
        );
        assert!(
            cx.debug_bounds("commit-staged-count").is_some(),
            "{line_read}: the staged count once read"
        );
    }
}

/// A working read that fails, its index unreadable, leaves no status and
/// no read running: the branch picker reads "Not read", saying the
/// failure and "Refresh to read it again", and offers no menu; the
/// composer names no branch; Fetch, Pull and Push refuse, saying
/// "Working tree not read · Refresh", as the palette's Branch does.
/// They fell to "Detached HEAD", "Switch to a local branch before
/// pulling or pushing" and "No configured remote selected", and Branch
/// to "Check out a named local branch first", while Changes said
/// "Changes unavailable" (FU39-A design review). Refreshed once the read
/// can succeed, the bar names the branch again.
#[gpui::test]
async fn a_failed_working_read_claims_no_branch_or_detached_head(cx: &mut gpui::TestAppContext) {
    use crate::views::tests::settle;
    let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
    // Tall enough for the composer's full form, with its branch line.
    cx.simulate_resize(gpui::size(gpui::px(1280.), gpui::px(1200.)));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // The fixture's history was imported, so it may have no index yet.
    let index = root.join(".git").join("index");
    let kept = std::fs::read(&index).ok();
    let picker = || crate::branch_actions::PICKER_LABEL.with(|label| label.borrow().clone());
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    assert_eq!(picker().as_deref(), Some("main"), "read");

    std::fs::write(&index, "not an index").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&crate::Refresh, window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.working_status_not_read()),
        "no status and no read running"
    );
    crate::views::tests::assert_claims_no_branch(&app, cx, "Working tree", "a failed read");
    let push = crate::tags::tests::rendered(cx, "push");
    cx.simulate_click(push.center(), gpui::Modifiers::default());
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        None,
        "Push runs nothing"
    );

    match kept {
        Some(kept) => std::fs::write(&index, kept).unwrap(),
        None => std::fs::remove_file(&index).unwrap(),
    }
    // Refreshed from there, they keep their look until the read lands,
    // rather than light up for the read and dim again.
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&crate::Refresh, window, cx)));
    crate::views::tests::draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.working_status_unread()),
        "read"
    );
    for id in ["fetch", "pull", "push"] {
        assert_eq!(
            super::refusals::get(id).map(|r| (r.announced, r.dimmed)),
            Some((true, true)),
            "{id} keeps its look through the read"
        );
    }
    drop(held);
    settle(&app, cx).await;
    assert_eq!(picker().as_deref(), Some("main"), "read again");
    let said = crate::views::CONTROL_TOOLTIPS
        .with(|tooltips| tooltips.borrow().get("push").cloned())
        .unwrap_or_default();
    assert!(
        !said.ends_with(super::NOT_READ_REASON),
        "Push no longer says it: {said}"
    );
}

/// Until an Open's status read lands, Fetch, Pull and Push refuse at
/// once, a press among them running nothing and showing their look,
/// but look refused only once the read has lasted 200 ms, as a write's
/// look waits (`BusyLook`): a read that lands sooner, as most do, draws
/// no dimmed frame. They dimmed the moment any read started, so each
/// Open flashed the bar.
#[gpui::test]
async fn a_quick_working_read_never_dims_the_bar(cx: &mut gpui::TestAppContext) {
    use crate::views::tests::{draw, fixture_git, fixture_repository, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    // Each pushed to a remote of its own, so once read nothing refuses
    // Fetch, Pull or Push.
    let [quick, slow, pressed] = ["quick", "slow", "pressed"].map(|name| {
        let repository = fixture_repository(fixture.path().join(name));
        fixture_git(
            repository.path(),
            &["commit", "-q", "--allow-empty", "-m", name],
        );
        let bare = fixture.path().join(format!("{name}.git"));
        let bare = bare.to_str().unwrap();
        fixture_git(
            fixture.path(),
            &["init", "-q", "--bare", "-b", "main", bare],
        );
        fixture_git(repository.path(), &["remote", "add", "origin", bare]);
        fixture_git(repository.path(), &["push", "-q", "-u", "origin", "main"]);
        repository
    });
    let actions = ["fetch", "pull", "push"];
    let states = || actions.map(|id| super::refusals::get(id).map(|r| (r.announced, r.dimmed)));
    let each = |state: (bool, bool)| actions.map(|_| Some(state));
    // Opens `repository` in a new tab with the operation executor held,
    // until its snapshot is installed and its status read waits.
    let open_held = |cx: &mut gpui::VisualTestContext,
                     repository: &gitturtle_core::GitRepository| {
        let held = app.read_with(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_repository_tab(repository.path().to_owned(), window, cx)
            })
        });
        for _ in 0..16 {
            let installed = app.read_with(cx, |app, _| {
                app.repository.as_ref().map(|repo| repo.git_dir()) == Some(repository.git_dir())
            });
            if installed {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        assert!(
            app.read_with(cx, |app, _| app.working_status_unread()
                && app.status_task.is_some()),
            "its status read waits"
        );
        draw(cx);
        held
    };

    // A read that lands before the delay: refused, never dimmed.
    let held = open_held(cx, &quick);
    assert_eq!(states(), each((true, false)), "quick: refused at once");
    cx.executor()
        .advance_clock(super::BUSY_LOOK_DELAY - std::time::Duration::from_millis(1));
    draw(cx);
    assert_eq!(states(), each((true, false)), "quick: not dimmed yet");
    drop(held);
    settle(&app, cx).await;
    assert_eq!(states(), each((false, false)), "quick: read, never dimmed");

    // One that lasts the delay looks refused.
    let held = open_held(cx, &slow);
    assert_eq!(states(), each((true, false)), "slow: refused at once");
    cx.executor().advance_clock(super::BUSY_LOOK_DELAY);
    draw(cx);
    assert_eq!(states(), each((true, true)), "slow: looks refused");
    drop(held);
    settle(&app, cx).await;
    assert_eq!(states(), each((false, false)), "slow: read");

    // A press in the delay runs nothing and shows the look at once.
    let held = open_held(cx, &pressed);
    assert_eq!(states(), each((true, false)), "pressed: refused at once");
    let push = crate::tags::tests::rendered(cx, "push");
    cx.simulate_click(push.center(), gpui::Modifiers::default());
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        None,
        "Push runs nothing"
    );
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    assert_eq!(states(), each((true, true)), "its look at once");
    drop(held);
    settle(&app, cx).await;
    assert_eq!(states(), each((false, false)), "pressed: read");
}

/// Until an Open's status is read, the Changes preview says the read,
/// as the list beside it does, rather than "Choose a file" from a list
/// that has no rows yet; once read, with nothing chosen, it says
/// "Choose a file" again.
#[gpui::test]
async fn changes_preview_says_the_read_until_an_open_s_status_lands(cx: &mut gpui::TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let topic = fixture_repository(fixture.path().join("topic"));
    fixture_git(
        topic.path(),
        &["commit", "-q", "--allow-empty", "-m", "Topic"],
    );
    std::fs::write(topic.path().join("new.txt"), "new\n").unwrap();
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(topic.path().to_owned(), window, cx)
        })
    });
    for _ in 0..16 {
        let installed = app.read_with(cx, |app, _| {
            app.repository.as_ref().map(|repo| repo.git_dir()) == Some(topic.git_dir())
        });
        if installed {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    assert!(
        app.read_with(cx, |app, _| app.working_status_unread()),
        "its status read waits"
    );
    assert!(cx.debug_bounds("working-reading").is_some(), "the list");
    assert!(
        cx.debug_bounds("working-preview-reading").is_some(),
        "the preview says the read"
    );
    assert!(
        cx.debug_bounds("empty-state").is_none(),
        "nothing to choose from"
    );

    drop(held);
    settle(&app, cx).await;
    crate::views::tests::draw(cx);
    assert!(cx.debug_bounds("working-preview-reading").is_none(), "read");
    assert!(
        cx.debug_bounds("empty-state").is_some(),
        "a file to choose once read"
    );
    assert!(
        crate::native_accessibility::written::get("empty-state:Choose a file").is_some(),
        "Choose a file"
    );
}

/// The Changes header measures the count it draws: none on a marked
/// tab, so its Actions keep their label in an inspector narrower, by
/// the count's chip and its gap, than where the status is counted.
/// Measured from the status kept beside the mark, or as "0" with none,
/// a chip that is not drawn took its room, and Actions gave their label
/// up while the header had room for it.
#[gpui::test]
async fn a_marked_tab_s_changes_header_measures_no_count(cx: &mut gpui::TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::write(root.join("untracked.txt"), "new\n").unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.refresh(&crate::Refresh, window, cx);
            app.show_working(window, cx);
        })
    });
    settle(&app, cx).await;
    draw(cx);
    assert!(cx.debug_bounds("working-header-count").is_some(), "counted");
    // The narrowest inspector whose header keeps Actions' label.
    let labelled_from = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            let this = app.read(cx);
            (100..1600)
                .map(|width| gpui::px(width as f32))
                .find(|&width| {
                    !(this.working_forms(width, width, false, 0, window, cx)).compact_actions
                })
                .expect("a width that keeps the label")
        })
    };
    let counted = labelled_from(cx);
    app.update(cx, |app, cx| {
        let index = app.repository_tabs.active.expect("a tab");
        app.repository_tabs.tabs[index].error = Some("Repository unavailable".into());
        cx.notify();
    });
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.work_status.is_some()),
        "the status kept beside the mark"
    );
    assert!(
        cx.debug_bounds("working-header-count").is_none(),
        "no count drawn"
    );
    let marked = labelled_from(cx);
    let rem = cx.update(|window, _| window.rem_size());
    assert!(
        marked + rem <= counted,
        "the label kept from {marked:?} on the marked tab, from {counted:?} counted"
    );
}

/// Where the tab is marked, the banner beneath the Git action bar offers
/// nothing from before: a merge stopped on a conflict, read before the
/// mark, draws no "Merge in progress" with Complete merge and Abort, and
/// branches the status from before found diverged draw no Merge… and
/// Rebase…. The banner read the operation and the status kept beside
/// the mark, so a marked tab offered to continue, abort or integrate
/// what it could no longer read. The palette's Review an interactive
/// rebase… says the mark too, as its Branch does, where it said to
/// finish or abort the merge from before.
#[gpui::test]
async fn a_marked_tab_s_banner_offers_nothing_from_before(cx: &mut gpui::TestAppContext) {
    use crate::views::tests::{draw, fixture_git, fixture_git_output, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let diverge = |app: &mut crate::GitTurtle| {
        let status = std::sync::Arc::make_mut(app.work_status.as_mut().expect("read"));
        (status.ahead, status.behind) = (1, 2);
        status.upstream = Some("origin/main".into());
    };
    app.update(cx, |app, cx| {
        diverge(app);
        cx.notify();
    });
    draw(cx);
    assert!(cx.debug_bounds("merge-upstream").is_some(), "diverged");
    for (key, value) in [
        ("user.name", "Fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        fixture_git(&root, &["config", key, value]);
    }
    let branch = fixture_git_output(&root, &["branch", "--show-current"]);
    let branch = String::from_utf8_lossy(&branch.stdout).trim().to_owned();
    fixture_git(&root, &["checkout", "-q", "-b", "side"]);
    std::fs::write(root.join("conflict.txt"), "side\n").unwrap();
    fixture_git(&root, &["add", "conflict.txt"]);
    fixture_git(&root, &["commit", "-q", "-m", "Side"]);
    fixture_git(&root, &["checkout", "-q", &branch]);
    std::fs::write(root.join("conflict.txt"), "main\n").unwrap();
    fixture_git(&root, &["add", "conflict.txt"]);
    fixture_git(&root, &["commit", "-q", "-m", "Main"]);
    let merge = fixture_git_output(&root, &["merge", "side"]);
    assert!(!merge.status.success(), "the merge stops on its conflict");
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.integration_state.is_some()));
    assert!(cx.debug_bounds("operation-banner").is_some(), "the merge");
    let rebase_reason = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            (app.read(cx)).menu_command_reason(
                crate::command_palette::CommandId::Rebase,
                window,
                cx,
            )
        })
    };
    assert_eq!(
        rebase_reason(cx),
        Some("Finish or abort the current Git operation first"),
        "the merge refuses it"
    );

    std::fs::rename(root.join(".git"), fixture.path().join("git-away")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&crate::Refresh, window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert!(app.read_with(cx, |app, _| app.shown_tab_unavailable()));
    assert!(
        app.read_with(cx, |app, _| app.integration_state.is_some()),
        "the merge read before the mark is kept beside it"
    );
    for id in ["operation-banner", "merge-upstream", "rebase-upstream"] {
        assert!(cx.debug_bounds(id).is_none(), "the merge kept: {id}");
    }
    assert_eq!(
        rebase_reason(cx),
        Some(crate::branch_actions::UNAVAILABLE_REASON),
        "the palette says the mark, not the merge from before"
    );
    app.update(cx, |app, cx| {
        app.integration_state = None;
        if app.work_status.is_none() {
            app.work_status = Some(Default::default());
        }
        diverge(app);
        cx.notify();
    });
    draw(cx);
    for id in ["operation-banner", "merge-upstream", "rebase-upstream"] {
        assert!(cx.debug_bounds(id).is_none(), "diverged before: {id}");
    }
}

/// A placeholder too wide for its field is cut between whole grapheme
/// clusters: a letter with its combining marks, a ZWJ emoji sequence or
/// a flag that does not fit whole beside the ellipsis is left out whole,
/// as is the space before it. Every character here is one unit wide.
#[test]
fn a_cut_placeholder_keeps_whole_grapheme_clusters() {
    use crate::text_cut::tests::{CLUSTERS, assert_whole_prefix};
    for (case, cluster) in CLUSTERS {
        let full = format!("Commit to {cluster}feature");
        for room in 11..=10 + cluster.chars().count() {
            let shown = super::cut_to_fit(&full, |text| text.chars().count() <= room);
            let kept = shown.strip_suffix('…').expect("a cut placeholder");
            assert_whole_prefix(&full, kept, case);
            assert_eq!(kept, "Commit to", "{case} in a room of {room}");
        }
    }
}

#[test]
fn small_working_inspector_reserves_files_after_wrapping_controls() {
    // Reported 680-point content: 490-point inspector less 165 points of
    // filter/selection controls and header, with Compact rows at UI 18.
    let body = 490. - 165.;
    let row = 34. * 18. / 13.;
    let composer = commit_composer_height(body, row, 244.);
    assert!(body - composer >= 3. * row);
    assert!(composer >= 36. * 18. / 13. + 48.);
    for body in [0., 80., 160., 325., 600., 1000.] {
        let composer = commit_composer_height(body, row, 344.);
        assert!((0. ..=body).contains(&composer));
        assert!(body - composer >= body * 0.30);
    }
}

#[test]
fn staging_preserves_path_selection_and_moves_area_only_when_needed() {
    assert_eq!(
        retained_area(ChangeArea::Unstaged, true, false),
        Some(ChangeArea::Staged)
    );
    assert_eq!(
        retained_area(ChangeArea::Staged, false, true),
        Some(ChangeArea::Unstaged)
    );
    assert_eq!(
        retained_area(ChangeArea::Unstaged, true, true),
        Some(ChangeArea::Unstaged)
    );
    assert_eq!(retained_area(ChangeArea::Staged, false, false), None);
}

#[test]
fn remote_defaults_follow_the_new_branch_and_its_upstream() {
    let remotes = [
        gitturtle_core::Remote {
            name: "origin".into(),
            url: "local".into(),
            push_url: "local".into(),
        },
        gitturtle_core::Remote {
            name: "team/upstream".into(),
            url: "other".into(),
            push_url: "other".into(),
        },
    ];
    let mut status = gitturtle_core::RepositoryStatus {
        branch: Some("feature/new".into()),
        ..Default::default()
    };
    assert_eq!(
        remote_defaults(&status, &remotes),
        ("origin".into(), "feature/new".into())
    );
    status.upstream = Some("team/upstream/different-name".into());
    assert_eq!(
        remote_defaults(&status, &remotes),
        ("team/upstream".into(), "different-name".into())
    );
}

/// A file row's ID keeps every byte of its path: `sub` deleted and an
/// untracked repository at `sub/` are two Unstaged rows, which `Path`,
/// equal for both, gave one ID; a name that is not UTF-8 keeps its
/// bytes; and a backslash in a name is never read as an escape.
#[test]
#[cfg(unix)]
fn working_row_ids_keep_every_byte_of_the_path() {
    use std::os::unix::ffi::OsStrExt as _;
    let id = |path: &[u8], area| {
        working_row_id(
            std::path::Path::new(std::ffi::OsStr::from_bytes(path)),
            area,
        )
    };
    let unstaged = ChangeArea::Unstaged;
    for (one, other) in [
        (&b"sub"[..], &b"sub/"[..]),
        (b"a\xff", b"a\xfe"),
        (b"a\xff", b"a\\xff"),
        (b"a//b", b"a/b"),
        (b"./a", b"a"),
    ] {
        assert_ne!(
            id(one, unstaged),
            id(other, unstaged),
            "{one:?} and {other:?}"
        );
    }
    assert_ne!(id(b"a", unstaged), id(b"a", ChangeArea::Staged));
    assert_eq!(id(b"a\xff", unstaged), id(b"a\xff", unstaged));
}

/// The rows' lookups by path (a menu's row, a departure's landing, the
/// cursor kept through a refresh, the scroll anchor, the selection's
/// files) compare every byte, as the rows' IDs do: `sub` and `sub/`,
/// which `Path` holds equal, are two files.
#[test]
fn same_path_tells_sub_from_sub_slash() {
    use crate::working_selection::same_path;
    use std::path::Path;
    assert!(!same_path(Path::new("sub"), Path::new("sub/")));
    assert!(!same_path(Path::new("a//b"), Path::new("a/b")));
    assert!(same_path(Path::new("sub/"), Path::new("sub/")));
}

#[test]
fn displayed_remote_address_does_not_expose_embedded_credentials_or_query() {
    assert_eq!(
        display_remote_url("https://user:secret@example.invalid/team/repo?token=private"),
        "https://example.invalid/team/repo"
    );
    assert_eq!(
        display_remote_url("git@example.invalid:team/repo.git"),
        "git@example.invalid:team/repo.git"
    );
}

#[cfg(test)]
mod targets_focus_tests {
    use crate::tags::tests::{draw, tagged_repository, window};
    use crate::*;
    use core::prelude::v1::test;

    /// Targets' Switch turns disabled while it holds focus: a completed switch
    /// clears the branch field. Tab and Shift+Tab, as keystrokes through the
    /// window, still leave it for its neighbours, past the Create button that
    /// the empty field disables too.
    #[gpui::test]
    fn tab_and_shift_tab_leave_a_focused_switch_that_turns_disabled(cx: &mut TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        let (app, cx) = window(cx, &repo);
        let set_branch = |cx: &mut VisualTestContext, value: &'static str| {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.git_actions_open = true;
                    app.branch_name
                        .update(cx, |input, cx| input.set_value(value, window, cx));
                    cx.notify();
                })
            });
            draw(cx);
        };
        let press = |cx: &mut VisualTestContext, keys: &str| {
            cx.simulate_keystrokes(keys);
            draw(cx);
            cx.update(|window, cx| window.focused(cx))
                .expect("a focused control")
        };

        set_branch(cx, "topic");
        let (branch, remote) = cx.read(|cx| {
            let app = app.read(cx);
            (
                app.branch_name.read(cx).focus_handle(cx),
                app.remote_name.read(cx).focus_handle(cx),
            )
        });
        cx.update(|window, cx| branch.focus(window, cx));
        draw(cx);
        // Enabled, Targets reads: branch field, Switch, Create, Remote field.
        let switch = press(cx, "tab");
        let create = press(cx, "tab");
        assert!(switch != branch && create != switch && create != remote);
        assert_eq!(press(cx, "tab"), remote, "Create precedes the Remote field");
        assert_eq!(press(cx, "shift-tab"), create);
        assert_eq!(press(cx, "shift-tab"), switch);

        set_branch(cx, "");
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            Some(switch.clone()),
            "the disabled Switch keeps focus until the keyboard moves it"
        );
        assert_eq!(
            press(cx, "tab"),
            remote,
            "Tab leaves the disabled Switch, past the disabled Create"
        );
        assert_eq!(
            press(cx, "shift-tab"),
            branch,
            "Shift+Tab passes over both disabled buttons"
        );

        set_branch(cx, "topic");
        assert_eq!(press(cx, "tab"), switch);
        set_branch(cx, "");
        assert_eq!(
            press(cx, "shift-tab"),
            branch,
            "Shift+Tab leaves the disabled Switch for the branch field"
        );
    }
}

#[cfg(test)]
mod composer_metrics_tests {
    use super::super::ComposerMetrics;
    use crate::views::tests::history_window;
    use crate::*;
    use core::prelude::v1::test;

    /// A composer exactly its least height keeps one line of its
    /// description at every scale, the default size and 18 pt, short or
    /// taller, with its heading or without: its rows are sums of
    /// device-pixel lengths, which at a fractional scale such as 1.2 come
    /// to a hair less than the line they hold, and counted with no slack the
    /// line rounded down to none, so the body scrolled where one line fit.
    #[gpui::test]
    async fn a_composer_its_least_height_keeps_one_line_at_every_scale(cx: &mut TestAppContext) {
        let (_fixture, _app, cx) = history_window(cx).await;
        let default_scale = cx.update(|window, _| window.scale_factor());
        let mut misses = Vec::new();
        for scale in [1., 1.2, 1.25, 1.5, 1.75, 2.] {
            cx.update(|window, _| window.set_scale_factor(scale));
            for text in [13, 18] {
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                cx.update(|window, _| {
                    for (short, heading) in
                        [(true, true), (true, false), (false, true), (false, false)]
                    {
                        let metrics = ComposerMetrics::new(short, heading, window);
                        let preferred = f32::from(metrics.description_least()) + 100.;
                        // The fields' other rows and the Description
                        // section's, each a whole number of device pixels.
                        for other in 0..200 {
                            for section in 20..60 {
                                let section = metrics.label + px(section as f32 / scale);
                                let rows =
                                    metrics.title_rows() + px(other as f32 / scale) + section;
                                let least = metrics.least(rows, section);
                                let field =
                                    metrics.description_field(least, rows, preferred, window);
                                if field.is_none() {
                                    misses.push((scale, text, short, heading, rows));
                                }
                            }
                        }
                    }
                });
            }
        }
        cx.update(|window, cx| {
            window.set_scale_factor(default_scale);
            appearance::apply_text_sizes(13, 12, window, cx)
        });
        assert!(
            misses.is_empty(),
            "{} of the least heights keep no line, the first {:?}",
            misses.len(),
            misses.first()
        );
    }
}

#[cfg(test)]
mod background_clone_tests {
    use crate::views::tests::{draw, history_window, settle};
    use crate::*;
    use core::prelude::v1::test;

    /// A clone that fails while another repository shows says so in the
    /// status line as one part, its destination's path whole: started from
    /// Projects into a folder whose name holds " · ", from a local folder
    /// that is not a repository, and left for the repository before Git
    /// answers, the status reads "Repository operation failed in <path>:
    /// <Git's report>", the repository's own error untouched, and in a
    /// 461 × 490 half tile, where it does not fit, the line keeps it whole
    /// up to its ellipsis rather than giving way at the separator inside
    /// the path. Set as a plain status, the line gave way there and read
    /// the path's head as if it were all of it.
    #[gpui::test]
    async fn a_clone_that_fails_in_the_background_keeps_its_path_one_part(cx: &mut TestAppContext) {
        let (fixture, app, cx) = history_window(cx).await;
        let folder = fixture.path().join("clones · b");
        let source = fixture.path().join("not a repository");
        std::fs::create_dir(&folder).unwrap();
        std::fs::create_dir(&source).unwrap();
        let destination = folder.join("copy");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.show_projects(window, cx);
                app.project_event(
                    &projects::ProjectEvent::Clone {
                        source: source.display().to_string(),
                        destination: destination.clone(),
                        options: gitturtle_core::CloneOptions::default(),
                    },
                    window,
                    cx,
                );
                app.return_from_page(window, cx);
            })
        });
        assert_eq!(
            app.read_with(cx, |app, _| app.page),
            AppPage::Repository,
            "the repository shows while Git clones"
        );
        // The clone answers on the operation executor, a thread of its own.
        app.read_with(cx, |app, _| app.operations.drain());
        settle(&app, cx).await;
        let (status, error) = app.read_with(cx, |app, _| {
            (app.status.clone(), app.operation_error_text())
        });
        let head = format!("Repository operation failed in {}: ", destination.display());
        assert!(
            status.starts_with(&head) && status.len() > head.len(),
            "the status says the clone failed, where and why: {status:?}"
        );
        assert_eq!(error, None, "the repository's own error says nothing");
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        let drawn =
            cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)));
        let line = cx.debug_bounds("status-line").expect("the status line");
        let need = cx.update(|window, _| {
            let weight = window.text_style().font_weight;
            crate::views::shaped_width(&status, appearance::ui_text(10.), weight, window)
        });
        assert!(
            need > line.size.width,
            "the status, {need:?} wide, does not fit the line {line:?}"
        );
        assert_eq!(
            drawn, status,
            "the line keeps the status whole up to its ellipsis, the path in it"
        );
        drop(fixture);
    }
}

#[cfg(test)]
mod filled_action_tests {
    use crate::views::tests::{
        draw, fixture_git, fixture_identity, history_window, painted_edges, painted_fills, settle,
    };
    use crate::*;
    use core::prelude::v1::test;

    /// A surface fills only the action its state leads to (decision,
    /// 2026-11-02). In Working Changes that is Commit, so Push there is the
    /// bordered secondary, edged in the toolkit's secondary edge (the
    /// dialog's), in the bounds it fills in History and with its icon and
    /// label where they were, full and compact, at 13 and 18 pt, in Midnight
    /// and Daylight. Working Changes drew Commit and Push as two filled
    /// primaries.
    #[gpui::test]
    async fn working_changes_fills_commit_alone_and_push_moves_nothing(cx: &mut TestAppContext) {
        let (fixture, app, cx) = history_window(cx).await;
        let worktree = fixture.path().join("narrow");
        let remote = fixture.path().join("remote.git");
        fixture_git(
            fixture.path(),
            &[
                "init",
                "--bare",
                "--quiet",
                "--initial-branch=main",
                remote.to_str().unwrap(),
            ],
        );
        fixture_git(&worktree, &["reset", "--hard", "--quiet"]);
        fixture_git(
            &worktree,
            &["remote", "add", "origin", remote.to_str().unwrap()],
        );
        fixture_git(
            &worktree,
            &["push", "--quiet", "--set-upstream", "origin", "main"],
        );
        fixture_identity(&worktree);
        std::fs::write(worktree.join("another.txt"), "another\n").unwrap();
        fixture_git(&worktree, &["add", "another.txt"]);
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        settle(&app, cx).await;
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.commit_title
                    .update(cx, |title, cx| title.set_value("Another", window, cx))
            })
        });
        let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
            cx.debug_bounds(selector)
                .unwrap_or_else(|| panic!("{selector} is drawn"))
        };
        let mut failures = Vec::new();
        for (window, compact) in [
            (size(px(1480.), px(980.)), false),
            (size(px(461.), px(400.)), true),
        ] {
            cx.simulate_resize(window);
            for text in [13, 18] {
                cx.update(|window, cx| appearance::apply_text_sizes(text, 12, window, cx));
                for theme in [
                    appearance::ThemeChoice::Midnight,
                    appearance::ThemeChoice::Daylight,
                ] {
                    let palette = theme.palette();
                    cx.update(|window, cx| palette.apply(palette.is_light(), Some(window), cx));
                    let at = format!("{} at {text} pt in {window:?}", theme.label());
                    let accent =
                        gpui_kit::Background::from(gpui_kit::Hsla::from(rgb(palette.accent)));

                    cx.update(|window, cx| app.update(cx, |app, cx| app.show_history(window, cx)));
                    settle(&app, cx).await;
                    draw(cx);
                    let filled = (bounds(cx, "push"), bounds(cx, "push/rest"));
                    // The compact Push is its icon's square, snapped to
                    // whole pixels.
                    assert_eq!(
                        (filled.0.size.width - appearance::ui_size(28.)).abs() < px(1.),
                        compact,
                        "{at}: compact {compact}: {filled:?}"
                    );
                    if !painted_fills(cx, "push").contains(&accent) {
                        failures.push(format!("{at}: History's Push is not filled"));
                    }

                    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
                    settle(&app, cx).await;
                    draw(cx);
                    let bordered = (bounds(cx, "push"), bounds(cx, "push/rest"));
                    if bordered != filled {
                        failures.push(format!("{at}: Push moved from {filled:?} to {bordered:?}"));
                    }
                    let fills = painted_fills(cx, "push");
                    if fills.contains(&accent) {
                        failures.push(format!("{at}: Working's Push is filled: {fills:?}"));
                    }
                    let edges = painted_edges(cx, "push");
                    if edges != [gpui_kit::Hsla::from(rgb(palette.dialog_edge()))] {
                        failures.push(format!("{at}: Working's Push edges {edges:?}"));
                    }
                    // A 400 px window scrolls the list and the composer
                    // together: Commit is painted where the body shows it.
                    cx.update(|_, cx| {
                        let scroll = app.read(cx).working_body.scroll().clone();
                        scroll.set_offset(point(px(0.), -scroll.max_offset().y));
                    });
                    draw(cx);
                    if !painted_fills(cx, "commit-staged").contains(&accent) {
                        failures.push(format!("{at}: Commit is not filled"));
                    }
                }
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        assert!(failures.is_empty(), "{}", failures.join("\n"));
        drop(fixture);
    }
}

#[cfg(test)]
mod git_actions_text_tests {
    use super::super::GIT_ACTIONS_TEXT_BUILT;
    use crate::native_accessibility::written;
    use crate::views::tests::{draw, history_window, hold_quiet_reads_for_test};
    use crate::*;
    use core::prelude::v1::test;

    /// The Git action bar builds its text only when what it shows changes
    /// ([`super::super::GitActionsInputs`]): frames at rest build none of it, where
    /// every frame formatted the edge's lines or the counts and their
    /// tooltip, Fetch's, Pull's and Push's tooltips and names, the operation
    /// in progress and the branch and target they name, and copied both
    /// Targets fields twice, only to draw the same text. A remote chosen in
    /// Targets, an upstream with counts, changed counts, another remote
    /// branch typed in Targets, a switched branch, a running write once it
    /// looks busy, an operation in progress and a detached HEAD each build
    /// it once, in the frame that shows them, and the bar draws the new
    /// lines, tooltips and names; a write that does not look busy yet shows
    /// nothing new and builds nothing, its end finds the text from before it
    /// kept, and the compact form, which draws the counts' and the actions'
    /// other forms, builds nothing either. What only the edge reads builds
    /// it once alone, the line following: a detached HEAD at another commit,
    /// a remote configured where Targets names none, and an unborn branch's
    /// first commit.
    #[gpui::test]
    async fn the_git_actions_build_their_text_only_when_what_they_show_changes(
        cx: &mut TestAppContext,
    ) {
        let (_fixture, app, cx) = history_window(cx).await;
        hold_quiet_reads_for_test(&app, cx);
        cx.simulate_resize(size(px(1480.), px(800.)));
        draw(cx);
        let built = || GIT_ACTIONS_TEXT_BUILT.with(std::cell::Cell::get);
        // The text built by frames at rest.
        let at_rest = |cx: &mut VisualTestContext| {
            let before = built();
            for _ in 0..3 {
                app.update(cx, |_, cx| cx.notify());
                draw(cx);
            }
            built() - before
        };
        // The text built by `update` and the frames that draw it.
        let builds =
            |cx: &mut VisualTestContext,
             update: &dyn Fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>)| {
                let before = built();
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        update(app, window, cx);
                        cx.notify()
                    })
                });
                draw(cx);
                built() - before
            };
        // Each change builds the text once, in the frame that draws it, and
        // frames at rest after it build none.
        let change =
            |what: &str,
             cx: &mut VisualTestContext,
             update: &dyn Fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>)| {
                assert_eq!(builds(cx, update), 1, "{what}: the text is built once");
                assert_eq!(at_rest(cx), 0, "{what}: and not again at rest");
            };
        fn status(app: &mut GitTurtle) -> &mut gitturtle_core::RepositoryStatus {
            Arc::make_mut(app.work_status.as_mut().expect("the status is read"))
        }
        let tooltip = |id: &str| {
            crate::views::CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get(id).cloned())
        };
        let actions = || ["fetch", "pull", "push"].map(|id| tooltip(id).unwrap_or_default());
        let summary = || {
            written::get("branch-sync-state").and_then(|line| line.node.value().map(str::to_owned))
        };
        let edge = || crate::empty_state::shown("branch-edge").map(|line| line.to_string());
        let explanation = || {
            written::get("branch-edge-line")
                .and_then(|line| line.node.description().map(str::to_owned))
        };
        assert_eq!(at_rest(cx), 0, "frames at rest build none of the text");
        assert_eq!(edge().as_deref(), Some("No remote"));
        assert_eq!(
            actions(),
            ["No configured remote selected · Check Targets"; 3],
            "no remote: each action says so"
        );

        change("a remote", cx, &|app, window, cx| {
            app.remotes.push(gitturtle_core::Remote {
                name: "origin".into(),
                url: "https://example.invalid/fixture.git".into(),
                push_url: "https://example.invalid/fixture.git".into(),
            });
            app.remote_name
                .update(cx, |input, cx| input.set_value("origin", window, cx));
            app.remote_branch
                .update(cx, |input, cx| input.set_value("main", window, cx));
        });
        assert_eq!(edge().as_deref(), Some("No upstream · Push sets one"));
        assert_eq!(
            actions(),
            [
                "Fetch from origin",
                "Pull origin/main into main · fast-forward only",
                "Push main to origin/main",
            ],
            "a remote: each action names its target"
        );

        change("an upstream with counts", cx, &|app, _, _| {
            let status = status(app);
            status.upstream = Some("origin/main".into());
            status.ahead = 2;
            status.behind = 1;
        });
        assert!(
            cx.debug_bounds("branch-edge-line").is_none(),
            "the counts take the edge's place"
        );
        assert_eq!(summary().as_deref(), Some("2 ahead, 1 behind"));
        assert_eq!(
            tooltip("branch-sync-state").as_deref(),
            Some("Compared with local origin/main. Fetch to update remote information.")
        );

        change("changed counts", cx, &|app, _, _| status(app).ahead = 3);
        assert_eq!(summary().as_deref(), Some("3 ahead, 1 behind"));

        change("another remote branch", cx, &|app, window, cx| {
            app.remote_branch
                .update(cx, |input, cx| input.set_value("  release ", window, cx));
        });
        assert_eq!(
            actions()[1..],
            [
                "Pull origin/release into main · fast-forward only",
                "Push main to origin/release",
            ],
            "another remote branch: Pull and Push name it, trimmed"
        );

        change("a switched branch", cx, &|app, _, _| {
            status(app).branch = Some("feature/x".into())
        });
        assert_eq!(
            actions()[1..],
            [
                "Pull origin/release into feature/x · fast-forward only",
                "Push feature/x to origin/release",
            ],
            "a switched branch: Pull and Push name it"
        );

        assert_eq!(
            builds(cx, &|app, _, _| app.operation_busy =
                Some("Fetching remote…")),
            0,
            "a write that does not look busy yet shows nothing new"
        );
        let before = built();
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.operation_shown().is_some()),
            "the write looks busy"
        );
        assert_eq!(
            built() - before,
            1,
            "a running write: the text is built once"
        );
        assert_eq!(at_rest(cx), 0, "a running write: and not again at rest");
        assert_eq!(actions(), ["Fetching remote…"; 3]);
        assert_eq!(
            builds(cx, &|app, _, _| app.operation_busy = None),
            0,
            "the write's end finds the text it had before"
        );
        assert_eq!(actions()[0], "Fetch from origin");

        change("an operation in progress", cx, &|app, _, _| {
            status(app).operation = Some("Merge".into())
        });
        let operation = cx
            .debug_bounds("git-operation-state")
            .expect("the bar draws the operation");
        change("another operation", cx, &|app, _, _| {
            status(app).operation = Some("Cherry-pick".into())
        });
        assert!(
            cx.debug_bounds("git-operation-state")
                .is_some_and(|wider| wider.size.width > operation.size.width),
            "the bar draws the new operation's words"
        );

        // The compact bar draws the counts' and the actions' other forms,
        // built with the rest.
        let before = built();
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        cx.simulate_resize(size(px(461.), px(490.)));
        draw(cx);
        assert_eq!(built(), before, "the compact form builds nothing");
        assert_eq!(
            tooltip("fetch").as_deref(),
            Some("Fetch · Fetch from origin"),
            "the compact Fetch leads its tooltip with its label"
        );
        assert_eq!(
            crate::views::COMPACT_LABELS
                .with(|names| names.borrow().get("push").cloned())
                .as_deref(),
            Some("Push: Push feature/x to origin/release")
        );
        assert_eq!(
            tooltip("branch-sync-state").as_deref(),
            Some(
                "3 ahead, 1 behind · Compared with local origin/main. Fetch to update remote information."
            ),
            "the compact counts lead their tooltip with the counts"
        );
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        cx.simulate_resize(size(px(1480.), px(800.)));
        draw(cx);

        let head = app.read_with(cx, |app, _| {
            app.work_status
                .as_ref()
                .and_then(|status| status.head.clone())
                .expect("the fixture's commit")
        });
        change("a detached HEAD", cx, &|app, _, _| {
            status(app).branch = None
        });
        assert_eq!(edge(), Some(format!("Detached at {}", &head[..7])));
        assert_eq!(
            explanation(),
            Some(format!(
                "HEAD is at commit {} with no branch. Create a branch here to keep new commits on it.",
                &head[..7]
            ))
        );
        assert_eq!(
            actions()[1..],
            ["Switch to a local branch before pulling or pushing"; 2],
            "a detached HEAD: Pull and Push say why they wait"
        );

        // The edge's own inputs, each changed alone: which commit a
        // detached HEAD is at, whether any remote is configured where
        // Targets names none of them, and whether the branch has a commit.
        let other = "0123456789abcdef0123456789abcdef01234567";
        change("detached at another commit", cx, &|app, _, _| {
            status(app).head = Some(other.into())
        });
        assert_eq!(edge(), Some(format!("Detached at {}", &other[..7])));

        change("an unborn branch with no remote", cx, &|app, window, cx| {
            let status = status(app);
            status.branch = Some("main".into());
            status.head = None;
            status.upstream = None;
            app.remotes.clear();
            app.remote_name
                .update(cx, |input, cx| input.set_value("elsewhere", window, cx));
        });
        assert_eq!(edge().as_deref(), Some("No remote"));

        change("a remote Targets does not name", cx, &|app, _, _| {
            app.remotes.push(gitturtle_core::Remote {
                name: "origin".into(),
                url: "https://example.invalid/fixture.git".into(),
                push_url: "https://example.invalid/fixture.git".into(),
            });
        });
        assert_eq!(
            edge().as_deref(),
            Some("No commits to push yet"),
            "a remote, though Targets names another: no longer No remote"
        );

        change("the branch's first commit", cx, &|app, _, _| {
            status(app).head = Some(head.clone())
        });
        assert_eq!(
            edge().as_deref(),
            Some("No upstream · Push sets one"),
            "a commit to push: no longer No commits to push yet"
        );
    }
}

#[cfg(test)]
mod draft_autosave_tests {
    use crate::{
        GitTurtle,
        operations::SerialExecutor,
        preferences::{CommitDraft, Preferences},
        workspace::REFUSED_SAVE_RETRY,
    };
    use gpui_kit::{Entity, TestAppContext, VisualTestContext, gpui};
    use std::path::Path;

    fn writer_answers(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
        app.read_with(cx, |app, _| app.preferences_writer.drain());
        cx.executor().run_until_parked();
    }

    fn typed(app: &Entity<GitTurtle>, worktree: &Path, title: &str, cx: &mut VisualTestContext) {
        let draft = CommitDraft {
            title: title.into(),
            description: String::new(),
        };
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.save_commit_draft(worktree.to_owned(), draft, window, cx)
            })
        });
        cx.executor().run_until_parked();
    }

    fn error(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Option<String> {
        app.read_with(cx, |app, _| app.draft_save_error.clone())
    }

    fn stored_title(worktree: &Path) -> Option<String> {
        Preferences::load()
            .commit_drafts
            .get(worktree)
            .map(|draft| draft.title.clone())
    }

    /// Typing saves the draft by itself, so a preference writer that is
    /// merely behind is not a failure: a queue other saves have filled
    /// refuses the save in silence and it asks again until the newest draft
    /// is stored, where a refusal once read as a failed save beneath the
    /// commit message and lost the last keystroke's save.
    #[gpui::test]
    async fn a_writer_that_is_behind_never_fails_a_draft_save(cx: &mut TestAppContext) {
        let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
        writer_answers(&app, cx);
        let worktree = fixture.path().join("worktree");

        let held = app.read_with(cx, |app, _| app.preferences_writer.hold_reached());
        let fillers: Vec<_> = (0..8)
            .map(|_| app.read_with(cx, |app, _| app.preferences_writer.submit(|| Ok(()))))
            .collect();
        for mut filler in fillers {
            assert!(matches!(filler.try_recv(), Ok(None)), "the queue fills");
        }
        typed(&app, &worktree, "Earlier title", cx);
        typed(&app, &worktree, "Newest title", cx);
        assert_eq!(error(&app, cx), None);
        // Still full: refused again, and still nothing to report.
        cx.executor().advance_clock(REFUSED_SAVE_RETRY);
        cx.executor().run_until_parked();
        assert_eq!(error(&app, cx), None);

        drop(held);
        writer_answers(&app, cx);
        assert_eq!(stored_title(&worktree), None, "only asking again brings it");
        cx.executor().advance_clock(REFUSED_SAVE_RETRY);
        cx.executor().run_until_parked();
        writer_answers(&app, cx);
        assert_eq!(
            stored_title(&worktree).as_deref(),
            Some("Newest title"),
            "the newest draft reaches the store"
        );
        assert_eq!(error(&app, cx), None);
    }

    /// A writer whose thread has stopped can never take the save, so asking
    /// again could not help: the composer says so.
    #[gpui::test]
    async fn a_stopped_writer_still_reports_a_draft_save(cx: &mut TestAppContext) {
        let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
        writer_answers(&app, cx);
        cx.update(|_, cx| {
            app.update(cx, |app, _| {
                app.preferences_writer = SerialExecutor::stopped("stopped");
            })
        });
        typed(&app, &fixture.path().join("worktree"), "Title", cx);
        let error = error(&app, cx).expect("the failure is reported");
        assert!(error.contains("Background executor"), "{error}");
    }
}

#[cfg(test)]
mod write_outcome_tests {
    use crate::native_accessibility::written;
    use crate::views::tests::{draw, fixture_git, fixture_git_output, history_window_from, settle};
    use crate::*;
    use core::prelude::v1::test;

    /// A `git fast-import` commit on `branch` adding `file`, marked `mark`,
    /// from `from` where it starts a branch.
    fn commit(branch: &str, mark: usize, from: Option<usize>, file: &str) -> String {
        let from = from.map_or(String::new(), |from| format!("from :{from}\n"));
        format!(
            "commit refs/heads/{branch}\nmark :{mark}\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{file}\n{from}M 100644 inline {file}.txt\ndata {}\n{file}\n\n",
            1_700_000_000 + mark,
            file.len(),
            file.len() + 1,
        )
    }

    /// An LFS download begins only once its write will run: with no
    /// repository the write returns before it is submitted, and begun
    /// before that return, the download stayed running for whoever asked,
    /// which waited for its end for good.
    #[gpui::test]
    async fn a_download_that_cannot_run_never_begins(cx: &mut gpui_kit::TestAppContext) {
        let fixture = tempfile::tempdir().unwrap();
        let repo = crate::tags::tests::tagged_repository(fixture.path());
        let (app, cx) = crate::tags::tests::window(cx, &repo);
        let target = gitturtle_core::LfsDownloadTarget {
            path: "flow.mmd".into(),
            blob_oid: None,
            pointer: b"version https://git-lfs.github.com/spec/v1\noid sha256:aa\nsize 1\n"
                .to_vec(),
        };
        let plan = gitturtle_core::LfsDownloadPlan::stand_in(target, "origin");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.repository = None;
                app.write_from(
                    gitturtle_core::WriteCommand::DownloadLfs(std::sync::Arc::new(plan)),
                    "Download object",
                    None,
                    window,
                    cx,
                );
            })
        });
        assert_eq!(
            app.read_with(cx, |app, _| (
                app.lfs_downloads.running(),
                app.operation_busy
            )),
            (None, None),
            "nothing runs, and no download is left running"
        );
    }

    /// A rebase in the app reports its outcome line alone, in the status
    /// line, its accessible value and the notice banner: Git writes each
    /// step's progress before it on one line, "Rebasing (1/3)\rRebasing
    /// (2/3)\rRebasing (3/3)\rSuccessfully rebased and updated
    /// refs/heads/main.", and a terminal leaves only the outcome
    /// (`gitturtle_core::GitRepository::execute`). QA-106e at 18 pt in a
    /// 461 × 490 half tile found the status reading "Rebasing (1/3)Rebasing
    /// (2/3)Rebasing (3/3)Successfully rebased…", the bar drawing
    /// "Rebasing (1/3) Reb…" and the banner wrapping all three steps before
    /// the outcome.
    #[gpui::test]
    async fn a_rebase_reports_its_outcome_without_its_progress(cx: &mut TestAppContext) {
        const OUTCOME: &str = "Successfully rebased and updated refs/heads/main.";
        let stream = [
            commit("main", 1, None, "base"),
            commit("side", 2, Some(1), "side"),
            commit("main", 3, None, "one"),
            commit("main", 4, None, "two"),
            commit("main", 5, None, "three"),
        ]
        .concat()
            + "done\n";
        let (fixture, app, cx) = history_window_from(cx, stream).await;
        let repository = fixture.path().join("narrow");
        fixture_git(&repository, &["reset", "--hard", "--quiet"]);
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        settle(&app, cx).await;
        let plan = app
            .read_with(cx, |app, _| app.repository.clone())
            .expect("a repository")
            .integration_plan("side")
            .expect("a plan to rebase onto side");
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.write(
                    gitturtle_core::WriteCommand::Integration(
                        gitturtle_core::IntegrationCommand::Rebase { plan },
                    ),
                    "Rebasing…",
                    window,
                    cx,
                )
            })
        });
        let rebase = app
            .update(cx, |app, _| app.operation_task.take())
            .expect("the rebase");
        rebase.await;
        settle(&app, cx).await;
        let log = fixture_git_output(&repository, &["log", "--format=%s"]);
        assert_eq!(
            String::from_utf8_lossy(&log.stdout),
            "three\ntwo\none\nside\nbase\n",
            "Git replayed three commits"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_notice.clone())
                .as_deref(),
            Some(OUTCOME),
            "the banner's text and accessible name"
        );
        for (points, width, height) in [(18, 461., 490.), (13, 1480., 973.)] {
            cx.update(|window, cx| appearance::apply_text_sizes(points, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            written::forget();
            draw(cx);
            let at = format!("{points} pt in {width} × {height}");
            let value =
                written::get("status-line").and_then(|line| line.node.value().map(str::to_owned));
            assert_eq!(
                value.as_deref(),
                Some(OUTCOME),
                "{at}: its accessible value"
            );
            let drawn =
                cx.update(|window, cx| app.update(cx, |app, cx| app.status_line_drawn(window, cx)));
            let kept = drawn.strip_suffix('…').unwrap_or(&drawn);
            assert!(
                !kept.is_empty() && OUTCOME.starts_with(kept),
                "{at}: the line draws the outcome, {drawn:?}"
            );
            if width > 1000. {
                assert_eq!(drawn, OUTCOME, "{at}: whole");
            }
            assert!(
                cx.debug_bounds("operation-notice-text").is_some(),
                "{at}: the banner is drawn"
            );
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }
}
