use super::*;
use ::core::prelude::v1::test;

/// " · unavailable" marks a tab while its repository cannot be opened
/// and clears once it opens: a tab opened on a folder that holds no
/// repository is marked, and opened again once one is there, it reads
/// as its name alone.
#[gpui::test]
async fn an_unavailable_tab_clears_once_its_repository_opens(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let arriving = fixture.path().join("arriving");
    let label = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let tab = &app.repository_tabs.tabs[1];
            (app.tab_label(tab).0, tab.error.is_some())
        })
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(arriving.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    assert_eq!(label(cx), ("arriving · unavailable".into(), true));
    crate::views::tests::fixture_repository(&arriving);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    settle_tab_test(&app, cx).await;
    assert_eq!(label(cx), ("arriving".into(), false), "opened, it clears");
}

/// Ends Git's search for a repository at `fixture`, the temporary
/// directory that holds the History window's repository, so that the
/// repository with its `.git` moved away is no repository, wherever the
/// temporary directory lies. Git looks for `.git` in each folder above
/// one that has none, and a folder inside a work tree opens that work
/// tree (`RepositorySession::open`): under a temporary directory inside a
/// checkout, as one under its `.local/` is, Refresh with the `.git` away
/// opened the checkout, 500 commits with no mark. Git refuses an invalid
/// `.git` file rather than look further up.
fn stop_discovery_at(fixture: &tempfile::TempDir) {
    std::fs::write(fixture.path().join(".git"), "no repository here\n").unwrap();
}

/// A tab's mark states its repository's current state: Refresh that
/// cannot open the repository, its `.git` moved away, marks the tab; a
/// quiet read the watcher asks for while it is still away keeps the
/// mark, and so does one that reads the working state but not History
/// (a branch naming a missing commit); once it reads whole, the next
/// quiet read clears the mark and the opening error the window and the
/// Projects page showed, and brings History back, as an explicit
/// Refresh does, so closing the last tab shows Projects without that
/// error. Only Refresh cleared it.
#[gpui::test]
async fn a_quiet_read_that_finds_the_repository_clears_its_tab_mark(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    stop_discovery_at(&fixture);
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let (git, away) = (root.join(".git"), root.join(".git-away"));
    let shown = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let tab = &app.repository_tabs.tabs[0];
            (
                app.tab_label(tab).0.ends_with(" · unavailable"),
                app.error.is_some(),
                app.commits.len(),
            )
        })
    };
    std::fs::rename(&git, &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(shown(cx), (true, true, 0), "Refresh cannot open it");
    quiet_read_landed(&app, cx);
    assert_eq!(
        shown(cx),
        (true, true, 0),
        "a quiet read that fails keeps it"
    );
    // Back, but with a branch naming a missing commit: the working state
    // reads, History does not, so the repository is not readable whole.
    std::fs::rename(&away, &git).unwrap();
    let broken = git.join("refs/heads/broken");
    std::fs::write(&broken, "1111111111111111111111111111111111111111\n").unwrap();
    quiet_read_landed(&app, cx);
    assert_eq!(
        shown(cx),
        (true, true, 0),
        "a quiet read whose History fails keeps it"
    );
    std::fs::remove_file(&broken).unwrap();
    quiet_read_landed(&app, cx);
    assert_eq!(
        shown(cx),
        (false, false, 1),
        "one that finds the repository clears it, History back"
    );
    // The Projects page's opening error went with it: closing the last
    // tab meets the person with no alert about the repository.
    let close = cx
        .debug_bounds("repository-tab-close-0")
        .expect("the tab's close button");
    cx.simulate_click(close.center(), gpui::Modifiers::default());
    crate::native_accessibility::written::forget();
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(app.read_with(cx, |app, _| app.page), AppPage::Projects);
    assert_eq!(
        crate::native_accessibility::written::announced_from("project-hub-error"),
        Vec::new(),
        "no stale opening error on Projects"
    );
}

/// A tab scoped to a branch is readable whole only once History reads
/// that branch: back, but with the branch gone, a quiet read finds the
/// working state and the branches but not the History the failed Open
/// cleared (`Retained`), so the mark and the opening error stay rather
/// than leave "No commits yet" with nothing to say why. Refresh opens
/// All history then.
#[gpui::test]
async fn a_quiet_read_whose_scope_vanished_keeps_the_tab_mark(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    stop_discovery_at(&fixture);
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::fixture_git(&root, &["branch", "topic"]);
    let topic = worker::Scope::Branch {
        name: "topic".into(),
        remote: false,
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open(
                root.clone(),
                Some(("topic".into(), topic.clone())),
                window,
                cx,
            )
        })
    });
    crate::views::tests::settle(&app, cx).await;
    let shown = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            let tab = &app.repository_tabs.tabs[0];
            (
                app.tab_label(tab).0.ends_with(" · unavailable"),
                app.error.is_some(),
                app.scope.as_ref().map(|scope| scope.1.clone()),
            )
        })
    };
    assert_eq!(
        shown(cx),
        (false, false, Some(topic.clone())),
        "scoped to topic"
    );
    let (git, away) = (root.join(".git"), root.join(".git-away"));
    std::fs::rename(&git, &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(
        shown(cx),
        (true, true, Some(topic.clone())),
        "Refresh cannot open it"
    );
    std::fs::rename(&away, &git).unwrap();
    crate::views::tests::fixture_git(&root, &["branch", "-D", "topic"]);
    quiet_read_landed(&app, cx);
    assert_eq!(
        shown(cx),
        (true, true, Some(topic)),
        "a quiet read whose scope vanished keeps it"
    );
    assert_eq!(app.read_with(cx, |app, _| app.commits.len()), 0);
}

/// The History fixture inside another work tree, with its `.git` moved
/// away and quiet reads held, so only the read a test asks for runs:
/// the window, its root, the enclosing root and how the first tab reads
/// once that read has landed: marked, on its own repository, with a
/// reason that names the enclosing repository, nothing of it shown.
async fn gone_inside_another(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    PathBuf,
    PathBuf,
) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let enclosing = enclosing_work_tree(fixture.path());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    (fixture, app, cx, root, enclosing)
}

/// Show latest reads the shown repository's latest history from its own
/// root and installs it in place: with the `.git` away inside another
/// work tree, it once installed the enclosing repository's history in
/// the tab. It now marks the tab and says why, as Refresh does.
#[gpui::test]
async fn show_latest_never_installs_the_enclosing_repository(cx: &mut TestAppContext) {
    let (_fixture, app, cx, root, enclosing) = gone_inside_another(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_latest_history(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Show latest");
}

/// Refresh in Changes reads the working state on the operation thread:
/// with the `.git` away inside another work tree, it once showed the
/// enclosing repository's status rows under the tab. It now marks the
/// tab and says why, as History's Refresh does, and shows none of them.
#[gpui::test]
async fn refresh_in_changes_never_shows_the_enclosing_status(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let enclosing = enclosing_work_tree(fixture.path());
    std::fs::write(fixture.path().join("enclosing.txt"), "changed\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.mode == WorkspaceMode::Working
            && app.repository_tabs.tabs[0].error.is_none()),
        "in Changes, readable"
    );
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh in Changes");
    assert!(
        app.read_with(cx, |app, _| app.working_rows.is_empty()),
        "no enclosing rows"
    );
}

/// With its `.git` gone and no repository enclosing its folder, Refresh
/// fails as any open of a folder that is not a repository does, and the
/// tab is marked with those reasons; the saved session keeps its path.
#[gpui::test]
async fn refresh_with_no_repository_found_says_the_folder_is_not_one(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_not_a_repository(&app, cx, &root, "Refresh");
    let saved = app.read_with(cx, |app, _| app.repository_tabs.saved());
    assert_eq!(saved.tabs[0].path.path(), root, "the saved path");
}

/// Show latest, with the tab's `.git` gone and no repository enclosing
/// its folder, marks the tab as Refresh does, with the reasons any
/// folder that is not a repository gets. It once left the tab unmarked,
/// its history still shown, under "Could not read local history: …".
#[gpui::test]
async fn show_latest_with_no_repository_found_marks_the_tab(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_latest_history(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_not_a_repository(&app, cx, &root, "Show latest");
}

/// Refresh in Changes, with its `.git` gone and no repository enclosing
/// its folder, marks the tab through its Open, which says the reasons
/// any folder that is not a repository gets; Refresh again in the
/// marked tab adds nothing beside them. It once said "Working tree: The
/// repository at … is gone. Git finds no repository there" above them.
#[gpui::test]
async fn refresh_in_changes_with_no_repository_found_says_only_why(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.mode == WorkspaceMode::Working
            && app.work_status.is_some()
            && app.repository_tabs.tabs[0].error.is_none()),
        "in Changes, readable"
    );
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    assert_not_a_repository(&app, cx, &root, "Refresh in Changes");
    assert_eq!(app.read_with(cx, |app, _| app.operation_error_text()), None);
    // The failed Open shows History; Changes again, and Refresh there.
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    let after = "Refresh in the marked tab's Changes";
    assert_not_a_repository(&app, cx, &root, after);
    app.read_with(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Working, "{after}: in Changes");
        assert_eq!(app.operation_error, None, "{after}: nothing beside it");
        assert!(app.work_status.is_none(), "{after}: no status");
    });
}

/// A marked tab's explicit Refresh in Changes states the reason that is
/// true now: marked with no repository found, once a work tree comes to
/// enclose its folder the mark names what Git now finds, in the words an
/// Open would use, and the window and Projects with it. The tab stays
/// on its own repository and in Changes, and opens nothing else. Where
/// nothing is found again, the mark goes back to those reasons. It once
/// kept the mark's old reason.
#[gpui::test]
async fn refresh_in_changes_states_the_marked_tab_s_current_reason(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    assert_not_a_repository(&app, cx, &root, "marked by Refresh");
    let projects = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, cx| {
            app.hub.read(cx).shown_error().map(str::to_owned)
        })
    };
    assert!(projects(cx).is_some(), "Projects says the same");
    let refresh_in_changes = async |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::settle(&app, cx).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::settle(&app, cx).await;
    };
    // Git starts finding another repository at the tab's folder. The
    // window's error follows the mark, whatever it said by then.
    let enclosing = enclosing_work_tree(fixture.path());
    cx.update(|_, cx| app.update(cx, |app, _| app.error = None));
    refresh_in_changes(cx).await;
    let after = "Refresh once Git finds another repository";
    assert_gone(&app, cx, 0, &root, &enclosing, after);
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert_eq!(shown.error, app.error, "{after}: the mark's reason");
        assert!(app.mode == WorkspaceMode::Working, "{after}: in Changes");
        assert_eq!(app.operation_error, None, "{after}: nothing beside it");
        assert_eq!(
            app.repository.as_ref().map(|repo| repo.path().to_owned()),
            Some(root.clone()),
            "{after}: its own repository, no other"
        );
    });
    assert_eq!(
        projects(cx),
        app.read_with(cx, |app, _| app.error.clone()),
        "{after}: Projects says the same"
    );

    // And back: nothing found again, the reasons a folder gets.
    std::fs::remove_dir_all(fixture.path().join(".git")).unwrap();
    refresh_in_changes(cx).await;
    assert_not_a_repository(&app, cx, &root, "Refresh once nothing is found again");
    app.read_with(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Working, "in Changes");
        assert_eq!(app.operation_error, None, "nothing beside it");
    });
}

/// A read that found a reason for a tab's mark lands to find the mark
/// gone, a quiet read having cleared it meanwhile: the read's own
/// failure still says what it did, and marks nothing. Lost with the
/// mark, nothing said why Changes had emptied.
#[gpui::test]
async fn a_marked_read_s_failure_says_what_it_did_once_the_mark_has_gone(cx: &mut TestAppContext) {
    let (_fixture, app, cx, _root) = settled_history_window(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.working_read_failed(
                worker::MarkedReadFailed {
                    reason: "the reason an Open gives".into(),
                    read: anyhow::anyhow!("the status read failed"),
                }
                .into(),
                window,
                cx,
            )
        })
    });
    assert_eq!(
        operation_error(&app, cx),
        Some("Working tree: the status read failed".into())
    );
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.tabs[0].error.is_none(), "no mark made");
        assert_eq!(app.error, None, "no reason shown");
    });
}

/// A quiet read the watcher asks for, with the tab's `.git` gone and no
/// repository enclosing its folder, reads the tab as Refresh reads it:
/// marked, with the reasons any folder that is not a repository gets,
/// and nothing beside them; a quiet read of the marked tab keeps that.
/// It once left the tab unmarked, its history still shown, under
/// "Local refresh:" and Git's own "not a git repository".
#[gpui::test]
async fn a_quiet_read_with_no_repository_found_marks_the_tab(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // The window's own first reads, the rescan the watcher's setup asks
    // for among them, land before the `.git` goes: one running across
    // the move reads the working state and then fails reading History.
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    assert_eq!(app.read_with(cx, |app, _| app.operation_error_text()), None);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|_, cx| app.update(cx, |app, _| app.automatic.hold_quiet_reads(false)));
    for after in ["a quiet read", "a quiet read of the marked tab"] {
        quiet_read_landed(&app, cx);
        crate::views::tests::settle(&app, cx).await;
        assert_not_a_repository(&app, cx, &root, after);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_error_text()),
            None,
            "{after}: nothing beside it"
        );
    }
}

/// Has the shown tab's quiet read fail with `error`, as its reply lands.
fn quiet_read_fails(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    error: impl Into<anyhow::Error>,
) {
    let error = error.into();
    cx.update(|window, cx| app.update(cx, |app, cx| app.quiet_read_failed(error, window, cx)));
}

/// A History window whose first reads have landed, quiet reads free to
/// start, and the root of its repository.
async fn settled_history_window(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    PathBuf,
) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| app.update(cx, |app, _| app.automatic.hold_quiet_reads(false)));
    (fixture, app, cx, root)
}

/// A quiet read that finds the marked tab's repository changed as it
/// reopened it, at its own path, writes no banner: the mark says it,
/// and such a banner once outlived the mark.
#[gpui::test]
async fn a_quiet_read_that_finds_it_changed_while_opening_writes_no_banner_beside_the_mark(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, _root, _third_git) = marked_by_a_swapped_git(cx).await;
    let (path, generation) = app.read_with(cx, |app, _| {
        (app.path.clone().expect("a repository"), app.generation)
    });
    quiet_read_fails(
        &app,
        cx,
        gitturtle_core::CoreError::ChangedWhileOpening {
            found: Some(path.clone()),
            path,
        },
    );
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(operation_error(&app, cx), None, "the mark says it");
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.tabs[0].error.is_some(), "still marked");
        assert_eq!(app.generation, generation, "a marked tab asks for no Open");
    });
}

/// The same read of an unmarked tab has no mark to say it: it keeps the
/// banner, which the next quiet read that succeeds takes away, and runs
/// no Open, which would leave Changes and cancel an open form for a
/// failure that may pass.
#[gpui::test]
async fn a_quiet_read_that_finds_it_changed_while_opening_keeps_the_banner_on_an_unmarked_tab(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, root) = settled_history_window(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    let generation = app.read_with(cx, |app, _| app.generation);
    quiet_read_fails(
        &app,
        cx,
        gitturtle_core::CoreError::ChangedWhileOpening {
            found: Some(root.clone()),
            path: root.clone(),
        },
    );
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(
        operation_error(&app, cx),
        Some(format!(
            "Local refresh: The repository at {} changed while it was opened. Open it again.",
            root.display()
        )),
        "nothing else says it"
    );
    app.read_with(cx, |app, _| {
        assert_eq!(app.generation, generation, "no Open");
        assert!(app.mode == WorkspaceMode::Working, "still in Changes");
        assert!(app.repository_tabs.tabs[0].error.is_none(), "not marked");
    });
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(operation_error(&app, cx), None, "the next good read");
}

/// The next quiet read that succeeds takes a "Local refresh:" banner
/// away, and a banner a write put in that slot, however it is worded,
/// stays: a passive read never clears a write's failure.
#[gpui::test]
async fn the_next_quiet_read_takes_only_its_own_banner(cx: &mut TestAppContext) {
    let (_fixture, app, cx, root) = settled_history_window(cx).await;
    let settle_read = async |app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
        quiet_read_landed(app, cx);
        crate::views::tests::settle(app, cx).await;
    };

    quiet_read_fails(&app, cx, anyhow::anyhow!("the read stopped"));
    let banner = "Local refresh: the read stopped".to_owned();
    assert_eq!(operation_error(&app, cx), Some(banner), "the banner");
    settle_read(&app, cx).await;
    assert_eq!(
        operation_error(&app, cx),
        None,
        "the next good read clears it"
    );

    // A write's failure in the same words stays, whichever read lands.
    let written = "Local refresh: a hook refused the commit".to_owned();
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.tab_operation_feedback(&root, None, Some(written.clone().into()), cx)
        })
    });
    settle_read(&app, cx).await;
    assert_eq!(
        operation_error(&app, cx),
        Some(written.clone()),
        "a write's stays"
    );
    quiet_read_fails(&app, cx, anyhow::anyhow!("the read stopped"));
    assert_eq!(
        operation_error(&app, cx),
        Some(written.clone()),
        "a read does not replace a write's failure"
    );
    settle_read(&app, cx).await;
    assert_eq!(
        operation_error(&app, cx),
        Some(written.clone()),
        "nor clear it"
    );

    // A write's failure over the read's banner stays too.
    cx.update(|_, cx| app.update(cx, |app, _| app.operation_error = None));
    quiet_read_fails(&app, cx, anyhow::anyhow!("the read stopped"));
    cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            app.tab_operation_feedback(&root, None, Some(written.clone().into()), cx)
        })
    });
    settle_read(&app, cx).await;
    assert_eq!(operation_error(&app, cx), Some(written), "over the banner");
}

/// A quiet read's banner draws the line core typed for its failure, its
/// report whole behind Details…, and the next good read takes that
/// failure by the whole of it: another failure with the same report and
/// a line of its own is not the banner this read wrote, and stays.
#[gpui::test]
async fn a_quiet_read_s_banner_keeps_its_summary_and_goes_by_its_whole_failure(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx, _root) = settled_history_window(cx).await;
    let report = "Local refresh: the whole report\nof what Git said";
    quiet_read_fails(
        &app,
        cx,
        gitturtle_core::CoreError::NotARepository {
            message: "the whole report\nof what Git said".into(),
            summary: Some("the line that says it".into()),
        },
    );
    app.read_with(cx, |app, _| {
        let shown = app.operation_error.as_ref().expect("the banner");
        assert_eq!(
            shown.banner().as_ref(),
            "Local refresh: the line that says it"
        );
        assert_eq!(&**shown, report, "its report whole");
    });
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            app.operation_error = Some(crate::views::OperationFailure::summarized(
                report.to_owned(),
                Some("a write's own line".to_owned()),
            ));
        })
    });
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        let shown = app.operation_error.as_ref().expect("not the read's banner");
        assert_eq!(shown.banner().as_ref(), "a write's own line");
    });
}

/// A banner left behind by a tab switch comes back with its tab and
/// still goes with that tab's next good read, whenever it lands.
#[gpui::test]
async fn a_local_refresh_banner_goes_with_its_tab(cx: &mut TestAppContext) {
    let (fixture, app, cx, _root) = settled_history_window(cx).await;
    let banner = "Local refresh: the read stopped".to_owned();
    quiet_read_fails(&app, cx, anyhow::anyhow!("the read stopped"));
    assert_eq!(
        operation_error(&app, cx),
        Some(banner.clone()),
        "the banner"
    );
    open_another_tab(&app, cx, &fixture.path().join("other")).await;
    assert_eq!(operation_error(&app, cx), None, "another tab's slot");
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    assert_eq!(operation_error(&app, cx), Some(banner), "back with its tab");
    // The switch starts the tab's rescan on the reader's thread, and the
    // watch it sets up on the operation thread asks for another as it
    // lands: both are waited for. `settle_tab_test` forgets a tab's quiet
    // reads as it ends, the banner they wrote among them: on a slow host
    // the rescan still read then, and was dropped with the banner it
    // would have taken.
    app.read_with(cx, |app, _| app.operations.drain());
    quiet_reads_landed(&app, cx);
    assert_eq!(
        operation_error(&app, cx),
        None,
        "its next good read clears it"
    );
}

/// A folder's permissions taken away until this drops, so a test that
/// takes them leaves a temporary directory that can be removed, however
/// it ends.
#[cfg(unix)]
struct DeniedFolder {
    path: PathBuf,
    mode: u32,
}

#[cfg(unix)]
impl DeniedFolder {
    fn new(path: &Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(path).unwrap().permissions().mode();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o000)).unwrap();
        Self {
            path: path.to_owned(),
            mode,
        }
    }
}

#[cfg(unix)]
impl Drop for DeniedFolder {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&self.path, std::fs::Permissions::from_mode(self.mode)).unwrap();
    }
}

/// Whether this process is denied a mode-000 folder: root enters one.
#[cfg(unix)]
fn denied_a_locked_folder() -> bool {
    let locked = tempfile::tempdir().unwrap();
    let denied = DeniedFolder::new(locked.path());
    let refused = std::fs::read_dir(locked.path()).is_err();
    drop(denied);
    refused
}

/// Which folder's permissions a test takes away.
#[cfg(unix)]
#[derive(Clone, Copy)]
enum Denied {
    /// The folder above the repository, so it cannot be reached.
    Parent,
    /// The repository's own folder, its metadata still readable from a
    /// parent that stays searchable.
    Repository,
}

#[cfg(unix)]
impl Denied {
    fn apply(self, fixture: &tempfile::TempDir, root: &Path) -> DeniedFolder {
        DeniedFolder::new(match self {
            Self::Parent => fixture.path(),
            Self::Repository => root,
        })
    }
}

/// A folder whose parent lost search permission, read by a quiet read,
/// could not be checked: the tab is not marked and keeps its history,
/// and the banner says the folder could not be read and why, never that
/// it is gone. Giving the permission back, the next read decides: it
/// once read as a folder gone, marked until that read.
#[cfg(unix)]
#[gpui::test]
async fn a_quiet_read_that_cannot_check_the_folder_marks_nothing(cx: &mut TestAppContext) {
    quiet_read_cannot_check(cx, Denied::Parent).await;
}

/// The repository's own folder denied says the same, its metadata still
/// readable: past a check of that alone, the failure came raw from
/// Git.
#[cfg(unix)]
#[gpui::test]
async fn a_quiet_read_of_a_denied_repository_folder_marks_nothing(cx: &mut TestAppContext) {
    quiet_read_cannot_check(cx, Denied::Repository).await;
}

