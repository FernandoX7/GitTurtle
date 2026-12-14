use super::*;

#[cfg(test)]
mod local_workspaces;
#[cfg(test)]
mod refresh_and_recovery;
#[cfg(test)]
mod session_and_persistence;
#[cfg(test)]
mod strip_layout_and_allocs;
#[cfg(test)]
mod switching_and_previews;
#[cfg(test)]
mod tabs_and_clones;

pub(super) async fn settle_tab_test(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..8 {
        cx.executor().run_until_parked();
        let tasks = cx.update(|_, cx| {
            app.update(cx, |app, _| {
                [
                    app.task.take(),
                    app.status_task.take(),
                    app.integration_task.take(),
                    app.repository_tabs.save_pending.take(),
                ]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
            })
        });
        if tasks.is_empty() {
            break;
        }
        for task in tasks {
            task.await;
        }
    }
    let (operations, preferences) = app.read_with(cx, |app, _| {
        (
            app.operations.submit_read(|| Ok(())),
            app.preferences_writer.submit_read(|| Ok(())),
        )
    });
    operations.await.unwrap().unwrap();
    preferences.await.unwrap().unwrap();
    cx.executor().run_until_parked();
    cx.update(|_, cx| {
        app.update(cx, |app, _| {
            app.automatic.reset();
            app._display_preferences_task = None;
        })
    });
}

/// Asks for a quiet read as the local watcher does for a change made
/// outside the app, and waits for it to land.
pub(super) fn quiet_read_landed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    quiet_read_of(
        app,
        cx,
        crate::local_refresh::LocalChange {
            worktree: true,
            ..Default::default()
        },
    );
}

/// As [`quiet_read_landed`], for the watcher's `change`.
pub(super) fn quiet_read_of(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    change: crate::local_refresh::LocalChange,
) {
    // The subscription is made on the operation thread.
    app.read_with(cx, |app, _| app.operations.drain());
    cx.executor().run_until_parked();
    app.update(cx, |app, _| app.automatic.report_local_change(change));
    quiet_reads_landed(app, cx);
}

/// Waits for the quiet reads the window has asked for to land, the one
/// running and any waiting behind it, on the reader's thread they read
/// on, which neither `run_until_parked` nor a drain of the operation
/// thread waits for.
pub(super) fn quiet_reads_landed(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) {
    for _ in 0..16 {
        cx.executor().run_until_parked();
        if !app.read_with(cx, |app, _| app.automatic.quiet_read_requested()) {
            crate::views::tests::draw(cx);
            return;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
    }
    panic!("the quiet read never landed");
}

/// Makes `folder`, the test's own temporary directory, a work tree with
/// one commit, "Enclosing commit", and returns its root, so a repository
/// inside it is nested in another wherever that directory lies. Git's
/// own `init`, since the app's refuses a folder that holds anything.
pub(super) fn enclosing_work_tree(folder: &Path) -> PathBuf {
    use crate::views::tests::{fixture_git, fixture_identity};
    fixture_git(folder, &["init", "-q", "-b", "main"]);
    fixture_identity(folder);
    std::fs::write(folder.join("enclosing.txt"), "enclosing\n").unwrap();
    fixture_git(folder, &["add", "enclosing.txt"]);
    fixture_git(folder, &["commit", "-qm", "Enclosing commit"]);
    gitturtle_core::GitRepository::open(folder)
        .unwrap()
        .path()
        .to_owned()
}

/// What the window shows of its first tab: how many tabs, the tab's
/// path, whether it is marked " · unavailable", the window's error, its
/// repository's path and History's subjects.
pub(super) type FirstTab = (
    usize,
    PathBuf,
    bool,
    Option<String>,
    Option<PathBuf>,
    Vec<String>,
);

pub(super) fn first_tab(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> FirstTab {
    app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        (
            app.repository_tabs.tabs.len(),
            tab.path.clone(),
            app.tab_label(tab).0.ends_with(" · unavailable"),
            app.error.clone(),
            app.repository.as_ref().map(|repo| repo.path().to_owned()),
            app.commits
                .iter()
                .map(|commit| commit.subject.clone())
                .collect(),
        )
    })
}

