use super::*;
use ::core::prelude::v1::test;

/// A tab stays on the repository the person opened. The History
/// fixture lies inside another work tree, and with its `.git` away Git
/// looks in the folder above and finds that one. A quiet read the
/// watcher asks for finds the repository gone, and the tab is read as
/// Refresh reads it: marked " · unavailable", History saying "Could not
/// open repository" and why, the enclosing repository's commit never
/// shown and its root never the tab's, and the saved session keeps the
/// tab's path. Refresh keeps that. Both once opened the enclosing
/// repository in the tab, with no mark and no error, and the next write
/// would have gone there. With its `.git` back, the next quiet read
/// finds the repository and clears the mark.
#[gpui::test]
async fn a_tab_never_moves_to_the_work_tree_enclosing_its_repository(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let enclosing = enclosing_work_tree(fixture.path());
    assert_eq!(
        first_tab(&app, cx),
        (
            1,
            root.clone(),
            false,
            None,
            Some(root.clone()),
            vec!["fixture notes".into()]
        ),
        "the History fixture"
    );
    let (git, away) = (root.join(".git"), fixture.path().join("narrow-git-away"));
    std::fs::rename(&git, &away).unwrap();
    let gone = |cx: &mut VisualTestContext, after: &str| {
        let (tabs, path, marked, error, repository, subjects) = first_tab(&app, cx);
        assert_eq!(
            (tabs, path, marked, repository, subjects),
            (
                1,
                root.clone(),
                true,
                Some(root.clone()),
                Vec::<String>::new()
            ),
            "{after}: marked, on its own repository"
        );
        let error = error.expect("the window says why");
        assert!(
            error.starts_with(&format!("The repository at {} is gone.", root.display()))
                && error.contains(&format!(
                    "finds the repository at {} there",
                    enclosing.display()
                )),
            "{after}: {error}"
        );
        assert!(
            cx.debug_bounds("empty-state").is_some(),
            "{after}: History says it could not open the repository"
        );
        let saved = app.read_with(cx, |app, _| app.repository_tabs.saved());
        assert_eq!(saved.tabs[0].path.path(), root, "{after}: the saved path");
        assert!(!saved.tabs[0].unresolved);
    };
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    gone(cx, "a quiet read");
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    gone(cx, "Refresh");
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
    gone(cx, "a quiet read of a marked tab");

    std::fs::rename(&away, &git).unwrap();
    quiet_read_landed(&app, cx);
    crate::views::tests::settle(&app, cx).await;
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
        "back, it clears"
    );
}

/// A tab restored at launch is a passive reopen too: saved by an older
/// session, with no word on how it was opened, its path is the root its
/// open resolved, and with that repository's `.git` gone, inside another
/// work tree, the restore marks it " · unavailable" and says why rather
/// than open the enclosing repository in it, and the session saved
/// after keeps its path. It once restored the enclosing repository.
#[gpui::test]
async fn a_restored_tab_never_opens_the_work_tree_enclosing_its_repository(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let enclosing = enclosing_work_tree(fixture.path());
    let inner = crate::views::tests::fixture_repository(enclosing.join("inner"));
    let root = inner.path().to_owned();
    let saved: Session = serde_json::from_value(serde_json::json!({
        "version": 1,
        "tabs": [{ "path": root.to_str().expect("a UTF-8 fixture path") }],
        "active": 0,
    }))
    .unwrap();
    std::fs::rename(root.join(".git"), fixture.path().join("inner-git-away")).unwrap();
    let destination = isolated_session("restored-gone.json");
    let (app, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        saved,
        destination.clone(),
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    settle_tab_test(&app, cx).await;
    let (tabs, path, marked, error, repository, subjects) = first_tab(&app, cx);
    assert_eq!(
        (tabs, path, marked, repository, subjects),
        (1, root.clone(), true, None, Vec::<String>::new()),
        "restored marked, on its own repository"
    );
    let error = error.expect("the window says why");
    // No Git directories saved: a `.git` gone and one never there are the
    // same on disk, so it says what works for both.
    assert!(
        error.starts_with(&format!(
            "This tab's folder {} has no repository of its own:",
            root.display()
        )) && error.contains(&enclosing.display().to_string()),
        "{error}"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.save_repository_session(window, cx)));
    settle_tab_test(&app, cx).await;
    let after = Session::load_at(&destination).unwrap();
    assert_eq!(after.tabs.len(), 1);
    assert_eq!(after.tabs[0].path.path(), root, "the saved path stays");
}

/// A tab an older session saved on a folder inside a work tree, with no
/// Git directories captured, has no repository of its own to bring
/// back: the tab is marked, and its message says what the person can do
/// about it, which Open Repository on that folder then does. It read
/// "The repository at … is gone … Restore its .git and refresh" for
/// good, about a folder that never held a `.git`.
#[gpui::test]
async fn a_saved_tab_inside_a_work_tree_says_what_can_be_done(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let enclosing = enclosing_work_tree(fixture.path());
    let folder = enclosing.join("sub").join("folder");
    std::fs::create_dir_all(&folder).unwrap();
    let saved: Session = serde_json::from_value(serde_json::json!({
        "version": 1,
        "tabs": [{ "path": folder.to_str().expect("a UTF-8 fixture path") }],
        "active": 0,
    }))
    .unwrap();
    let (app, mut window_cx) = open_tab_window(
        cx,
        folder.clone(),
        saved,
        isolated_session("saved-inside-a-work-tree.json"),
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    settle_tab_test(&app, cx).await;
    let (tabs, path, marked, error, repository, subjects) = first_tab(&app, cx);
    assert_eq!(
        (tabs, path, marked, repository, subjects),
        (1, folder.clone(), true, None, Vec::<String>::new()),
        "marked, and opening nothing"
    );
    let error = error.expect("the window says why");
    assert_eq!(
        error,
        format!(
            "This tab's folder {} has no repository of its own: Git finds the repository at {} there, which this tab does not open. To open that repository here, choose this folder with Open Repository; otherwise close this tab.",
            folder.display(),
            enclosing.display()
        )
    );

    // What it says works.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(folder.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    let (tabs, path, marked, error, repository, subjects) = first_tab(&app, cx);
    assert_eq!(
        (tabs, path, marked, error, repository),
        (1, enclosing.clone(), false, None, Some(enclosing.clone())),
        "Open Repository on the folder opens the repository found there"
    );
    assert_eq!(subjects, vec!["Enclosing commit".to_owned()]);
}

/// The session is saved as tabs change, and the person asks for none of
/// those saves, so a preference writer that is merely behind is not a
/// failure: a queue other saves have filled refuses the save in silence
/// and it asks again until the newest session is stored. A refusal once
/// read "Repository session: Background executor is busy" beneath the
/// commit message.
#[gpui::test]
async fn a_writer_that_is_behind_never_fails_the_session_save(cx: &mut TestAppContext) {
    use crate::workspace::REFUSED_SAVE_RETRY;
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let destination = fixture.path().join("session-behind-a-busy-writer.json");
    let saved = destination.clone();
    cx.update(|_, cx| app.update(cx, |app, _| app.repository_tabs.save_path = Some(saved)));
    // The wait before a session save, and then the ask's own turn.
    let wait = std::time::Duration::from_millis(250);
    let pass = |time: std::time::Duration, cx: &mut VisualTestContext| {
        cx.executor().advance_clock(time);
        cx.executor().run_until_parked();
    };
    let answer = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| app.preferences_writer.drain());
        cx.executor().run_until_parked();
    };
    let error =
        |cx: &mut VisualTestContext| app.read_with(cx, |app, _| app.draft_save_error.clone());
    let change = |group: &str, cx: &mut VisualTestContext| {
        let group = group.to_owned();
        cx.update(|_, cx| app.update(cx, |app, _| app.repository_tabs.groups.push(group)));
    };
    pass(wait, cx);
    answer(cx);

    let held = app.read_with(cx, |app, _| app.preferences_writer.hold_reached());
    let fillers: Vec<_> = (0..8)
        .map(|_| app.read_with(cx, |app, _| app.preferences_writer.submit(|| Ok(()))))
        .collect();
    for mut filler in fillers {
        assert!(matches!(filler.try_recv(), Ok(None)), "the queue fills");
    }
    change("Refused", cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.save_repository_session(window, cx)));
    pass(wait, cx);
    assert_eq!(error(cx), None);
    // Still full: refused again, and still nothing to report.
    pass(REFUSED_SAVE_RETRY, cx);
    pass(wait, cx);
    assert_eq!(error(cx), None);

    drop(held);
    answer(cx);
    let stored = |cx: &mut VisualTestContext| {
        answer(cx);
        Session::load_at(&destination)
            .map(|session| session.groups)
            .unwrap_or_default()
    };
    assert_eq!(
        stored(cx),
        Vec::<String>::new(),
        "only asking again brings it"
    );

    change("Newest", cx);
    pass(REFUSED_SAVE_RETRY, cx);
    pass(wait, cx);
    assert_eq!(
        stored(cx),
        vec!["Refused".to_owned(), "Newest".to_owned()],
        "the newest session reaches the store"
    );
    assert_eq!(error(cx), None);
}