#[cfg(unix)]
async fn quiet_read_cannot_check(cx: &mut TestAppContext, which: Denied) {
    if !denied_a_locked_folder() {
        return;
    }
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| app.update(cx, |app, _| app.automatic.hold_quiet_reads(false)));
    let shows = app.read_with(cx, |app, _| app.commits.len());
    assert!(shows > 0, "history shown");

    let denied = which.apply(&fixture, &root);
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert!(shown.error.is_none(), "nothing marked");
        assert!(!app.tab_label(shown).0.ends_with(" · unavailable"));
        assert_eq!(app.error, None, "no failed Open");
        assert_eq!(app.commits.len(), shows, "history stays");
        let banner = app.operation_error.clone().expect("the read says why");
        assert!(
            banner.starts_with(&format!("Local refresh: Could not read {}", root.display()))
                && banner.contains("Permission denied")
                && !banner.contains("gone"),
            "{banner}"
        );
    });

    drop(denied);
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert!(shown.error.is_none(), "unmarked");
        assert_eq!(app.commits.len(), shows, "history stays");
    });
}

/// An explicit Refresh that cannot check the folder fails as an Open:
/// the window says it could not be read, the tab keeps its state, marked
/// nothing new, and the next read that finds the folder decides, bringing
/// History back and taking the words with it.
#[cfg(unix)]
#[gpui::test]
async fn a_refresh_that_cannot_check_the_folder_marks_nothing_new(cx: &mut TestAppContext) {
    refresh_cannot_check(cx, Denied::Parent).await;
}

/// History's Refresh of the repository's own denied folder agrees with
/// the quiet read: it once failed raw past the metadata check and marked
/// the tab.
#[cfg(unix)]
#[gpui::test]
async fn a_refresh_of_a_denied_repository_folder_marks_nothing_new(cx: &mut TestAppContext) {
    refresh_cannot_check(cx, Denied::Repository).await;
}

#[cfg(unix)]
async fn refresh_cannot_check(cx: &mut TestAppContext, which: Denied) {
    if !denied_a_locked_folder() {
        return;
    }
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| app.update(cx, |app, _| app.automatic.hold_quiet_reads(false)));
    let shows = app.read_with(cx, |app, _| app.commits.len());
    assert!(shows > 0, "history shown");

    let denied = which.apply(&fixture, &root);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert!(shown.error.is_none(), "nothing marked");
        assert!(!app.tab_label(shown).0.ends_with(" · unavailable"));
        let error = app.error.clone().expect("the window says why");
        assert!(
            error.contains(&format!("Could not read {}", root.display()))
                && error.contains("Permission denied")
                && !error.contains("gone"),
            "{error}"
        );
    });

    drop(denied);
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.tabs[0].error.is_none(), "unmarked");
        assert_eq!(app.error, None, "the read found it");
        assert_eq!(app.commits.len(), shows, "History back");
    });
}

/// A Refresh in Changes that cannot check the folder, its parent's
/// search permission lost, fails its working read as
/// `gitturtle_core::CouldNotCheck` and leaves no status and no read
/// running: nothing claims a branch or a detached HEAD, the picker
/// saying the failure and the way back
/// (`GitTurtle::working_status_not_read`). The picker, Fetch, Pull, Push
/// and the composer fell to "Detached HEAD" while Changes said "Changes
/// unavailable". With the permission back, Refresh reads the branch
/// again.
#[cfg(unix)]
#[gpui::test]
async fn a_refresh_in_changes_that_cannot_check_the_folder_claims_no_branch(
    cx: &mut TestAppContext,
) {
    if !denied_a_locked_folder() {
        return;
    }
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    // Tall enough for the composer's full form, with its branch line.
    cx.simulate_resize(size(px(1280.), px(1200.)));
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let picker = || crate::branch_actions::PICKER_LABEL.with(|label| label.borrow().clone());
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(picker().as_deref(), Some("main"), "read");

    let denied = Denied::Parent.apply(&fixture, &root);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert!(!app.shown_tab_unavailable(), "nothing marked");
        assert!(app.working_status_not_read(), "no status, no read running");
    });
    crate::views::tests::assert_claims_no_branch(
        &app,
        cx,
        &format!("Working tree: Could not read {}", root.display()),
        "a folder that cannot be checked",
    );

    drop(denied);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_eq!(picker().as_deref(), Some("main"), "read again");
}

/// A marked tab's navigation lists no branch, worktree or count read
/// before the mark: in each mode it says what the mark says, as the
/// header does, with the mark's way back in its tooltip, and its keys
/// open nothing on what it no longer lists. It listed "LOCAL BRANCHES 1"
/// over "main", of a repository the tab can no longer open, and Shift
/// F10 opened that branch's actions. A Refresh that finds the
/// repository again lists them again.
#[gpui::test]
async fn a_marked_tab_s_navigation_lists_nothing_from_before(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let local = "nav-section/LOCAL BRANCHES/1";
    // Shift F10 on the branch row, which opens its actions where it is
    // listed; the menu, if any, is put away again.
    let manage = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.nav_cursor =
                    (app.nav_rows.iter()).position(|row| matches!(row, NavRow::Branch(..)));
                window.focus(&app.nav_focus, cx);
                cx.notify();
            })
        });
        draw(cx);
        cx.simulate_keystrokes("shift-f10");
        draw(cx);
        app.update(cx, |app, _| app.nav_menu.take().is_some())
    };
    draw(cx);
    assert!(
        cx.debug_bounds(local).is_some(),
        "the count before the mark"
    );
    assert!(
        cx.debug_bounds("navigation-unavailable").is_none(),
        "nothing to say before the mark"
    );
    assert!(manage(cx), "Shift F10 opens the branch's actions");

    let away = fixture.path().join("git-away");
    std::fs::rename(root.join(".git"), &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    assert!(
        app.read_with(cx, |app, _| !app.branches.is_empty()),
        "the branches read before the mark are kept"
    );
    assert!(!manage(cx), "Shift F10 opens nothing from before");
    for (mode, line) in [
        (NavMode::Local, "Branches unavailable"),
        (NavMode::Remote, "Remote branches unavailable"),
        (NavMode::Worktrees, "Worktrees unavailable"),
    ] {
        app.update(cx, |app, cx| {
            app.nav_mode = mode;
            app.rebuild_navigation(cx);
            cx.notify();
        });
        draw(cx);
        assert!(
            cx.debug_bounds("navigation-unavailable").is_some(),
            "{line}: said"
        );
        assert_eq!(
            crate::empty_state::shown("navigation-unavailable").as_deref(),
            Some(line),
            "{line}: its words"
        );
        let way_back = crate::native_accessibility::written::get("navigation-unavailable-line")
            .and_then(|line| line.node.description().map(str::to_owned));
        assert_eq!(
            way_back.as_deref(),
            Some(crate::branch_actions::UNAVAILABLE_WAY_BACK),
            "{line}: the mark's way back"
        );
        for row in ["nav-row-0", "nav-row-1", "nav-row-2"] {
            assert!(cx.debug_bounds(row).is_none(), "{line}: {row} not listed");
        }
        for section in [
            local,
            "nav-section/REMOTE BRANCHES/0",
            "nav-section/WORKTREES/1",
        ] {
            assert!(cx.debug_bounds(section).is_none(), "{line}: {section}");
        }
    }
    app.update(cx, |app, cx| {
        app.nav_mode = NavMode::Local;
        app.rebuild_navigation(cx);
        cx.notify();
    });

    std::fs::rename(&away, root.join(".git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    assert!(
        !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "unmarked"
    );
    assert!(cx.debug_bounds(local).is_some(), "listed again");
    assert!(cx.debug_bounds("navigation-unavailable").is_none());
}

/// A branch's menu open as the tab's mark lands closes, as a resize
/// closes it (`GitTurtle::close_menus_for_the_mark`): no menu is drawn,
/// focus moves from it to the mark's way back, the navigation's
/// Refresh, the keyboard hint goes and the tree is named by its line and
/// the way back. It was hidden, never closed: focus stayed on a menu no
/// frame drew, Escape doing nothing, the hint still offered the tree's
/// keys, and as the mark cleared the menu came back, still focused,
/// with its actions on the branch from before. The mark clearing brings
/// no menu back.
#[gpui::test]
async fn a_branch_menu_open_as_the_mark_lands_closes_to_the_way_back(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let tree_name = || {
        crate::native_accessibility::written::get("repository-navigation")
            .and_then(|tree| tree.node.label().map(str::to_owned))
    };
    // Wide enough for the keyboard hint below the tree.
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let panels = app.read_with(cx, |app, _| app.history_panels.clone());
    cx.update(|window, cx| {
        panels.update(cx, |panels, cx| {
            panels.resize_panel(0, px(320.), window, cx)
        })
    });
    draw(cx);
    assert!(
        cx.debug_bounds("navigation-hint").is_some(),
        "the keyboard hint at rest"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.nav_cursor =
                (app.nav_rows.iter()).position(|row| matches!(row, NavRow::Branch(..)));
            window.focus(&app.nav_focus, cx);
            cx.notify();
        })
    });
    draw(cx);
    cx.simulate_keystrokes("shift-f10");
    draw(cx);
    assert!(
        cx.debug_bounds("navigation-menu-overlay").is_some(),
        "the branch's menu is drawn"
    );
    assert!(
        cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus is in it"
    );

    // As a quiet read finds the repository gone (`tab_repository_gone`).
    let away = fixture.path().join("moved-away");
    std::fs::rename(root.join(".git"), &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    assert!(
        app.read_with(cx, |app, _| app.nav_menu.is_none()),
        "the menu is closed"
    );
    assert!(
        cx.debug_bounds("navigation-menu-overlay").is_none(),
        "no menu is drawn"
    );
    assert!(
        cx.debug_bounds("navigation-refresh").is_some(),
        "the way back is drawn"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).mark_way_back.is_focused(window)),
        "focus is on the way back"
    );
    assert!(
        cx.debug_bounds("navigation-hint").is_none(),
        "no hint offers the tree's keys"
    );
    assert_eq!(
        tree_name(),
        Some(format!(
            "Branches unavailable. {}",
            crate::branch_actions::UNAVAILABLE_WAY_BACK
        )),
        "the tree's name gives the line and the way back, in the mark's words"
    );

    std::fs::rename(&away, root.join(".git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    assert!(
        !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "unmarked"
    );
    assert!(
        cx.debug_bounds("nav-section/LOCAL BRANCHES/1").is_some(),
        "the branches listed again"
    );
    assert!(
        app.read_with(cx, |app, _| app.nav_menu.is_none())
            && cx.debug_bounds("navigation-menu-overlay").is_none(),
        "no menu comes back"
    );
    assert!(
        cx.debug_bounds("navigation-hint").is_some(),
        "the hint is back"
    );
}

/// A button's menu open as the tab's mark lands closes too, as a resize
/// closes it, focus moving from it to the mark's way back: here the
/// branch picker's, which on a marked tab offers no menu. It stayed
/// open over the "Unavailable" picker, its items acting on the branches
/// from before.
#[gpui::test]
async fn a_button_menu_open_as_the_mark_lands_closes_to_the_way_back(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    const ITEM: &str = "menu-item: Find or create a branch… · MenuItem";
    draw(cx);
    let picker = cx
        .debug_bounds("current-branch")
        .expect("the branch picker");
    cx.simulate_click(picker.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(
        cx.debug_bounds(ITEM).is_some(),
        "the picker's menu is drawn"
    );
    assert!(
        cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus is in it"
    );

    let away = fixture.path().join("moved-away");
    std::fs::rename(root.join(".git"), &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    assert!(cx.debug_bounds(ITEM).is_none(), "the menu is closed");
    assert!(
        !cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus left it"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).mark_way_back.is_focused(window)),
        "focus is on the way back"
    );

    std::fs::rename(&away, root.join(".git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    assert!(
        !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "unmarked"
    );
    assert!(cx.debug_bounds(ITEM).is_none(), "no menu comes back");
}

/// Focus in Settings' Name as a quiet read finds the repository gone
/// goes on to the mark's way back, the navigation's Refresh, once the
/// Open that read asks for marks the tab, and takes it there once: the
/// Open's return to History gave it to the list the marked tab draws
/// empty, where a key does nothing, since a marked tab's Name and Email
/// leave the Tab order (decided 2026-11-14).
#[gpui::test]
async fn a_marked_tab_s_way_back_takes_focus_from_a_settings_identity_field(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Focus events carry focus paths only in an active window.
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    settle(&app, cx).await;
    let (name, way_back, list) = app.read_with(cx, |app, cx| {
        (
            app.identity_name_for_test().focus_handle(cx),
            app.mark_way_back.clone(),
            app.focus.clone(),
        )
    });
    cx.update(|window, cx| window.focus(&name, cx));
    draw(cx);
    // Every control focus comes to, in order, as a screen reader says it.
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
    let _listening = cx.update(|window, cx| {
        [(list, "the list"), (way_back.clone(), "the way back")].map(|(handle, name)| {
            let heard = heard.clone();
            window.on_focus_in(&handle, cx, move |_, _| heard.borrow_mut().push(name))
        })
    });

    let away = fixture.path().join("moved-away");
    std::fs::rename(root.join(".git"), &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    assert!(
        cx.debug_bounds("navigation-refresh").is_some(),
        "the way back is drawn"
    );
    assert!(
        cx.update(|window, _| way_back.is_focused(window)),
        "focus is on the way back"
    );
    let heard = heard.borrow().clone();
    assert_eq!(
        (
            heard.iter().filter(|name| **name == "the way back").count(),
            heard.last().copied()
        ),
        (1, Some("the way back")),
        "the way back is said once, last: {heard:?}"
    );
    std::fs::rename(&away, root.join(".git")).unwrap();
}

/// A row's right-click menu open as the tab's mark lands closes, focus
/// moving from it to the mark's way back: here a commit's in History,
/// whose row the marked tab no longer draws, the menu going with it.
/// Before the mark's close, focus the menu held never reached the way
/// back.
#[gpui::test]
async fn a_right_click_menu_open_as_the_mark_lands_closes_to_the_way_back(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    const ITEM: &str = "menu-item: Revert this commit… · MenuItem";
    draw(cx);
    let row = cx.debug_bounds("history-row-0").expect("a commit row");
    let pointer = point(row.left() + px(16.), row.center().y);
    cx.simulate_mouse_move(pointer, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(
        pointer,
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    cx.simulate_mouse_up(
        pointer,
        gpui::MouseButton::Right,
        gpui::Modifiers::default(),
    );
    cx.executor().run_until_parked();
    draw(cx);
    draw(cx);
    assert!(
        cx.debug_bounds(ITEM).is_some(),
        "the commit's menu is drawn"
    );
    assert!(
        cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus is in it"
    );

    let away = fixture.path().join("moved-away");
    std::fs::rename(root.join(".git"), &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    assert!(cx.debug_bounds(ITEM).is_none(), "the menu is closed");
    assert!(
        !cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus left it"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).mark_way_back.is_focused(window)),
        "focus is on the way back"
    );
}

/// The Linux Main Menu open as the tab's mark lands closes too, by the
/// mark's close itself, the one every tab change uses
/// (`GitTurtle::close_menus_for_the_mark`), and focus moves from it to
/// the mark's way back, the navigation's Refresh, never back to the
/// list it opened from: opened for the repository read before the mark,
/// its items acted on that repository. The mark clearing brings no menu
/// back.
#[cfg(target_os = "linux")]
#[gpui::test]
async fn the_main_menu_open_as_the_mark_lands_closes_to_the_way_back(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    let quick = crate::command_palette::COMMANDS
        .iter()
        .find(|spec| spec.id == crate::command_palette::CommandId::QuickOpen)
        .expect("Quick Open is a command")
        .label;
    let drawn = |cx: &mut VisualTestContext| {
        ["MenuItem", "MenuItem disabled"].iter().any(|role| {
            cx.debug_bounds(format!("menu-item: {quick} · {role}").leak())
                .is_some()
        })
    };
    let list = app.read_with(cx, |app, _| app.focus.clone());
    cx.update(|window, cx| list.focus(window, cx));
    draw(cx);
    let trigger = cx.debug_bounds("main-menu").expect("the Main Menu button");
    cx.simulate_click(trigger.center(), gpui::Modifiers::default());
    draw(cx);
    assert!(drawn(cx), "the Main Menu is drawn");
    assert!(
        cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus is in it"
    );

    let dismissed = crate::native_accessibility::tab_dismissals();
    let away = fixture.path().join("moved-away");
    std::fs::rename(root.join(".git"), &away).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    assert!(!drawn(cx), "the Main Menu is closed");
    assert!(
        crate::native_accessibility::tab_dismissals() > dismissed,
        "closed by the mark's close itself"
    );
    assert!(
        !cx.update(|window, _| crate::native_accessibility::focus_in_menu(window)),
        "focus left it"
    );
    assert!(
        cx.update(|window, cx| app.read(cx).mark_way_back.is_focused(window)),
        "focus is on the way back"
    );
    assert!(
        !cx.update(|window, _| list.is_focused(window)),
        "not back on the list it opened from"
    );

    std::fs::rename(&away, root.join(".git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle(&app, cx).await;
    draw(cx);
    assert!(
        !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "unmarked"
    );
    assert!(!drawn(cx), "no menu comes back");
}

/// Refresh pressed under "Branches unavailable" on a tab its read leaves
/// marked gives focus back to that Refresh, whether Return presses it,
/// held with its repeats marked held and, as X11 sends them, fresh, the
/// pointer while it holds focus or the Refresh shortcut there, and so
/// does the Refresh shortcut on the rail's Open repository, the way back
/// where the rail stands in the navigation's place
/// (`GitTurtle::return_to_the_way_back`). Open's return to History took
/// focus to the list the marked tab draws empty, where Return again did
/// nothing.
#[gpui::test]
async fn a_refresh_that_leaves_the_tab_marked_gives_focus_back_to_the_way_back(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    draw(cx);
    std::fs::rename(root.join(".git"), fixture.path().join("moved-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    let (way_back, list) =
        app.read_with(cx, |app, _| (app.mark_way_back.clone(), app.focus.clone()));
    let refresh_keys = crate::shortcuts::resolve_key("primary-r", cfg!(target_os = "macos"));
    // GPUI presses a focused Button as Return comes up.
    let enter = |cx: &mut VisualTestContext, is_held: bool| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let release = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
    };
    for (route, way) in [
        ("Return", "navigation-refresh"),
        ("a held Return", "navigation-refresh"),
        ("the pointer", "navigation-refresh"),
        ("the shortcut", "navigation-refresh"),
        ("the shortcut", "rail-open"),
    ] {
        if way == "rail-open" {
            cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_sidebar(window, cx)));
            draw(cx);
        }
        assert!(cx.debug_bounds(way).is_some(), "{route} on {way}: drawn");
        cx.update(|window, cx| window.focus(&way_back, cx));
        draw(cx);
        let before = app.read_with(cx, |app, _| app.generation);
        match route {
            "Return" => {
                enter(cx, false);
                release(cx);
            }
            "a held Return" => {
                enter(cx, false);
                enter(cx, true);
                enter(cx, true);
                enter(cx, false);
                enter(cx, false);
                release(cx);
            }
            "the pointer" => {
                let bounds = cx.debug_bounds(way).expect(way);
                cx.simulate_click(bounds.center(), gpui::Modifiers::default());
            }
            _ => cx.simulate_keystrokes(&refresh_keys),
        }
        settle(&app, cx).await;
        draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.generation) > before,
            "{route} on {way}: the repository is read again"
        );
        assert!(
            app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "{route} on {way}: still marked"
        );
        assert!(
            cx.update(|window, _| way_back.is_focused(window)),
            "{route} on {way}: focus is back on the way back"
        );
        assert!(
            !cx.update(|window, _| list.is_focused(window)),
            "{route} on {way}: not on the empty list"
        );
    }
}

/// Refresh pressed on a marked tab's way back keeps focus there for the
/// whole read, never passing through the commit list the tab draws
/// empty (`GitTurtle::open_keeps_the_way_back`), by Return, the pointer
/// and the Refresh shortcut on the navigation's Refresh and the
/// shortcut on the rail's Open repository: every frame of the held read
/// draws focus on the way back and nothing else takes focus, so a
/// screen reader says "Refresh" once. A read that clears the mark gives
/// focus to the list as the Refresh goes. Open's return to History took
/// focus to the list at once, and only the read's end brought it back.
#[gpui::test]
async fn a_marked_tab_s_refresh_keeps_focus_for_its_whole_read(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Focus events carry focus paths only in an active window.
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    draw(cx);
    let moved = fixture.path().join("moved-away");
    std::fs::rename(root.join(".git"), &moved).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    let (way_back, list) =
        app.read_with(cx, |app, _| (app.mark_way_back.clone(), app.focus.clone()));
    // Every control focus comes to, in order, from the press on.
    let heard = std::rc::Rc::new(std::cell::RefCell::new(Vec::<&str>::new()));
    let _listening = cx.update(|window, cx| {
        [
            (list.clone(), "the list"),
            (way_back.clone(), "the way back"),
        ]
        .map(|(handle, name)| {
            let heard = heard.clone();
            window.on_focus_in(&handle, cx, move |_, _| heard.borrow_mut().push(name))
        })
    });
    let refresh_keys = crate::shortcuts::resolve_key("primary-r", cfg!(target_os = "macos"));
    let press = |cx: &mut VisualTestContext, route: &str, way: &'static str| match route {
        "Return" => {
            cx.simulate_event(gpui::KeyDownEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
                is_held: false,
                prefer_character_input: false,
            });
            cx.simulate_event(gpui::KeyUpEvent {
                keystroke: gpui::Keystroke::parse("enter").unwrap(),
            });
        }
        "the pointer" => {
            let bounds = cx.debug_bounds(way).expect(way);
            cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        }
        _ => cx.simulate_keystrokes(&refresh_keys),
    };
    // Draws the held read's frames, each with focus on the way back.
    let held_frames = |cx: &mut VisualTestContext, when: &str| {
        for frame in 0..3 {
            draw(cx);
            assert!(
                app.read_with(cx, |app, _| app.loading.is_some()),
                "{when}: the read is held"
            );
            assert_eq!(
                drawn_focus(&app, cx),
                Some(way_back.clone()),
                "{when}: frame {frame} of the read draws focus on the way back"
            );
        }
    };
    for (route, way) in [
        ("Return", "navigation-refresh"),
        ("the pointer", "navigation-refresh"),
        ("the shortcut", "navigation-refresh"),
        ("the shortcut", "rail-open"),
    ] {
        let when = format!("{route} on {way}");
        if way == "rail-open" {
            cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_sidebar(window, cx)));
            draw(cx);
        }
        assert!(cx.debug_bounds(way).is_some(), "{when}: drawn");
        cx.update(|window, cx| window.focus(&way_back, cx));
        draw(cx);
        heard.borrow_mut().clear();
        let before = app.read_with(cx, |app, _| app.generation);
        let held = hold_reads(&app, cx);
        press(cx, route, way);
        assert!(
            app.read_with(cx, |app, _| app.generation) > before,
            "{when}: the repository is read again"
        );
        held_frames(cx, &when);
        drop(held);
        settle(&app, cx).await;
        draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "{when}: still marked"
        );
        assert_eq!(
            drawn_focus(&app, cx),
            Some(way_back.clone()),
            "{when}: focus stays on the way back"
        );
        assert_eq!(
            *heard.borrow(),
            Vec::<&str>::new(),
            "{when}: focus never moved, so Refresh is said once"
        );
    }

    // Found again, the read clears the mark and its way back with it.
    cx.update(|window, cx| app.update(cx, |app, cx| app.toggle_sidebar(window, cx)));
    draw(cx);
    std::fs::rename(&moved, root.join(".git")).unwrap();
    cx.update(|window, cx| window.focus(&way_back, cx));
    draw(cx);
    heard.borrow_mut().clear();
    let held = hold_reads(&app, cx);
    press(cx, "Return", "navigation-refresh");
    held_frames(cx, "Return on a tab found again");
    drop(held);
    settle(&app, cx).await;
    draw(cx);
    assert!(
        !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "unmarked"
    );
    assert!(
        cx.debug_bounds("navigation-refresh").is_none(),
        "the way back goes with the mark"
    );
    assert_eq!(
        drawn_focus(&app, cx),
        Some(list.clone()),
        "focus goes to the list the read fills"
    );
    assert_eq!(*heard.borrow(), ["the list"], "once, as the read ends");
    assert_eq!(
        app.read_with(cx, |app, _| app.repository_tabs.open_focus),
        OpenFocus::Elsewhere,
        "the Open's focus is forgotten as it succeeds"
    );
}

/// The navigation's Refresh under the mark's line says why a running
/// write refuses it, as the other refused controls do
/// (`refusing_with_reason`): announced unavailable at once, and dimmed
/// with the busy reason in its tooltip once the write looks busy, or at
/// once as a press is refused. A press refused as it begins stays
/// refused for its whole press (`GitTurtle::way_back_key_down`,
/// `GitTurtle::way_back_pointer_down`): Return held, its repeats marked
/// held and, as X11 sends them, fresh, through the write's end reads
/// nothing as it comes up, and nor does the pointer's release after the
/// write; the next press reads the repository again. It was drawn
/// enabled, its tooltip only its name and shortcut, a press doing
/// nothing, and a Return held through the write's end refreshed as it
/// came up.
#[gpui::test]
async fn a_marked_tab_s_refresh_says_why_a_write_refuses_its_whole_press(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    use crate::workspace::refusals::{self, Refusal};
    const KEY: &str = "navigation-refresh";
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    draw(cx);
    std::fs::rename(root.join(".git"), fixture.path().join("moved-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    let way_back = app.read_with(cx, |app, _| app.mark_way_back.clone());
    let generation = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.generation);
    let busy = |cx: &mut VisualTestContext, write: Option<&'static str>| {
        app.update(cx, |app, _| app.operation_busy = write);
        draw(cx);
    };
    let looks_busy = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.busy_shown());
    let enter = |cx: &mut VisualTestContext, is_held: bool| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let release = |cx: &mut VisualTestContext| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse("enter").unwrap(),
        });
        draw(cx);
    };
    let shortcut = crate::shortcuts::label(crate::shortcuts::ShortcutId::Refresh);
    let refusal = |announced, dimmed| Some(Refusal { announced, dimmed });
    assert_eq!(refusals::get(KEY), refusal(false, false), "offered at rest");
    assert_eq!(
        refusals::tooltip(KEY).as_deref(),
        Some(format!("Refresh · {shortcut}").as_str())
    );

    busy(cx, Some("Fetching…"));
    assert_eq!(
        refusals::get(KEY),
        refusal(true, false),
        "a write refuses it at once, dimmed only once it looks busy"
    );
    cx.update(|window, cx| window.focus(&way_back, cx));
    draw(cx);
    let before = generation(cx);
    enter(cx, false);
    assert!(
        looks_busy(cx),
        "a refused Return shows the busy look at once"
    );
    assert_eq!(refusals::get(KEY), refusal(true, true), "dimmed at once");
    assert_eq!(
        refusals::tooltip(KEY).as_deref(),
        Some(format!("Refresh · {} · {shortcut}", crate::workspace::BUSY_REASON).as_str()),
        "its tooltip says why"
    );
    for is_held in [true, true, false, false] {
        enter(cx, is_held);
    }
    busy(cx, None);
    assert_eq!(
        refusals::get(KEY),
        refusal(false, false),
        "offered again as the write ends"
    );
    for is_held in [true, false] {
        enter(cx, is_held);
    }
    release(cx);
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before,
        "the refused Return reads nothing as it comes up after the write"
    );
    assert!(
        cx.update(|window, _| way_back.is_focused(window)),
        "focus stays on Refresh"
    );
    enter(cx, false);
    release(cx);
    settle(&app, cx).await;
    assert!(
        generation(cx) > before,
        "the next Return reads the repository again"
    );

    busy(cx, Some("Fetching…"));
    let before = generation(cx);
    let center = cx.debug_bounds(KEY).expect("the Refresh").center();
    cx.simulate_mouse_move(center, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    assert!(
        looks_busy(cx),
        "a refused click shows the busy look at once"
    );
    assert_eq!(refusals::get(KEY), refusal(true, true), "dimmed at once");
    busy(cx, None);
    cx.simulate_mouse_up(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before,
        "the refused click reads nothing as it comes up after the write"
    );
    cx.simulate_click(center, gpui::Modifiers::default());
    settle(&app, cx).await;
    assert!(
        generation(cx) > before,
        "the next click reads the repository again"
    );
}