pub(super) fn assert_gone(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    tab: usize,
    root: &Path,
    enclosing: &Path,
    after: &str,
) {
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[tab];
        assert_eq!(app.repository_tabs.active, Some(tab), "{after}");
        assert_eq!(shown.path, root, "{after}: on its own repository");
        assert!(
            app.tab_label(shown).0.ends_with(" · unavailable"),
            "{after}: marked"
        );
        let error = app.error.clone().expect("the window says why");
        assert!(
            error.starts_with(&format!("The repository at {} is gone.", root.display()))
                && error.contains(&format!(
                    "finds the repository at {} there",
                    enclosing.display()
                )),
            "{after}: {error}"
        );
        assert!(app.commits.is_empty(), "{after}: no enclosing history");
        // The enclosing repository's status names its own file and the
        // tab's folder; the tab's own earlier status may still be shown.
        let enclosing_entry =
            |path: &Path| path == Path::new("enclosing.txt") || path.starts_with("narrow");
        assert!(
            app.work_status.as_ref().is_none_or(|status| {
                !status
                    .entries
                    .iter()
                    .any(|entry| enclosing_entry(&entry.path))
            }),
            "{after}: no enclosing working state"
        );
    });
}

/// The History fixture with its `.git` moved away and no repository
/// enclosing it: how the first tab reads once a read has found nothing
/// there. Marked, on its own repository, saying the reasons any folder
/// that is not a repository gets (`repository_access::explain`) in its
/// mark and the window, never that the repository is gone, which is
/// only for another repository Git finds at its path.
pub(super) fn assert_not_a_repository(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    root: &Path,
    after: &str,
) {
    app.read_with(cx, |app, _| {
        let shown = &app.repository_tabs.tabs[0];
        assert_eq!(shown.path, root, "{after}: on its own repository");
        assert!(
            app.tab_label(shown).0.ends_with(" · unavailable"),
            "{after}: marked"
        );
        let error = app.error.clone().expect("the window says why");
        assert!(
            error.starts_with("This folder is not an available Git repository.")
                && error.contains(&format!("Folder: {}", root.display()))
                && !error.contains("is gone"),
            "{after}: {error}"
        );
        assert_eq!(
            shown.error.as_ref(),
            Some(&error),
            "{after}: the mark's reason"
        );
        assert!(app.commits.is_empty(), "{after}: no history");
    });
}