/// A writer whose thread has stopped can never take the save, so asking
/// again could not help: the window says so.
#[gpui::test]
async fn a_stopped_writer_still_reports_the_session_save(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
    app.read_with(cx, |app, _| app.preferences_writer.drain());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.preferences_writer = crate::operations::SerialExecutor::stopped("stopped");
            app.save_repository_session(window, cx);
        })
    });
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(250));
    cx.executor().run_until_parked();
    let error = app
        .read_with(cx, |app, _| app.draft_save_error.clone())
        .expect("the failure is reported");
    assert!(error.starts_with("Repository session:"), "{error}");
    assert!(
        app.read_with(cx, |app, _| app.repository_tabs.save_retry.is_none()),
        "nothing asks again"
    );
}

/// A worktree's row opens that worktree's own root, as Git lists it, and
/// nothing else: the linked worktree lies inside the main work tree,
/// which lies inside another, and with its `.git` file gone Git finds
/// the main work tree from its folder. Its row opens a tab of its own,
/// marked " · unavailable" with the reason, and leaves the main tab as
/// it was; it once opened the main work tree, the new tab folded into
/// the main one, with no word that the worktree had gone.
#[gpui::test]
async fn a_worktree_row_never_opens_the_work_tree_enclosing_its_worktree(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    enclosing_work_tree(fixture.path());
    let linked = root.join("linked");
    crate::views::tests::fixture_git(
        &root,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "feature",
            linked.to_str().expect("a UTF-8 fixture path"),
        ],
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    let linked = linked.canonicalize().unwrap();
    let row = app.update(cx, |app, cx| {
        app.nav_mode = crate::NavMode::Worktrees;
        app.rebuild_navigation(cx);
        app.nav_rows
            .iter()
            .position(|row| {
                matches!(row, crate::NavRow::Worktree(index)
                    if app.worktrees[*index].path.canonicalize().ok().as_ref() == Some(&linked))
            })
            .expect("the linked worktree's row")
    });
    std::fs::remove_file(linked.join(".git")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.activate_navigation(row, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    app.read_with(cx, |app, _| {
        let tabs = &app.repository_tabs.tabs;
        assert_eq!(tabs.len(), 2, "a tab of its own");
        assert_eq!(tabs[0].path, root, "the main tab as it was");
        assert!(tabs[0].error.is_none());
        assert_eq!(app.repository_tabs.active, Some(1));
        assert_eq!(tabs[1].path.canonicalize().unwrap(), linked);
        assert!(app.tab_label(&tabs[1]).0.ends_with(" · unavailable"));
        let error = app.error.clone().expect("the window says why");
        assert!(
            error.starts_with(&format!(
                "The repository at {} is gone.",
                tabs[1].path.display()
            )) && error.contains(&format!("finds the repository at {} there", root.display())),
            "{error}"
        );
        assert!(app.repository.is_none() && app.commits.is_empty());
    });
}

/// An explicit Open of a marked tab's folder whose snapshot names a
/// repository another tab already shows, as the work tree enclosing the
/// folder can be once the folder's own `.git` has gone, merges into that
/// tab as a new tab's Open does (`tab_snapshot_accepted`): the marked tab
/// goes, and the other is shown, read once and unmarked, so no two tabs
/// hold one repository.
#[gpui::test]
async fn a_recapture_onto_a_repository_another_tab_shows_merges_into_it(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let enclosing = enclosing_work_tree(fixture.path());
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(enclosing.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    std::fs::rename(root.join(".git"), fixture.path().join("root-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(app.repository_tabs.tabs.len(), 2);
        assert_eq!(app.repository_tabs.active, Some(0));
        assert!(
            app.repository_tabs.tabs[0].error.is_some(),
            "Refresh marks it"
        );
    });

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        let paths: Vec<_> = (app.repository_tabs.tabs.iter())
            .map(|tab| tab.path.clone())
            .collect();
        assert_eq!(paths, vec![enclosing.clone()], "the marked tab goes");
        assert_eq!(app.repository_tabs.active, Some(0), "the other shown");
        assert_eq!(app.path.as_ref(), Some(&enclosing));
        assert!(!app.shown_tab_unavailable(), "unmarked");
        assert_eq!(app.error, None);
    });
}

/// A cold tab shown again is opened by its captured root: with its
/// `.git` away inside another work tree, the switch once opened the
/// enclosing repository in it. It now shows the tab marked, on its own
/// repository, and leaves the other tab as it was.
#[gpui::test]
async fn a_cold_switch_never_opens_the_enclosing_repository(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let enclosing = enclosing_work_tree(fixture.path());
    let other = crate::views::tests::fixture_repository(fixture.path().join("other"));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(other.path().to_owned(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    app.update(cx, |app, _| app.repository_tabs.tabs[0].warm = None);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(&app, cx, 0, &root, &enclosing, "a cold switch");
    app.read_with(cx, |app, _| {
        assert_eq!(app.repository_tabs.tabs.len(), 2);
        assert_eq!(app.repository_tabs.tabs[1].path, other.path());
    });
}

/// A cold tab shown again names the Git directory it captured at its
/// root, which the reopen must find there: with its `.git` swapped for
/// a third repository's gitfile while another tab was shown, the switch
/// once opened that third repository in it, the root being the same.
#[gpui::test]
async fn a_cold_switch_never_takes_a_swapped_git_entry(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let other = crate::views::tests::fixture_repository(fixture.path().join("other"));
    let third = crate::views::tests::fixture_repository(fixture.path().join("third"));
    let third_git = gitturtle_core::GitRepository::open(third.path())
        .unwrap()
        .git_dir()
        .to_owned();
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(other.path().to_owned(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    app.update(cx, |app, _| app.repository_tabs.tabs[0].warm = None);
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", third_git.display()),
    )
    .unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert_gone(
        &app,
        cx,
        0,
        &root,
        &third_git,
        "a cold switch to a swapped .git",
    );
}

/// Regaining focus with the tab's `.git` gone and no repository
/// enclosing its folder sets up the watcher again and asks for a quiet
/// read: the tab is marked with the reasons any folder that is not a
/// repository gets, and nothing says "Some changes need Refresh" beside
/// them. The watcher's setup once failed as Git's own "not a git
/// repository" into that warning.
#[gpui::test]
async fn regained_focus_with_no_repository_found_says_only_why(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    // What the window's activation observer asks for (`main.rs`).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.ensure_local_watcher(true, window, cx);
            app.queue_automatic_refresh(
                crate::local_refresh::LocalChange {
                    rescan: true,
                    ..Default::default()
                },
                window,
                cx,
            );
        })
    });
    for _ in 0..4 {
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::settle(&app, cx).await;
    }
    assert_not_a_repository(&app, cx, &root, "regained focus");
    app.read_with(cx, |app, _| {
        assert_eq!(app.operation_error, None, "nothing beside the mark");
        assert_eq!(
            app.automatic.watch_warning(),
            None,
            "the watcher's setup marked the tab instead"
        );
    });
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("local-refresh-warning").is_none(),
        "no \"Some changes need Refresh\" beside the mark"
    );
}