/// A press of the marked tab's Refresh refused as it began ends as
/// FU45-A5's rule ends a refused press (`GitTurtle::way_back_key_down`,
/// `GitTurtle::way_back_pointer_down`): a key's at its key-up or as focus
/// moves to another control inside the window, never as the window goes
/// inactive, so a Return held through an X11 keyboard grab and the
/// write's end presses nothing with its next repeat or its key-up; a
/// key's refuses no click, so with its key-up lost outside the window a
/// click after the write reads once, and the lost key-up costs one key
/// press at most; a key going down never ends the pointer's, so the
/// pointer's release over the Refresh after the write presses nothing
/// though a letter was typed meanwhile; and the pointer's ends as it
/// comes up, off the Refresh as well as over it, dimmed, so the next
/// Return reads once. The window going inactive ended a key's press, the
/// next repeat after the write arming the Refresh; a key's press whose
/// key-up was lost refused every later click; any key going down ended
/// the pointer's, its release reading; and released off the Refresh, or
/// over it dimmed, which makes no click, the pointer's stayed refused,
/// and so did every Return after the write.
#[gpui::test]
async fn a_marked_tab_s_refused_refresh_press_ends_only_as_it_ends(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    const KEY: &str = "navigation-refresh";
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Focus events carry focus paths only in an active window.
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    draw(cx);
    std::fs::rename(root.join(".git"), fixture.path().join("moved-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    let (way_back, list) =
        app.read_with(cx, |app, _| (app.mark_way_back.clone(), app.focus.clone()));
    let generation = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.generation);
    let busy = |cx: &mut VisualTestContext, write: Option<&'static str>| {
        app.update(cx, |app, _| app.operation_busy = write);
        draw(cx);
    };
    let key_down = |cx: &mut VisualTestContext, key: &str, is_held: bool| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let key_up = |cx: &mut VisualTestContext, key: &str| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
        });
        draw(cx);
    };
    let focus = |cx: &mut VisualTestContext, handle: &FocusHandle| {
        cx.update(|window, cx| window.focus(handle, cx));
        draw(cx);
    };
    let looks_busy = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.busy_shown());
    // What the Refresh draws with no write running, whatever press is
    // refused: no busy look, and its tooltip its name and shortcut.
    let at_rest = |cx: &mut VisualTestContext, at: &str| {
        assert!(!looks_busy(cx), "{at}: no busy look without a write");
        assert_eq!(
            crate::workspace::refusals::tooltip(KEY).as_deref(),
            Some(
                format!(
                    "Refresh · {}",
                    crate::shortcuts::label(crate::shortcuts::ShortcutId::Refresh)
                )
                .as_str()
            ),
            "{at}: its tooltip gives its name and shortcut"
        );
    };

    // The window going inactive mid-hold, as an X11 keyboard grab
    // takes it, keeps a key's press.
    focus(cx, &way_back);
    busy(cx, Some("Fetching…"));
    let before = generation(cx);
    key_down(cx, "enter", false);
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    draw(cx);
    assert!(
        cx.update(|window, _| way_back.is_focused(window)),
        "focus comes back to the Refresh"
    );
    busy(cx, None);
    key_down(cx, "enter", true);
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before,
        "a press held through the window going inactive reads nothing"
    );
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    settle(&app, cx).await;
    assert!(generation(cx) > before, "the next Return: it reads again");

    // A key's press refuses no click: its key-up lost outside the
    // window, a click after the write reads once; and the key press the
    // lost key-up costs, one at most, Space's here, refused with
    // Return's, ends that too, so the next Return reads.
    busy(cx, Some("Fetching…"));
    let before = generation(cx);
    key_down(cx, "enter", false);
    cx.deactivate_window();
    cx.update(|window, _| window.activate_window());
    draw(cx);
    busy(cx, None);
    at_rest(cx, "the key-up lost outside the window");
    let center = cx.debug_bounds(KEY).expect("the Refresh").center();
    cx.simulate_click(center, gpui::Modifiers::default());
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before + 1,
        "a click after a key-up lost outside the window reads once"
    );
    assert!(
        cx.update(|window, _| way_back.is_focused(window)),
        "focus stays on the Refresh"
    );
    key_down(cx, "space", false);
    at_rest(cx, "the key press the lost key-up costs");
    key_up(cx, "space");
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before + 1,
        "the one key press the lost key-up costs"
    );
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    settle(&app, cx).await;
    assert_eq!(generation(cx), before + 2, "the next Return reads once");

    // Focus moving to another control inside the window ends it: the
    // next Return there reads.
    busy(cx, Some("Fetching…"));
    let before = generation(cx);
    key_down(cx, "enter", false);
    focus(cx, &list);
    busy(cx, None);
    focus(cx, &way_back);
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    settle(&app, cx).await;
    assert!(
        generation(cx) > before,
        "a Return after focus moved: it reads again"
    );

    // A key going down keeps the pointer's press: pressed while the
    // Refresh is offered, not yet dimmed, and released over it once the
    // write has ended. Any key going down puts the window in keyboard
    // modality, in which GPUI hovers nothing, so a release straight
    // after it drops the click its press queued, refused or not: the
    // pointer moves on the Refresh, still held, as a hand does, which
    // hovers it again, and its release then clicks.
    let center = cx.debug_bounds(KEY).expect("the Refresh").center();
    let nudged = center + gpui::point(px(1.), px(0.));
    busy(cx, Some("Fetching…"));
    assert!(!looks_busy(cx), "offered as the press begins");
    let before = generation(cx);
    cx.simulate_mouse_move(center, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    assert!(looks_busy(cx), "the press is refused as it begins");
    busy(cx, None);
    assert!(
        cx.update(|window, _| way_back.is_focused(window)),
        "the letter goes to the Refresh"
    );
    key_down(cx, "a", false);
    key_up(cx, "a");
    cx.simulate_mouse_move(
        nudged,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::default(),
    );
    draw(cx);
    cx.simulate_mouse_up(nudged, gpui::MouseButton::Left, gpui::Modifiers::default());
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before,
        "the refused click reads nothing though a letter was typed"
    );
    let press_return = |cx: &mut VisualTestContext| {
        focus(cx, &way_back);
        key_down(cx, "enter", false);
        key_up(cx, "enter");
    };
    press_return(cx);
    settle(&app, cx).await;
    assert_eq!(generation(cx), before + 1, "the next Return reads once");
    // With no write the same press, the letter and the move on the
    // Refresh with it, reads once: its release does click there.
    let before = generation(cx);
    cx.simulate_mouse_move(center, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    key_down(cx, "a", false);
    key_up(cx, "a");
    cx.simulate_mouse_move(
        nudged,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::default(),
    );
    draw(cx);
    cx.simulate_mouse_up(nudged, gpui::MouseButton::Left, gpui::Modifiers::default());
    settle(&app, cx).await;
    assert_eq!(
        generation(cx),
        before + 1,
        "with no write the same press reads once"
    );

    // The pointer's press ends as it comes up over the Refresh, dimmed
    // as the press is refused, which makes no click.
    busy(cx, Some("Fetching…"));
    assert!(!looks_busy(cx), "offered as the press begins");
    let before = generation(cx);
    cx.simulate_mouse_move(center, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    assert_eq!(
        crate::workspace::refusals::get(KEY),
        Some(crate::workspace::refusals::Refusal {
            announced: true,
            dimmed: true,
        }),
        "dimmed as the press is refused"
    );
    cx.simulate_mouse_up(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    busy(cx, None);
    assert_eq!(generation(cx), before, "released, it reads nothing");
    press_return(cx);
    settle(&app, cx).await;
    assert_eq!(generation(cx), before + 1, "the next Return reads once");

    // The pointer's press ends as it comes up off the Refresh.
    busy(cx, Some("Fetching…"));
    let before = generation(cx);
    let bounds = cx.debug_bounds(KEY).expect("the Refresh");
    let off = gpui::point(center.x, bounds.top() - px(12.));
    cx.simulate_mouse_move(center, None, gpui::Modifiers::default());
    cx.simulate_mouse_down(center, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    cx.simulate_mouse_move(
        off,
        Some(gpui::MouseButton::Left),
        gpui::Modifiers::default(),
    );
    cx.simulate_mouse_up(off, gpui::MouseButton::Left, gpui::Modifiers::default());
    draw(cx);
    busy(cx, None);
    assert_eq!(generation(cx), before, "released off it, it reads nothing");
    focus(cx, &way_back);
    key_down(cx, "enter", false);
    key_up(cx, "enter");
    settle(&app, cx).await;
    assert!(generation(cx) > before, "the next Return: it reads again");
}

/// Return or Space pressed on the marked tab's Refresh while the other
/// key's refused press is down is refused with it, though the write has
/// ended, and its key-up leaves the first key's press refused
/// (`GitTurtle::way_back_key_down`), in either key order and whichever
/// comes up first: the first key's repeats after it and its key-up press
/// nothing, and the next press of it reads once. The second key going
/// down ended the first's press, so the press GPUI armed on the second
/// key-down was made at whichever key-up came next, and read.
#[gpui::test]
async fn a_marked_tab_s_refused_refresh_key_press_refuses_the_other_key(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|_, cx| {
        crate::shortcuts::bind_keys(cx);
        crate::native_accessibility::bind_keys(cx);
    });
    draw(cx);
    std::fs::rename(root.join(".git"), fixture.path().join("moved-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    let way_back = app.read_with(cx, |app, _| app.mark_way_back.clone());
    let generation = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.generation);
    let busy = |cx: &mut VisualTestContext, write: Option<&'static str>| {
        app.update(cx, |app, _| app.operation_busy = write);
        draw(cx);
    };
    let key_down = |cx: &mut VisualTestContext, key: &str, is_held: bool| {
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
            is_held,
            prefer_character_input: false,
        });
        draw(cx);
    };
    let key_up = |cx: &mut VisualTestContext, key: &str| {
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap(),
        });
        draw(cx);
    };
    let tooltip = format!(
        "Refresh · {}",
        crate::shortcuts::label(crate::shortcuts::ShortcutId::Refresh)
    );
    cx.update(|window, cx| window.focus(&way_back, cx));
    draw(cx);
    for (first, second, first_up_first) in [
        ("enter", "space", false),
        ("space", "enter", false),
        ("enter", "space", true),
    ] {
        busy(cx, Some("Fetching…"));
        let before = generation(cx);
        key_down(cx, first, false);
        busy(cx, None);
        key_down(cx, second, false);
        // Refused with the first, it draws nothing of the write that
        // ended: no busy look, its tooltip its name and shortcut.
        assert!(
            !app.read_with(cx, |app, _| app.busy_shown()),
            "{second} refused after the write: no busy look ({first} up first: \
             {first_up_first})"
        );
        assert_eq!(
            crate::workspace::refusals::tooltip("navigation-refresh").as_deref(),
            Some(tooltip.as_str()),
            "{second} refused after the write: its tooltip gives its name and \
             shortcut ({first} up first: {first_up_first})"
        );
        if first_up_first {
            key_up(cx, first);
            key_down(cx, second, true);
            key_up(cx, second);
        } else {
            key_up(cx, second);
            // The first key's repeats, marked held and, as X11 sends
            // them, fresh, then its key-up.
            key_down(cx, first, true);
            key_down(cx, first, false);
            key_up(cx, first);
        }
        settle(&app, cx).await;
        assert_eq!(
            generation(cx),
            before,
            "{second} pressed while a refused {first} is down reads nothing \
             ({first} up first: {first_up_first})"
        );
        assert!(
            cx.update(|window, _| way_back.is_focused(window)),
            "focus stays on the Refresh"
        );
        key_down(cx, first, false);
        key_up(cx, first);
        settle(&app, cx).await;
        assert_eq!(
            generation(cx),
            before + 1,
            "the next {first} reads once ({first} up first: {first_up_first})"
        );
    }
}

/// A Return or Space held in Settings' Name as the read that marks the
/// tab gives focus on to the mark's way back presses nothing there, as
/// its press began on Name (decided 2026-11-14: a press acts only on the
/// control it began on; `GitTurtle::way_back_key_down`): its repeats,
/// marked held and, as X11 sends them, fresh or a release with its
/// press, and its key-up read nothing, while a fresh press after its
/// key-up reads once. The repeats armed the Refresh, so a release with
/// its press, and the key-up, read the repository again.
#[gpui::test]
async fn a_marked_tab_s_refresh_takes_no_press_that_began_elsewhere(cx: &mut TestAppContext) {
    use crate::branch_actions::tests::REPEATS;
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Focus events carry focus paths only in an active window.
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let away = fixture.path().join("moved-away");
    let generation = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.generation);
    // A key event as the window gets it, with no frame or task between
    // it and the next, as a release and its press come together.
    let key = |cx: &mut VisualTestContext, name: &str, down: Option<bool>| {
        let keystroke = gpui::Keystroke::parse_with_os(name, crate::shortcuts::host_os()).unwrap();
        let input = match down {
            Some(is_held) => gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }),
            None => gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }),
        };
        cx.update(|window, cx| window.dispatch_event(input, cx));
    };
    let way_back = app.read_with(cx, |app, _| app.mark_way_back.clone());
    for name in ["enter", "space"] {
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
        settle(&app, cx).await;
        let field = app.read_with(cx, |app, cx| app.identity_name_for_test().focus_handle(cx));
        cx.update(|window, cx| window.focus(&field, cx));
        draw(cx);
        key(cx, name, Some(false));
        std::fs::rename(root.join(".git"), &away).unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
        settle(&app, cx).await;
        assert!(
            app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "{name}: marked"
        );
        assert!(
            cx.update(|window, _| way_back.is_focused(window)),
            "{name}: focus goes on to the way back, the key still down"
        );
        let before = generation(cx);
        let held = REPEATS
            .iter()
            .copied()
            .chain(std::iter::once(("its key-up", &[None][..])));
        for (repeat, events) in held {
            for down in events {
                key(cx, name, *down);
            }
            settle(&app, cx).await;
            assert_eq!(
                generation(cx),
                before,
                "{name}, {repeat}: the press that began on Name reads nothing"
            );
        }
        assert!(
            cx.update(|window, _| way_back.is_focused(window)),
            "{name}: focus stays on the way back"
        );
        key(cx, name, Some(false));
        key(cx, name, None);
        settle(&app, cx).await;
        assert_eq!(
            generation(cx),
            before + 1,
            "{name}: a fresh press after the key-up reads once"
        );
        // Found again, so the next key's read can mark the tab.
        std::fs::rename(&away, root.join(".git")).unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
        settle(&app, cx).await;
        assert!(
            !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "{name}: found again"
        );
    }
}