/// `operation_error` as the window holds it.
pub(super) fn operation_error(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> Option<String> {
    app.read_with(cx, |app, _| app.operation_error_text())
}

/// A session saved with `repository`'s tab as it holds it once its
/// snapshot is accepted, read back from a file as a launch reads it.
#[cfg(unix)]
pub(super) fn saved_with_inodes(repository: &gitturtle_core::GitRepository, name: &str) -> Session {
    let path = repository.path().to_str().expect("UTF-8");
    let older: Session = serde_json::from_value(serde_json::json!({
        "version": 1,
        "tabs": [{ "path": path }],
        "active": 0,
    }))
    .unwrap();
    let mut state = State::from_session(older);
    let captured = worker::GitDirectories::of(repository);
    state.tabs[0].git_dir = Some(captured.clone());
    let file = isolated_session(name);
    state.saved().save_at(&file).unwrap();
    let saved = Session::load_at(&file).unwrap();
    let directories = saved.tabs[0]
        .git_directories
        .as_ref()
        .expect("saved with the tab");
    assert_eq!(directories.git_dir_inode, captured.inodes.git_dir);
    assert_eq!(directories.common_inode, captured.inodes.common);
    assert_eq!(directories.git_dir_birth, captured.inodes.git_dir_birth);
    assert_eq!(directories.common_birth, captured.inodes.common_birth);
    saved
}

/// Presses the Projects page's row for `path`, as a person would.
pub(super) fn press_projects_row(app: &Entity<GitTurtle>, cx: &mut VisualTestContext, path: &Path) {
    let hub = app.read_with(cx, |app, _| app.hub.clone());
    cx.update(|window, cx| {
        hub.update(cx, |hub, cx| hub.set_recent(vec![path.to_owned()], cx));
        app.update(cx, |app, cx| app.show_projects(window, cx));
    });
    crate::views::tests::draw(cx);
    let row = cx
        .debug_bounds("recent-project-0")
        .expect("the project's row");
    cx.simulate_click(row.center(), gpui::Modifiers::default());
}

/// The tab at `index` took the repository found at its folder from a
/// Projects row: the same tab, shown on the repository page, its mark
/// gone and that repository's Git directory captured. Once its status
/// read has landed, the header says that repository's working state, as
/// the mark had hidden it: the count of the one file added while the
/// tab was marked, which only a status read since then finds, the branch
/// and the edge. Until it lands the header shows none
/// ([`assert_a_fresh_capture_shows_nothing_from_before`]).
pub(super) fn assert_recaptured(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    index: usize,
    root: &Path,
    git_dir: &Path,
) {
    crate::views::tests::draw(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.changes_label(), "Changes · 1", "the header's count");
        // Counted by a read since the mark: the status from before it,
        // of the Git directory the tab had, counted another change.
        let counted = app.header_status().map(|status| {
            (status.entries.iter())
                .map(|entry| (entry.path.as_path(), entry.untracked))
                .collect::<Vec<_>>()
        });
        assert_eq!(
            counted,
            Some(vec![(Path::new("untracked.txt"), true)]),
            "the file added while the tab was marked"
        );
        assert_eq!(
            app.repository_edge(),
            Some(crate::empty_state::RepositoryEdge::NoRemote),
            "its edge"
        );
    });
    assert_eq!(
        crate::branch_actions::PICKER_LABEL
            .with(|label| label.borrow().clone())
            .as_deref(),
        Some("main"),
        "its branch"
    );
    assert!(cx.debug_bounds("branch-edge").is_some(), "its edge's line");
    app.read_with(cx, |app, _| {
        assert_eq!(app.page, AppPage::Repository, "the tab is shown");
        assert_eq!(app.repository_tabs.active, Some(index));
        let tab = &app.repository_tabs.tabs[index];
        assert_eq!(tab.path, root, "the same tab");
        assert!(tab.error.is_none(), "its mark cleared");
        assert!(!app.tab_label(tab).0.ends_with(" · unavailable"));
        assert_eq!(app.error, None, "nothing left to say");
        assert_eq!(
            tab.git_dir.as_ref().map(|dirs| dirs.git_dir.as_path()),
            Some(git_dir),
            "the repository found there, by the accepted snapshot"
        );
        assert_eq!(
            app.repository.as_ref().map(|repo| repo.git_dir()),
            Some(git_dir)
        );
    });
}

/// A fresh capture of the shown marked tab through `route`, which asks
/// for it as a person would, shows and acts on nothing from the Git
/// directory the tab had until the status read of the one found lands.
/// The tab read on branch `before`, its upstream on `origin` (bare
/// `a.git`), a file staged and a title typed; then its `.git` became a
/// third repository's gitfile, with `origin` at bare `b.git`, a commit on
/// `main` and a file of its own staged that no read has shown, and
/// History's Refresh marked it, keeping the status read before. With the
/// operation executor held, the accepted snapshot's status read waits:
/// in the frame the mark clears in, and in Changes opened after it,
/// there is no count, branch, remote, Targets value or row from before,
/// and Fetch, Pull, Push and Commit refuse. Opened again in place, the
/// tab kept the status read before, so until the read landed Push
/// pushed the third repository's `main` to its own `origin`, and Commit
/// committed its staged file, never shown, under the title typed for
/// the other (security probes W1 and W3, FU39-A4).
pub(crate) async fn assert_a_fresh_capture_shows_nothing_from_before(
    cx: &mut TestAppContext,
    route: impl FnOnce(&Entity<GitTurtle>, &mut VisualTestContext, &Path),
) {
    assert_a_capture_shows_nothing_from_before(cx, Replaced::Marked, route).await;
}