/// The watcher's setup failing after Git reported the administration
/// directories, its watch refused as when the host's inotify instances
/// run out, warns only while the tab's repository is still the one at
/// its path. With the tab's `.git` swapped for a third repository's
/// gitfile, whose directories Git then reports, the tab is marked and
/// names that repository, with no "Some changes need Refresh" beside
/// the mark. The refused watch once warned there and left the tab
/// unmarked, and with no watcher nothing marked it later.
#[gpui::test]
async fn a_refused_watch_warns_only_while_the_repository_is_still_there(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let root = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let third = crate::views::tests::fixture_repository(fixture.path().join("third"));
    let third_git = gitturtle_core::GitRepository::open(third.path())
        .unwrap()
        .git_dir()
        .to_owned();
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    let refuse_watch = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.watch_through(crate::local_refresh::Backend::Unavailable, window, cx)
            })
        });
    };

    refuse_watch(&app, cx);
    for _ in 0..2 {
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::settle(&app, cx).await;
    }
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert!(
            !app.tab_label(shown).0.ends_with(" · unavailable"),
            "still there: unmarked"
        );
        assert_eq!(app.error, None, "still there");
        let warning = app
            .automatic
            .watch_warning()
            .expect("still there: the watcher's warning");
        assert!(
            warning.starts_with("Automatic refresh could not start.")
                && warning.contains("Create native local-change watcher"),
            "{warning}"
        );
    });
    assert!(
        cx.debug_bounds("local-refresh-warning").is_some(),
        "still there: \"Some changes need Refresh\""
    );

    std::fs::rename(root.join(".git"), fixture.path().join("narrow-git-away")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", third_git.display()),
    )
    .unwrap();
    refuse_watch(&app, cx);
    for _ in 0..2 {
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::settle(&app, cx).await;
    }
    let after = "a refused watch of a swapped .git";
    assert_gone(&app, cx, 0, &root, &third_git, after);
    app.read_with(cx, |app, _| {
        assert_eq!(
            app.automatic.watch_warning(),
            None,
            "{after}: marked instead"
        );
        assert_eq!(
            app.operation_error, None,
            "{after}: nothing beside the mark"
        );
    });
    assert!(
        cx.debug_bounds("local-refresh-warning").is_none(),
        "{after}: no \"Some changes need Refresh\" beside the mark"
    );
}

/// A tab restored at launch is reopened by its saved root as it was
/// saved, never resolved again: with that root turned into a link to
/// another repository while the app was closed, the restore marks the
/// tab " · unavailable" and says why, on its own path, rather than open
/// the other repository in it.
#[cfg(unix)]
#[gpui::test]
async fn a_restored_tab_whose_root_became_a_link_is_marked_not_switched(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let repository = crate::views::tests::fixture_repository(fixture.path().join("repository"));
    let other = crate::views::tests::fixture_repository(fixture.path().join("other"));
    let root = repository.path().to_owned();
    let saved: Session = serde_json::from_value(serde_json::json!({
        "version": 1,
        "tabs": [{ "path": root.to_str().expect("a UTF-8 fixture path") }],
        "active": 0,
    }))
    .unwrap();
    std::fs::rename(&root, fixture.path().join("moved")).unwrap();
    std::os::unix::fs::symlink(other.path(), &root).unwrap();
    let destination = isolated_session("restored-linked.json");
    let (app, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        saved,
        destination,
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    settle_tab_test(&app, cx).await;
    let (tabs, path, marked, error, repository, subjects) = first_tab(&app, cx);
    assert_eq!(
        (tabs, path, marked, repository, subjects),
        (1, root.clone(), true, None, Vec::<String>::new()),
        "restored marked, on its own path"
    );
    let error = error.expect("the window says why");
    assert!(
        error.starts_with(&format!("The repository at {} is gone.", root.display()))
            && error.contains(&other.path().display().to_string()),
        "{error}"
    );
}

/// A tab restored at launch whose saved root reaches its repository
/// through a folder that is a link, as macOS reaches every temporary
/// folder through `/var` (a link to `/private/var`), opens that
/// repository unmarked and takes its real root, and Refresh keeps it; a
/// tab saved at its real root with its Git directories, whose folder
/// was then moved and linked back from its old place, opens the same
/// way when it is switched to cold. Compared as saved, both were marked
/// " · unavailable", where they opened before.
#[cfg(unix)]
#[gpui::test]
async fn a_restored_tab_reached_through_a_linked_folder_opens(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().canonicalize().unwrap();
    for folder in ["real", "kept"] {
        std::fs::create_dir(base.join(folder)).unwrap();
    }
    let first = fixture_repository(base.join("real/first"));
    let second = fixture_repository(base.join("kept/second"));
    for (repository, subject) in [(&first, "First fixture"), (&second, "Second fixture")] {
        fixture_git(
            repository.path(),
            &["commit", "--allow-empty", "-m", subject],
        );
    }
    std::os::unix::fs::symlink(base.join("real"), base.join("link")).unwrap();
    let through = base.join("link/first");
    let captured = worker::GitDirectories::of(&second);
    let tab = |path: &Path, git_directories| SavedTab {
        path: SavedPath::new(path),
        bookmark: Bookmark::default(),
        unresolved: false,
        git_directories,
    };
    let saved = Session {
        version: 1,
        active: 0,
        tabs: vec![
            tab(&through, None),
            tab(
                second.path(),
                Some(SavedGitDirectories {
                    git_dir: SavedPath::new(&captured.git_dir),
                    common: SavedPath::new(&captured.common),
                    git_dir_inode: captured.inodes.git_dir,
                    common_inode: captured.inodes.common,
                    git_dir_birth: captured.inodes.git_dir_birth,
                    common_birth: captured.inodes.common_birth,
                }),
            ),
        ],
        ..Default::default()
    };
    // Moved on the one filesystem and linked back: its inodes are kept.
    std::fs::rename(base.join("kept"), base.join("moved")).unwrap();
    std::os::unix::fs::symlink(base.join("moved"), base.join("kept")).unwrap();
    let (app, mut window_cx) = open_tab_window(
        cx,
        through,
        saved,
        isolated_session("restored-through-a-link.json"),
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    let opened = |cx: &mut VisualTestContext, index: usize, root: &Path, subject: &str| {
        app.read_with(cx, |app, _| {
            assert_eq!(app.repository_tabs.active, Some(index), "{subject}");
            let tab = &app.repository_tabs.tabs[index];
            assert!(
                !app.tab_label(tab).0.ends_with(" · unavailable"),
                "{subject}: marked, {:?}",
                app.error
            );
            assert_eq!(app.error, None, "{subject}");
            assert_eq!(tab.path, root, "{subject}: the tab takes its real root");
            assert_eq!(
                app.repository.as_ref().map(|repository| repository.path()),
                Some(root),
                "{subject}"
            );
            assert_eq!(
                app.commits
                    .iter()
                    .map(|commit| commit.subject.as_str())
                    .collect::<Vec<_>>(),
                [subject]
            );
        });
    };
    settle_tab_test(&app, cx).await;
    opened(cx, 0, first.path(), "First fixture");
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle_tab_test(&app, cx).await;
    opened(cx, 0, first.path(), "First fixture");

    let moved = base.join("moved/second");
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    settle_tab_test(&app, cx).await;
    opened(cx, 1, &moved, "Second fixture");
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle_tab_test(&app, cx).await;
    opened(cx, 1, &moved, "Second fixture");
}

/// A folder that is a link to a repository's own folder opens that
/// repository in a tab that takes its real root, as Git reports it;
/// Refresh opens it again, and so does the restore of the session saved
/// after it, unmarked.
#[cfg(unix)]
#[gpui::test]
async fn an_opened_link_to_a_repository_folder_refreshes_and_restores(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().canonicalize().unwrap();
    let repository = fixture_repository(base.join("repository"));
    fixture_git(
        repository.path(),
        &["commit", "--allow-empty", "-m", "Linked fixture"],
    );
    let root = repository.path().to_owned();
    let link = base.join("link-to-repository");
    std::os::unix::fs::symlink(&root, &link).unwrap();
    let destination = isolated_session("opened-through-a-link.json");
    let opened = |app: &Entity<GitTurtle>, cx: &mut VisualTestContext, after: &str| {
        assert_eq!(
            first_tab(app, cx),
            (
                1,
                root.clone(),
                false,
                None,
                Some(root.clone()),
                vec!["Linked fixture".to_owned()]
            ),
            "{after}"
        );
    };
    let (app, mut window_cx) = open_tab_window(
        cx,
        link,
        Session::default(),
        destination.clone(),
        size(px(1000.), px(680.)),
    );
    settle_tab_test(&app, &mut window_cx).await;
    opened(&app, &mut window_cx, "opened");
    window_cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    settle_tab_test(&app, &mut window_cx).await;
    opened(&app, &mut window_cx, "Refresh");
    window_cx
        .update(|window, cx| app.update(cx, |app, cx| app.save_repository_session(window, cx)));
    settle_tab_test(&app, &mut window_cx).await;

    let saved = Session::load_at(&destination).unwrap();
    let (restored, mut window_cx) = open_tab_window(
        cx,
        saved.tabs[0].path.path(),
        saved,
        isolated_session("restored-after-a-link.json"),
        size(px(1000.), px(680.)),
    );
    settle_tab_test(&restored, &mut window_cx).await;
    opened(&restored, &mut window_cx, "restored");
}

/// History's single commit and a clone of its repository at `twin`,
/// which lists the same commit, so each History row has the same ID in
/// either tab, as two clones of one project's have.
fn clone_of_history(fixture: &tempfile::TempDir, twin: &str) -> PathBuf {
    crate::tags::tests::git(fixture.path(), &["clone", "--quiet", "narrow", twin]);
    fixture.path().join(twin)
}

/// Whether the History commit's right-click menu is drawn, by its
/// Cherry-pick item, offered or refused.
fn commit_menu_drawn(cx: &mut VisualTestContext) -> bool {
    ["MenuItem", "MenuItem disabled"].iter().any(|role| {
        cx.debug_bounds(format!("menu-item: Cherry-pick this commit… · {role}").leak())
            .is_some()
    })
}

/// Opens the right-click menu of History's first row, focused, and
/// draws it; returns whether it is drawn.
fn right_click_first_commit(cx: &mut VisualTestContext) -> bool {
    let row = cx
        .debug_bounds("history-row-0")
        .expect("History's first row");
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
    crate::views::tests::draw(cx);
    crate::views::tests::draw(cx);
    commit_menu_drawn(cx)
}

/// Whether an open right-click menu holds focus, so a key pressed now
/// is pressed from inside it rather than from the list beneath it.
fn right_click_menu_holds_focus(cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| crate::native_accessibility::pointer_menu_return(window, cx))
        .is_some()
}

/// What the window shows once the shown tab changed: whether the
/// commit's menu is drawn, whether a right-click menu holds focus, the
/// shown tab and what holds focus.
async fn after_tab_change(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> (bool, bool, Option<usize>, Option<FocusHandle>) {
    settle_tab_test(app, cx).await;
    crate::views::tests::draw(cx);
    crate::views::tests::draw(cx);
    (
        commit_menu_drawn(cx),
        cx.update(|window, cx| crate::native_accessibility::pointer_menu_return(window, cx))
            .is_some(),
        app.read_with(cx, |app, _| app.repository_tabs.active),
        cx.update(|window, cx| window.focused(cx)),
    )
}

/// Binds the app's keys as its launch does, the menus' own before the
/// shortcuts, so a keystroke reaches what it reaches in the app: a test
/// window binds none, and a shortcut pressed in it matches nothing.
fn bind_app_keys(cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        crate::native_accessibility::bind_keys(cx);
        crate::shortcuts::bind_keys(cx);
    });
}