/// The rail's Open repository, the mark's way back where the rail stands
/// in the navigation's place, takes no press that began on another
/// control either: in a window too narrow for the navigation, a Return
/// or Space held in Settings' Name as the read that marks the tab gives
/// focus on to it opens no folder chooser, its repeats, marked held and,
/// as X11 sends them, fresh or a release with its press, and its key-up
/// included, while a fresh press after its key-up opens one, once. It
/// held the way back's focus with none of the Refresh's capture, so the
/// held key's repeats armed it and its key-up, or a release with its
/// press, opened the chooser (FU44-D9's code and design re-checks).
#[gpui::test]
async fn a_marked_tab_s_rail_open_takes_no_press_that_began_elsewhere(cx: &mut TestAppContext) {
    use crate::branch_actions::tests::REPEATS;
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Focus events carry focus paths only in an active window.
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    // Too narrow for the navigation, so the rail stands in its place.
    cx.simulate_resize(size(px(700.), px(900.)));
    draw(cx);
    let away = fixture.path().join("moved-away");
    // A key event as the window gets it, with no frame or task between
    // it and the next, as a release and its press come together.
    let key = |cx: &mut VisualTestContext, name: &str, down: Option<bool>| {
        let keystroke = gpui::Keystroke::parse_with_os(name, crate::shortcuts::host_os()).unwrap();
        let input = match down {
            Some(is_held) => gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke,
                is_held,
                prefer_character_input: false,
            }),
            None => gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke }),
        };
        cx.update(|window, cx| window.dispatch_event(input, cx));
    };
    let way_back = app.read_with(cx, |app, _| app.mark_way_back.clone());
    for name in ["enter", "space"] {
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
        settle(&app, cx).await;
        let field = app.read_with(cx, |app, cx| app.identity_name_for_test().focus_handle(cx));
        cx.update(|window, cx| window.focus(&field, cx));
        draw(cx);
        key(cx, name, Some(false));
        std::fs::rename(root.join(".git"), &away).unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
        settle(&app, cx).await;
        assert!(
            app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "{name}: marked"
        );
        assert!(
            cx.debug_bounds("rail-open").is_some()
                && cx.debug_bounds("navigation-refresh").is_none(),
            "{name}: the rail's Open repository is the way back"
        );
        assert!(
            cx.update(|window, _| way_back.is_focused(window)),
            "{name}: focus goes on to it, the key still down"
        );
        let held = REPEATS
            .iter()
            .copied()
            .chain(std::iter::once(("its key-up", &[None][..])));
        for (repeat, events) in held {
            for down in events {
                key(cx, name, *down);
            }
            settle(&app, cx).await;
            assert!(
                !cx.did_prompt_for_paths(),
                "{name}, {repeat}: the press that began on Name opens no folder chooser"
            );
        }
        assert!(
            cx.update(|window, _| way_back.is_focused(window)),
            "{name}: focus stays on the rail's Open repository"
        );
        key(cx, name, Some(false));
        key(cx, name, None);
        settle(&app, cx).await;
        assert!(
            cx.did_prompt_for_paths(),
            "{name}: a fresh press after the key-up opens the folder chooser"
        );
        cx.simulate_path_prompt_response(|_| None);
        settle(&app, cx).await;
        assert!(!cx.did_prompt_for_paths(), "{name}: one chooser");
        // Found again, so the next key's read can mark the tab.
        std::fs::rename(&away, root.join(".git")).unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
        settle(&app, cx).await;
        assert!(
            !app.read_with(cx, |app, _| app.shown_tab_unavailable()),
            "{name}: found again"
        );
    }
}

/// The window losing keyboard focus, to another app or to nothing in it
/// focused, ends every Return and Space press it noted, whose key-up it
/// may then never get (decided 2026-11-14 night, by the 2026-11-11 latch
/// rule: a press latch ends on a lost key-up, focus leaving the view or
/// the window), so the next press of that key on a marked tab's Refresh
/// reads. A press begun on the list, its key-up lost so, was kept, and
/// the Refresh took that next press for the one that began elsewhere
/// and refused it, once, with nothing to say why (FU44-D9's code
/// re-check). Each first press here sends no key-up: the window never
/// gets it.
#[gpui::test]
async fn a_marked_tab_s_refresh_takes_a_press_after_the_window_lost_keyboard_focus(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::{draw, settle};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    // Focus events carry focus paths only in an active window.
    cx.update(|window, _| window.activate_window());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::rename(root.join(".git"), fixture.path().join("moved-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.tab_repository_gone(window, cx)));
    settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.shown_tab_unavailable()),
        "marked"
    );
    let generation = |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.generation);
    let key = |cx: &mut VisualTestContext, name: &str, down: bool| {
        let keystroke = gpui::Keystroke::parse_with_os(name, crate::shortcuts::host_os()).unwrap();
        let input = if down {
            gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            })
        } else {
            gpui::PlatformInput::KeyUp(gpui::KeyUpEvent { keystroke })
        };
        cx.update(|window, cx| window.dispatch_event(input, cx));
    };
    let (way_back, list) =
        app.read_with(cx, |app, _| (app.mark_way_back.clone(), app.focus.clone()));
    for name in ["enter", "space"] {
        for lost in ["another app takes focus", "nothing in the window has focus"] {
            cx.update(|window, cx| window.focus(&list, cx));
            draw(cx);
            key(cx, name, true);
            if lost == "another app takes focus" {
                cx.deactivate_window();
                draw(cx);
                cx.update(|window, _| window.activate_window());
            } else {
                cx.update(|window, cx| window.blur(cx));
            }
            draw(cx);
            cx.update(|window, cx| window.focus(&way_back, cx));
            draw(cx);
            let before = generation(cx);
            key(cx, name, true);
            key(cx, name, false);
            settle(&app, cx).await;
            assert_eq!(
                generation(cx),
                before + 1,
                "{name}, {lost}: the next press on the Refresh reads once"
            );
        }
    }
}

/// A repository cloned again at the shown tab's path during the run,
/// brought in by `read`: the tab's directories and inodes follow, so the
/// next session save holds the ones that are now true and a window
/// restored from that save finds the tab whole. They once stayed as
/// captured and the launch after marked the tab. The tab of another
/// repository takes nothing.
#[cfg(unix)]
async fn a_tab_follows_a_repository_cloned_again(
    cx: &mut TestAppContext,
    name: &str,
    read: impl FnOnce(&Entity<GitTurtle>, &mut VisualTestContext),
) {
    use crate::views::tests::{fixture_git, fixture_repository};
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().canonicalize().unwrap();
    let repository = fixture_repository(base.join("repository"));
    fixture_git(
        repository.path(),
        &["commit", "--allow-empty", "-m", "Before"],
    );
    let root = repository.path().to_owned();
    let window_size = size(px(1000.), px(680.));
    let (app, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        Session::default(),
        isolated_session(&format!("{name}-first.json")),
        window_size,
    );
    // Keeps the watcher, as `settle_tab_test` does not: a quiet read
    // comes through it.
    crate::views::tests::settle(&app, &mut window_cx).await;
    // The rescan that follows the watcher's setup lands first: running
    // as the repository moves, it finds no repository and marks the tab.
    quiet_read_landed(&app, &mut window_cx);
    // Moved aside rather than deleted, which could free the inode for
    // the new `.git` to take.
    std::fs::rename(&root, base.join("before")).unwrap();
    let cloned = fixture_repository(&root);
    fixture_git(cloned.path(), &["commit", "--allow-empty", "-m", "After"]);
    assert_ne!(cloned.git_dir_inode(), repository.git_dir_inode());

    read(&app, &mut window_cx);
    crate::views::tests::settle(&app, &mut window_cx).await;
    let other = fixture_repository(base.join("other"));
    let saved = app.update(&mut window_cx, |app, _| {
        app.repository_tabs.follow_read_repository(&other);
        app.repository_tabs.saved()
    });
    let directories = saved.tabs[0]
        .git_directories
        .as_ref()
        .expect("saved with the tab");
    assert_eq!(directories.git_dir.path(), cloned.git_dir());
    assert_eq!(directories.git_dir_inode, cloned.git_dir_inode());
    assert_eq!(directories.common_inode, cloned.common_dir_inode());

    let (restored, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        saved,
        isolated_session(&format!("{name}-second.json")),
        window_size,
    );
    settle_tab_test(&restored, &mut window_cx).await;
    restored.read_with(&window_cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        assert!(tab.error.is_none(), "{:?}", tab.error);
        assert!(!app.tab_label(tab).0.ends_with(" · unavailable"));
        assert_eq!(app.commits[0].subject, "After");
    });
}

/// A quiet read of a change in the Git directory reads History, which
/// brings the repository cloned again in.
#[cfg(unix)]
#[gpui::test]
async fn a_quiet_read_takes_a_repository_cloned_again_into_the_tab(cx: &mut TestAppContext) {
    a_tab_follows_a_repository_cloned_again(cx, "quiet-read", |app, cx| {
        app.read_with(cx, |app, _| app.operations.drain());
        cx.executor().run_until_parked();
        app.update(cx, |app, _| {
            app.automatic
                .report_local_change(crate::local_refresh::LocalChange {
                    git: true,
                    ..Default::default()
                })
        });
        // Found cloned again, the repository's status is read on the
        // operation thread and its watch is made again, whose rescan
        // follows (`apply_quiet_refresh`).
        for _ in 0..16 {
            cx.executor().run_until_parked();
            let reading = app.read_with(cx, |app, _| {
                app.automatic.quiet_read_requested() || app.status_task.is_some()
            });
            if !reading {
                return;
            }
            app.read_with(cx, |app, _| {
                app.worker.wait_idle();
                app.operations.drain();
            });
        }
        panic!("the quiet read and the status read it asked for never landed");
    })
    .await;
}

/// Show latest installs the snapshot it reads in place, past the
/// acceptance an Open's snapshot takes.
#[cfg(unix)]
#[gpui::test]
async fn show_latest_takes_a_repository_cloned_again_into_the_tab(cx: &mut TestAppContext) {
    a_tab_follows_a_repository_cloned_again(cx, "show-latest", |app, cx| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_latest_history(window, cx)))
    })
    .await;
}

/// An explicit Open of the folder a marked tab shows is a fresh
/// capture: it names no root or Git directory, and once accepted the
/// tab takes the repository Git finds there and its mark clears. It
/// once reopened the tab by its old identity and was refused again.
#[gpui::test]
async fn an_explicit_open_of_a_marked_tab_s_folder_captures_it_afresh(cx: &mut TestAppContext) {
    let (_fixture, app, cx, root, third_git) = marked_by_a_swapped_git(cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert_eq!(shown.path, root, "the same tab");
        assert!(shown.error.is_none(), "its mark cleared");
        assert!(!app.tab_label(shown).0.ends_with(" · unavailable"));
        assert_eq!(
            shown.git_dir.as_ref().map(|dirs| dirs.git_dir.as_path()),
            Some(third_git.as_path())
        );
        assert_eq!(
            app.repository
                .as_ref()
                .map(|repository| repository.git_dir()),
            Some(third_git.as_path()),
            "the repository found there"
        );
    });
}

/// The History fixture with its `.git` swapped for a gitfile to a third
/// repository's Git directory and quiet reads held, marked " ·
/// unavailable" by Refresh, then a file added to its folder that no read
/// has seen: the window, the tab's root and the third repository's Git
/// directory. The fixture's folder held nothing else to count, so a
/// header that read "Changes" after a fresh capture said nothing of
/// whether it was read ([`assert_recaptured`]).
async fn marked_by_a_swapped_git(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    &mut VisualTestContext,
    PathBuf,
    PathBuf,
) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let third = crate::views::tests::fixture_repository(fixture.path().join("third"));
    let third_git = third.git_dir().to_owned();
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", third_git.display()),
    )
    .unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert!(
        app.read_with(cx, |app, _| app.repository_tabs.tabs[0].error.is_some()),
        "Refresh marks the tab"
    );
    std::fs::write(root.join("untracked.txt"), "new\n").unwrap();
    (fixture, app, cx, root, third_git)
}

/// Opens a tab on a new repository at `path` and lands its read.
async fn open_another_tab(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, path: &Path) {
    let repository = crate::views::tests::fixture_repository(path);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(repository.path().to_owned(), window, cx)
        })
    });
    settle_tab_test(app, cx).await;
}

/// An explicit Open of a marked tab's folder from another tab reads it
/// afresh too: what the tab retained goes, so its switch opens it, and
/// the tab takes the repository Git finds there, its mark cleared. It
/// once showed the tab as retained and opened nothing, its root and Git
/// directory already cleared, so a quiet read that found the repository
/// left it unmarked with nothing captured, saved as unresolved.
#[gpui::test]
async fn an_explicit_open_of_a_marked_tab_s_folder_from_another_tab_captures_it_afresh(
    cx: &mut TestAppContext,
) {
    let (fixture, app, cx, root, third_git) = marked_by_a_swapped_git(cx).await;
    open_another_tab(&app, cx, &fixture.path().join("other")).await;
    assert!(
        app.read_with(cx, |app, _| app.repository_tabs.active == Some(1)
            && app.repository_tabs.tabs[0].warm.is_some()),
        "the marked tab retained, another shown"
    );
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(app.repository_tabs.active, Some(0), "the marked tab shown");
        let shown = &app.repository_tabs.tabs[0];
        assert_eq!(shown.path, root, "the same tab");
        assert!(shown.error.is_none(), "its mark cleared");
        assert!(!app.tab_label(shown).0.ends_with(" · unavailable"));
        assert!(shown.resolved);
        assert_eq!(
            shown.git_dir.as_ref().map(|dirs| dirs.git_dir.as_path()),
            Some(third_git.as_path())
        );
        assert_eq!(
            app.repository
                .as_ref()
                .map(|repository| repository.git_dir()),
            Some(third_git.as_path()),
            "the repository found there"
        );
        assert!(!app.repository_tabs.saved().tabs[0].unresolved);
    });
}

/// QA-107: where the tab is marked the header says what the mark says,
/// in the full bars and the compact ones. "Changes · 1" and the branch
/// came from the last status read, kept beside the mark; with no status
/// read the picker read "Detached HEAD", of a repository that cannot be
/// opened. The picker refuses its menu, which listed the branches from
/// before, and the edge's "No remote" goes with its action. The profile
/// picker names no author and its tooltip no address from before, read
/// from the configuration of the repository the tab cannot open.
#[gpui::test]
async fn a_marked_tab_s_header_shows_nothing_from_before(cx: &mut TestAppContext) {
    use crate::branch_actions::PICKER_LABEL;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    std::fs::write(root.join("untracked.txt"), "new\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::draw(cx);
    let before = app.read_with(cx, |app, _| app.changes_label());
    assert!(before.starts_with("Changes · "), "a count: {before}");
    assert_eq!(
        PICKER_LABEL.with(|label| label.borrow().clone()).as_deref(),
        Some("main")
    );
    assert!(
        app.read_with(cx, |app, _| app.repository_edge().is_some()),
        "the edge before the mark: no remote"
    );
    let read_identity = |cx: &mut VisualTestContext| {
        app.update(cx, |app, cx| {
            app.profile = Some(gitturtle_core::GitProfile {
                name: "Ada Lovelace".into(),
                email: "ada@example.invalid".into(),
                private_worktree: false,
                ..app.profile.clone().unwrap_or_default()
            });
            cx.notify();
        });
        crate::views::tests::draw(cx);
    };
    let picker_drawn =
        || crate::profiles::PROFILE_PICKER_DRAWN.with(|drawn| drawn.borrow().clone());
    read_identity(cx);
    assert_eq!(
        picker_drawn(),
        Some((
            "Git profile: Ada Lovelace. Choose or manage profiles".into(),
            "Ada Lovelace <ada@example.invalid> · Repository configuration shared by linked worktrees"
                .into()
        )),
        "the identity before the mark"
    );

    std::fs::rename(root.join(".git"), fixture.path().join("git-away")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::draw(cx);
    assert!(app.read_with(cx, |app, _| app.shown_tab_unavailable()));
    // The identity read before, kept beside the mark.
    read_identity(cx);
    let says_the_mark = |cx: &mut VisualTestContext, at: &str| {
        assert_eq!(
            app.read_with(cx, |app, _| app.changes_label()),
            "Changes",
            "{at}: no count from before"
        );
        assert_eq!(
            picker_drawn(),
            Some((
                "Git profile: Profiles. Choose or manage profiles".into(),
                "Choose or manage named Git author profiles".into()
            )),
            "{at}: no identity from before"
        );
        assert_eq!(
            PICKER_LABEL.with(|label| label.borrow().clone()).as_deref(),
            Some("Unavailable"),
            "{at}: no branch from before"
        );
        let refusal = crate::workspace::refusals::get("current-branch").expect("drawn");
        assert!(
            refusal.dimmed && refusal.announced,
            "{at}: refuses its menu"
        );
        assert_eq!(
            crate::views::CONTROL_TOOLTIPS
                .with(|tooltips| tooltips.borrow().get("current-branch").cloned())
                .as_deref(),
            Some("Repository unavailable · Refresh, or choose a repository with Open Repository"),
            "{at}: the way back, in the mark's words"
        );
        assert!(
            app.read_with(cx, |app, _| app.repository_edge().is_none()),
            "{at}: no edge from before"
        );
        assert!(cx.debug_bounds("branch-edge").is_none(), "{at}: its line");
        assert!(cx.debug_bounds("branch-sync-state").is_none(), "{at}");
    };
    says_the_mark(cx, "the status kept beside the mark");
    cx.update(|window, cx| crate::appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    crate::views::tests::draw(cx);
    says_the_mark(cx, "the compact bars");
    assert_eq!(
        crate::views::COMPACT_LABELS
            .with(|names| names.borrow().get("changes-tab").cloned())
            .as_deref(),
        Some("Changes"),
        "the compact toggle's name"
    );
    assert!(
        cx.debug_bounds("changes-count-badge").is_none(),
        "the compact toggle's badge"
    );
    app.update(cx, |app, cx| {
        app.work_status = None;
        cx.notify();
    });
    crate::views::tests::draw(cx);
    says_the_mark(cx, "no status read");
}

/// Where the tab is marked, Fetch, Pull and Push refuse and say the mark
/// as the branch picker does, with a remote configured and without one.
/// With the status absent they read it as a detached HEAD, Pull and Push
/// saying "Switch to a local branch before pulling or pushing", and
/// Fetch stayed "Fetch from origin", a remote from before, and pressed.
/// Targets' Switch and Create refuse there too, with a branch named,
/// their tooltips saying the mark after what they do: they stayed
/// available toward the repository the tab can no longer open.
#[gpui::test]
async fn a_marked_tab_s_git_actions_refuse_and_say_the_mark(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let tooltip = |id: &str| {
        crate::views::CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get(id).cloned())
    };
    let with_a_remote = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.remotes.push(gitturtle_core::Remote {
                    name: "origin".into(),
                    url: "https://example.invalid/fixture.git".into(),
                    push_url: "https://example.invalid/fixture.git".into(),
                });
                app.remote_name
                    .update(cx, |input, cx| input.set_value("origin", window, cx));
                app.remote_branch
                    .update(cx, |input, cx| input.set_value("main", window, cx));
                cx.notify();
            })
        });
        crate::views::tests::draw(cx);
    };
    let destination = || crate::workspace::TARGETS_DESTINATION.with(|line| line.borrow().clone());
    let branch_forms = [
        ("checkout-branch", "Switch to the named local branch"),
        ("create-branch", "Create and switch to a branch from HEAD"),
    ];
    let says_the_mark = |at: &str, compact: bool| {
        for (id, label) in [("fetch", "Fetch"), ("pull", "Pull"), ("push", "Push")] {
            let refusal = crate::workspace::refusals::get(id).expect("drawn");
            assert!(refusal.announced && refusal.dimmed, "{at}: {id} refuses");
            let reason = crate::branch_actions::UNAVAILABLE_REASON;
            let said = if compact {
                format!("{label} · {reason}")
            } else {
                reason.to_owned()
            };
            assert_eq!(tooltip(id), Some(said), "{at}: {id}'s tooltip");
            if compact {
                assert_eq!(
                    crate::views::COMPACT_LABELS
                        .with(|names| names.borrow().get(id).cloned())
                        .as_deref(),
                    Some(format!("{label}: {reason}").as_str()),
                    "{at}: {id}'s name"
                );
            }
        }
        // Targets' line names no remote or branch from before either.
        assert_eq!(
            destination().as_deref(),
            Some(crate::branch_actions::UNAVAILABLE_REASON),
            "{at}: where Push goes"
        );
        if !compact {
            for (id, purpose) in branch_forms {
                let refusal = crate::workspace::refusals::get(id).expect("drawn");
                assert!(refusal.announced && refusal.dimmed, "{at}: {id} refuses");
                assert_eq!(
                    tooltip(id),
                    Some(format!(
                        "{purpose} · {}",
                        crate::branch_actions::UNAVAILABLE_REASON
                    )),
                    "{at}: {id}'s tooltip"
                );
            }
        }
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.git_actions_open = true;
            app.branch_name
                .update(cx, |input, cx| input.set_value("topic", window, cx));
            cx.notify();
        })
    });
    with_a_remote(cx);
    let before = destination().expect("Targets' line");
    assert!(
        before.starts_with("Push to origin/main · "),
        "before the mark: {before}"
    );
    for (id, purpose) in branch_forms {
        let refusal = crate::workspace::refusals::get(id).expect("drawn");
        assert!(
            !refusal.announced && !refusal.dimmed,
            "before the mark: {id} with a branch named"
        );
        assert_eq!(tooltip(id).as_deref(), Some(purpose), "before the mark");
    }
    app.update(cx, |app, cx| {
        app.remotes.clear();
        cx.notify();
    });
    crate::views::tests::draw(cx);
    std::fs::rename(root.join(".git"), fixture.path().join("git-away")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::draw(cx);
    assert!(app.read_with(cx, |app, _| app.shown_tab_unavailable()));
    says_the_mark("no remote", false);
    with_a_remote(cx);
    says_the_mark("a remote", false);
    cx.update(|window, cx| crate::appearance::apply_text_sizes(18, 12, window, cx));
    cx.simulate_resize(size(px(461.), px(490.)));
    crate::views::tests::draw(cx);
    says_the_mark("the compact bar, a remote", true);
    app.update(cx, |app, cx| {
        app.remotes.clear();
        cx.notify();
    });
    crate::views::tests::draw(cx);
    says_the_mark("the compact bar, no remote", true);

    // A click does nothing: no write starts.
    let fetch = crate::tags::tests::rendered(cx, "fetch");
    cx.simulate_click(fetch.center(), gpui::Modifiers::default());
    crate::views::tests::draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_none()),
        "nothing runs"
    );
}

/// QA-107 check 1.2: the Projects page's row for the shown marked tab
/// reads its folder afresh, as the Local workspaces row and Open do. It
/// went back to the tab through `open`, and the tab stayed unavailable
/// with the reason it had.
#[gpui::test]
async fn a_projects_row_captures_the_shown_marked_tab_afresh(cx: &mut TestAppContext) {
    let (_fixture, app, cx, root, third_git) = marked_by_a_swapped_git(cx).await;
    press_projects_row(&app, cx, &root);
    settle_tab_test(&app, cx).await;
    assert_recaptured(&app, cx, 0, &root, &third_git);
}

/// The same from another tab: pressed behind the tab shown, the row's
/// `open` became a switch, which reads the tab's own identity again.
#[gpui::test]
async fn a_projects_row_captures_a_marked_tab_behind_another_afresh(cx: &mut TestAppContext) {
    let (fixture, app, cx, root, third_git) = marked_by_a_swapped_git(cx).await;
    open_another_tab(&app, cx, &fixture.path().join("other")).await;
    press_projects_row(&app, cx, &root);
    settle_tab_test(&app, cx).await;
    assert_recaptured(&app, cx, 0, &root, &third_git);
}

#[gpui::test]
async fn a_projects_row_s_fresh_capture_shows_nothing_from_before(cx: &mut TestAppContext) {
    assert_a_fresh_capture_shows_nothing_from_before(cx, press_projects_row).await;
}