/// How [`assert_a_capture_shows_nothing_from_before`] puts the third
/// repository where the tab's was.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Replaced {
    /// The tab's `.git` becomes the third repository's gitfile, which
    /// History's Refresh marks: `route` reads the marked tab's folder.
    Marked,
    /// The third repository's Git directory moves to the tab's `.git`,
    /// as a re-clone at the path leaves it, which marks nothing.
    InPlace,
    /// The tab, opened at `x/repo`, sees `x` moved aside and linked to
    /// `y`, whose `repo` is the third repository: a folder above the
    /// root re-pointed, which a reopen follows (`worker::FoldersAbove`)
    /// and which marks nothing.
    Above,
}

/// [`assert_a_fresh_capture_shows_nothing_from_before`], with the third
/// repository put where the tab's was as `replaced` says; `route` then
/// reads the folder, marked or not.
pub(super) async fn assert_a_capture_shows_nothing_from_before(
    cx: &mut TestAppContext,
    replaced: Replaced,
    route: impl FnOnce(&Entity<GitTurtle>, &mut VisualTestContext, &Path),
) {
    use crate::views::tests::{fixture_git, fixture_git_output, fixture_repository};
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let base = fixture.path().to_owned();
    let root = if replaced == Replaced::Above {
        for folder in ["x", "y"] {
            std::fs::create_dir_all(base.join(folder)).unwrap();
        }
        let repository = fixture_repository(base.join("x").join("repo"));
        std::fs::write(repository.path().join("before.txt"), "before\n").unwrap();
        fixture_git(repository.path(), &["add", "before.txt"]);
        fixture_git(repository.path(), &["commit", "-q", "-m", "Before"]);
        let root = repository.path().to_owned();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.open_repository_tab(root.clone(), window, cx)
            })
        });
        settle_tab_test(&app, cx).await;
        root
    } else {
        app.read_with(cx, |app, _| app.path.clone().expect("a repository"))
    };
    let read = |dir: &Path, args: &[&str]| {
        let output = fixture_git_output(dir, args);
        (output.status.success()).then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    };
    let tip = |bare: &Path, branch: &str| read(bare, &["rev-parse", "--verify", "-q", branch]);
    let (bare_a, bare_b) = (base.join("a.git"), base.join("b.git"));
    for bare in [&bare_a, &bare_b] {
        fixture_git(
            &base,
            &["init", "--bare", "-b", "main", bare.to_str().unwrap()],
        );
    }
    crate::views::tests::hold_quiet_reads_for_test(&app, cx);
    fixture_git(&root, &["switch", "-c", "before"]);
    fixture_git(
        &root,
        &["remote", "add", "origin", bare_a.to_str().unwrap()],
    );
    fixture_git(&root, &["push", "-q", "-u", "origin", "before"]);
    // A branch in a folder the navigation shows open.
    fixture_git(&root, &["branch", "old/kept"]);
    std::fs::write(root.join("staged.txt"), "the person's\n").unwrap();
    fixture_git(&root, &["add", "staged.txt"]);
    let third = fixture_repository(if replaced == Replaced::Above {
        base.join("y").join("repo")
    } else {
        base.join("third")
    });
    std::fs::write(third.path().join("third.txt"), "third\n").unwrap();
    fixture_git(third.path(), &["add", "third.txt"]);
    fixture_git(third.path(), &["commit", "-q", "-m", "Third"]);
    // Its current branch in a folder, which the found repository's
    // navigation opens as an Open's does.
    fixture_git(third.path(), &["switch", "-q", "-c", "team/third"]);
    fixture_git(
        third.path(),
        &["remote", "add", "origin", bare_b.to_str().unwrap()],
    );
    std::fs::write(third.path().join("planted.txt"), "not the person's\n").unwrap();
    fixture_git(third.path(), &["add", "planted.txt"]);
    let third_git = third.git_dir().to_owned();
    let pushed = tip(&bare_a, "refs/heads/before");
    // Settled before Changes opens: opened in the same update, it
    // cancelled the Refresh's snapshot, and History had no rows from
    // before for a capture to forget.
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.commit_title.update(cx, |title, cx| {
                title.set_value("The person's title", window, cx)
            });
            app.show_history(window, cx);
            app.git_actions_open = true;
        })
    });
    crate::views::tests::settle(&app, cx).await;
    // History shows the replaced repository: its newest commit selected,
    // its changed files loaded, and the folder of its branch `old/kept`
    // open.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let newest = *app.visible.first().expect("a row from before");
            app.select_commit(newest, window, cx);
            app.expanded_folders.insert("local:old".into());
            app.rebuild_navigation(cx);
        })
    });
    crate::views::tests::settle(&app, cx).await;
    let before = app.read_with(cx, |app, _| {
        let selected = app.selected_commit.expect("a commit selected");
        assert!(!app.files.is_empty(), "its changed files loaded");
        assert!(
            app.expanded_folders.contains("local:old"),
            "its folder open"
        );
        assert!(
            (app.commits.iter()).all(|commit| commit.subject != "Third"),
            "the replaced repository's rows"
        );
        app.commits[selected].oid.clone()
    });
    let picker = || crate::branch_actions::PICKER_LABEL.with(|label| label.borrow().clone());
    assert_eq!(picker().as_deref(), Some("before"), "read before the mark");
    assert_eq!(
        app.read_with(cx, |app, _| app.changes_label()),
        if replaced == Replaced::Above {
            "Changes · 1"
        } else {
            "Changes · 2"
        }
    );
    assert!(
        !crate::workspace::refusals::get("push")
            .expect("drawn")
            .announced
    );

    let found_git = match replaced {
        Replaced::InPlace => {
            std::fs::rename(root.join(".git"), base.join("before-git-away")).unwrap();
            std::fs::rename(&third_git, root.join(".git")).unwrap();
            root.join(".git")
        }
        Replaced::Marked => {
            std::fs::rename(root.join(".git"), base.join("before-git-away")).unwrap();
            std::fs::write(
                root.join(".git"),
                format!("gitdir: {}\n", third_git.display()),
            )
            .unwrap();
            cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
            crate::views::tests::settle(&app, cx).await;
            assert!(
                app.read_with(cx, |app, _| app.shown_tab_unavailable()),
                "Refresh marks the tab"
            );
            third_git.clone()
        }
        Replaced::Above => {
            std::fs::rename(base.join("x"), base.join("x-away")).unwrap();
            #[cfg(unix)]
            std::os::unix::fs::symlink(base.join("y"), base.join("x")).unwrap();
            #[cfg(not(unix))]
            unreachable!("a folder above is re-pointed through a link");
            third_git.clone()
        }
    };
    let identity = |app: &GitTurtle| {
        (app.repository.as_ref()).map(|repo| (repo.git_dir().to_owned(), repo.git_dir_inode()))
    };
    let shown = app.read_with(cx, |app, _| identity(app));
    assert_eq!(
        read(
            &base,
            &[
                "--git-dir",
                found_git.to_str().unwrap(),
                "cat-file",
                "-e",
                &format!("{before}^{{commit}}"),
            ]
        ),
        None,
        "the selected commit is not the found repository's"
    );
    if replaced != Replaced::Marked {
        app.read_with(cx, |app, _| {
            assert_eq!(
                (app.selected_commit).map(|index| app.commits[index].oid.clone()),
                Some(before.clone()),
                "still selected as the route starts"
            );
        });
    }

    let held = app.read_with(cx, |app, _| app.operations.hold());
    route(&app, cx, &root);
    for _ in 0..16 {
        let installed = app.read_with(cx, |app, _| {
            identity(app).is_some_and(|found| Some(found) != shown) && app.loading.is_none()
        });
        if installed {
            break;
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
    }
    app.update(cx, |app, cx| {
        assert_eq!(app.page, AppPage::Repository, "the snapshot installed");
        assert!(!app.shown_tab_unavailable(), "its mark cleared");
        assert!(app.status_task.is_some(), "its status read waits");
        app.git_actions_open = true;
        cx.notify();
    });
    let frame = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        })
    };
    let refuses = |cx: &mut VisualTestContext, id: &'static str, at: &str| {
        let bounds = crate::tags::tests::rendered(cx, id);
        let refusal = crate::workspace::refusals::get(id).expect("drawn");
        assert!(refusal.announced && refusal.dimmed, "{at}: {id} refuses");
        bounds
    };
    let nothing_runs = |cx: &mut VisualTestContext, bounds: Bounds<Pixels>, at: &str| {
        cx.simulate_click(bounds.center(), gpui::Modifiers::default());
        assert_eq!(app.read_with(cx, |app, _| app.operation_busy), None, "{at}");
    };
    let destination = || crate::workspace::TARGETS_DESTINATION.with(|line| line.borrow().clone());
    let a = bare_a.display().to_string();
    frame(cx);
    // Refused at once, Fetch, Pull and Push look it once the read has
    // lasted a moment, as a write's look waits (`track_unread_look`).
    cx.executor()
        .advance_clock(crate::workspace::BUSY_LOOK_DELAY);
    frame(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.changes_label()),
        "Changes",
        "no count from before"
    );
    assert_ne!(picker().as_deref(), Some("before"), "no branch from before");
    assert!(
        destination().is_none_or(|line| !line.contains("before") && !line.contains(&a)),
        "Targets names no remote from before: {:?}",
        destination()
    );
    app.read_with(cx, |app, cx| {
        assert!(app.header_status().is_none(), "no status from before");
        assert!(app.remotes.is_empty(), "no remote from before");
        assert_eq!(
            app.remote_name.read(cx).value().as_ref(),
            "",
            "Targets' remote"
        );
        assert_eq!(
            app.remote_branch.read(cx).value().as_ref(),
            "",
            "Targets' branch"
        );
    });
    // History lists and retains nothing of the replaced repository and
    // selects as an Open does, the found repository's newest row with
    // its changed files, so its row menu offers a write on that commit
    // only, and the navigation's folders are the found one's: its
    // current branch's open, the replaced one's closed.
    let found_row = |subject: &str| subject == "Third";
    app.read_with(cx, |app, _| {
        let subjects = (app.commits.iter())
            .map(|commit| commit.subject.as_str())
            .collect::<Vec<_>>();
        assert!(
            subjects.iter().all(|subject| found_row(subject)),
            "no row from before: {subjects:?}"
        );
        assert_eq!(
            app.automatic.retained_commit, None,
            "no row retained from before"
        );
        assert_eq!(
            (app.selected_commit).map(|index| app.commits[index].subject.as_str()),
            Some("Third"),
            "the found repository's newest row selected"
        );
        assert_eq!(
            (app.files.iter())
                .map(|file| file.path().to_owned())
                .collect::<Vec<_>>(),
            [PathBuf::from("third.txt")],
            "its changed files"
        );
        assert_eq!(
            app.expanded_folders,
            HashSet::from(["local:team".to_owned()]),
            "the navigation's folders"
        );
        assert_eq!(
            app.expanded_folders,
            crate::navigation::current_ancestors(&app.branches)
        );
    });
    cx.update(|window, cx| {
        let focus = app.read(cx).focus.clone();
        window.focus(&focus, cx);
        window.dispatch_action(Box::new(crate::native_accessibility::RowActions), cx);
    });
    frame(cx);
    let offered = app.update(cx, |app, cx| {
        let offered = (app.commit_menu.take()).and_then(|_| {
            let commit = app.commits.get(app.selected_commit?)?;
            Some(commit.subject.clone())
        });
        cx.notify();
        offered
    });
    assert_eq!(
        offered.as_deref(),
        Some("Third"),
        "the row menu offers a write on the found repository's commit only"
    );
    frame(cx);
    let actions = ["fetch", "pull", "push"].map(|id| (id, refuses(cx, id, "History")));
    for (id, bounds) in actions {
        nothing_runs(cx, bounds, id);
    }

    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    frame(cx);
    app.read_with(cx, |app, _| {
        assert!(app.working_rows.is_empty(), "no Changes row from before");
        assert!(app.actionable_working_rows().is_empty(), "nothing to stage");
    });
    assert!(
        cx.debug_bounds("working-header-count").is_none(),
        "Changes: no count"
    );
    if cx.debug_bounds("commit-staged").is_some() {
        let commit = refuses(cx, "commit-staged", "Changes");
        nothing_runs(cx, commit, "Commit");
    }
    let push = refuses(cx, "push", "Changes");
    nothing_runs(cx, push, "Push in Changes");

    drop(held);
    settle_tab_test(&app, cx).await;
    assert_eq!(
        picker().as_deref(),
        Some("team/third"),
        "the branch read since"
    );
    app.read_with(cx, |app, cx| {
        let staged = app.header_status().map(|status| {
            (status.entries.iter())
                .filter(|entry| entry.staged.is_some())
                .map(|entry| entry.path.clone())
                .collect::<Vec<_>>()
        });
        assert_eq!(
            staged,
            Some(vec![PathBuf::from("planted.txt")]),
            "its own index"
        );
        assert_eq!(
            (app.remotes.iter())
                .map(|remote| remote.url.as_str())
                .collect::<Vec<_>>(),
            [bare_b.to_str().unwrap()],
            "its own remote"
        );
        assert_eq!(app.remote_name.read(cx).value().as_ref(), "origin");
        assert_eq!(app.remote_branch.read(cx).value().as_ref(), "team/third");
        assert_eq!(app.operation_notice, None, "nothing ran");
    });
    frame(cx);
    assert_eq!(
        destination().as_deref(),
        Some(format!("Push to origin/team/third · {}", bare_b.display()).as_str()),
        "Targets name its own remote"
    );
    assert_eq!(
        read(&bare_b, &["for-each-ref"]).as_deref(),
        Some(""),
        "Push pushed nothing"
    );
    assert_eq!(tip(&bare_a, "refs/heads/before"), pushed);
    assert_eq!(
        read(
            &base,
            &[
                "--git-dir",
                found_git.to_str().unwrap(),
                "log",
                "-1",
                "--format=%s"
            ]
        )
        .as_deref(),
        Some("Third"),
        "Commit committed nothing"
    );
    if replaced == Replaced::Above {
        // Back as it was, so the folder's removal stays inside it.
        std::fs::remove_file(base.join("x")).unwrap();
        std::fs::rename(base.join("x-away"), base.join("x")).unwrap();
    }
}