/// History in the first of two tabs, the second a clone of its
/// repository listing the same commit, with the app's keys bound and the
/// first commit selected by a click, which focuses the list.
async fn clones_in_two_tabs(
    cx: &mut TestAppContext,
) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    bind_app_keys(cx);
    let twin = clone_of_history(&fixture, "twin");
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(twin, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    crate::views::tests::draw(cx);
    let row = cx
        .debug_bounds("history-row-0")
        .expect("History's first row");
    cx.simulate_click(row.center(), gpui::Modifiers::default());
    crate::views::tests::draw(cx);
    (fixture, app, cx)
}

/// The live regions the frames drawn since [`written::forget`] announce,
/// by element ID: what assistive technology says of its own as the
/// shown tab changes, beside the name of what takes focus.
///
/// [`written::forget`]: crate::native_accessibility::written::forget
fn announced_since_forget() -> Vec<String> {
    crate::native_accessibility::written::announced_from("")
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

/// The name assistive technology reads for what holds focus, History's
/// list or the navigator, as the last frame drawn wrote it; `None` where
/// neither holds it.
fn focused_name(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Option<String> {
    let (list, navigator) = app.read_with(cx, |app, _| (app.focus.clone(), app.nav_focus.clone()));
    let id = cx.update(|window, _| {
        if list.is_focused(window) {
            Some("history-pane")
        } else if navigator.is_focused(window) {
            Some("repository-navigation")
        } else {
            None
        }
    })?;
    let written = crate::native_accessibility::written::get(id)?;
    written.node.label().map(str::to_owned)
}

/// A new tab opened while a History commit's right-click menu is open,
/// as Open…'s folder panel, which does not block the window, lets a
/// person choose one, closes the menu as the tab changes: the new tab, a
/// clone listing the same commit, draws no menu built from the tab left
/// and takes focus where a new tab opened from the navigator with no
/// menu open puts it, on its History list, which says its name, and
/// nothing is announced. The row is right-clicked while the navigator
/// holds focus, so the closed menu, which gives focus back where it was
/// as it opened, would put it on the navigator: the list holds it
/// because the new tab gave it there. The menu stayed open over the new
/// tab's row; then, gone only with the frame that took its row away, it
/// was not closed by the change.
#[gpui::test]
async fn a_commit_s_right_click_menu_closes_as_a_new_tab_opens(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let (first, second) = (
        clone_of_history(&fixture, "first"),
        clone_of_history(&fixture, "second"),
    );
    let row = cx
        .debug_bounds("history-row-0")
        .expect("History's first row");
    cx.simulate_click(row.center(), gpui::Modifiers::default());
    crate::views::tests::draw(cx);
    let (list, navigator) = app.read_with(cx, |app, _| (app.focus.clone(), app.nav_focus.clone()));
    cx.update(|window, cx| navigator.focus(window, cx));
    crate::views::tests::draw(cx);
    // Where a new tab opened from the navigator with no menu open puts
    // focus.
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(first, window, cx)));
    let (_, _, _, unmenued) = after_tab_change(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| navigator.focus(window, cx));
    crate::views::tests::draw(cx);
    let on_navigator = cx.update(|window, _| navigator.is_focused(window));
    let opened = right_click_first_commit(cx);
    let gives_back =
        cx.update(|window, cx| crate::native_accessibility::pointer_menu_return(window, cx));
    let dismissed = crate::native_accessibility::tab_dismissals();
    crate::native_accessibility::written::forget();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(second, window, cx)));
    let (drawn, held, active, focus) = after_tab_change(&app, cx).await;
    let named = focused_name(&app, cx);
    let said = announced_since_forget();
    assert!(on_navigator, "the navigator holds focus");
    assert!(opened, "a right-click opens the commit's menu");
    assert!(
        gives_back == Some(Some(navigator.clone())),
        "which holds focus, to give it back to the navigator as it closes"
    );
    assert_eq!(active, Some(2), "the new tab shows");
    assert!(!drawn, "the menu closes as the new tab shows");
    assert!(
        crate::native_accessibility::tab_dismissals() > dismissed,
        "closed by the tab change itself"
    );
    assert!(!held, "and holds no focus");
    assert!(
        focus.is_some() && focus == unmenued && focus == Some(list),
        "the new tab takes focus where it does with no menu open, on its list"
    );
    assert!(
        focus != Some(navigator),
        "the closed menu gives none back to the navigator it was opened from"
    );
    assert_eq!(
        named.as_deref(),
        Some("Commit history"),
        "which says its name"
    );
    assert_eq!(said, Vec::<String>::new(), "nothing is announced");
}