/// History's Refresh that finds another repository's Git directory at
/// the tab's own `.git`, as a re-clone at the path leaves it, captures
/// it afresh, unmarked as it is: until its status read lands, Push and
/// Commit refuse and nothing read of the replaced one is shown, and then
/// Targets name its own remote. Opened again in place, the tab kept the
/// status read before, so Push pushed the found repository's branch to
/// its own remote while Targets named the other's (security probe N1,
/// FU39-A5).
#[gpui::test]
async fn a_refresh_that_finds_another_git_directory_in_place_captures_it_afresh(
    cx: &mut TestAppContext,
) {
    assert_a_capture_shows_nothing_from_before(cx, Replaced::InPlace, |app, cx, _| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    })
    .await;
}

/// Show latest over a re-clone at the tab's path captures it afresh,
/// and a Refresh that follows it shows nothing from before either. A
/// sequencing check only: the capture forgot the status's repository
/// (`GitTurtle::working_identity`), so this Refresh compares the found
/// repository with the window's handle, itself, and runs as a plain
/// Refresh, which reads everything again. The comparison with the
/// repository the shown status was read from rather than the handle
/// (security probe S2, FU44-A) is held by
/// `a_refresh_compares_the_status_s_repository_not_the_window_s_handle`.
#[gpui::test]
async fn a_refresh_after_show_latest_over_a_re_clone_captures_it_afresh(cx: &mut TestAppContext) {
    assert_a_capture_shows_nothing_from_before(cx, Replaced::InPlace, |app, cx, _| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_latest_history(window, cx)));
        for _ in 0..16 {
            if app.read_with(cx, |app, _| app.loading.is_none()) {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    })
    .await;
}

/// A Refresh compares the repository it finds with the one the shown
/// working status and remotes were read from, never with the window's
/// handle: with the handle on a re-clone at the tab's path already, the
/// status and remotes shown still the replaced repository's, a Refresh
/// that finds the re-clone forgets them before the found one's status
/// lands. Compared with the handle, it compared the re-clone with itself
/// and kept them.
#[gpui::test]
async fn a_refresh_compares_the_status_s_repository_not_the_window_s_handle(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::{fixture_git, fixture_repository};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let base = fixture.path().to_owned();
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let remote = base.join("a.git");
    fixture_git(
        &root,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let read = app.read_with(cx, |app, _| {
        assert_eq!(app.remotes.len(), 1, "the remote read");
        app.working_identity.clone().expect("the status read")
    });
    let third = fixture_repository(base.join("third"));
    fixture_git(
        third.path(),
        &["commit", "-q", "--allow-empty", "-m", "Third"],
    );
    std::fs::rename(root.join(".git"), base.join("before-git-away")).unwrap();
    std::fs::rename(third.git_dir(), root.join(".git")).unwrap();
    let found = gitturtle_core::GitRepository::open(&root).unwrap();
    assert!(!same_git_directories(
        &read,
        &worker::GitDirectories::of(&found)
    ));
    // The handle on the re-clone, the status shown the other's.
    app.update(cx, |app, _| app.repository = Some(found));
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    for _ in 0..16 {
        if app.read_with(cx, |app, _| app.loading.is_none()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    app.read_with(cx, |app, _| {
        let subjects = (app.commits.iter())
            .map(|commit| commit.subject.as_str())
            .collect::<Vec<_>>();
        assert_eq!(subjects, ["Third"], "the snapshot installed");
        assert!(app.remotes.is_empty(), "no remote from before");
        assert!(app.work_status.is_none(), "no status from before");
        assert!(app.status_task.is_some(), "its status read waits");
    });
    drop(held);
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert!(app.remotes.is_empty(), "the re-clone has none");
        assert!(app.work_status.is_some(), "its own status read");
    });
}

/// A working status is labelled with the repository whose handle read
/// it, the one the window held as it asked for the read, never with the
/// handle it holds as the read lands: a read of one repository that
/// lands after the handle moved to another names the one it read, which
/// every later capture is compared with. Labelled at its landing, it
/// named the other.
#[gpui::test]
async fn a_status_read_names_the_repository_that_read_it(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let other = crate::views::tests::fixture_repository(fixture.path().join("other"));
    let read = app.read_with(cx, |app, _| {
        worker::GitDirectories::of(app.repository.as_ref().expect("opened"))
    });
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    // The handle moves while the read waits.
    app.update(cx, |app, _| app.repository = Some(other.clone()));
    drop(held);
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if app.read_with(cx, |app, _| app.status_task.is_none()) {
            break;
        }
        app.read_with(cx, |app, _| app.operations.drain());
    }
    app.read_with(cx, |app, _| {
        assert!(app.status_task.is_none(), "the status read landed");
        assert_eq!(app.working_identity.as_ref(), Some(&read));
        assert_ne!(read, worker::GitDirectories::of(&other));
    });
}

/// A status read asked for again while the first still waits in the
/// operation executor takes it over with the newer request's handle:
/// with the handle moved meanwhile to a re-clone at the tab's path, the
/// status that lands is the re-clone's, labelled with it. The waiting
/// read once kept the handle it was built with and answered the newer
/// request, so the status was labelled with the replaced repository
/// (security re-check O1, FU44-C2).
#[gpui::test]
async fn a_status_read_taken_over_names_the_newer_request_s_repository(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let base = fixture.path().to_owned();
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let replaced = app.read_with(cx, |app, _| {
        worker::GitDirectories::of(app.repository.as_ref().expect("opened"))
    });
    let third = fixture_repository(base.join("third"));
    fixture_git(
        third.path(),
        &["commit", "-q", "--allow-empty", "-m", "Third"],
    );
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    std::fs::rename(root.join(".git"), base.join("before-git-away")).unwrap();
    std::fs::rename(third.git_dir(), root.join(".git")).unwrap();
    let found = gitturtle_core::GitRepository::open(&root).unwrap();
    let found_directories = worker::GitDirectories::of(&found);
    assert!(!same_git_directories(&replaced, &found_directories));
    // The handle moves to the re-clone and Changes is read again while
    // the first read still waits.
    app.update(cx, |app, _| app.repository = Some(found));
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    drop(held);
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if app.read_with(cx, |app, _| app.status_task.is_none()) {
            break;
        }
        app.read_with(cx, |app, _| app.operations.drain());
    }
    app.read_with(cx, |app, _| {
        assert!(app.status_task.is_none(), "the status read landed");
        assert_eq!(app.working_identity.as_ref(), Some(&found_directories));
    });
}

/// Two bare remotes and the window's repository pushed to the first; a
/// third repository with a commit of its own and the second as its
/// `origin`, to be moved to the tab's `.git` as a re-clone at the path
/// leaves it ([`ReClone::in_place`]).
struct ReClone {
    base: PathBuf,
    root: PathBuf,
    bare_a: PathBuf,
    bare_b: PathBuf,
    pushed: Option<String>,
    third_git: PathBuf,
}

impl ReClone {
    fn prepare(base: &Path, root: &Path) -> Self {
        use crate::views::tests::{fixture_git, fixture_repository};
        let (bare_a, bare_b) = (base.join("a.git"), base.join("b.git"));
        for bare in [&bare_a, &bare_b] {
            fixture_git(
                base,
                &["init", "--bare", "-b", "main", bare.to_str().unwrap()],
            );
        }
        fixture_git(root, &["remote", "add", "origin", bare_a.to_str().unwrap()]);
        fixture_git(root, &["push", "-q", "-u", "origin", "main"]);
        let third = fixture_repository(base.join("third"));
        fixture_git(
            third.path(),
            &["commit", "-q", "--allow-empty", "-m", "Third"],
        );
        fixture_git(
            third.path(),
            &["remote", "add", "origin", bare_b.to_str().unwrap()],
        );
        let clone = Self {
            base: base.to_owned(),
            root: root.to_owned(),
            pushed: None,
            third_git: third.git_dir().to_owned(),
            bare_a,
            bare_b,
        };
        Self {
            pushed: clone.tip(&clone.bare_a, "refs/heads/main"),
            ..clone
        }
    }

    fn tip(&self, git_dir: &Path, reference: &str) -> Option<String> {
        let output = crate::views::tests::fixture_git_output(
            &self.base,
            &[
                "--git-dir",
                git_dir.to_str().unwrap(),
                "rev-parse",
                "--verify",
                "-q",
                reference,
            ],
        );
        (output.status.success()).then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    /// The third repository's Git directory moved to the tab's `.git`,
    /// the replaced one aside.
    fn in_place(&self) {
        std::fs::rename(self.root.join(".git"), self.base.join("before-git-away")).unwrap();
        std::fs::rename(&self.third_git, self.root.join(".git")).unwrap();
    }

    /// The tab's repository cloned again from the remote it pushed to,
    /// `main` at the same commit tracking the same branch, its Git
    /// directory moved to the tab's `.git` and the replaced one aside, as
    /// deleting the folder's `.git` and cloning again leaves it: the
    /// status the tab shows reads the same, and only the Git directory's
    /// identity tells the two apart.
    fn again_in_place(&self, elsewhere: &Path) {
        let again = elsewhere.join("again");
        crate::views::tests::fixture_git(
            elsewhere,
            &[
                "clone",
                "-q",
                self.bare_a.to_str().unwrap(),
                again.to_str().unwrap(),
            ],
        );
        std::fs::rename(self.root.join(".git"), self.base.join("before-git-away")).unwrap();
        std::fs::rename(again.join(".git"), self.root.join(".git")).unwrap();
    }

    /// Neither remote took a push: the first holds what the tab pushed
    /// before, the second nothing.
    fn assert_remotes_untouched(&self) {
        assert_eq!(
            self.tip(&self.bare_b, "refs/heads/main"),
            None,
            "Push pushed nothing"
        );
        assert_eq!(self.tip(&self.bare_a, "refs/heads/main"), self.pushed);
    }

    /// The write refused before Git started, in a marked tab's words:
    /// at the tab's root Git now finds the repository at its `.git`.
    fn assert_refused(&self, app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
        let error = app.read_with(cx, |app, _| {
            (app.operation_error.as_ref()).map(|error| error.banner().to_string())
        });
        let words = format!(
            "Git now finds the repository at {}",
            self.root.join(".git").display()
        );
        assert!(
            error.as_deref().is_some_and(
                |error| error.contains(&words) && error.contains("Git was not started")
            ),
            "refused: {error:?}"
        );
    }
}

/// A Push from a warm tab whose path was cloned again while another tab
/// was shown, pressed before any read has seen the re-clone (the tab's
/// rescan held), is refused before Git starts: the handle's Git
/// directory is another directory now, by its inode, so neither remote
/// takes anything. It once pushed the found repository's `main` to its
/// own remote while Targets named the replaced one's (security probe
/// C2b, FU44-C).
#[gpui::test]
async fn a_push_from_a_warm_tab_cloned_again_in_place_is_refused(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let clone = ReClone::prepare(fixture.path(), &root);
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    open_another_tab(&app, cx, &fixture.path().join("other")).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    clone.in_place();
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    // What the switch asked for lands before Push is drawn: the shown
    // tab's watch is set up on the operation thread, which neither the
    // reader's idle wait nor a park waits for. Landing it first is a
    // precaution: no reply of it can then land, and draw, between the
    // press and the release.
    for _ in 0..8 {
        app.read_with(cx, |app, _| app.operations.drain());
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
        if app.read_with(cx, |app, _| app.automatic.replies_landed()) {
            break;
        }
    }
    app.update(cx, |app, cx| {
        assert!(app.automatic.replies_landed(), "the switch's reads landed");
        assert_eq!(
            app.path.as_deref(),
            Some(root.as_path()),
            "the warm tab shown"
        );
        app.git_actions_open = true;
        cx.notify();
    });
    crate::views::tests::draw(cx);
    let push = cx.debug_bounds("push").expect("Push drawn");
    assert_eq!(
        crate::workspace::refusals::get("push").map(|refusal| (refusal.announced, refusal.dimmed)),
        Some((false, false)),
        "offered, as no read has seen the re-clone"
    );
    // Held across the click: refused before Git starts, the write
    // answers within microseconds, and its reply, landing in the
    // click's own park, once ended the busy spell before it was read.
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.simulate_click(push.center(), gpui::Modifiers::default());
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_some()),
        "Push submitted"
    );
    drop(held);
    settle_tab_test(&app, cx).await;
    clone.assert_refused(&app, cx);
    clone.assert_remotes_untouched();
}

/// A write submitted before its repository was cloned again in place,
/// and run once a Refresh that found the re-clone has landed, is refused
/// before Git starts: it carries the handle of the replaced repository,
/// whose Git directory is another directory now, so no branch is made
/// in either repository. The branch was once created and checked out in
/// the found repository (security probe C3, FU44-C).
#[gpui::test]
async fn a_write_run_after_a_re_clone_in_place_is_refused(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let clone = ReClone::prepare(fixture.path(), &root);
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::CreateBranch {
                    name: "made-after".into(),
                    start_point: None,
                },
                "Creating branch…",
                window,
                cx,
            )
        })
    });
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_some()),
        "submitted"
    );
    clone.in_place();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    for _ in 0..6 {
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    drop(held);
    settle_tab_test(&app, cx).await;
    clone.assert_refused(&app, cx);
    for git_dir in [root.join(".git"), clone.base.join("before-git-away")] {
        assert_eq!(
            clone.tip(&git_dir, "refs/heads/made-after"),
            None,
            "no branch made in {}",
            git_dir.display()
        );
    }
}

/// A press in Changes of a write that reads only the working state
/// after it.
#[derive(Clone, Copy, Debug)]
enum WorkingPress {
    /// The row's Stage control.
    Stage,
    /// Changes' Stage all.
    StageAll,
    /// Discard…'s review, confirmed.
    Discard,
}

/// `press` on the untracked `fresh.txt`, after the tab's repository was
/// cloned again in place from its remote where no read has seen it
/// ([`ReClone::again_in_place`]), is refused before Git starts, writes
/// nothing in either repository, and leads to its own recovery: the tab
/// reads the repository again, so without a Refresh it holds the found
/// repository, its status and history, the refusal says so, and the
/// same press then writes there. Read through the window's handle, the
/// working state after it came back under the replaced repository's
/// identity, the same as before, so nothing else read again and every
/// such press was refused until Refresh (FU44-C4 re-check S2).
async fn a_refused_press_reads_the_repository_again(cx: &mut TestAppContext, press: WorkingPress) {
    use crate::views::tests::fixture_git_output;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let clone = ReClone::prepare(fixture.path(), &root);
    // The imported commit checked out, so its file reads as unchanged.
    crate::views::tests::fixture_git(&root, &["reset", "--hard", "--quiet"]);
    std::fs::write(root.join("fresh.txt"), "the person's\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle_tab_test(&app, cx).await;
    // The tab watched as the window watches a shown tab: the settle
    // forgets the watch, and the write's working read then subscribed
    // afresh, whose rescan read the repository again and found the
    // re-clone whatever the write asked for, so these tests passed
    // with the recapture removed. Watched, that read checks the watch
    // and reads the working state only, as it does in the product.
    cx.update(|window, cx| app.update(cx, |app, cx| app.ensure_local_watcher(false, window, cx)));
    // Nothing waits to read: the press's own read is the only one that
    // can find the re-clone.
    let quiet = |app: &GitTurtle, _: &App| {
        app.automatic.watching()
            && !app.automatic.quiet_read_requested()
            && app.automatic.replies_landed()
            && app.status_task.is_none()
    };
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if app.read_with(cx, quiet) {
            break;
        }
        app.read_with(cx, |app, _| app.operations.drain());
        app.read_with(cx, |app, _| app.worker.wait_idle());
    }
    assert!(app.read_with(cx, quiet), "the opening reads landed");
    crate::path_filter::filters_land(&app, cx);
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    if let WorkingPress::Discard = press {
        let entry = app.read_with(cx, |app, _| {
            (app.work_status.as_ref().expect("a status").entries.iter())
                .find(|entry| entry.path == Path::new("fresh.txt"))
                .cloned()
                .expect("the untracked row")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_discard(entry, window, cx)));
        for _ in 0..8 {
            app.read_with(cx, |app, _| app.operations.drain());
            crate::views::tests::draw(cx);
            if cx.debug_bounds("confirm-discard").is_some() {
                break;
            }
        }
    }
    let replaced = app.read_with(cx, |app, _| {
        (app.repository.as_ref().expect("opened")).git_dir_inode()
    });
    let elsewhere = tempfile::tempdir().unwrap();
    clone.again_in_place(elsewhere.path());
    let found = gitturtle_core::GitRepository::open(&root).unwrap();
    assert_ne!(found.git_dir_inode(), replaced, "another Git directory");
    let row = app.read_with(cx, |app, _| {
        let entries = &app.work_status.as_ref().expect("a status").entries;
        (app.working_rows.iter())
            .position(|row| {
                matches!(row, crate::workspace::WorkingRow::File(index, _)
                    if entries[*index].path == Path::new("fresh.txt"))
            })
            .expect("fresh.txt's row")
    });
    let selector = match press {
        WorkingPress::Stage => format!("working-stage-{row}"),
        WorkingPress::StageAll => "stage-all".to_owned(),
        WorkingPress::Discard => "confirm-discard".to_owned(),
    };
    let selector: &'static str = selector.leak();
    crate::views::tests::draw(cx);
    let control = cx.debug_bounds(selector).expect(selector);
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.simulate_click(control.center(), gpui::Modifiers::default());
    assert!(
        app.read_with(cx, |app, _| app.operation_busy.is_some()),
        "{press:?} submitted"
    );
    app.update(cx, |app, _| {
        assert!(
            !app.automatic.quiet_read_requested() && app.automatic.watching(),
            "{press:?}: no read but the write's own waits, the tab watched"
        );
        app.automatic.hold_quiet_reads(false);
    });
    drop(held);
    let landed = |app: &GitTurtle, _: &App| {
        app.repository
            .as_ref()
            .is_some_and(|repo| repo.git_dir_inode() == found.git_dir_inode())
            && app.operation_busy.is_none()
            && !app.automatic.quiet_read_requested()
            && app.automatic.replies_landed()
            && app.status_task.is_none()
    };
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if app.read_with(cx, landed) {
            break;
        }
        app.read_with(cx, |app, _| app.operations.drain());
        app.read_with(cx, |app, _| app.worker.wait_idle());
    }
    assert!(
        app.read_with(cx, landed),
        "{press:?}: the tab read the found repository, with no Refresh"
    );
    settle_tab_test(&app, cx).await;
    clone.assert_refused(&app, cx);
    let banner = app.read_with(cx, |app, _| {
        (app.operation_error.as_ref()).map(|error| error.banner().to_string())
    });
    // What stays true once the read has landed, as it has here and as
    // it does a frame or two after the refusal, while the banner stays
    // until dismissed: "…, and the tab reads the repository again."
    // outlived the read.
    assert!(
        banner.as_deref().is_some_and(|banner| banner
            .ends_with(". Nothing was written; the tab now shows the repository found there.")),
        "{press:?}: it says what the tab shows: {banner:?}"
    );
    // Nothing written: neither index holds the file, which is still
    // there with its bytes.
    for git_dir in [root.join(".git"), clone.base.join("before-git-away")] {
        let staged = fixture_git_output(
            &root,
            &[
                "--git-dir",
                git_dir.to_str().unwrap(),
                "--work-tree",
                root.to_str().unwrap(),
                "ls-files",
                "--stage",
                "--",
                "fresh.txt",
            ],
        );
        assert!(
            staged.status.success() && staged.stdout.is_empty(),
            "{press:?}: nothing staged in {}",
            git_dir.display()
        );
    }
    assert_eq!(
        std::fs::read(root.join("fresh.txt")).unwrap(),
        b"the person's\n",
        "{press:?}: nothing discarded"
    );
    // The found repository's state, with no Refresh.
    let head = fixture_git_output(&root, &["rev-parse", "HEAD"]);
    let head = String::from_utf8_lossy(&head.stdout).trim().to_owned();
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.working_identity.as_ref(),
            Some(&worker::GitDirectories::of(&found)),
            "{press:?}: the status is the found repository's"
        );
        assert_eq!(
            app.work_status
                .as_ref()
                .and_then(|status| status.head.clone()),
            Some(head.clone()),
            "{press:?}: its HEAD"
        );
        assert_eq!(
            app.commits.first().map(|commit| commit.oid.clone()),
            Some(head),
            "{press:?}: History shows the found repository's newest commit"
        );
    });
    clone.assert_remotes_untouched();
    // The same press again writes, in the found repository only.
    if let WorkingPress::Discard = press {
        return;
    }
    crate::views::tests::draw(cx);
    let control = cx.debug_bounds(selector).expect(selector);
    cx.simulate_click(control.center(), gpui::Modifiers::default());
    let write = (app.update(cx, |app, _| app.operation_task.take())).expect("written");
    write.await;
    settle_tab_test(&app, cx).await;
    for (git_dir, staged) in [
        (root.join(".git"), true),
        (clone.base.join("before-git-away"), false),
    ] {
        let index = fixture_git_output(
            &root,
            &[
                "--git-dir",
                git_dir.to_str().unwrap(),
                "--work-tree",
                root.to_str().unwrap(),
                "ls-files",
                "--stage",
                "--",
                "fresh.txt",
            ],
        );
        assert_eq!(
            !index.stdout.is_empty(),
            staged,
            "{press:?} again: staged in the found repository only ({})",
            git_dir.display()
        );
    }
}

#[gpui::test]
async fn a_stage_refused_after_a_re_clone_reads_the_repository_again(cx: &mut TestAppContext) {
    a_refused_press_reads_the_repository_again(cx, WorkingPress::Stage).await;
}

#[gpui::test]
async fn a_stage_all_refused_after_a_re_clone_reads_the_repository_again(cx: &mut TestAppContext) {
    a_refused_press_reads_the_repository_again(cx, WorkingPress::StageAll).await;
}

#[gpui::test]
async fn a_discard_refused_after_a_re_clone_reads_the_repository_again(cx: &mut TestAppContext) {
    a_refused_press_reads_the_repository_again(cx, WorkingPress::Discard).await;
}