/// Three frames, each followed by the work it schedules.
pub(super) fn draw_tab_frames(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, cx| {
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
        });
        cx.executor().run_until_parked();
    }
}

/// `commits` linear commits on `main` without a checkout: History lists
/// the oldest last, at index `commits - 1`.
pub(super) fn linear_history_fixture(path: PathBuf, commits: u32) -> GitRepository {
    use std::{
        io::Write,
        process::{Command, Stdio},
    };

    let repo = crate::views::tests::fixture_repository(path);
    let mut input = String::new();
    for index in 0..commits {
        let message = format!("history commit {index}");
        input.push_str(&format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{}\n",
            1_700_000_000 + index,
            message.len(),
            message
        ));
    }
    input.push_str("done\n");
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(repo.path())
        .args(["fast-import", "--quiet"])
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
    ] {
        command.env_remove(name);
    }
    command.env(
        crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
        crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
    );
    let mut import = command.spawn().unwrap();
    import
        .stdin
        .take()
        .unwrap()
        .write_all(input.as_bytes())
        .unwrap();
    let imported = import.wait_with_output().unwrap();
    assert!(
        imported.status.success(),
        "{}",
        String::from_utf8_lossy(&imported.stderr)
    );
    repo
}

/// Where a test window saves its tab session, `name` in a directory of the
/// test process's root that goes with the root at exit. A window's queued
/// save can run after its test, and a save makes its folder again, so a
/// session in the test's fixture came back outside it once it was gone.
pub(super) fn isolated_session(name: &str) -> PathBuf {
    preferences::test_directories::until_exit("tab-session").join(name)
}