/// Whether the branch picker's menu is drawn, by its Manage another
/// branch… item, offered or refused.
fn picker_menu_drawn(cx: &mut VisualTestContext) -> bool {
    ["MenuItem", "MenuItem disabled"].iter().any(|role| {
        cx.debug_bounds(format!("menu-item: Manage another branch… · {role}").leak())
            .is_some()
    })
}

/// The branch picker's menu belongs to the tab that drew it: left open
/// as a new tab opens, as Open…'s folder panel, which does not block the
/// window, lets a person choose one, it closes as the new tab shows,
/// which takes focus where a new tab opened from the navigator with no
/// menu open puts it, on its History list: the closed menu gives none
/// back to the navigator that held focus as it opened, and nothing is
/// announced. Built from the tab left, the menu stayed open over the new
/// tab's picker, the same Button in its header, where its choices did
/// nothing, as they act only on the repository they were built for.
#[gpui::test]
async fn the_branch_picker_s_menu_closes_as_a_new_tab_opens(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let (first, second) = (
        clone_of_history(&fixture, "first"),
        clone_of_history(&fixture, "second"),
    );
    let (list, navigator) = app.read_with(cx, |app, _| (app.focus.clone(), app.nav_focus.clone()));
    cx.update(|window, cx| navigator.focus(window, cx));
    crate::views::tests::draw(cx);
    // Where a new tab opened from the navigator with no menu open puts
    // focus.
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(first, window, cx)));
    let (_, _, _, unmenued) = after_tab_change(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| navigator.focus(window, cx));
    crate::views::tests::draw(cx);
    let on_navigator = cx.update(|window, _| navigator.is_focused(window));
    let picker = cx
        .debug_bounds("current-branch")
        .expect("the branch picker");
    cx.simulate_click(picker.center(), gpui::Modifiers::default());
    crate::views::tests::draw(cx);
    crate::views::tests::draw(cx);
    let opened = picker_menu_drawn(cx);
    let dismissed = crate::native_accessibility::tab_dismissals();
    crate::native_accessibility::written::forget();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(second, window, cx)));
    let (_, _, active, focus) = after_tab_change(&app, cx).await;
    let drawn = picker_menu_drawn(cx);
    let said = announced_since_forget();
    assert!(on_navigator, "the navigator holds focus");
    assert!(opened, "a click opens the picker's menu");
    assert_eq!(active, Some(2), "the new tab shows");
    assert!(!drawn, "the menu closes as the new tab shows");
    assert!(
        crate::native_accessibility::tab_dismissals() > dismissed,
        "closed by the tab change itself"
    );
    assert!(
        focus.is_some() && focus == unmenued && focus == Some(list),
        "the new tab takes focus where it does with no menu open, on its list"
    );
    assert_eq!(said, Vec::<String>::new(), "nothing is announced");
}