/// The refusal of a write through a repository at a 74-character root
/// under `base`, as macOS's per-user temporary folder gives one, after
/// another repository's Git directory took its `.git`: core's sentence
/// around both paths, followed by what the window does, as the write's
/// reply builds it.
fn a_refusal_at_a_74_character_root(base: &Path) -> crate::views::OperationFailure {
    use crate::views::tests::fixture_repository;
    std::fs::create_dir_all(base).unwrap();
    let pad = 74_usize
        .checked_sub(base.as_os_str().len() + 1)
        .filter(|pad| *pad > 0)
        .expect("a temporary folder shorter than 74 characters");
    let root = base.join("r".repeat(pad));
    assert_eq!(root.as_os_str().len(), 74);
    let repository = fixture_repository(&root);
    let third = fixture_repository(base.join("third"));
    std::fs::rename(root.join(".git"), base.join("before-git-away")).unwrap();
    std::fs::rename(third.git_dir(), root.join(".git")).unwrap();
    let error = gitturtle_core::run_controlled(Default::default(), || {
        repository.execute(&gitturtle_core::WriteCommand::CreateBranch {
            name: "made-after".into(),
            start_point: None,
        })
    })
    .expect_err("refused");
    assert!(gitturtle_core::write_refused(&error), "{error:#}");
    crate::views::OperationFailure::of(&error).followed_by(crate::workspace::REFUSED_READ_AGAIN)
}

/// `refusal` in the banner of `app`'s window, `window` in size at
/// `interface` pt, Midnight with the app's key bindings, as the focus
/// sweep walks a window.
fn a_refusal_shown(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    refusal: crate::views::OperationFailure,
    interface: u8,
    window: Size<Pixels>,
) {
    crate::focus_ring::sweep::prepare(app, cx);
    cx.simulate_resize(window);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.settings.interface_text_size = interface;
            let code = app.settings.code_text_size;
            appearance::apply_text_sizes(interface, code, window, cx);
            app.operation_error = Some(refusal);
            cx.notify();
        })
    });
    crate::views::tests::draw(cx);
}

/// At the largest interface text size, 18 pt, in a 461 × 490 half
/// tile, a refusal taller than its line's box is never cut by the box's
/// clip (DESIGN.md, "One responsive order"): the box holds the most
/// whole lines a scaled 100 px holds, inside the banner's row with its
/// padding and the row inside the window, Details… and Dismiss whole
/// beside it. Its words scroll inside it, cued by the toolkit's
/// scrollbar, and it is a Tab stop, by Tab and by Shift+Tab, ringed on
/// its own edge and read by the alert's whole report, which Down
/// scrolls a whole line at a time to the refusal's last sentence, and
/// Up back, focus staying on it. It scrolled with nothing to say so and
/// no key to reach that sentence, its bound cutting a line at its foot;
/// the tests drew it in a 680 px window.
#[gpui::test]
async fn a_refused_write_s_box_holds_whole_lines_and_scrolls_by_key_at_18_pt(
    cx: &mut TestAppContext,
) {
    use crate::focus_ring::sweep;
    use crate::native_accessibility::written;
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    let report = refusal.to_string();
    assert!(
        report.ends_with(" Nothing was written; the tab now shows the repository found there."),
        "the refusal's last sentence: {report}"
    );
    let interface = *appearance::INTERFACE_TEXT_RANGE.end();
    assert_eq!(interface, 18, "the largest interface text size");
    a_refusal_shown(&app, cx, refusal, interface, size(px(461.), px(490.)));
    let (line, viewport, device) = cx.update(|window, _| {
        (
            crate::image_compare::text_line(appearance::ui_text(11.), window),
            window.viewport_size(),
            px(1.) / window.scale_factor(),
        )
    });
    let drawn = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        cx.debug_bounds(selector).expect(selector)
    };
    let (row, kept, text) = (
        drawn(cx, "operation-error-row"),
        drawn(cx, "operation-error-summary"),
        drawn(cx, "operation-error-text"),
    );
    let bound = appearance::ui_size(100.);
    let lines = (bound / line).floor();
    assert!(lines >= 2., "the bound {bound:?} holds lines of {line:?}");
    assert!(
        text.size.height > kept.size.height,
        "its words are taller than its box: {text:?} in {kept:?}"
    );
    assert!(
        (kept.size.height - line * lines).abs() <= device,
        "the box holds {lines} whole lines of {line:?}, the most {bound:?} holds: {kept:?}"
    );
    assert!(
        (text.top() - kept.top()).abs() <= device,
        "its first line starts at the box's top: {text:?} in {kept:?}"
    );
    assert!(
        kept.top() > row.top() && kept.bottom() < row.bottom(),
        "inside the row and its padding: {kept:?} in {row:?}"
    );
    assert!(
        row.top() >= px(0.) && row.bottom() <= viewport.height,
        "the row inside the window: {row:?} in {viewport:?}"
    );
    let bar = drawn(cx, "operation-error-scrollbar");
    assert!(
        bar.size.height > px(0.)
            && bar.top() >= kept.top() - device
            && bar.bottom() <= kept.bottom() + device
            && bar.right() <= kept.right() + device,
        "the toolkit's scrollbar cues the scroll, over the box: {bar:?} in {kept:?}"
    );
    let mut beside = kept.right();
    for selector in ["operation-error-details", "dismiss-operation-error"] {
        let button = drawn(cx, selector);
        assert!(
            button.left() >= beside
                && button.top() >= row.top()
                && button.bottom() <= row.bottom()
                && button.right() <= row.right()
                && button.right() <= viewport.width,
            "{selector} whole beside the line, inside the row and the window: {button:?} \
             in {row:?}"
        );
        beside = button.right();
    }
    // A Tab stop by either key, its ring on its own edge.
    let mut failures = Vec::new();
    for key in ["tab", "shift-tab"] {
        let mut reached = false;
        let mut walked = Vec::new();
        sweep::walk_each(
            &app,
            cx,
            key,
            &format!("the refused write's banner by {key}"),
            interface,
            &mut walked,
            &mut |cx, stop, rings| {
                if !cx.update(|window, _| crate::views::refusal_box_focused(window)) {
                    return;
                }
                reached = true;
                let kept = drawn(cx, "operation-error-box");
                let rings: Vec<_> = rings.iter().map(|ring| ring.bounds).collect();
                if !sweep::rings_edge(&rings, kept) {
                    failures.push(format!(
                        "{stop}: no ring on the box's edge, {kept:?}, only {rings:?}"
                    ));
                }
            },
        );
        failures.extend(walked);
        if !reached {
            failures.push(format!("{key} never focused the refusal's box"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
    for _ in 0..80 {
        if cx.update(|window, _| crate::views::refusal_box_focused(window)) {
            break;
        }
        cx.simulate_keystrokes("tab");
        draw(cx);
    }
    let focused = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, _| crate::views::refusal_box_focused(window))
    };
    assert!(focused(cx), "Tab reaches the refusal's box");
    // Read whole: the stop is the alert, named and valued by the whole
    // report.
    written::forget();
    draw(cx);
    let id = app.read_with(cx, |app, _| app.error_refusals);
    let node = written::get(&format!("operation-error-summary-{id}"))
        .expect("the box's node")
        .node;
    assert_eq!(
        node.role(),
        gpui::accesskit::Role::Alert,
        "the box is the alert"
    );
    assert_eq!(
        node.label(),
        Some(report.as_str()),
        "the stop reads the whole refusal"
    );
    let scrolled = |cx: &mut gpui::VisualTestContext| {
        let (kept, text) = (
            drawn(cx, "operation-error-summary"),
            drawn(cx, "operation-error-text"),
        );
        (kept.top() - text.top(), kept, text)
    };
    let press = |key: &str, cx: &mut gpui::VisualTestContext| {
        cx.simulate_keystrokes(key);
        draw(cx);
    };
    let (mut at, _, _) = scrolled(cx);
    assert!(at.abs() <= device, "from its top: {at:?}");
    let mut steps = 0;
    loop {
        press("down", cx);
        let (now, kept, text) = scrolled(cx);
        let whole = (now / line).round();
        assert!(
            (now - line * whole).abs() <= device,
            "Down leaves whole lines in the box: {now:?} past its top, lines of {line:?}"
        );
        if (now - at).abs() <= device {
            // At its end: the refusal's last line, its last sentence's
            // end, at the box's foot, inside it.
            assert!(
                (text.bottom() - kept.bottom()).abs() <= device,
                "Down reaches the refusal's last line: {text:?} in {kept:?}"
            );
            break;
        }
        assert!(
            (now - at - line).abs() <= device,
            "Down scrolls a line: {at:?} to {now:?}"
        );
        at = now;
        steps += 1;
        assert!(steps < 40, "Down reaches the end");
    }
    assert!(steps >= 1, "Down scrolled the box");
    assert!(focused(cx), "Down keeps focus on the box");
    press("up", cx);
    assert!(
        (scrolled(cx).0 - (at - line)).abs() <= device,
        "Up scrolls back a line"
    );
    assert!(focused(cx), "Up keeps focus on the box");
}

/// Presses Tab until the refusal's box holds focus.
fn tab_to_the_refusal_s_box(cx: &mut gpui::VisualTestContext) {
    for _ in 0..80 {
        if cx.update(|window, _| crate::views::refusal_box_focused(window)) {
            return;
        }
        cx.simulate_keystrokes("tab");
        crate::views::tests::draw(cx);
    }
    panic!("Tab never reached the refusal's box");
}

/// Whether the installed Button ring is painted around `selector`: a
/// bordered quad the ring's room outside the control.
fn button_ringed(cx: &mut gpui::VisualTestContext, selector: &'static str) -> bool {
    let control = cx.debug_bounds(selector).expect(selector);
    let ring = control.dilate(cx.read(appearance::button_ring_room));
    cx.update(|window, _| {
        let scale = window.scale_factor();
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.border_widths.top.0 > 0.)
            .any(|quad| {
                let logical = |value: ScaledPixels| px(value.as_f32() / scale);
                let (origin, extent) = (quad.bounds.origin, quad.bounds.size);
                let quad = Bounds::new(
                    point(logical(origin.x), logical(origin.y)),
                    size(logical(extent.width), logical(extent.height)),
                );
                [
                    (quad.left(), ring.left()),
                    (quad.top(), ring.top()),
                    (quad.right(), ring.right()),
                    (quad.bottom(), ring.bottom()),
                ]
                .into_iter()
                .all(|(drawn, edge)| (drawn - edge).abs() < px(0.5))
            })
    })
}

/// At 18 pt in a 461 × 490 half tile, the refusal's box keeps its 1 px
/// keyboard ring clear of its words on every side, at the test
/// platform's scale 2 and at the fractional 1.25 and 1.5 a desktop sets:
/// the region that clips them, holding its whole lines, lies the Button
/// ring's room snapped to device pixels inside the ring (3, 3.2 and
/// 2.67 px), the same on every side, and a wider installed Button ring's
/// room as File History's failed message keeps it (4 px at 1.5), with
/// the first glyph at its top left and, scrolled to its end, the last
/// line at its foot, while the words keep the left edge and the wrap
/// room a line Git answered has in the banner. Drawn on the box's own
/// edge, the ring lay over the first column of letters and the first
/// line's tops; a fixed 3 px kept its room from an installed ring's.
#[gpui::test]
async fn a_refused_write_s_ring_clears_its_words_on_every_side_at_18_pt(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    use gpui_kit::component::{FocusRing, Theme};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    let half_tile = size(px(461.), px(490.));
    // A resize takes the platform's scale again, so each scale is set
    // after it.
    let at = |cx: &mut gpui::VisualTestContext, scale: f32| {
        cx.simulate_resize(half_tile);
        cx.update(|window, _| window.set_scale_factor(scale));
        draw(cx);
        assert_eq!(cx.update(|window, _| window.scale_factor()), scale);
    };
    let installed = cx.read(|cx| Theme::global(cx).button_focus_ring);
    let wider = FocusRing {
        width: px(2.),
        gap: px(2.),
        ..installed
    };
    let cases = [(2., None), (1.25, None), (1.5, None), (1.5, Some(wider))];
    // A line Git answered at each scale, whose edges the words keep.
    a_refusal_shown(&app, cx, "Short".into(), 18, half_tile);
    let answered: Vec<_> = cases
        .iter()
        .map(|&(scale, _)| {
            at(cx, scale);
            cx.debug_bounds("operation-error-summary").expect("a line")
        })
        .collect();
    app.update(cx, |app, cx| {
        app.operation_error = Some(refusal);
        cx.notify();
    });
    at(cx, cases[0].0);
    tab_to_the_refusal_s_box(cx);
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let drawn = |cx: &mut gpui::VisualTestContext, selector: &'static str| {
        cx.debug_bounds(selector).expect(selector)
    };
    for (&(scale, ring), answered) in cases.iter().zip(answered) {
        // The box keeps focus as the scale changes; Up back to its top.
        at(cx, scale);
        let scale = if let Some(ring) = ring {
            cx.update(|window, cx| {
                Theme::global_mut(cx).button_focus_ring = ring;
                app.update(cx, |_, cx| cx.notify());
                window.refresh();
            });
            draw(cx);
            format!("{scale} with a {:?} Button ring", ring.gap + ring.width)
        } else {
            scale.to_string()
        };
        for _ in 0..40 {
            cx.simulate_keystrokes("up");
            draw(cx);
        }
        assert!(
            cx.update(|window, _| crate::views::refusal_box_focused(window)),
            "at {scale}, the box keeps focus"
        );
        let (line, device, room) = cx.update(|window, cx| {
            (
                crate::image_compare::text_line(appearance::ui_text(11.), window),
                px(1.) / window.scale_factor(),
                window.pixel_snap(appearance::button_ring_room(cx)),
            )
        });
        let ring = |cx: &mut gpui::VisualTestContext, kept: Bounds<Pixels>| {
            let rings: Vec<_> = crate::focus_ring::painted_outlines(cx, accent)
                .into_iter()
                .filter(|ring| ring.bounds.contains(&kept.center()))
                .collect();
            assert!(
                rings.len() == 1 && rings[0].whole,
                "at {scale}, one whole ring around the box: {rings:?}"
            );
            rings[0].bounds
        };
        // The room on every side is the snapped room itself, whole
        // device pixels: within a device pixel of 3 px, a room the
        // layout rounds to another pixel count would pass.
        let clear = |ring: Bounds<Pixels>, kept: Bounds<Pixels>| {
            [
                (kept.left() - ring.left(), "left"),
                (kept.top() - ring.top(), "top"),
                (ring.right() - kept.right(), "right"),
                (ring.bottom() - kept.bottom(), "bottom"),
            ]
            .into_iter()
            .filter(|(gap, _)| (*gap - room).abs() > px(0.01))
            .map(|(gap, side)| format!("{side} {gap:?}"))
            .collect::<Vec<_>>()
        };
        let (kept, text) = (
            drawn(cx, "operation-error-summary"),
            drawn(cx, "operation-error-text"),
        );
        assert!(
            (kept.left() - answered.left()).abs() <= device
                && (kept.right() - answered.right()).abs() <= device,
            "at {scale}, the banner's left edge and wrap room: {kept:?}, a line Git answered {answered:?}"
        );
        assert!(
            text.size.height > kept.size.height,
            "at {scale}, its words scroll: {text:?} in {kept:?}"
        );
        let around = ring(cx, kept);
        assert_eq!(
            clear(around, kept),
            Vec::<String>::new(),
            "at {scale}, the ring {room:?} outside the words' region {kept:?}: {around:?}"
        );
        assert!(
            (text.left() - kept.left()).abs() <= device
                && (text.top() - kept.top()).abs() <= device,
            "at {scale}, the first glyph at the region's top left: {text:?} in {kept:?}"
        );
        assert!(
            (kept.size.height / line - (kept.size.height / line).round()).abs() * line <= device,
            "at {scale}, the region holds whole lines of {line:?}: {kept:?}"
        );
        for _ in 0..40 {
            cx.simulate_keystrokes("down");
            draw(cx);
        }
        let (kept, text) = (
            drawn(cx, "operation-error-summary"),
            drawn(cx, "operation-error-text"),
        );
        assert!(
            (text.bottom() - kept.bottom()).abs() <= device,
            "at {scale}, Down reaches the last line, at the region's foot: {text:?} in {kept:?}"
        );
        let around = ring(cx, kept);
        assert_eq!(
            clear(around, kept),
            Vec::<String>::new(),
            "at {scale}, at the end, the ring {room:?} below the last line {kept:?}: {around:?}"
        );
    }
    cx.update(|window, cx| {
        Theme::global_mut(cx).button_focus_ring = installed;
        window.refresh();
    });
}

/// From the refusal's box, while it scrolls, Tab moves on to Details…
/// and then Dismiss, and Shift+Tab back to the box: the order they are
/// read in, the words first.
#[gpui::test]
async fn tab_moves_from_a_refused_write_s_box_to_details_then_dismiss(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal, 18, size(px(461.), px(490.)));
    tab_to_the_refusal_s_box(cx);
    let at = |cx: &mut gpui::VisualTestContext| {
        let mut at = Vec::new();
        if cx.update(|window, _| crate::views::refusal_box_focused(window)) {
            at.push("box");
        }
        for (selector, name) in [
            ("operation-error-details", "Details…"),
            ("dismiss-operation-error", "Dismiss"),
        ] {
            if button_ringed(cx, selector) {
                at.push(name);
            }
        }
        at
    };
    let mut walked = vec![at(cx)];
    for key in ["tab", "tab", "shift-tab", "shift-tab"] {
        cx.simulate_keystrokes(key);
        draw(cx);
        walked.push(at(cx));
    }
    assert_eq!(
        walked,
        [
            vec!["box"],
            vec!["Details…"],
            vec!["Dismiss"],
            vec!["Details…"],
            vec!["box"]
        ],
        "Tab and Shift+Tab through the banner"
    );
}

/// Made to fit while it holds focus, by a window grown around it, the
/// refusal's box keeps focus, drawing no scrollbar, and the next Tab
/// moves on to Details…, as it does from the box that scrolls.
#[gpui::test]
async fn a_refused_write_s_box_grown_to_fit_keeps_focus_until_the_next_tab(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal, 18, size(px(461.), px(490.)));
    tab_to_the_refusal_s_box(cx);
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    draw(cx);
    assert!(
        cx.debug_bounds("operation-error-scrollbar").is_none(),
        "the refusal fits the grown window"
    );
    assert!(
        cx.update(|window, _| crate::views::refusal_box_focused(window)),
        "the box keeps focus"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        button_ringed(cx, "operation-error-details"),
        "the next Tab moves on to Details…"
    );
}

/// While the refusal's box holds focus, the same refusal reported again
/// opens it at its top, and a shorter one that fits keeps focus on it,
/// drawing no scrollbar, the next Tab moving on to Details…. Keyed on its
/// line alone, the same refusal again opened where the last was left
/// scrolled. Gone as a line Git answered takes the place of a refusal
/// that replaced another while it held focus, the box gives focus to the
/// control the first write was refused on, here Targets, which the
/// window's ring shows on: had the refusal that replaced another noted
/// the box itself as that control, Targets was lost.
#[gpui::test]
async fn a_refused_write_s_box_keeps_focus_as_another_refusal_replaces_it(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal.clone(), 18, size(px(461.), px(490.)));
    let device = cx.update(|window, _| px(1.) / window.scale_factor());
    let targets = tab_to_targets(cx);
    let report = |failure: crate::views::OperationFailure, cx: &mut gpui::VisualTestContext| {
        a_failure_reported(&app, cx, Some(failure));
        draw(cx);
    };
    // A write refused while focus rests on Targets.
    report(refusal.clone(), cx);
    tab_to_the_refusal_s_box(cx);
    let scrolled = |cx: &mut gpui::VisualTestContext| {
        let kept = cx.debug_bounds("operation-error-summary").expect("its box");
        let text = cx.debug_bounds("operation-error-text").expect("its words");
        kept.top() - text.top()
    };
    for _ in 0..2 {
        cx.simulate_keystrokes("down");
        draw(cx);
    }
    assert!(scrolled(cx) > device, "Down scrolled the box");
    report(refusal.clone(), cx);
    assert!(
        scrolled(cx).abs() <= device,
        "the same refusal again opens at its top: {:?}",
        scrolled(cx)
    );
    assert!(
        cx.update(|window, _| crate::views::refusal_box_focused(window)),
        "the box keeps focus as the refusal comes again"
    );
    a_failure_reported(
        &app,
        cx,
        Some("fatal: unable to access 'https://example.invalid/': Could not resolve host".into()),
    );
    let after: Vec<_> = (0..2).map(|_| a_frame(cx)).collect();
    assert_eq!(
        after,
        vec![Some(targets.clone()); 2],
        "the box gone, focus moves to Targets, where the first write was refused"
    );
    assert!(
        app.read_with(cx, |app, _| app.focus_ring.shows(&targets))
            && button_ringed(cx, "git-actions-toggle"),
        "Targets draws the ring the window shows on it"
    );
    report(refusal, cx);
    tabs_to_the_refusal_s_box(cx);
    report(
        crate::views::OperationFailure::refused("Git was not started."),
        cx,
    );
    draw(cx);
    assert!(
        cx.debug_bounds("operation-error-scrollbar").is_none(),
        "the shorter refusal fits"
    );
    assert!(
        cx.update(|window, _| crate::views::refusal_box_focused(window)),
        "the box keeps focus as a shorter refusal replaces it"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert!(
        button_ringed(cx, "operation-error-details"),
        "the next Tab moves on to Details…"
    );
}

/// A refused write's box that holds focus as a dialog opens from it,
/// gone under the dialog as a line Git answered takes the refusal's
/// place, gives focus to the control the write was refused on, here
/// Targets, ringed, as the dialog closes and gives focus back to the
/// box. Let go while the dialog was open, the control was lost and focus
/// went on to History's commits.
#[gpui::test]
async fn a_refused_write_s_box_gone_under_a_dialog_gives_focus_to_the_control_as_it_closes(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal.clone(), 18, size(px(461.), px(490.)));
    let targets = tab_to_targets(cx);
    // A write refused while focus rests on Targets.
    a_failure_reported(&app, cx, Some(refusal));
    draw(cx);
    tab_to_the_refusal_s_box(cx);
    cx.update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog.title("Probe")));
    draw(cx);
    a_failure_reported(
        &app,
        cx,
        Some("fatal: unable to access 'https://example.invalid/': Could not resolve host".into()),
    );
    draw(cx);
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the dialog stays open"
    );
    assert!(
        cx.debug_bounds("operation-error-box").is_none(),
        "the line Git answered takes the box's place"
    );
    cx.update(|window, cx| window.close_dialog(cx));
    let after: Vec<_> = (0..2).map(|_| a_frame(cx)).collect();
    assert_eq!(
        after,
        vec![Some(targets.clone()); 2],
        "as the dialog closes, focus goes on from the box to Targets"
    );
    assert!(
        app.read_with(cx, |app, _| app.focus_ring.shows(&targets))
            && button_ringed(cx, "git-actions-toggle"),
        "Targets draws the ring the window shows on it"
    );
}