/// A window that is `window_size` from its first frame, opening `initial`
/// with `saved` as its repository session and saving to `save_path`.
/// `add_window_view` opens a maximized window and runs the deferred open
/// before it returns: on a loaded host a cold tab's reads can finish
/// there, and a resize afterwards is a real viewport change over the
/// restored layout.
pub(super) fn open_tab_window(
    cx: &mut TestAppContext,
    initial: PathBuf,
    saved: Session,
    save_path: PathBuf,
    window_size: Size<Pixels>,
) -> (Entity<GitTurtle>, VisualTestContext) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let window = cx
        .update(|cx| {
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        point(px(0.), px(0.)),
                        window_size,
                    ))),
                    ..Default::default()
                },
                move |window, cx| {
                    let app = cx.new(|cx| {
                        let mut app = GitTurtle::new(
                            Some(initial),
                            Preferences::default(),
                            saved,
                            activity::State::default(),
                            recovery_drafts::State::default(),
                            window,
                            cx,
                        );
                        app.repository_tabs.save_path = Some(save_path);
                        app
                    });
                    *captured.borrow_mut() = Some(app.clone());
                    cx.new(|cx| Root::new(app, window, cx))
                },
            )
        })
        .unwrap();
    let app = observed.borrow_mut().take().unwrap();
    (app, VisualTestContext::from_window(*window, cx))
}