/// Opens History's commit menu from the keyboard, Shift+F10 on the
/// list's selected row, and draws it; returns whether it is open, drawn
/// and holding focus.
fn open_commit_menu_by_key(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> bool {
    cx.simulate_keystrokes("shift-f10");
    crate::views::tests::draw(cx);
    crate::views::tests::draw(cx);
    let list = app.read_with(cx, |app, _| app.focus.clone());
    let held = cx.update(|window, cx| window.focused(cx).is_some() && !list.is_focused(window));
    app.read_with(cx, |app, _| app.commit_menu.is_some()) && held && commit_menu_drawn(cx)
}

/// History's commit menu opened by Shift+F10 belongs to the tab that
/// drew it: the palette's Move repository tab right, run from the
/// palette its shortcut opened while the menu held focus, closes it as
/// the tab moves, and focus goes back to the list it was opened from,
/// which a move leaves shown, with nothing announced. Its blur closed it
/// on a switch or a close, which focus the tab shown, but a move left it
/// open over the moved tab, holding focus.
#[gpui::test]
async fn a_commit_s_keyboard_menu_closes_as_its_tab_moves(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = clones_in_two_tabs(cx).await;
    let list = app.read_with(cx, |app, _| app.focus.clone());
    let opened = open_commit_menu_by_key(&app, cx);
    let palette = crate::shortcuts::resolve_key("primary-shift-p", cfg!(target_os = "macos"));
    cx.simulate_keystrokes(&palette);
    crate::views::tests::draw(cx);
    let asked = cx.update(|window, cx| window.has_active_dialog(cx));
    cx.simulate_input("Move repository tab right");
    crate::views::tests::draw(cx);
    crate::native_accessibility::written::forget();
    cx.simulate_keystrokes("enter");
    cx.simulate_event(gpui::KeyUpEvent {
        keystroke: gpui::Keystroke::parse("enter").unwrap(),
    });
    let (drawn, _, active, focus) = after_tab_change(&app, cx).await;
    let open = app.read_with(cx, |app, _| app.commit_menu.is_some());
    let moved = app.read_with(cx, |app, _| {
        app.repository_tabs
            .tabs
            .first()
            .map(|tab| tab.path.ends_with("twin"))
    });
    let said = announced_since_forget();
    assert!(
        opened,
        "Shift+F10 opens the commit's menu, which holds focus"
    );
    assert!(asked, "the palette's shortcut opens it over the menu");
    assert!(
        active == Some(1) && moved == Some(true),
        "the tab moves right, and stays shown"
    );
    assert!(!open && !drawn, "the menu closes as its tab moves");
    assert!(
        focus == Some(list),
        "focus goes back to the list it was opened from"
    );
    assert_eq!(said, Vec::<String>::new(), "nothing is announced");
}

/// History's commit menu opened by Shift+F10 closes as another tab
/// shows, Ctrl+Tab pressed while the menu holds focus, by the app's
/// bound keys: the other clone's tab shows, focus where Ctrl+Tab from
/// the list with no menu open puts it, on that tab's list, nothing of
/// the menu drawn, and nothing announced. The tab change itself
/// dismisses it, as it dismisses every menu, beside its blur as the tab
/// shown takes focus and its row, which no longer holds its commit once
/// another repository shows, neither of which a move brings.
#[gpui::test]
async fn a_commit_s_keyboard_menu_closes_as_another_tab_shows(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = clones_in_two_tabs(cx).await;
    // Where Ctrl+Tab from the list with no menu open puts focus.
    cx.simulate_keystrokes("ctrl-tab");
    let (_, _, _, unmenued) = after_tab_change(&app, cx).await;
    cx.simulate_keystrokes("ctrl-tab");
    settle_tab_test(&app, cx).await;
    crate::views::tests::draw(cx);
    let opened = open_commit_menu_by_key(&app, cx);
    let dismissed = crate::native_accessibility::tab_dismissals();
    crate::native_accessibility::written::forget();
    cx.simulate_keystrokes("ctrl-tab");
    let (drawn, _, active, focus) = after_tab_change(&app, cx).await;
    let open = app.read_with(cx, |app, _| app.commit_menu.is_some());
    let said = announced_since_forget();
    assert!(
        opened,
        "Shift+F10 opens the commit's menu, which holds focus"
    );
    assert_eq!(active, Some(1), "Ctrl+Tab shows the second tab");
    assert!(!open && !drawn, "the menu closes as that tab shows");
    assert!(
        crate::native_accessibility::tab_dismissals() > dismissed,
        "closed by the tab change itself"
    );
    assert!(
        focus.is_some() && focus == unmenued,
        "focus is where a switch with no menu open puts it"
    );
    assert_eq!(said, Vec::<String>::new(), "nothing is announced");
}

/// A History commit's right-click menu belongs to the tab that drew it,
/// and the tab shortcuts act from inside it as they do from the list:
/// Ctrl+Tab, and Ctrl+Shift+Tab, pressed while the menu holds focus,
/// show the other clone's tab, which lists the same commit, and close
/// the menu, focus where the same key with no menu open puts it, on that
/// tab's list, nothing of the first tab's menu drawn or holding focus,
/// and nothing announced. Kept by its row's ID, the menu stayed open
/// over the second tab's row, built from the first tab, and took focus
/// back from the tab shown.
#[gpui::test]
async fn a_commit_s_right_click_menu_closes_as_ctrl_tab_shows_another_tab(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = clones_in_two_tabs(cx).await;
    for key in ["ctrl-tab", "ctrl-shift-tab"] {
        // Where the key from the list with no menu open puts focus.
        cx.simulate_keystrokes(key);
        let (_, _, _, unmenued) = after_tab_change(&app, cx).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle_tab_test(&app, cx).await;
        crate::views::tests::draw(cx);
        let opened = right_click_first_commit(cx);
        let menu_held = right_click_menu_holds_focus(cx);
        crate::native_accessibility::written::forget();
        cx.simulate_keystrokes(key);
        let (drawn, held, active, focus) = after_tab_change(&app, cx).await;
        let said = announced_since_forget();
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle_tab_test(&app, cx).await;
        crate::views::tests::draw(cx);
        assert!(
            opened && menu_held,
            "{key}: a right-click opens the commit's menu, which holds focus as the key is \
             pressed"
        );
        assert_eq!(active, Some(1), "{key} shows the second tab");
        assert!(!drawn, "{key}: the menu closes as the second tab shows");
        assert!(!held, "{key}: and holds no focus");
        assert!(
            focus.is_some() && focus == unmenued,
            "{key}: focus is where the key with no menu open puts it"
        );
        assert_eq!(said, Vec::<String>::new(), "{key}: nothing is announced");
    }
}

/// Ctrl+W, pressed with a History commit's right-click menu open and
/// holding focus, closes the menu with its tab, as from the list: the
/// other clone's tab shows, its first row the same commit, focus where a
/// switch to it puts it, on its list, nothing of the menu drawn, and
/// nothing announced. The menu stayed open over that row.
#[gpui::test]
async fn a_commit_s_right_click_menu_closes_with_its_tab(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = clones_in_two_tabs(cx).await;
    // Where a switch from the list with no menu open puts focus.
    cx.simulate_keystrokes("ctrl-tab");
    let (_, _, _, unmenued) = after_tab_change(&app, cx).await;
    cx.simulate_keystrokes("ctrl-tab");
    settle_tab_test(&app, cx).await;
    crate::views::tests::draw(cx);
    let opened = right_click_first_commit(cx);
    let menu_held = right_click_menu_holds_focus(cx);
    let close = crate::shortcuts::resolve_key("primary-w", cfg!(target_os = "macos"));
    crate::native_accessibility::written::forget();
    cx.simulate_keystrokes(&close);
    let (drawn, held, active, focus) = after_tab_change(&app, cx).await;
    let tabs = app.read_with(cx, |app, _| app.repository_tabs.tabs.len());
    let said = announced_since_forget();
    assert!(
        opened && menu_held,
        "a right-click opens the commit's menu, which holds focus as the key is pressed"
    );
    assert!(
        tabs == 1 && active == Some(0),
        "Ctrl+W closes the first tab"
    );
    assert!(!drawn, "the menu closes with its tab");
    assert!(!held, "and holds no focus");
    assert!(
        focus.is_some() && focus == unmenued,
        "focus is where a switch to the tab shown puts it"
    );
    assert_eq!(said, Vec::<String>::new(), "nothing is announced");
}

#[gpui::test]
async fn cold_tab_restores_rendered_history_offset_without_revealing_manual_selection(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repo = linear_history_fixture(fixture.path().join("history"), 500);
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new("end", LastRow, Some("GitTurtleList"))]);
    });
    let mut expected_y = None;
    let mut expected_oid = None;
    // Save End at a resized viewport, restore it cold, then restore an
    // intentional manual scroll away from that same selected commit.
    for pass in 0..3 {
        let saved = if pass == 0 {
            Session::default()
        } else {
            Session::load_at(&destination).unwrap()
        };
        if pass > 0 {
            assert_eq!(Some(px(saved.tabs[0].bookmark.history_y)), expected_y);
        }
        // The cold tab restores into a window already at its own size.
        let (app, mut window_cx) = open_tab_window(
            cx,
            repo.path().to_owned(),
            saved,
            destination.clone(),
            size(px(1480.), px(981.)),
        );
        let window_cx = &mut window_cx;
        settle_tab_test(&app, window_cx).await;
        draw_tab_frames(window_cx);
        if pass == 0 {
            window_cx.simulate_resize(size(px(1000.), px(680.)));
            draw_tab_frames(window_cx);
            window_cx.update(|window, cx| {
                let focus = app.read(cx).focus.clone();
                window.focus(&focus, cx);
            });
            window_cx.simulate_keystrokes("end");
            settle_tab_test(&app, window_cx).await;
            window_cx.simulate_resize(size(px(1480.), px(981.)));
            draw_tab_frames(window_cx);
        }
        window_cx.read(|cx| {
            let app = app.read(cx);
            assert_eq!(app.visible.len(), 500);
            assert_eq!(app.selected_commit, Some(499));
            let oid = &app.commits[499].oid;
            if let Some(expected) = &expected_oid {
                assert_eq!(oid, expected);
            }
            let scroll = app.history_scroll.0.borrow();
            let offset = scroll.base_handle.offset().y;
            if let Some(expected) = expected_y {
                assert_eq!(
                    offset, expected,
                    "cold first layout must retain the saved viewport"
                );
            }
            let measured = scroll
                .last_item_size
                .as_ref()
                .expect("rendered list geometry");
            let row_height = measured.contents.height / app.visible.len() as f32;
            let selected_bottom = offset + row_height * app.visible.len();
            if pass < 2 {
                assert!(selected_bottom <= measured.item.height + px(1.));
                assert!(selected_bottom - row_height >= px(0.));
            } else {
                assert!(
                    selected_bottom > measured.item.height,
                    "manual scroll stays away from selection"
                );
            }
        });
        if pass == 1 {
            let manual_y = window_cx.update(|window, cx| {
                let (position, delta) = app.update(cx, |app, cx| {
                    // A real file read is still pending when the wheel
                    // event arrives; its reply must not reset the viewport.
                    app.repository_tabs.restoring = Some(app.tab_bookmark(cx));
                    app.select_commit(499, window, cx);
                    let scroll = &app.history_scroll.0.borrow().base_handle;
                    (scroll.bounds().center(), -scroll.offset().y / 2.)
                });
                window.dispatch_event(
                    gpui::PlatformInput::Scroll(gpui::ScrollEvent {
                        position,
                        delta: gpui::ScrollDelta::Pixels(point(px(0.), delta)),
                        modifiers: Modifiers::default(),
                        touch_phase: gpui::TouchPhase::Moved,
                        source: Default::default(),
                    }),
                    cx,
                );
                let app = app.read(cx);
                assert!(app.repository_tabs.restoring.is_some());
                let moved = app.history_scroll.0.borrow().base_handle.offset().y;
                assert_ne!(
                    Some(moved),
                    expected_y,
                    "the actual wheel event must scroll"
                );
                moved
            });
            settle_tab_test(&app, window_cx).await;
            draw_tab_frames(window_cx);
            window_cx.read(|cx| {
                assert_eq!(
                    app.read(cx)
                        .history_scroll
                        .0
                        .borrow()
                        .base_handle
                        .offset()
                        .y,
                    manual_y,
                    "the completed file read must preserve the newer wheel scroll"
                );
            });
        }
        let completion = window_cx.update(|_, cx| {
            app.update(cx, |app, cx| {
                expected_y = Some(app.history_scroll.0.borrow().base_handle.offset().y);
                expected_oid = Some(app.commits[499].oid.clone());
                app.queue_session_snapshot(cx)
            })
        });
        completion.await.unwrap();
        window_cx.update(|window, _| window.remove_window());
        let closing = window_cx.cx.update(|cx| {
            app.read(cx)
                .repository_tabs
                .save_completion
                .clone()
                .unwrap()
        });
        closing.await.unwrap();
    }
}