/// `failure` reported in the banner of `app`'s shown tab as a write's
/// reply reports it (`GitTurtle::tab_operation_feedback`), a fresh
/// refusal each time; `None` takes the banner away.
fn a_failure_reported(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    failure: Option<crate::views::OperationFailure>,
) {
    app.update(cx, |app, cx| {
        let path = app.path.clone().expect("the tab's repository");
        app.tab_operation_feedback(&path, None, failure, cx);
        cx.notify();
    });
}

/// One frame of `cx`'s window, and where focus is after it.
fn a_frame(cx: &mut gpui::VisualTestContext) -> Option<FocusHandle> {
    cx.update(|window, cx| {
        window.simulate_next_frame(cx);
        window.draw(cx).clear(cx);
    });
    cx.executor().run_until_parked();
    cx.update(|window, cx| window.focused(cx))
}

/// Presses Tab from where focus is until the refusal's box holds it, and
/// returns the presses taken.
fn tabs_to_the_refusal_s_box(cx: &mut gpui::VisualTestContext) -> usize {
    for press in 1..=80 {
        cx.simulate_keystrokes("tab");
        crate::views::tests::draw(cx);
        if cx.update(|window, _| crate::views::refusal_box_focused(window)) {
            return press;
        }
    }
    panic!("Tab never reached the refusal's box");
}

/// Presses Tab until Targets draws its ring, and returns its focus.
fn tab_to_targets(cx: &mut gpui::VisualTestContext) -> FocusHandle {
    for _ in 0..80 {
        if button_ringed(cx, "git-actions-toggle") {
            return cx
                .update(|window, cx| window.focused(cx))
                .expect("Targets holds focus");
        }
        cx.simulate_keystrokes("tab");
        crate::views::tests::draw(cx);
    }
    panic!("Tab never reached Targets");
}

/// At 18 pt in a 461 × 490 half tile, a refused write's box that holds
/// focus as a line Git answered takes the refusal's place gives focus,
/// in the frame that draws the line, to the control the write was
/// refused on, where focus rested as the refusal came, here Targets: one
/// move, heard once, the control ringed, and Tab moving on from it. The
/// refusal reported again is a Tab stop again, reached from Targets
/// within the page's stops. Focus once stayed on the box no frame drew, which
/// the window's ring kept alive: no key reached a binding, so Tab moved
/// nothing, the new refusal's box, under another handle, never reached.
#[gpui::test]
async fn a_refused_write_s_box_gone_with_focus_gives_it_to_the_control_refused_on(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal.clone(), 18, size(px(461.), px(490.)));
    let targets = tab_to_targets(cx);
    // A write refused while focus rests on Targets.
    a_failure_reported(&app, cx, Some(refusal.clone()));
    draw(cx);
    tabs_to_the_refusal_s_box(cx);
    // From the box round to it again: the page's stops.
    let cycle = tabs_to_the_refusal_s_box(cx);
    a_failure_reported(
        &app,
        cx,
        Some("fatal: unable to access 'https://example.invalid/': Could not resolve host".into()),
    );
    let after: Vec<_> = (0..4).map(|_| a_frame(cx)).collect();
    assert_eq!(
        after,
        vec![Some(targets.clone()); 4],
        "focus moves to Targets in the frame that draws the line, once, and stays"
    );
    assert!(
        cx.debug_bounds("operation-error-summary").is_some()
            && cx.debug_bounds("operation-error-box").is_none(),
        "the line Git answered takes the box's place"
    );
    assert!(
        button_ringed(cx, "git-actions-toggle"),
        "Targets draws its ring"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    assert_ne!(
        cx.update(|window, cx| window.focused(cx)),
        Some(targets.clone()),
        "Tab moves on from Targets"
    );
    cx.simulate_keystrokes("shift-tab");
    draw(cx);
    assert_eq!(cx.update(|window, cx| window.focused(cx)), Some(targets));
    a_failure_reported(&app, cx, Some(refusal));
    draw(cx);
    let again = tabs_to_the_refusal_s_box(cx);
    assert!(
        again <= cycle,
        "the refusal again is reached within the page's {cycle} stops: {again}"
    );
}

/// A refused write's box that holds focus as nothing takes the refusal's
/// place, where focus rested on nothing a person can see as the refusal
/// came, the window's root, gives focus to the shown mode's own list,
/// History's commits, which the window names as its pane, never to
/// nothing; Tab moves on from it and reaches the next refusal's box.
#[gpui::test]
async fn a_refused_write_s_box_gone_with_focus_and_no_control_gives_it_to_the_list(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal.clone(), 18, size(px(461.), px(490.)));
    let (root, list) = app.read_with(cx, |app, _| (app.app_focus.clone(), app.focus.clone()));
    cx.update(|window, cx| window.focus(&root, cx));
    a_failure_reported(&app, cx, Some(refusal.clone()));
    draw(cx);
    tab_to_the_refusal_s_box(cx);
    app.update(cx, |app, _| app.pane = crate::Pane::Files);
    a_failure_reported(&app, cx, None);
    assert_eq!(
        a_frame(cx),
        Some(list.clone()),
        "focus moves to History's commits"
    );
    let accent: Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let edge = cx
        .debug_bounds("history-list-edge")
        .expect("the list's edge");
    let outlines = crate::focus_ring::painted_outlines(cx, accent);
    assert!(
        outlines.iter().any(|ring| ring.whole
            && [
                (ring.bounds.left(), edge.left()),
                (ring.bounds.top(), edge.top()),
                (ring.bounds.right(), edge.right()),
                (ring.bounds.bottom(), edge.bottom()),
            ]
            .into_iter()
            .all(|(drawn, at)| (drawn - at).abs() < px(0.5))),
        "History's commits draw their outline whole on their edge {edge:?}: {outlines:?}"
    );
    assert!(
        app.read_with(cx, |app, _| app.pane == crate::Pane::History),
        "the window names the list's pane"
    );
    cx.simulate_keystrokes("tab");
    draw(cx);
    let moved = cx.update(|window, cx| window.focused(cx));
    assert!(
        moved.is_some() && moved != Some(list) && moved != Some(root),
        "Tab moves on from the list: {moved:?}"
    );
    a_failure_reported(&app, cx, Some(refusal));
    draw(cx);
    tabs_to_the_refusal_s_box(cx);
}

/// A refusal that fits its line's box, at 13 pt in a window 1,480 wide,
/// draws no scrollbar and is no Tab stop, by Tab or by Shift+Tab:
/// nothing in it is left for a key to reach.
#[gpui::test]
async fn a_refused_write_that_fits_its_box_is_no_tab_stop(cx: &mut TestAppContext) {
    use crate::focus_ring::sweep;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    a_refusal_shown(&app, cx, refusal, 13, size(px(1480.), px(980.)));
    let kept = cx
        .debug_bounds("operation-error-summary")
        .expect("its line");
    let text = cx.debug_bounds("operation-error-text").expect("its words");
    assert!(
        (text.size.height - kept.size.height).abs() < px(0.5),
        "its words fit the box: {text:?} in {kept:?}"
    );
    assert!(
        cx.debug_bounds("operation-error-scrollbar").is_none(),
        "a refusal that fits draws no scrollbar"
    );
    let mut failures = Vec::new();
    for key in ["tab", "shift-tab"] {
        sweep::walk_each(
            &app,
            cx,
            key,
            &format!("the refused write's banner by {key}"),
            13,
            &mut failures,
            &mut |cx, stop, _| {
                assert!(
                    !cx.update(|window, _| crate::views::refusal_box_focused(window)),
                    "{stop}: a refusal that fits is no Tab stop"
                );
            },
        );
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// A refusal before Git started, of a repository at a 74-character
/// root as macOS's per-user temporary folder gives one, is laid out
/// whole on screen, half tile or wide: wrapped inside its box, on as
/// many lines as its words take, scrolled inside a bounded height
/// where they take more, and inside the banner's row with its padding.
/// Cut to one line with an ellipsis, it hid the path Git now finds and
/// "Git was not started" in any window narrower than about 1,600
/// pixels, and the row, clipped at 100 pixels, hid the top and bottom
/// of a taller line.
#[gpui::test]
async fn a_refused_write_s_line_is_laid_out_whole_at_every_width(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let refusal = a_refusal_at_a_74_character_root(&fixture.path().join("wrap"));
    let line = refusal.banner().to_string();
    let text_size = crate::appearance::ui_text(11.);
    for width in [461., 1480.] {
        cx.simulate_resize(size(px(width), px(680.)));
        // One line's height: a line Git answered, cut to one.
        app.update(cx, |app, cx| {
            app.operation_error = Some("Short".into());
            cx.notify();
        });
        draw(cx);
        let one = cx.debug_bounds("operation-error-summary").expect("a line");
        app.update(cx, |app, cx| {
            app.operation_error = Some(refusal.clone());
            cx.notify();
        });
        draw(cx);
        let at = format!("{width} wide");
        let row = cx.debug_bounds("operation-error-row").expect("the banner");
        let summary = cx
            .debug_bounds("operation-error-summary")
            .expect("its line");
        let text = (cx.debug_bounds("operation-error-text")).expect("the refusal's text");
        let whole = cx.update(|window, _| crate::views::line_widths(&[(&line, text_size)], window));
        assert!(
            whole > summary.size.width,
            "{at}: the line needs more than one line"
        );
        assert!(
            text.size.width <= summary.size.width,
            "{at}: wrapped inside its box"
        );
        // Every line at most the box's width, so the lines laid out
        // hold the whole line's width only if none was cut.
        assert!(
            f32::from(text.size.height) * f32::from(text.size.width)
                >= f32::from(whole) * f32::from(one.size.height),
            "{at}: {text:?} holds {whole:?} at {one:?} a line"
        );
        assert!(
            summary.size.height <= crate::appearance::ui_size(100.),
            "{at}: a bounded height, which scrolls: {summary:?}"
        );
        assert!(
            summary.top() > row.top() && summary.bottom() < row.bottom(),
            "{at}: inside the row and its padding: {summary:?} in {row:?}"
        );
    }
}

/// Show latest that finds a re-clone at the tab's path installs it in
/// place as a fresh capture, as an accepted Refresh does: what was read
/// of the replaced repository goes and the found one's status is read,
/// so Push and Commit refuse until it lands and Targets then name the
/// found one's remote. Installed over the status and remotes read
/// before, Push pushed the found repository's `main` to its own remote
/// while Targets named the other's (security probe S1, FU44-A).
#[gpui::test]
async fn show_latest_over_a_re_clone_captures_it_afresh(cx: &mut TestAppContext) {
    assert_a_capture_shows_nothing_from_before(cx, Replaced::InPlace, |app, cx, _| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_latest_history(window, cx)));
    })
    .await;
}

/// A Refresh that finds the tab's repository through a folder above its
/// root re-pointed at a folder holding another repository by the same
/// name, which the reopen follows (`worker::FoldersAbove`), captures it
/// afresh: at other paths only the inodes tell the repository, and
/// they differ. Compared only at the same path, it kept the status read
/// before, and Push pushed the found repository's `main` to its own
/// remote while Targets named the other's (security probe S3, FU44-A).
#[cfg(unix)]
#[gpui::test]
async fn a_refresh_through_a_re_pointed_folder_above_captures_another_repository_afresh(
    cx: &mut TestAppContext,
) {
    assert_a_capture_shows_nothing_from_before(cx, Replaced::Above, |app, cx, _| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    })
    .await;
}

/// A quiet read of a Git change that finds a re-clone at the tab's path
/// captures it afresh, as an accepted Refresh does: what was read of the
/// replaced repository goes and the found one's status is read
/// explicitly, so Push and Commit refuse until it lands. It once took
/// the working state its read had gone through the window's handle for,
/// by path, which may be either repository's.
#[gpui::test]
async fn a_quiet_read_that_finds_a_re_clone_captures_it_afresh(cx: &mut TestAppContext) {
    assert_a_capture_shows_nothing_from_before(cx, Replaced::InPlace, |app, cx, _| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.automatic.hold_quiet_reads(false);
                app.queue_automatic_refresh(
                    crate::local_refresh::LocalChange {
                        git: true,
                        worktree: true,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
            })
        });
        quiet_reads_landed(app, cx);
        app.update(cx, |app, _| app.automatic.hold_quiet_reads(true));
    })
    .await;
}

/// A quiet read that finds a re-clone at the tab's path while History
/// is scoped to a branch the found repository lacks does what an Open
/// with a vanished scope does: it reads the found repository's All
/// history in place, says "History scope changed: …. Showing All
/// history." and drops the scope, so the tab saves neither the scope
/// nor the pinned tips from before, and History selects its newest row
/// as an Open does. The replaced history's paging goes with its rows:
/// kept, Older asked the found repository for the replaced traversal's
/// next page (FU44-C3's N4). Installing only the found repository's
/// metadata, it once left History empty under "The displayed history is
/// retained".
#[gpui::test]
async fn a_quiet_read_that_finds_a_re_clone_beside_a_vanished_scope_reads_all_history(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::{fixture_git, fixture_repository};
    let page = crate::history_paging::PAGE_SIZE;
    let (fixture, app, cx) = crate::views::tests::history_window_from(
        cx,
        &crate::views::tests::history_script(page + 1, 1),
    )
    .await;
    let base = fixture.path().to_owned();
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    fixture_git(&root, &["branch", "before"]);
    let scope = worker::Scope::Branch {
        name: "before".into(),
        remote: false,
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open(root.clone(), Some(("before".into(), scope)), window, cx)
        })
    });
    crate::views::tests::settle(&app, cx).await;
    let paging = |app: &GitTurtle, cx: &App| {
        (
            app.history_paging.scope.is_some(),
            app.history_paging.offset,
            app.history_paging.next_offset,
            app.tab_bookmark(cx).pinned.is_some(),
        )
    };
    assert_eq!(
        app.read_with(cx, paging),
        (true, 0, Some(page), true),
        "the scoped history read a page at a time, its scope saved"
    );
    let tip = |root: &Path| {
        let output = crate::views::tests::fixture_git_output(root, &["rev-parse", "HEAD"]);
        String::from_utf8_lossy(&output.stdout).trim().to_owned()
    };
    let replaced_tip = tip(&root);
    let third = fixture_repository(base.join("third"));
    fixture_git(
        third.path(),
        &["commit", "-q", "--allow-empty", "-m", "Third"],
    );
    std::fs::rename(root.join(".git"), base.join("before-git-away")).unwrap();
    std::fs::rename(third.git_dir(), root.join(".git")).unwrap();
    let found_tip = tip(&root);
    let found = gitturtle_core::GitRepository::open(&root)
        .unwrap()
        .git_dir_inode();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.automatic.hold_quiet_reads(false);
            app.queue_automatic_refresh(
                crate::local_refresh::LocalChange {
                    git: true,
                    worktree: true,
                    ..Default::default()
                },
                window,
                cx,
            );
        })
    });
    // Landed once the found repository's status read and watch, which
    // the capture asks for on the operation thread and which hold the
    // rescan back, and the history it reads in place have answered too:
    // the reader's idle wait alone never saw the capture land.
    let landed = |app: &GitTurtle, _: &App| {
        app.repository
            .as_ref()
            .is_some_and(|repo| repo.git_dir_inode() == found)
            && app.loading.is_none()
            && app.task.is_none()
            && !app.automatic.quiet_read_requested()
            && app.automatic.replies_landed()
            && app.status_task.is_none()
    };
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if app.read_with(cx, landed) {
            break;
        }
        app.read_with(cx, |app, _| app.operations.drain());
        app.read_with(cx, |app, _| app.worker.wait_idle());
    }
    assert!(
        app.read_with(cx, landed),
        "the capture and its reads landed"
    );
    app.update(cx, |app, _| app.automatic.hold_quiet_reads(true));
    crate::views::tests::settle(&app, cx).await;
    let (subjects, selected, scope, notice, banner) = app.read_with(cx, |app, cx| {
        (
            (app.commits.iter())
                .map(|commit| commit.subject.clone())
                .collect::<Vec<_>>(),
            app.selected_commit,
            (app.scope.is_some(), app.tab_bookmark(cx).scope.is_some()),
            app.operation_notice.clone(),
            app.operation_error_text(),
        )
    });
    assert_eq!(
        subjects.first().map(String::as_str),
        Some("Third"),
        "the found repository's history, newest first: {subjects:?}"
    );
    assert!(
        subjects.len() < page,
        "no row from before: {} rows",
        subjects.len()
    );
    assert_eq!(
        selected,
        Some(0),
        "its newest row selected, as an Open selects"
    );
    assert_eq!(
        scope,
        (false, false),
        "All history, saved without the scope"
    );
    assert!(
        notice.as_deref().is_some_and(|notice| {
            notice.starts_with("History scope changed: ")
                && notice.ends_with("Showing All history.")
        }),
        "it says so: {notice:?}"
    );
    assert!(
        !banner
            .as_deref()
            .is_some_and(|banner| banner.contains("retained")),
        "no claim of a history it does not show: {banner:?}"
    );
    let (next, pinned) = app.read_with(cx, |app, cx| {
        (app.history_paging.next_offset, app.tab_bookmark(cx).pinned)
    });
    assert_eq!(next, None, "no page from before");
    assert!(
        matches!(&pinned, Some(SavedHistoryScope::Pinned(tips))
            if tips.contains(&found_tip) && !tips.contains(&replaced_tip)),
        "the found repository's tips pinned, none from before: {pinned:?}"
    );
}

/// A quiet read that finds the tab's own repository lacking History's
/// scope, a branch deleted outside the app, keeps the displayed history
/// as its banner says: its rows, and the paging they were read at, so
/// Older still continues them and the tab saves their pinned tips and
/// offset. Only a re-clone's landing drops the paging and reads All
/// history, its rows gone with the replaced repository (FU44-C5
/// re-check S1).
#[gpui::test]
async fn a_quiet_read_that_finds_the_scope_gone_keeps_the_history_it_shows(
    cx: &mut TestAppContext,
) {
    use crate::views::tests::fixture_git;
    let page = crate::history_paging::PAGE_SIZE;
    let (_fixture, app, cx) = crate::views::tests::history_window_from(
        cx,
        &crate::views::tests::history_script(page + 1, 1),
    )
    .await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    fixture_git(&root, &["branch", "before"]);
    let scope = worker::Scope::Branch {
        name: "before".into(),
        remote: false,
    };
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open(root.clone(), Some(("before".into(), scope)), window, cx)
        })
    });
    crate::views::tests::settle(&app, cx).await;
    let paging = |app: &GitTurtle, cx: &App| {
        (
            app.history_paging.scope.is_some(),
            app.history_paging.offset,
            app.history_paging.next_offset,
            app.tab_bookmark(cx).pinned.is_some(),
        )
    };
    assert_eq!(app.read_with(cx, paging), (true, 0, Some(page), true));
    let rows = app.read_with(cx, |app, _| app.commits.len());
    fixture_git(&root, &["branch", "-D", "before"]);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.automatic.hold_quiet_reads(false);
            app.queue_automatic_refresh(
                crate::local_refresh::LocalChange {
                    git: true,
                    worktree: true,
                    ..Default::default()
                },
                window,
                cx,
            );
        })
    });
    quiet_reads_landed(&app, cx);
    app.update(cx, |app, _| app.automatic.hold_quiet_reads(true));
    crate::views::tests::settle(&app, cx).await;
    let banner = app.read_with(cx, |app, _| app.operation_error_text());
    assert!(
        banner
            .as_deref()
            .is_some_and(|banner| banner.contains("The displayed history is retained")),
        "{banner:?}"
    );
    assert_eq!(
        app.read_with(cx, |app, _| app.commits.len()),
        rows,
        "its rows kept"
    );
    assert_eq!(
        app.read_with(cx, paging),
        (true, 0, Some(page), true),
        "its paging kept, the bookmark pinned"
    );
}

#[gpui::test]
async fn open_s_fresh_capture_shows_nothing_from_before(cx: &mut TestAppContext) {
    assert_a_fresh_capture_shows_nothing_from_before(cx, |_, cx, root| {
        cx.update(|window, cx| window.dispatch_action(Box::new(crate::OpenRepository), cx));
        assert!(cx.did_prompt_for_paths(), "Open… asks for a folder");
        cx.simulate_path_prompt_response(|_| Some(vec![root.to_owned()]));
    })
    .await;
}