pub(super) fn session(paths: &[&str], active: usize) -> Session {
    Session {
        version: 1,
        tabs: paths
            .iter()
            .map(|path| SavedTab {
                path: SavedPath::Text((*path).into()),
                bookmark: Bookmark::default(),
                unresolved: false,
                git_directories: None,
            })
            .collect(),
        active,
        ..Default::default()
    }
}

pub(super) fn commit(oid: &str) -> Commit {
    Commit {
        oid: oid.into(),
        parents: vec!["first-parent".into(), "second-parent".into()],
        author: "Author\t名".into(),
        timestamp: -42,
        subject: "Subject\ncontinued".into(),
        body: "Body\nwith literal metadata".into(),
    }
}

/// The control holding focus, where the last frame drew it inside the
/// window's root, which itself draws no focus.
pub(super) fn drawn_focus(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> Option<FocusHandle> {
    cx.update(|window, cx| {
        let app = app.read(cx);
        window
            .focused(cx)
            .filter(|focus| *focus != app.app_focus && app.app_focus.contains(focus, window))
    })
}

/// Holds the repository reader once it is idle, so its next read waits.
pub(super) fn hold_reads(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
) -> crate::worker::ReaderHeld {
    app.read_with(cx, |app, _| {
        app.worker.wait_idle();
        app.worker.hold()
    })
}