/// A cold tab's changed-files read can land on the first frame after the
/// window resizes, as it did on a loaded host. That frame still lays
/// History's table out for the width its previous frame measured, so the
/// frame after it widens the table without the window changing: the
/// restored viewport, scrolled away from the selected commit, must stay.
#[gpui::test]
async fn restored_viewport_survives_its_last_read_landing_after_a_resize(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repo = linear_history_fixture(fixture.path().join("history"), 500);
    crate::views::tests::init_app(cx);
    // A test window's maximized size, before the window manager tiles it.
    let (app, mut window_cx) = open_tab_window(
        cx,
        repo.path().to_owned(),
        Session::default(),
        isolated_session("isolated-session.json"),
        size(px(1920.), px(1080.)),
    );
    let window_cx = &mut window_cx;
    settle_tab_test(&app, window_cx).await;
    window_cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(499, window, cx)));
    settle_tab_test(&app, window_cx).await;
    window_cx.update(|_, cx| {
        app.read(cx)
            .history_scroll
            .0
            .borrow()
            .base_handle
            .set_offset(point(px(0.), px(-4000.)))
    });
    draw_tab_frames(window_cx);
    let saved = window_cx.update(|_, cx| app.read(cx).tab_bookmark(cx));
    assert_eq!(saved.history_y, -4000.);
    // Restore the bookmark as `finish_tab_snapshot` does once the cold
    // snapshot is in: the changed-files read is the only one pending
    // when the window takes its tiled size.
    window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.repository_tabs.restoring = Some(saved.clone());
            app.restore_tab_selection(window, cx);
        })
    });
    window_cx.simulate_resize(size(px(1480.), px(981.)));
    settle_tab_test(&app, window_cx).await;
    draw_tab_frames(window_cx);
    window_cx.read(|cx| {
        let app = app.read(cx);
        assert!(app.repository_tabs.restoring.is_none(), "the read landed");
        assert_eq!(app.selected_commit, Some(499));
        let scroll = app.history_scroll.0.borrow();
        let offset = scroll.base_handle.offset().y;
        assert_eq!(
            offset,
            px(saved.history_y),
            "the restored viewport must not reveal the selection"
        );
        let measured = scroll
            .last_item_size
            .as_ref()
            .expect("rendered list geometry");
        let row_height = measured.contents.height / app.visible.len() as f32;
        assert!(
            offset + row_height * app.visible.len() > measured.item.height,
            "the selected commit stays below the restored viewport"
        );
    });
    window_cx.update(|window, _| window.remove_window());
    let closing = window_cx.cx.update(|cx| {
        app.read(cx)
            .repository_tabs
            .save_completion
            .clone()
            .unwrap()
    });
    closing.await.unwrap();
}

#[gpui::test]
async fn warm_tabs_restore_measured_viewports_with_their_manual_scroll_positions(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let first = crate::views::tests::fixture_repository(fixture.path().join("first"));
    let second = crate::views::tests::fixture_repository(fixture.path().join("second"));
    let initial = first.path().to_owned();
    let next = second.path().to_owned();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, window_cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    settle_tab_test(&app, window_cx).await;
    let first_history = Some((size(px(760.), px(440.)), px(34.)));
    let first_files = Some((size(px(320.), px(260.)), px(44.)));
    let second_history = Some((size(px(640.), px(380.)), px(34.)));
    let second_files = Some((size(px(440.), px(210.)), px(44.)));
    let history_offset = point(px(-30.), px(-680.));
    let files_offset = point(px(0.), px(-352.));
    window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            // These are the snapshots produced by each list's layout
            // probe. Exercise the real tab ownership transfer together
            // with its scroll handles before another frame can measure.
            app.history_list_layout = first_history;
            app.file_list_layout = first_files;
            app.history_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(history_offset);
            app.file_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(files_offset);
            app.open_repository_tab(next, window, cx);
            assert!(app.history_list_layout.is_none());
            assert!(app.file_list_layout.is_none());
        });
    });
    settle_tab_test(&app, window_cx).await;
    window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.history_list_layout = second_history;
            app.file_list_layout = second_files;
            app.switch_repository_tab(0, window, cx);
            assert_eq!(app.history_list_layout, first_history);
            assert_eq!(app.file_list_layout, first_files);
            assert_eq!(
                app.history_scroll.0.borrow().base_handle.offset(),
                history_offset
            );
            assert_eq!(
                app.file_scroll.0.borrow().base_handle.offset(),
                files_offset
            );
            app.close_repository_tab(0, window, cx);
            assert_eq!(app.history_list_layout, second_history);
            assert_eq!(app.file_list_layout, second_files);
            app.close_repository_tab(0, window, cx);
            assert!(app.history_list_layout.is_none());
            assert!(app.file_list_layout.is_none());
        });
    });
    settle_tab_test(&app, window_cx).await;
}

/// Compare's unified patch keeps its decorations with its editor. The active tab's figure
/// counts them and the presentation they were built from, so a decorated patch reaches the
/// retained-tabs bound that the same patch without them stays within.
#[gpui::test]
async fn compare_patch_decorations_count_toward_the_retained_tabs_bound(cx: &mut TestAppContext) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let first = crate::views::tests::fixture_repository(fixture.path().join("first"));
    let second = crate::views::tests::fixture_repository(fixture.path().join("second"));
    let initial = first.path().to_owned();
    let next = second.path().to_owned();
    let destination = isolated_session("isolated-session.json");
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, window_cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    settle_tab_test(&app, window_cx).await;
    window_cx
        .update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(next, window, cx)));
    settle_tab_test(&app, window_cx).await;

    let (decorated, without) = window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            assert_eq!(app.repository_tabs.active, Some(1));
            assert!(app.repository_tabs.tabs[0].warm.is_some());
            let content = Arc::new(text::decorated_patch_content());
            let Content::Text {
                patch,
                presentation,
                ..
            } = content.as_ref()
            else {
                unreachable!()
            };
            let (editor, decoration) = text::editor_with_decorations(
                patch,
                "diff",
                Some(presentation.as_ref()),
                window,
                cx,
            );
            let presentation = presentation.retained_bytes();
            let decoration = decoration.expect("a patch editor keeps its decorations");
            let decorated = decoration.retained_bytes();
            assert!(decorated > 0, "a patch with changes has decorations");
            app.text_mode = TextMode::Unified;
            app.patch_editor = Some(editor);
            app.content = Some(content);
            app.patch_decoration = Some(decoration);

            let with = app.tab_retained_bytes();
            let decoration = app.patch_decoration.take();
            let without = app.tab_retained_bytes();
            assert_eq!(with - without, decorated);
            let content = app.content.take();
            assert!(without - app.tab_retained_bytes() >= presentation);
            app.content = content;
            app.patch_decoration = decoration;
            (decorated, without)
        })
    });

    // Fill the warm tab so the undecorated patch exactly reaches the bound.
    let at_bound = |app: &mut GitTurtle| {
        app.repository_tabs.tabs[0]
            .warm
            .as_mut()
            .expect("the first tab stays warm")
            .bytes = MAX_RETAINED_BYTES - without;
    };
    window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            at_bound(app);
            app.error = None;
            assert_eq!(app.tab_retained_bytes(), without + decorated);
            app.switch_repository_tab(0, window, cx);
            assert_eq!(
                app.repository_tabs.active,
                Some(1),
                "the decorated patch is refused at the bound"
            );
            assert!(
                app.repository_tabs
                    .refusal
                    .as_deref()
                    .is_some_and(|e| e.contains("512 MiB")),
                "the tab strip says why"
            );
            assert_eq!(app.error, None, "not over the preview");
            assert!(
                app.patch_decoration.is_some(),
                "a refusal keeps the preview"
            );

            app.patch_decoration = None;
            app.error = None;
            app.switch_repository_tab(0, window, cx);
            assert_eq!(
                app.repository_tabs.active,
                Some(0),
                "the same patch without decorations is retained"
            );
            assert!(app.error.is_none());
            assert_eq!(
                app.repository_tabs.tabs[1]
                    .warm
                    .as_ref()
                    .map(|warm| warm.bytes),
                Some(without)
            );
        })
    });
    settle_tab_test(&app, window_cx).await;
}