/// Until an Open's status read lands, the branch picker names the branch
/// the accepted snapshot found checked out, or claims none where it
/// found none, and Fetch, Pull and Push refuse saying the read, as
/// Changes says it, as does Targets' destination line. The palette's
/// Branch opens the snapshot's branch, as the picker's "Current branch
/// settings…" does, and says the read where the snapshot found none.
/// With no status they read a detached HEAD and no remote: "Detached
/// HEAD", "Switch to a local branch before pulling or pushing", "No
/// configured remote selected · Check Targets", "No remote configured"
/// and "Check out a named local branch first"; then Branch refused the
/// branch the picker named, saying the read.
#[gpui::test]
async fn an_open_says_its_status_is_being_read_until_it_lands(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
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
    let picker = || crate::branch_actions::PICKER_LABEL.with(|label| label.borrow().clone());
    let tooltip = |id: &str| {
        crate::views::CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get(id).cloned())
    };
    let reading = crate::workspace::READING_WORKING_TREE;
    let destination = || {
        crate::workspace::TARGETS_DESTINATION
            .with(|line| line.borrow().as_ref().map(ToString::to_string))
    };
    let branch_reason = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            (app.read(cx)).menu_command_reason(
                crate::command_palette::CommandId::Branch,
                window,
                cx,
            )
        })
    };
    for (repository, while_read, branch_while_read, read, branch_once_read) in [
        (&topic, "topic", None, "topic", None),
        (
            &detached,
            crate::branch_actions::READING,
            Some(reading),
            "Detached HEAD",
            Some("Check out a named local branch first"),
        ),
    ] {
        let held = app.read_with(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_repository_tab(repository.path().to_owned(), window, cx);
                app.git_actions_open = true;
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
            app.read_with(cx, |app, _| app.work_status.is_none()
                && app.status_task.is_some()),
            "{while_read}: its status read waits"
        );
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            picker().as_deref(),
            Some(while_read),
            "the picker while read"
        );
        for id in ["fetch", "pull", "push"] {
            assert!(cx.debug_bounds(id).is_some(), "{while_read}: {id} drawn");
            let refusal = crate::workspace::refusals::get(id).expect("drawn");
            assert!(
                refusal.announced && !refusal.dimmed,
                "{while_read}: {id} refuses, its look waiting"
            );
            let said = tooltip(id).unwrap_or_default();
            assert!(said.ends_with(reading), "{while_read}: {id} says {said}");
        }
        // The look comes once the read has lasted a moment, as a
        // write's does (`GitTurtle::track_unread_look`).
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        for id in ["fetch", "pull", "push"] {
            let refusal = crate::workspace::refusals::get(id).expect("drawn");
            assert!(
                refusal.announced && refusal.dimmed,
                "{while_read}: {id} looks refused"
            );
        }
        assert_eq!(
            destination().as_deref(),
            Some(reading),
            "{while_read}: Targets' destination"
        );
        assert_eq!(
            branch_reason(cx),
            branch_while_read,
            "{while_read}: the palette's Branch"
        );
        if branch_while_read.is_none() {
            // It opens the snapshot's branch, its settings read as the
            // picker's "Current branch settings…" reads them.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let path = app.path.clone();
                    app.run_menu_command(
                        crate::command_palette::CommandId::Branch,
                        &path,
                        window,
                        cx,
                    )
                })
            });
            assert_eq!(
                app.read_with(cx, |app, _| app.operation_busy),
                Some(crate::branch_actions::PREPARING),
                "{while_read}: Branch reads its settings"
            );
            app.update(cx, |app, _| app.cancel_branch_action());
        }
        drop(held);
        settle_tab_test(&app, cx).await;
        assert_eq!(picker().as_deref(), Some(read), "the picker once read");
        for id in ["fetch", "pull", "push"] {
            let said = tooltip(id).unwrap_or_default();
            assert!(!said.ends_with(reading), "{read}: {id} says {said}");
        }
        let line = destination().unwrap_or_default();
        assert!(
            line.starts_with("No remote configured"),
            "{read}: Targets once read says {line}"
        );
        assert_eq!(
            branch_reason(cx),
            branch_once_read,
            "{read}: Branch once read"
        );
    }
}

/// Before an Open's snapshot lands, with no repository installed and no
/// status read started, the status is not read yet either: the branch
/// picker reads "Reading…" and Fetch, Pull and Push refuse saying the
/// read, for an Open of a new path from History and for a cold switch
/// to a tab that is not marked. Until the snapshot landed they said
/// "Detached HEAD" and "No configured remote selected · Check Targets"
/// (FU39-A5 review probe).
#[gpui::test]
async fn an_open_says_its_status_is_being_read_before_its_snapshot_lands(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let topic = fixture_repository(fixture.path().join("topic"));
    fixture_git(
        topic.path(),
        &["commit", "-q", "--allow-empty", "-m", "Topic"],
    );
    fixture_git(topic.path(), &["switch", "-q", "-c", "topic"]);
    let picker = || crate::branch_actions::PICKER_LABEL.with(|label| label.borrow().clone());
    let tooltip = |id: &str| {
        crate::views::CONTROL_TOOLTIPS.with(|tooltips| tooltips.borrow().get(id).cloned())
    };
    let reading = crate::workspace::READING_WORKING_TREE;
    let assert_reading = |cx: &mut VisualTestContext, route: &str| {
        assert!(
            app.read_with(cx, |app, _| app.page == AppPage::Repository
                && app.repository.is_none()
                && app.loading.is_some()
                && app.status_task.is_none()),
            "{route}: its snapshot read waits"
        );
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        assert_eq!(
            picker().as_deref(),
            Some(crate::branch_actions::READING),
            "{route}: the picker"
        );
        for id in ["fetch", "pull", "push"] {
            assert!(cx.debug_bounds(id).is_some(), "{route}: {id} drawn");
            let refusal = crate::workspace::refusals::get(id).expect("drawn");
            assert!(refusal.announced, "{route}: {id} refuses");
            let said = tooltip(id).unwrap_or_default();
            assert!(said.ends_with(reading), "{route}: {id} says {said}");
        }
        // Looking it once the read has lasted a moment
        // (`GitTurtle::track_unread_look`).
        cx.executor()
            .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        for id in ["fetch", "pull", "push"] {
            let refusal = crate::workspace::refusals::get(id).expect("drawn");
            assert!(refusal.dimmed, "{route}: {id} looks refused");
        }
    };

    let held = app.read_with(cx, |app, _| app.worker.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(topic.path().to_owned(), window, cx);
            app.git_actions_open = true;
        })
    });
    assert_reading(cx, "an Open from History");
    drop(held);
    settle_tab_test(&app, cx).await;
    assert_eq!(picker().as_deref(), Some("topic"), "the Open's branch");

    app.update(cx, |app, _| app.repository_tabs.tabs[0].warm = None);
    let held = app.read_with(cx, |app, _| app.worker.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.switch_repository_tab(0, window, cx);
            app.git_actions_open = true;
        })
    });
    assert_reading(cx, "a cold switch");
    drop(held);
    settle_tab_test(&app, cx).await;
    assert_eq!(picker().as_deref(), Some("main"), "the switch's branch");
    for id in ["fetch", "pull", "push"] {
        let said = tooltip(id).unwrap_or_default();
        assert!(!said.ends_with(reading), "read: {id} says {said}");
    }
}

/// A row whose fresh capture fails keeps the tab's root, Git directories
/// and mark, and says what the Open found, as Open and the Local
/// workspaces row do: the tab shown with that failure, which the Projects
/// page says too when it is opened again.
#[gpui::test]
async fn a_projects_row_whose_capture_fails_keeps_the_marked_tab(cx: &mut TestAppContext) {
    let (fixture, app, cx, root, enclosing) = gone_inside_another(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh");
    let (git_dir, mark) = app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        (tab.git_dir.clone(), tab.error.clone())
    });
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    press_projects_row(&app, cx, &root);
    settle_tab_test(&app, cx).await;
    let hub = app.read_with(cx, |app, _| app.hub.clone());
    hub.read_with(cx, |hub, _| assert!(!hub.shown_busy(), "the wait is over"));
    let said = hub.read_with(cx, |hub, _| hub.shown_error().map(str::to_owned));
    let said = said.expect("what the Open found");
    assert!(!said.contains("is gone"), "not the mark's reason: {said}");
    app.read_with(cx, |app, _| {
        assert_eq!(app.page, AppPage::Repository, "the tab shown");
        assert_eq!(app.error.as_deref(), Some(said.as_str()));
        let tab = &app.repository_tabs.tabs[0];
        assert_eq!(tab.path, root, "its root");
        assert_eq!(tab.git_dir, git_dir, "its Git directories");
        assert_eq!(tab.error, mark, "its mark as it was");
        assert!(!app.repository_tabs.saved().tabs[0].unresolved);
    });
}

/// A row's fresh capture refused as the switch to its tab is, past the
/// retained allowance, ends the page's wait and says why under the row,
/// as the tab limit's refusal is said, and the tab strip says nothing.
/// Left waiting, every action on the page stayed refused under "Opening
/// project…" with nothing read; then it ended the wait and said why in
/// the strip. A whole tab's row refused so left the page waiting.
#[gpui::test]
async fn a_projects_row_refused_its_switch_ends_the_pages_wait(cx: &mut TestAppContext) {
    let (fixture, app, cx, root, third_git) = marked_by_a_swapped_git(cx).await;
    let other = fixture.path().join("other");
    open_another_tab(&app, cx, &other).await;
    open_another_tab(&app, cx, &fixture.path().join("another")).await;
    let other = app.read_with(cx, |app, _| app.repository_tabs.tabs[1].path.clone());
    let bytes = app.update(cx, |app, _| {
        let warm = app.repository_tabs.tabs[1]
            .warm
            .as_mut()
            .expect("the second tab retained");
        std::mem::replace(&mut warm.bytes, MAX_RETAINED_BYTES + 1)
    });
    let hub = app.read_with(cx, |app, _| app.hub.clone());
    for (row, what) in [
        (&root, "the marked tab's row"),
        (&other, "a whole tab's row"),
    ] {
        press_projects_row(&app, cx, row);
        settle_tab_test(&app, cx).await;
        hub.read_with(cx, |hub, _| {
            assert!(!hub.shown_busy(), "{what}: the wait is over");
            assert!(
                hub.shown_error()
                    .is_some_and(|said| said == RETAINED_ALLOWANCE_REFUSAL),
                "{what}: said under the row"
            );
        });
        app.read_with(cx, |app, _| {
            assert_eq!(app.page, AppPage::Projects, "{what}");
            assert_eq!(app.repository_tabs.active, Some(2), "{what}: refused");
            assert_eq!(
                app.repository_tabs.refusal, None,
                "{what}: not in the strip"
            );
            let tab = &app.repository_tabs.tabs[0];
            assert!(tab.error.is_some(), "{what}: its mark as it was");
            assert!(tab.warm.is_some(), "{what}: what it retained kept");
        });
    }

    // A refused switch ends only the wait its own Open began: an Open…
    // of the marked tab's folder while the page waits for a Clone says
    // why in the tab strip, the Clone's wait going on.
    cx.update(|window, cx| {
        hub.update(cx, |hub, cx| hub.wait_for_clone(cx));
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        });
    });
    crate::views::tests::draw(cx);
    hub.read_with(cx, |hub, _| {
        assert!(hub.shown_busy(), "the Clone's wait goes on")
    });
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.repository_tabs.refusal.as_deref(),
            Some(RETAINED_ALLOWANCE_REFUSAL),
            "the tab strip says why"
        );
    });
    hub.update(cx, |hub, cx| hub.set_busy(false, cx));
    app.update(cx, |app, _| {
        let warm = app.repository_tabs.tabs[1]
            .warm
            .as_mut()
            .expect("the second tab retained");
        warm.bytes = bytes;
    });
    // Asked again, with the allowance back, it reads.
    press_projects_row(&app, cx, &root);
    settle_tab_test(&app, cx).await;
    assert_recaptured(&app, cx, 0, &root, &third_git);
}

/// Open… of a marked tab's folder chosen while a write runs, which may
/// start after the picker opened, captures nothing: it says in the tab
/// strip that it waits for the write, in the words the palette and the
/// Projects page give it, and the tab keeps its mark, root and Git
/// directory, as the Projects and pane rows refuse it. It once captured
/// the tab afresh, and the write, failing safe, then named the replaced
/// repository on the fresh tab (FU39-A security review). Asked again
/// once the write ends, it captures the tab.
#[gpui::test]
async fn open_refuses_to_capture_a_marked_tab_while_a_write_runs(cx: &mut TestAppContext) {
    let (_fixture, app, cx, root, third_git) = marked_by_a_swapped_git(cx).await;
    let open = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.dispatch_action(Box::new(crate::OpenRepository), cx));
        assert!(cx.did_prompt_for_paths(), "Open… asks for a folder");
    };
    let captured = app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        (
            tab.path.clone(),
            tab.git_dir.as_ref().map(|d| d.git_dir.clone()),
        )
    });
    open(cx);
    app.update(cx, |app, cx| {
        app.operation_busy = Some("Pushing branch…");
        cx.notify();
    });
    cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.repository_tabs.refusal.as_deref(),
            Some(crate::workspace::BUSY_REASON),
            "the tab strip says it waits for the write"
        );
        let tab = &app.repository_tabs.tabs[0];
        assert!(tab.error.is_some(), "its mark as it was");
        assert_eq!(
            (
                tab.path.clone(),
                tab.git_dir.as_ref().map(|d| d.git_dir.clone())
            ),
            captured,
            "its root and Git directory as they were"
        );
        assert!(app.repository_tabs.recapture.is_none(), "nothing read");
        assert_eq!(app.loading, None, "nothing read");
    });
    assert!(
        cx.debug_bounds("repository-tab-refusal").is_some(),
        "said beneath the strip"
    );

    app.update(cx, |app, cx| {
        app.operation_busy = None;
        cx.notify();
    });
    open(cx);
    cx.simulate_path_prompt_response(|_| Some(vec![root.clone()]));
    settle_tab_test(&app, cx).await;
    assert_recaptured(&app, cx, 0, &root, &third_git);
}

/// A refused switch changes nothing on a marked tab: an explicit Open of
/// its folder from another tab, with the tabs retained past their
/// allowance or with a dialog open, opens nothing and leaves the tab its
/// root, Git directory, mark and what it retained, so shown again and
/// refreshed it is a passive reopen still, which never opens the work
/// tree enclosing it. It once cleared the root and Git directory first,
/// leaving the tab with nothing captured, saved as unresolved, and that
/// Refresh opened the enclosing repository in the tab.
#[gpui::test]
async fn a_refused_open_of_a_marked_tab_s_folder_changes_nothing_on_it(cx: &mut TestAppContext) {
    let (fixture, app, cx, root, enclosing) = gone_inside_another(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh");
    let (git_dir, mark) = app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        (tab.git_dir.clone(), tab.error.clone())
    });
    open_another_tab(&app, cx, &fixture.path().join("other")).await;
    open_another_tab(&app, cx, &fixture.path().join("another")).await;
    let unchanged = |cx: &mut VisualTestContext, after: &str| {
        app.read_with(cx, |app, _| {
            assert_eq!(app.repository_tabs.active, Some(2), "{after}: refused");
            let tab = &app.repository_tabs.tabs[0];
            assert_eq!(tab.path, root, "{after}");
            assert!(tab.resolved, "{after}: its root as captured");
            assert_eq!(tab.git_dir, git_dir, "{after}: its Git directory");
            assert_eq!(tab.error, mark, "{after}: its mark as it was");
            assert!(tab.warm.is_some(), "{after}: what it retained kept");
            assert!(!app.repository_tabs.saved().tabs[0].unresolved, "{after}");
        });
    };
    let bytes = app.update(cx, |app, _| {
        let warm = app.repository_tabs.tabs[1]
            .warm
            .as_mut()
            .expect("the second tab retained");
        std::mem::replace(&mut warm.bytes, MAX_RETAINED_BYTES + 1)
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    unchanged(cx, "past the allowance");
    assert!(
        app.read_with(cx, |app, _| app
            .repository_tabs
            .refusal
            .as_deref()
            .is_some_and(|refusal| refusal.contains("512 MiB"))),
        "the tab strip says why"
    );
    app.update(cx, |app, _| {
        app.repository_tabs.tabs[1]
            .warm
            .as_mut()
            .expect("the second tab retained")
            .bytes = bytes;
    });

    cx.update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog.title("Probe")));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    unchanged(cx, "a dialog open");
    cx.update(|window, cx| window.close_dialog(cx));

    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh, shown again");
}

/// An explicit Open of a marked tab's folder superseded before its read
/// lands leaves the tab as it was: Refresh pressed meanwhile is a passive
/// reopen still, which finds the repository gone and never opens the
/// work tree enclosing it. With the tab's root and Git directory cleared
/// as the Open was asked, that Refresh once opened the enclosing
/// repository in the tab.
#[gpui::test]
async fn a_superseded_open_of_a_marked_tab_s_folder_leaves_it_as_it_was(cx: &mut TestAppContext) {
    let (_fixture, app, cx, root, enclosing) = gone_inside_another(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh");
    let git_dir = app.read_with(cx, |app, _| app.repository_tabs.tabs[0].git_dir.clone());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx);
            app.refresh(&Refresh, window, cx);
        })
    });
    settle_tab_test(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh after the Open");
    app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        assert!(tab.resolved && tab.git_dir == git_dir, "as captured");
        assert!(!app.repository_tabs.saved().tabs[0].unresolved);
    });
}

/// The History fixture inside another work tree, marked " ·
/// unavailable" by Refresh with its `.git` away, and an explicit Open of
/// its folder that fails, the folder's `.git` a gitfile to nowhere: from
/// the tab itself or, `from_another`, from a second tab shown meanwhile.
/// The tab keeps the root, Git directory and mark it had, saved as
/// resolved, and the window says why the Open failed. With that gitfile
/// gone, Refresh, a passive reopen still, finds the repository gone, and
/// Show latest with a gitfile to the enclosing repository's Git
/// directory, the tab's captured one named, installs none of its
/// history; neither ever puts the enclosing repository where a write
/// would go. The failed Open once left the tab
/// with nothing captured, saved as unresolved, and its next Refresh, an
/// explicit open too, opened the enclosing repository in the tab.
async fn a_failed_open_keeps_the_marked_tab(cx: &mut TestAppContext, from_another: bool) {
    let (fixture, app, cx, root, enclosing) = gone_inside_another(cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh");
    let (git_dir, mark) = app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        (
            tab.git_dir.clone().expect("captured as it opened"),
            tab.error.clone().expect("marked"),
        )
    });
    if from_another {
        open_another_tab(&app, cx, &fixture.path().join("other")).await;
        assert_eq!(
            app.read_with(cx, |app, _| app.repository_tabs.active),
            Some(1)
        );
    }
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    let kept = |cx: &mut VisualTestContext, after: &str| {
        app.read_with(cx, |app, _| {
            assert_eq!(app.repository_tabs.active, Some(0), "{after}: shown");
            let tab = &app.repository_tabs.tabs[0];
            assert_eq!(tab.path, root, "{after}: its root");
            assert!(tab.resolved, "{after}: its root as captured");
            assert_eq!(tab.git_dir.as_ref(), Some(&git_dir), "{after}");
            assert!(
                app.tab_label(tab).0.ends_with(" · unavailable"),
                "{after}: marked"
            );
            assert!(
                app.repository.as_ref().is_none_or(
                    |repo| repo.path() == root && worker::GitDirectories::of(repo) == git_dir
                ),
                "{after}: writes would go to no other repository"
            );
            let saved = app.repository_tabs.saved();
            assert_eq!(saved.tabs[0].path.path(), root, "{after}");
            assert!(!saved.tabs[0].unresolved, "{after}: saved as resolved");
        });
    };
    kept(cx, "the failed Open");
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.repository_tabs.tabs[0].error.as_ref(),
            Some(&mark),
            "its mark as it was"
        );
        let error = app
            .error
            .clone()
            .expect("the window says why the Open failed");
        assert!(error != mark && !error.contains("is gone"), "{error}");
    });

    std::fs::remove_file(root.join(".git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    kept(cx, "Refresh");
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh");

    let enclosing_git = gitturtle_core::GitRepository::open(&enclosing)
        .unwrap()
        .git_dir()
        .to_owned();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", enclosing_git.display()),
    )
    .unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_latest_history(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    kept(cx, "Show latest");
    assert!(
        app.read_with(cx, |app, _| app.commits.is_empty()),
        "Show latest: no enclosing history"
    );
}

#[gpui::test]
async fn a_failed_open_of_the_shown_marked_tab_s_folder_keeps_what_it_captured(
    cx: &mut TestAppContext,
) {
    a_failed_open_keeps_the_marked_tab(cx, false).await;
}

#[gpui::test]
async fn a_failed_open_of_a_marked_tab_s_folder_from_another_tab_keeps_what_it_captured(
    cx: &mut TestAppContext,
) {
    a_failed_open_keeps_the_marked_tab(cx, true).await;
}

/// What the window says for a failed fresh capture of a marked tab's
/// folder goes with the mark it left in place: with the repository's
/// `.git` back, a quiet read that finds it readable clears both and
/// brings History back, where the Open's failure would have stayed
/// beside it, its text not the mark's.
#[gpui::test]
async fn a_failed_open_s_failure_goes_with_the_mark_it_kept(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let enclosing = enclosing_work_tree(fixture.path());
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "Refresh");
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    let error = app.read_with(cx, |app, _| app.error.clone());
    assert!(
        error.is_some_and(|error| !error.contains("is gone")),
        "the Open's failure"
    );
    std::fs::remove_file(root.join(".git")).unwrap();
    std::fs::rename(fixture.path().join("narrow-git-away"), root.join(".git")).unwrap();
    work_tree_changed(&app, cx).await;
    assert_eq!(
        first_tab(&app, cx),
        (
            1,
            root.clone(),
            false,
            None,
            Some(root),
            vec!["fixture notes".into()]
        ),
        "readable again"
    );
}

/// Lands the quiet read a change in the shown tab's work tree asks for,
/// as the watcher would report it, with no watcher needed.
async fn work_tree_changed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let change = crate::local_refresh::LocalChange {
                worktree: true,
                ..Default::default()
            };
            app.queue_automatic_refresh(change, window, cx)
        })
    });
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
    }
    crate::views::tests::settle(app, cx).await;
}

/// A failed fresh capture's word belongs to its own tab: another marked
/// tab found readable clears its own mark and leaves the first tab's
/// failure on the Projects page, that tab still unavailable. Kept for
/// whichever tab was found readable next, the failure once went with
/// another tab's mark.
#[gpui::test]
async fn another_tab_found_readable_keeps_a_failed_open_s_failure(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    enclosing_work_tree(fixture.path());
    open_another_tab(&app, cx, &fixture.path().join("other")).await;
    let other = app.read_with(cx, |app, _| app.path.clone().expect("the second tab"));
    let refresh = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)))
    };
    std::fs::rename(other.join(".git"), fixture.path().join("other-git-away")).unwrap();
    refresh(cx);
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    refresh(cx);
    settle_tab_test(&app, cx).await;
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", fixture.path().join("nowhere").display()),
    )
    .unwrap();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    let failure = app.read_with(cx, |app, cx| {
        let failure = app.error.clone().expect("the Open's failure");
        assert_eq!(app.hub.read(cx).shown_error(), Some(failure.as_str()));
        assert!(
            app.repository_tabs
                .tabs
                .iter()
                .all(|tab| tab.error.is_some())
        );
        failure
    });

    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    settle_tab_test(&app, cx).await;
    std::fs::rename(fixture.path().join("other-git-away"), other.join(".git")).unwrap();
    work_tree_changed(&app, cx).await;
    app.read_with(cx, |app, cx| {
        let tabs = &app.repository_tabs.tabs;
        assert_eq!(app.repository_tabs.active, Some(1));
        assert!(tabs[1].error.is_none(), "the second tab readable");
        assert!(tabs[0].error.is_some(), "the first still unavailable");
        assert_eq!(
            app.hub.read(cx).shown_error(),
            Some(failure.as_str()),
            "its failure kept"
        );
    });
}