#[gpui::test]
async fn closing_warm_tabs_keeps_open_repository_keyboard_shortcut_reachable(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let paths = (0..4)
        .map(|index| {
            crate::views::tests::fixture_repository(
                fixture.path().join(format!("repository-{index}")),
            )
            .path()
            .to_owned()
        })
        .collect::<Vec<_>>();
    let initial = paths[0].clone();
    let destination = isolated_session("isolated-session.json");
    let open_key = if cfg!(target_os = "macos") {
        "cmd-o"
    } else {
        "ctrl-o"
    };
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new(open_key, OpenRepository, Some("GitTurtle"))]);
    });
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, window_cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.repository_tabs.save_path = Some(destination);
            app
        });
        *captured.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow_mut().take().unwrap();
    settle_tab_test(&app, window_cx).await;
    for path in paths.iter().skip(1) {
        window_cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_repository_tab(path.clone(), window, cx)
            });
        });
        settle_tab_test(&app, window_cx).await;
    }
    fn draw(cx: &mut VisualTestContext) {
        for _ in 0..3 {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            cx.executor().run_until_parked();
        }
    }
    fn click(cx: &mut VisualTestContext, selector: &'static str) {
        draw(cx);
        let bounds = cx.debug_bounds(selector).expect("rendered tab control");
        cx.simulate_click(bounds.center(), Modifiers::default());
    }
    // The toolkit leaves mouse focus unchanged. Keyboard navigation can
    // focus the fourth tab before a mouse switch captures that handle in
    // the first workspace. The close sequence then removes its target.
    click(window_cx, "repository-tab-0");
    settle_tab_test(&app, window_cx).await;
    draw(window_cx);
    let retired_focus = window_cx.update(|window, cx| {
        window.blur(cx);
        for _ in 0..7 {
            window.focus_next(cx);
        }
        let focus = window.focused(cx).expect("keyboard-focused fourth tab");
        assert!(app.read(cx).app_focus.contains(&focus, window));
        focus
    });
    click(window_cx, "repository-tab-3");
    settle_tab_test(&app, window_cx).await;
    for selector in [
        "repository-tab-close-3",
        "repository-tab-close-2",
        "repository-tab-close-1",
    ] {
        click(window_cx, selector);
        settle_tab_test(&app, window_cx).await;
    }
    draw(window_cx);
    let attached = window_cx.update(|window, cx| {
        let app = app.read(cx);
        assert_eq!(app.repository_tabs.tabs.len(), 1);
        assert_eq!(app.path.as_deref(), Some(paths[0].as_path()));
        assert!(
            !app.app_focus.contains(&retired_focus, window),
            "the previously keyboard-focused tab has been removed"
        );
        window
            .focused(cx)
            .is_some_and(|focus| app.app_focus.contains(&focus, window))
    });
    assert!(!window_cx.did_prompt_for_paths());
    window_cx.simulate_keystrokes(open_key);
    assert!(
        window_cx.did_prompt_for_paths(),
        "Open shortcut must reach the native picker after repeated warm closes; attached focus={attached}"
    );
    assert!(
        attached,
        "the restored focus must belong to the visible workspace"
    );
    window_cx.simulate_path_prompt_response(|_| None);
    settle_tab_test(&app, window_cx).await;

    // A surviving editor target must still be restored exactly; fixing a
    // removed tab must not replace every warm return with generic focus.
    window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.search.read(cx).focus_handle(cx).focus(window, cx);
            app.open_repository_tab(paths[1].clone(), window, cx);
        });
    });
    settle_tab_test(&app, window_cx).await;
    click(window_cx, "repository-tab-close-1");
    settle_tab_test(&app, window_cx).await;
    draw(window_cx);
    window_cx.update(|window, cx| {
        assert!(
            app.read(cx)
                .search
                .read(cx)
                .focus_handle(cx)
                .is_focused(window),
            "warm return must retain the surviving search input focus"
        );
    });
    settle_tab_test(&app, window_cx).await;
}

#[gpui::test]
async fn clone_and_create_refuse_at_tab_limit_before_touching_disk(cx: &mut TestAppContext) {
    let dir = tempfile::tempdir().unwrap();
    let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
    // Fill tabs up to MAX_TABS.
    app.update(cx, |app, _| {
        while app.repository_tabs.tabs.len() < MAX_TABS {
            let index = app.repository_tabs.tabs.len();
            let path = dir.path().join(format!("slot-{index}"));
            app.repository_tabs.tabs.push(Tab {
                path,
                resolved: false,
                git_dir: None,
                saved: Bookmark::default(),
                warm: None,
                error: None,
                before_mark: None,
            });
        }
    });
    let create_dest = dir.path().join("should-not-exist-create");
    let clone_dest = dir.path().join("should-not-exist-clone");
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.project_event(
                &projects::ProjectEvent::Create {
                    destination: create_dest.clone(),
                    branch: "main".into(),
                },
                window,
                cx,
            );
            app.project_event(
                &projects::ProjectEvent::Clone {
                    source: "https://example.invalid/repo.git".into(),
                    destination: clone_dest.clone(),
                    options: gitturtle_core::CloneOptions::default(),
                },
                window,
                cx,
            );
        });
    });
    assert!(
        !create_dest.exists(),
        "Create at tab limit must refuse before touching disk"
    );
    assert!(
        !clone_dest.exists(),
        "Clone at tab limit must refuse before touching disk"
    );
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        None,
        "no background Git write should start when at tab limit"
    );
}

#[gpui::test]
async fn reorder_repository_tab_moves_tabs_and_preserves_active_tab(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let first = app.read_with(cx, |app, _| app.path.clone().expect("first repo"));
    let second = first.with_file_name("second-tab-order");
    let third = first.with_file_name("third-tab-order");
    app.update(cx, |app, _| {
        for path in [&second, &third] {
            app.repository_tabs.tabs.push(Tab {
                path: path.clone(),
                resolved: true,
                git_dir: None,
                saved: Bookmark::default(),
                warm: None,
                error: None,
                before_mark: None,
            });
        }
        app.repository_tabs.active = Some(0);
    });
    // Move tab 0 to index 2 -> [second, third, first], active tracks first (index 2).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.reorder_repository_tab(0, 2, window, cx);
        });
    });
    let order = app.read_with(cx, |app, _| {
        (
            app.repository_tabs
                .tabs
                .iter()
                .map(|t| t.path.clone())
                .collect::<Vec<_>>(),
            app.repository_tabs.active,
        )
    });
    assert_eq!(order.0, vec![second.clone(), third.clone(), first.clone()]);
    assert_eq!(order.1, Some(2));

    // Move tab 2 back to index 1 -> [second, first, third], active tracks first (index 1).
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.reorder_repository_tab(2, 1, window, cx);
        });
    });
    let order = app.read_with(cx, |app, _| {
        (
            app.repository_tabs
                .tabs
                .iter()
                .map(|t| t.path.clone())
                .collect::<Vec<_>>(),
            app.repository_tabs.active,
        )
    });
    assert_eq!(order.0, vec![second, first, third]);
    assert_eq!(order.1, Some(1));
}
