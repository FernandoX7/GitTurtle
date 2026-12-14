use super::*;
use ::core::prelude::v1::test;

/// The places a comparison restored with a tab is saved with, here its
/// zoom and a PDF page, belong to that tab. Left while the comparison's
/// read runs, the tab keeps them in its bookmark, as a session saved
/// then does, and in its warm state, and as it returns it reads the
/// comparison again, whose reply restores them. The window keeps none:
/// the tab shown in its place, in Compare at a zoom of its own, keeps
/// that zoom as the window returns from Settings or Projects, and so
/// does the tab shown when the restoring one is closed. The window kept
/// them, so the next tab took up the left one's zoom on a return from
/// Settings, and the left tab's bookmark saved the window's zoom and no
/// PDF page, which it came back without.
#[gpui::test]
async fn a_tab_left_mid_restore_keeps_its_comparisons_places(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    let second = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(second.path().join("second"));
    std::fs::write(repo.path().join("notes.txt"), "second notes\n").unwrap();
    crate::tags::tests::git(repo.path(), &["add", "notes.txt"]);
    crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", "second notes"]);
    let places = |saved: &Bookmark| {
        serde_json::to_value((saved.zoom, &saved.pdf, &saved.model, &saved.markdown)).unwrap()
    };
    let show_page =
        |page: AppPage, app: &mut GitTurtle, window: &mut Window, cx: &mut Context<GitTurtle>| {
            match page {
                AppPage::Settings => app.show_settings(window, cx),
                _ => app.show_projects(window, cx),
            }
            assert!(app.page == page);
        };
    // The first tab shows its file in Compare, at a zoom of its own.
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let zoom = 1.5;
    app.update(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
        app.zoom = zoom;
    });
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let saved = app.read_with(cx, |app, _| {
        assert_eq!(app.repository_tabs.active, Some(1));
        let commit = &app.commits[app.selected_commit.expect("a selected commit")];
        let file = app.files.first().expect("the second tab's file");
        Bookmark {
            selected_oid: Some(commit.oid.clone()),
            selection: Some(SavedCommit::new(commit)),
            comparison: Some(SavedFile::new(file)),
            origins: [commit.parents.first().cloned(), Some(commit.oid.clone())],
            selected_file: Some(SavedPath::new(file.path())),
            pdf: [
                None,
                Some(
                    serde_json::from_value(
                        serde_json::json!({"page": 3, "zoom": 1.25, "linked": false}),
                    )
                    .unwrap(),
                ),
            ],
            zoom: 2.5,
            compare: true,
            ..Default::default()
        }
    });
    // The second tab restores its comparison, whose read the reader
    // holds, idle first so nothing it ran before counts as running.
    let restore = |app: &mut GitTurtle, window: &mut Window, cx: &mut Context<GitTurtle>| {
        app.clear_preview();
        app.repository_tabs.restoring = Some(saved.clone());
        app.restore_tab_selection(window, cx);
        assert_eq!(app.loading, Some(RESTORED_PREVIEW_LABEL));
    };
    let held = app.read_with(cx, |app, _| {
        app.worker.wait_idle();
        app.worker.hold()
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            restore(app, window, cx);
            assert_eq!(
                places(&app.tab_bookmark(cx)),
                places(&saved),
                "a session saved mid-restore keeps the comparison's places"
            );
            app.switch_repository_tab(0, window, cx);
            assert!(
                app.repository_tabs.document_restore.is_none(),
                "the left tab's places leave the window with it"
            );
            assert_eq!(app.zoom, zoom, "the first tab shows at its own zoom");
            let left = &app.repository_tabs.tabs[1];
            assert_eq!(
                places(&left.saved),
                places(&saved),
                "its bookmark keeps them"
            );
            assert!(
                left.warm
                    .as_ref()
                    .is_some_and(|warm| warm.document_restore.is_some()),
                "its warm state keeps them"
            );
        })
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    for page in [AppPage::Settings, AppPage::Projects] {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                show_page(page, app, window, cx);
                app.return_from_page(window, cx);
            })
        });
        settle_tab_test(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert!(app.page == AppPage::Repository && app.repository_tabs.active == Some(0));
            assert_eq!(
                app.zoom, zoom,
                "the first tab keeps its zoom on the return from {page:?}"
            );
        });
    }
    // Shown again, the left tab reads its comparison again and restores
    // the places it was saved with.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.switch_repository_tab(1, window, cx);
            assert_eq!(
                app.loading,
                Some(RESTORED_PREVIEW_LABEL),
                "the comparison is read again"
            );
        })
    });
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
        assert_eq!(app.zoom, 2.5, "the tab comes back at its saved zoom");
        assert!(app.repository_tabs.document_restore.is_none());
    });
    // Closed while its read runs, the tab takes its places with it.
    let held = app.read_with(cx, |app, _| {
        app.worker.wait_idle();
        app.worker.hold()
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            restore(app, window, cx);
            app.close_repository_tab(1, window, cx);
            assert_eq!(app.repository_tabs.active, Some(0));
            assert!(app.repository_tabs.document_restore.is_none());
            assert_eq!(app.zoom, zoom);
        })
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            show_page(AppPage::Settings, app, window, cx);
            app.return_from_page(window, cx);
            assert_eq!(app.zoom, zoom, "the first tab keeps its zoom");
        })
    });
}

/// Where a cold tab's restore stands as it is left: its snapshot read,
/// the changed files of its saved selection, or its saved comparison.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ColdStage {
    History,
    Changes,
    Comparison,
}

/// The bookmark a cold tab is restored from belongs to that tab. Left
/// at any stage of its restore for a warm tab, or closed, it leaves the
/// window none: the tab shown reveals its selection as History's
/// viewport changes and keeps its own zoom, widths, text mode and
/// selection through its Refresh and a commit selection, reading
/// nothing of the left tab's. The left tab, left before its comparison
/// is read, stays cold with its bookmark, so it comes back with its
/// selection, comparison, zoom and widths. Left in the window, the
/// bookmark stopped the next tab's reveal, its Refresh took up the left
/// tab's zoom, widths and comparison, read in the wrong repository, and
/// the left tab came back warm without its selection; left before its
/// snapshot landed, that snapshot closed the tab shown.
#[gpui::test]
async fn a_cold_tab_left_mid_restore_takes_its_bookmark_with_it(cx: &mut TestAppContext) {
    let (_first, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(60, 1))
            .await;
    let second = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(second.path().join("second"));
    std::fs::write(repo.path().join("second.txt"), "second notes\n").unwrap();
    crate::tags::tests::git(repo.path(), &["add", "second.txt"]);
    crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", "second notes"]);
    let first_path = app.read_with(cx, |app, _| app.path.clone().unwrap());
    let json = |saved: &Bookmark| serde_json::to_value(saved).unwrap();
    // The second tab shows its file in Compare, at its own zoom, text
    // mode and widths, and is left for the first.
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let second_oid = app.update(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
        app.zoom = 2.5;
        app.text_mode = TextMode::Split;
        app.settings.navigation_width = 310.;
        app.settings.inspector_width = 430.;
        app.commits[0].oid.clone()
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    // The first tab selects its oldest commit, below History's viewport
    // once scrolled to the top, at a zoom and widths of its own.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.zoom = 1.5;
            app.settings.navigation_width = 250.;
            app.settings.inspector_width = 380.;
            app.select_commit(59, window, cx);
        })
    });
    settle_tab_test(&app, cx).await;
    let (compared, first_oid) = app.read_with(cx, |app, _| {
        let mut saved = app.repository_tabs.tabs[1].saved.clone();
        saved.pdf[1] = Some(
            serde_json::from_value(serde_json::json!({"page": 3, "zoom": 1.25, "linked": false}))
                .unwrap(),
        );
        (saved, app.commits[59].oid.clone())
    });
    assert!(compared.comparison.is_some() && compared.zoom == 2.5);
    let mut selected = compared.clone();
    selected.comparison = None;
    selected.compare = false;
    let first_tab = |app: &GitTurtle, tabs: usize, when: &str| {
        assert_eq!(
            app.repository_tabs.tabs.len(),
            tabs,
            "{when}: no tab closes"
        );
        assert_eq!(app.repository_tabs.active, Some(0), "{when}");
        assert_eq!(app.path.as_ref(), Some(&first_path), "{when}");
        assert!(
            app.repository_tabs.restoring.is_none(),
            "{when}: no bookmark waits"
        );
        assert!(app.repository_tabs.document_restore.is_none(), "{when}");
        assert!(app.mode == WorkspaceMode::History, "{when}: History stays");
        assert_eq!(app.zoom, 1.5, "{when}: its own zoom");
        assert!(app.text_mode == TextMode::Unified, "{when}: its text mode");
        assert_eq!(
            (app.settings.navigation_width, app.settings.inspector_width),
            (250., 380.),
            "{when}: its own widths"
        );
        assert!(
            app.files
                .iter()
                .all(|file| file.path() != Path::new("second.txt")),
            "{when}: nothing of the left tab's is read"
        );
    };
    let selected_oid = |app: &GitTurtle| {
        app.selected_commit
            .and_then(|index| app.commits.get(index))
            .map(|commit| commit.oid.clone())
    };
    let shows_selection = |app: &GitTurtle| {
        let scroll = app.history_scroll.0.borrow();
        let offset = -scroll.base_handle.offset().y;
        let measured = scroll.last_item_size.as_ref().expect("History's geometry");
        let row = measured.contents.height / app.visible.len() as f32;
        let index = app.visible.iter().position(|&i| i == 59).unwrap() as f32;
        row * index >= offset && row * (index + 1.) <= offset + measured.item.height
    };
    let mut height = 680.;
    for (stage, saved, close) in [
        (ColdStage::History, &compared, false),
        (ColdStage::Changes, &selected, false),
        (ColdStage::Comparison, &compared, false),
        (ColdStage::Changes, &selected, true),
    ] {
        // The second tab is cold, as a launch leaves every tab but the
        // one shown, and is restored with its read held at `stage`.
        app.update(cx, |app, _| {
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = saved.clone();
        });
        let mut held = app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.switch_repository_tab(1, window, cx);
                assert!(app.repository_tabs.restoring.is_some());
                assert_eq!(app.loading, Some("Reading local history…"));
            })
        });
        if stage != ColdStage::History {
            drop(held);
            held = app.read_with(cx, |app, _| {
                app.worker.wait_idle();
                app.worker.hold()
            });
            cx.executor().run_until_parked();
            app.read_with(cx, |app, _| {
                let label = match stage {
                    ColdStage::Changes => "Reading changed files…",
                    _ => RESTORED_PREVIEW_LABEL,
                };
                assert_eq!(app.loading, Some(label), "{stage:?}");
                assert_eq!(
                    app.repository_tabs.restoring.is_some(),
                    stage == ColdStage::Changes
                );
            });
        }
        let when = format!("{stage:?}{}", if close { ", closed" } else { "" });
        let tabs = if close { 1 } else { 2 };
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if close {
                    app.close_repository_tab(1, window, cx);
                    first_tab(app, tabs, &when);
                    return;
                }
                app.switch_repository_tab(0, window, cx);
                first_tab(app, tabs, &when);
                let left = &app.repository_tabs.tabs[1];
                if stage == ColdStage::Comparison {
                    assert!(
                        left.warm
                            .as_ref()
                            .is_some_and(|warm| warm.document_restore.is_some()),
                        "{when}: its comparison is read again on return"
                    );
                } else {
                    assert!(left.warm.is_none(), "{when}: the left tab stays cold");
                    assert_eq!(json(&left.saved), json(saved), "{when}: its bookmark");
                }
            })
        });
        drop(held);
        settle_tab_test(&app, cx).await;
        app.read_with(cx, |app, _| {
            first_tab(app, tabs, &format!("{when}, its read ended"));
            assert_eq!(selected_oid(app), Some(first_oid.clone()), "{when}");
        });
        // Scrolled away from its selection, History reveals it as its
        // viewport changes.
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            app.history_scroll
                .0
                .borrow()
                .base_handle
                .set_offset(point(px(0.), px(0.)))
        });
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| assert!(!shows_selection(app), "{when}"));
        height = if height == 680. { 600. } else { 680. };
        cx.simulate_resize(size(px(1000.), px(height)));
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(shows_selection(app), "{when}: the selection is revealed")
        });
        // Refreshed, and with a commit selected, the first tab keeps
        // its own.
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh(&Refresh, window, cx)));
        settle_tab_test(&app, cx).await;
        app.read_with(cx, |app, _| {
            first_tab(app, tabs, &format!("{when}, refreshed"));
            assert_eq!(selected_oid(app), Some(first_oid.clone()), "{when}");
            assert!(app.content.is_none(), "{when}: no comparison is read");
        });
        for index in [58, 59] {
            cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(index, window, cx)));
            settle_tab_test(&app, cx).await;
        }
        app.read_with(cx, |app, _| {
            first_tab(app, tabs, &format!("{when}, a commit selected"));
            assert_eq!(selected_oid(app), Some(first_oid.clone()), "{when}");
            assert!(!app.files.is_empty(), "{when}: its own files");
        });
        if close {
            // The last tab closed mid-restore leaves no bookmark either.
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.repository_tabs.restoring = Some(app.tab_bookmark(cx));
                    app.close_repository_tab(0, window, cx);
                    assert!(app.repository_tabs.tabs.is_empty());
                    assert!(app.repository_tabs.restoring.is_none(), "{when}");
                })
            });
            break;
        }
        // Shown again, the second tab comes back as it was saved. Left
        // warm while its comparison was read, it reads it once, under
        // its own label (`resume_tab_documents`), before a returning
        // tab's preview would be read again (`resume_tab_preview`).
        let previews = app.read_with(cx, |app, _| app.worker.previews());
        let comparison = stage == ColdStage::Comparison;
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.switch_repository_tab(1, window, cx);
                if comparison {
                    assert_eq!(app.loading, Some(RESTORED_PREVIEW_LABEL), "{when}");
                    assert_eq!(app.worker.previews(), previews + 1, "{when}: one read");
                }
            })
        });
        settle_tab_test(&app, cx).await;
        app.read_with(cx, |app, _| {
            if comparison {
                assert_eq!(app.worker.previews(), previews + 1, "{when}: read once");
            }
            assert_eq!(app.repository_tabs.active, Some(1), "{when}");
            assert_eq!(selected_oid(app), Some(second_oid.clone()), "{when}");
            let file = app.selected_file.and_then(|index| app.files.get(index));
            assert_eq!(
                file.map(FileChange::path),
                Some(Path::new("second.txt")),
                "{when}: its file"
            );
            assert_eq!(
                app.mode == WorkspaceMode::Compare,
                saved.compare,
                "{when}: its comparison"
            );
            if saved.compare {
                assert!(app.content.is_some(), "{when}: its comparison shows");
                assert_eq!(app.zoom, 2.5, "{when}: at its zoom");
                assert!(app.text_mode == TextMode::Split, "{when}");
            }
            assert_eq!(
                (app.settings.navigation_width, app.settings.inspector_width),
                (310., 430.),
                "{when}: its widths"
            );
            assert!(app.repository_tabs.restoring.is_none(), "{when}: restored");
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle_tab_test(&app, cx).await;
    }
}

/// A warm tab left while its comparison's preview is read reads it
/// again as it is shown again: one read, of the same file, whose reply
/// shows. Back still cancels such a read and stays in History when the
/// reply would have landed. The switch cancelled the read, and the tab
/// came back in Compare with its file selected, no content and nothing
/// reading it.
#[gpui::test]
async fn a_tab_left_while_its_preview_is_read_reads_it_again(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    let second = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(second.path().join("second"));
    std::fs::write(repo.path().join("second.txt"), "second notes\n").unwrap();
    crate::tags::tests::git(repo.path(), &["add", "second.txt"]);
    crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", "second notes"]);
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let shown = |app: &GitTurtle| {
        app.selected_file
            .and_then(|index| app.files.get(index))
            .cloned()
    };
    let hold = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        })
    };
    // The first tab's preview is read, held, as the tab is left.
    let held = hold(cx);
    let file = cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_file(0, window, cx);
            assert_eq!(app.loading, Some(PREVIEW_LABEL));
            let file = shown(app).expect("a selected file");
            app.switch_repository_tab(1, window, cx);
            file
        })
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    for back in [false, true] {
        let held = hold(cx);
        let previews = app.read_with(cx, |app, _| app.worker.previews());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.switch_repository_tab(0, window, cx);
                assert!(app.mode == WorkspaceMode::Compare);
                assert_eq!(shown(app).as_ref(), Some(&file), "its file stays selected");
                assert_eq!(
                    app.loading,
                    Some(PREVIEW_LABEL),
                    "its preview is read again"
                );
                assert_eq!(app.worker.previews(), previews + 1, "once");
                if back {
                    app.automatic.hold_quiet_reads(true);
                    app.back_to_history(window, cx);
                    assert_eq!(app.loading, None, "Back cancels the read");
                }
            })
        });
        drop(held);
        settle_tab_test(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.worker.previews(),
                previews + 1,
                "nothing reads it twice"
            );
            if back {
                assert!(
                    app.mode == WorkspaceMode::History,
                    "the reply opens nothing"
                );
                assert!(app.content.is_none());
            } else {
                assert!(app.mode == WorkspaceMode::Compare);
                assert_eq!(shown(app).as_ref(), Some(&file));
                assert!(app.content.is_some(), "its reply shows");
            }
        });
        if !back {
            // Left again while it is read, for Back on the return.
            let held = hold(cx);
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.clear_preview();
                    app.load_file(0, window, cx);
                    assert_eq!(app.loading, Some(PREVIEW_LABEL));
                    app.switch_repository_tab(1, window, cx);
                })
            });
            drop(held);
            settle_tab_test(&app, cx).await;
        }
    }
}

/// A warm tab left while its Quick Open working-tree source is read
/// reads it again as it returns, as it was opened, by one tracked read
/// and no comparison read: the file's working content shows. Read again
/// as a comparison, the source asked for neither side's object, since
/// its working side has none, and showed an empty file.
#[gpui::test]
async fn a_tab_left_while_its_source_is_read_reads_it_again(cx: &mut TestAppContext) {
    use gitturtle_core::{HistoryCancellation, PathScope};
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    // The fixture's history is imported: its file is checked out and
    // changed, for a working-tree source of its own.
    let first_path = app.read_with(cx, |app, _| app.path.clone().unwrap());
    crate::tags::tests::git(&first_path, &["reset", "--quiet", "--hard"]);
    std::fs::write(first_path.join("notes.txt"), "working notes\n").unwrap();
    let second = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(second.path().join("second"));
    std::fs::write(repo.path().join("second.txt"), "second notes\n").unwrap();
    crate::tags::tests::git(repo.path(), &["add", "second.txt"]);
    crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", "second notes"]);
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let hold = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        })
    };
    let reads = |app: &GitTurtle| (app.worker.previews(), app.worker.tracked_previews());
    // The source is read, held, as the tab is left.
    let held = hold(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let repo = app.repository.clone().expect("a repository");
            let paths = repo
                .search_tracked_paths(
                    &PathScope::Worktree,
                    "notes",
                    &HistoryCancellation::default(),
                )
                .expect("tracked paths");
            let entry = paths.entries.first().expect("the file").clone();
            app.show_tracked_file(paths.scope, entry, window, cx);
            assert_eq!(app.loading, Some("Reading tracked file…"));
            app.switch_repository_tab(1, window, cx);
        })
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    let held = hold(cx);
    let (previews, tracked) = app.read_with(cx, |app, _| reads(app));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.switch_repository_tab(0, window, cx);
            assert!(app.is_quick_source(), "the source stays shown");
            assert_eq!(
                app.loading,
                Some("Reading tracked file…"),
                "it is read again"
            );
            assert_eq!(reads(app), (previews, tracked + 1), "by its tracked read");
        })
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(reads(app), (previews, tracked + 1), "once");
        assert!(app.mode == WorkspaceMode::Compare && app.is_quick_source());
        assert!(
            matches!(
                app.content.as_deref(),
                Some(Content::Text { new, .. }) if new == "working notes\n"
            ),
            "its working content shows"
        );
    });
}

/// A cold tab's restore ends as a read the person asks for in the tab
/// takes the place of its own, here Quick Open while its saved
/// selection's changed files are read, or as its own read fails: left,
/// the tab stays warm with what it shows, its Quick Open source and its
/// selection, and comes back with them. Left cold all the same, as while
/// its restore still waits for its own read, it dropped its source and
/// came back restored from its bookmark, the restore having waited for a
/// reply that never came.
#[gpui::test]
async fn a_tab_whose_restore_is_replaced_or_fails_is_left_warm(cx: &mut TestAppContext) {
    use gitturtle_core::{HistoryCancellation, PathScope};
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    let second = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(second.path().join("second"));
    std::fs::write(repo.path().join("second.txt"), "second notes\n").unwrap();
    crate::tags::tests::git(repo.path(), &["add", "second.txt"]);
    crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", "second notes"]);
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let oid = app.read_with(cx, |app, _| app.commits[0].oid.clone());
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    let saved = app.read_with(cx, |app, _| app.repository_tabs.tabs[1].saved.clone());
    assert_eq!(saved.selected_oid.as_deref(), Some(oid.as_str()));
    let hold = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        })
    };
    let selected_oid = |app: &GitTurtle| {
        app.selected_commit
            .and_then(|index| app.commits.get(index))
            .map(|commit| commit.oid.clone())
    };
    let shows_source = |app: &GitTurtle| {
        app.is_quick_source()
            && matches!(
                app.content.as_deref(),
                Some(Content::Text { new, .. }) if new == "second notes\n"
            )
    };
    for failed in [false, true] {
        let when = if failed { "failed" } else { "Quick Open" };
        // The second tab is cold, as a launch leaves it, and restored,
        // its saved selection's changed files read, held.
        app.update(cx, |app, _| {
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = saved.clone();
        });
        let held = hold(cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        drop(held);
        let held = hold(cx);
        cx.executor().run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.loading, Some("Reading changed files…"), "{when}");
            assert!(app.repository_tabs.restoring.is_some(), "{when}");
        });
        if failed {
            // Its commit's tree is gone, so the read fails.
            let output = std::process::Command::new("git")
                .args(["rev-parse", "HEAD^{tree}"])
                .current_dir(repo.path())
                .env(
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
                )
                .output()
                .unwrap();
            let tree = String::from_utf8(output.stdout).unwrap();
            let tree = tree.trim();
            std::fs::remove_file(
                repo.path()
                    .join(".git/objects")
                    .join(&tree[..2])
                    .join(&tree[2..]),
            )
            .unwrap();
            drop(held);
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
            app.read_with(cx, |app, _| assert!(app.error.is_some(), "{when}"));
        } else {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    let repo = app.repository.clone().expect("a repository");
                    let paths = repo
                        .search_tracked_paths(
                            &PathScope::Worktree,
                            "second",
                            &HistoryCancellation::default(),
                        )
                        .expect("tracked paths");
                    let entry = paths.entries.first().expect("the file").clone();
                    app.show_tracked_file(paths.scope, entry, window, cx);
                })
            });
            drop(held);
            settle_tab_test(&app, cx).await;
            app.read_with(cx, |app, _| assert!(shows_source(app), "{when}"));
        }
        app.read_with(cx, |app, _| {
            assert!(
                app.repository_tabs.restoring.is_none(),
                "{when}: its restore ends"
            );
        });
        // Left, it stays warm, and comes back as it was left.
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.switch_repository_tab(0, window, cx);
                assert!(
                    app.repository_tabs.tabs[1].warm.is_some(),
                    "{when}: left warm"
                );
            })
        });
        settle_tab_test(&app, cx).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        settle_tab_test(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}");
            if failed {
                assert!(app.mode == WorkspaceMode::History, "{when}");
                assert_eq!(
                    selected_oid(app),
                    Some(oid.clone()),
                    "{when}: its selection"
                );
            } else {
                assert!(shows_source(app), "{when}: its source");
            }
        });
        if !failed {
            // Its selection waits under the source.
            cx.update(|window, cx| app.update(cx, |app, cx| app.back_to_history(window, cx)));
            settle_tab_test(&app, cx).await;
            app.read_with(cx, |app, _| {
                assert!(app.mode == WorkspaceMode::History, "{when}");
                assert_eq!(
                    selected_oid(app),
                    Some(oid.clone()),
                    "{when}: its selection"
                );
            });
        }
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle_tab_test(&app, cx).await;
    }
}

/// A cold tab restored onto a merge's second parent reads the first
/// parent's changes and then, in their place, the saved parent's: that
/// read is the restore's own, so the restore goes on and lands its saved
/// parent and file. Taken for a read the person asked for, it ended the
/// restore.
#[gpui::test]
async fn a_restore_onto_a_merge_parent_keeps_its_bookmark(cx: &mut TestAppContext) {
    let script = "commit refs/heads/main\nmark :1\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 4\nbase\nM 100644 inline base.txt\ndata 5\nbase\n\ncommit refs/heads/side\nmark :2\ncommitter Fixture <fixture@example.invalid> 1700000001 +0000\ndata 4\nside\nfrom :1\nM 100644 inline side.txt\ndata 5\nside\n\ncommit refs/heads/main\nmark :3\ncommitter Fixture <fixture@example.invalid> 1700000002 +0000\ndata 5\nmerge\nfrom :1\nmerge :2\nM 100644 inline main.txt\ndata 5\nmain\n\ndone\n";
    let (_first, app, cx) = crate::views::tests::history_window_from(cx, script).await;
    let second = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(second.path().join("second"));
    std::fs::write(repo.path().join("second.txt"), "second notes\n").unwrap();
    crate::tags::tests::git(repo.path(), &["add", "second.txt"]);
    crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", "second notes"]);
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    // The merge is selected against its second parent, its second file
    // selected.
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
    settle_tab_test(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.change_parent(1, window, cx)));
    settle_tab_test(&app, cx).await;
    app.update(cx, |app, _| app.selected_file = Some(1));
    let shown = |app: &GitTurtle| {
        (
            app.parent,
            app.files
                .iter()
                .map(|file| file.path().to_owned())
                .collect::<Vec<_>>(),
            app.selected_file,
        )
    };
    let left = app.read_with(cx, |app, _| {
        assert_eq!(app.commits[0].parents.len(), 2, "a merge");
        shown(app)
    });
    assert_eq!(
        left,
        (
            1,
            vec![PathBuf::from("main.txt"), PathBuf::from("side.txt")],
            Some(1)
        )
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    settle_tab_test(&app, cx).await;
    // Cold, it is restored, its reads held one at a time.
    app.update(cx, |app, _| app.repository_tabs.tabs[0].warm = None);
    let hold = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        })
    };
    let held = hold(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    drop(held);
    let held = hold(cx);
    cx.executor().run_until_parked();
    app.read_with(cx, |app, _| {
        assert_eq!(app.loading, Some("Reading comparison…"));
        assert!(
            app.repository_tabs.restoring.is_some(),
            "its own read goes on"
        );
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.restoring.is_none(), "restored");
        assert_eq!(shown(app), left, "its saved parent's changes and file");
    });
}

/// A second tab whose last commit changes `notes.txt` and `report.pdf`
/// from the commit before, opened beside the first and shown.
async fn open_compared_tab(
    app: &Entity<GitTurtle>,
    root: &Path,
    cx: &mut VisualTestContext,
) -> GitRepository {
    let repo = crate::views::tests::fixture_repository(root.join("second"));
    for version in ["first", "second"] {
        std::fs::write(repo.path().join("notes.txt"), format!("{version} notes\n")).unwrap();
        std::fs::write(
            repo.path().join("report.pdf"),
            format!("%PDF-1.4\n% {version}\n1 0 obj\n<<>>\nendobj\ntrailer\n<<>>\n%%EOF\n"),
        )
        .unwrap();
        crate::tags::tests::git(repo.path(), &["add", "notes.txt", "report.pdf"]);
        crate::tags::tests::git(repo.path(), &["commit", "--quiet", "-m", version]);
    }
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(app, cx).await;
    repo
}

/// Saves the shown second tab on `name` in its commit `commit`, in
/// Compare or selected in History, shows the first tab and leaves the
/// second cold with that bookmark, as a launch leaves it.
async fn leave_tab_cold_on(
    app: &Entity<GitTurtle>,
    commit: usize,
    name: &str,
    compare: bool,
    cx: &mut VisualTestContext,
) {
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.back_to_history(window, cx);
            app.select_commit(commit, window, cx);
        })
    });
    settle_tab_test(app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            let index = app
                .files
                .iter()
                .position(|file| file.path() == Path::new(name))
                .expect("the commit changes it");
            if compare {
                app.select_file(index, window, cx);
            } else {
                app.selected_file = Some(index);
            }
        })
    });
    settle_tab_test(app, cx).await;
    let saved = app.read_with(cx, |app, cx| app.tab_bookmark(cx));
    assert_eq!(
        saved.comparison.is_some(),
        compare,
        "{name}: its comparison"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(app, cx).await;
    draw_tab_frames(cx);
    app.update(cx, |app, _| {
        let tab = &mut app.repository_tabs.tabs[1];
        tab.warm = None;
        tab.saved = saved;
    });
}

/// A cold tab whose restore lands in Compare, on a PDF or on a text
/// diff, focuses its changed-file list as choosing the file does, and
/// one that lands in History focuses History's commit list as History's
/// entry does. Every frame of the restore draws the control holding
/// focus, and a key then acts: Escape goes back to History, Up selects
/// the commit above. Showing the tab put focus on History's list, which
/// the restored comparison does not draw, so keys reached none of the
/// window's shortcuts until a click on a file row.
#[gpui::test]
async fn a_cold_restore_focuses_what_its_page_draws(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, files) = app.read_with(cx, |app, _| (app.focus.clone(), app.file_focus.clone()));
    for (commit, name, compare) in [
        (0, "report.pdf", true),
        (0, "notes.txt", true),
        (1, "notes.txt", false),
    ] {
        let when = format!("{name} in {}", if compare { "Compare" } else { "History" });
        leave_tab_cold_on(&app, commit, name, compare, cx).await;
        // Shown, it reads its snapshot with History's list focused.
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.loading, Some("Reading local history…"), "{when}");
        });
        assert_eq!(
            drawn_focus(&app, cx),
            Some(list.clone()),
            "{when}: its snapshot"
        );
        // Its next stage: the comparison, or the saved commit's changes.
        drop(held);
        let held = hold_reads(&app, cx);
        cx.executor().run_until_parked();
        draw_tab_frames(cx);
        let stage = if compare {
            RESTORED_PREVIEW_LABEL
        } else {
            "Reading changed files…"
        };
        let shown = if compare { &files } else { &list };
        app.read_with(cx, |app, _| assert_eq!(app.loading, Some(stage), "{when}"));
        assert_eq!(
            drawn_focus(&app, cx),
            Some(shown.clone()),
            "{when}: {stage}"
        );
        drop(held);
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}: restored");
            assert_eq!(app.mode == WorkspaceMode::Compare, compare, "{when}");
            let file = app.selected_file.and_then(|index| app.files.get(index));
            assert_eq!(file.map(FileChange::path), Some(Path::new(name)), "{when}");
            assert!(!compare || app.content.is_some(), "{when}: its comparison");
        });
        assert_eq!(
            drawn_focus(&app, cx),
            Some(shown.clone()),
            "{when}: restored"
        );
        if compare {
            cx.simulate_keystrokes("escape");
            draw_tab_frames(cx);
            app.read_with(cx, |app, _| {
                assert!(
                    app.mode == WorkspaceMode::History,
                    "{when}: Escape goes back"
                );
            });
            assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}: back");
        } else {
            cx.simulate_keystrokes("up");
            settle_tab_test(&app, cx).await;
            app.read_with(cx, |app, _| {
                assert_eq!(app.selected_commit, Some(0), "{when}: Up selects");
            });
        }
    }
}

/// Focus the person moves while a cold tab is restored is theirs as the
/// restore lands in Compare: a control Compare draws too, the window's
/// first control, in the tab strip every repository page draws, reached
/// by the keyboard while the snapshot is read, keeps it; one Compare
/// takes away, the navigation's filter, gives way to the changed-file
/// list as the frame that draws Compare ends. Settings opened over the
/// restore keeps its focus; Back returns to the changed-file list, not
/// to History's list where showing the tab had put focus, nor to the
/// navigation's filter, which Settings opened from it returned to.
/// History's search shortcut pressed meanwhile opens History's search
/// as the restore lands instead
/// (`a_search_asked_for_while_a_tab_loads_opens_as_it_lands`).
#[gpui::test]
async fn a_cold_restore_keeps_focus_the_person_moved(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, files, navigation) = app.read_with(cx, |app, cx| {
        (
            app.focus.clone(),
            app.file_focus.clone(),
            app.nav_search.read(cx).focus_handle(cx),
        )
    });
    for moved in [
        "tab strip",
        "navigation",
        "settings",
        "navigation, then settings",
    ] {
        leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        // The person moves focus while the snapshot is read.
        match moved {
            // Next Control from nothing focused: the window's first.
            "tab strip" => cx.update(|window, cx| {
                window.blur(cx);
                window.focus_next(cx);
            }),
            "navigation" => cx.update(|window, cx| window.focus(&navigation, cx)),
            "settings" => {
                cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)))
            }
            // Settings opened from the navigation's filter returns to
            // that filter, which Compare takes away.
            _ => {
                cx.update(|window, cx| window.focus(&navigation, cx));
                draw_tab_frames(cx);
                assert_eq!(drawn_focus(&app, cx), Some(navigation.clone()));
                cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
                app.read_with(cx, |app, _| {
                    assert_eq!(app.page_return_focus, Some(navigation.clone()), "{moved}");
                });
            }
        }
        draw_tab_frames(cx);
        let before = cx.update(|window, cx| window.focused(cx));
        match moved {
            "tab strip" => {
                let kept = before.clone().expect("the window's first control");
                assert!(kept != list && kept != files, "{moved}: neither list");
                assert_eq!(drawn_focus(&app, cx), Some(kept), "{moved}: drawn");
            }
            // Drawn where History shows it, so only the frame that
            // draws Compare takes it away.
            "navigation" => assert_eq!(drawn_focus(&app, cx), Some(navigation.clone())),
            _ => assert!(before.is_some() && before != Some(files.clone()), "{moved}"),
        }
        drop(held);
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{moved}: restored");
            assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
        });
        let after = cx.update(|window, cx| window.focused(cx));
        match moved {
            "tab strip" => {
                assert_eq!(after, before, "the person's control keeps focus");
                assert_eq!(drawn_focus(&app, cx), before, "drawn in Compare");
            }
            "navigation" => {
                assert_eq!(
                    drawn_focus(&app, cx),
                    Some(files.clone()),
                    "{moved}: not stranded"
                );
            }
            _ => {
                assert_eq!(after, before, "{moved}: the page keeps its focus");
                cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
                draw_tab_frames(cx);
                assert_eq!(
                    drawn_focus(&app, cx),
                    Some(files.clone()),
                    "{moved}: back from the page"
                );
            }
        }
    }
}

/// History's search, asked for by its shortcut while a tab's snapshot
/// is read, opens in that tab once it can show it, never Projects: as a
/// cold tab's restore lands in Compare, which the search leaves for
/// History, as one that stays in History lands its snapshot, and as a
/// new tab's snapshot lands. Focus the person moves meanwhile keeps its
/// place, and the search does not open. With no repository read yet,
/// History, which the shortcut showed, was Projects, whose own control
/// took focus, so the key acted on another page.
#[gpui::test]
async fn a_search_asked_for_while_a_tab_loads_opens_as_it_lands(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, files, search, navigation) = app.read_with(cx, |app, cx| {
        (
            app.focus.clone(),
            app.file_focus.clone(),
            app.search.read(cx).focus_handle(cx),
            app.nav_search.read(cx).focus_handle(cx),
        )
    });
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    let focused = |cx: &mut VisualTestContext| cx.update(|window, cx| window.focused(cx));
    for (commit, compare, moved) in [(0, true, false), (1, false, false), (0, true, true)] {
        let when = format!(
            "{} restore{}",
            if compare { "Compare" } else { "History" },
            if moved { ", focus moved" } else { "" }
        );
        leave_tab_cold_on(&app, commit, "notes.txt", compare, cx).await;
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}");
        cx.simulate_keystrokes(find);
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.page == AppPage::Repository, "{when}: the tab stays");
            assert!(app.repository.is_none(), "{when}: still read");
        });
        assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}: kept");
        if moved {
            cx.update(|window, cx| window.focus(&navigation, cx));
            draw_tab_frames(cx);
        }
        drop(held);
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        assert!(
            app.read_with(cx, |app, _| app.repository_tabs.restoring.is_none()),
            "{when}: restored"
        );
        if moved {
            assert!(app.read_with(cx, |app, _| app.mode == WorkspaceMode::Compare));
            assert_eq!(drawn_focus(&app, cx), Some(files.clone()), "{when}");
        } else {
            assert!(
                app.read_with(cx, |app, _| app.page == AppPage::Repository
                    && app.mode == WorkspaceMode::History),
                "{when}: History shows"
            );
            assert_eq!(drawn_focus(&app, cx), Some(search.clone()), "{when}");
        }
    }

    // A new tab, opened from the shown one.
    let third = crate::views::tests::fixture_repository(root.path().join("third"));
    std::fs::write(third.path().join("notes.txt"), "third\n").unwrap();
    crate::tags::tests::git(third.path(), &["add", "notes.txt"]);
    crate::tags::tests::git(third.path(), &["commit", "--quiet", "-m", "third"]);
    let held = hold_reads(&app, cx);
    let path = third.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    draw_tab_frames(cx);
    assert_eq!(
        app.read_with(cx, |app, _| app.loading),
        Some("Reading local history…"),
        "the new tab reads its snapshot"
    );
    let before = focused(cx);
    cx.simulate_keystrokes(find);
    draw_tab_frames(cx);
    assert!(app.read_with(cx, |app, _| app.page == AppPage::Repository));
    assert_eq!(focused(cx), before, "focus stays where the key found it");
    drop(held);
    settle_tab_test(&app, cx).await;
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.path.as_deref(), Some(third.path()), "the new tab");
        assert!(app.page == AppPage::Repository && app.mode == WorkspaceMode::History);
    });
    assert_eq!(drawn_focus(&app, cx), Some(search), "History's search");
}

/// History's search, asked for while a cold tab's snapshot is read,
/// opens where a restore bound for Compare ends in History instead: a
/// bookmark in Compare, as an older session saved it, whose file the
/// saved commit no longer changes or that chose none
/// (`restore_tab_file`), and one whose changed files' read fails, which
/// ends the restore (`request`). Held for a Compare that never came,
/// the search was lost, and focus stayed on History's list.
#[gpui::test]
async fn a_search_asked_for_while_a_compare_restore_ends_in_history_opens_there(
    cx: &mut TestAppContext,
) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, search) = app.read_with(cx, |app, cx| {
        (app.focus.clone(), app.search.read(cx).focus_handle(cx))
    });
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    // The failed read comes last: it takes the commit's tree away.
    for (when, file) in [
        ("its file gone", Some("gone.txt")),
        ("no file chosen", None),
        ("its read failed", Some("notes.txt")),
    ] {
        let failed = when == "its read failed";
        leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
        app.update(cx, |app, _| {
            let saved = &mut app.repository_tabs.tabs[1].saved;
            saved.comparison = None;
            saved.compare = true;
            saved.selected_file = file.map(|name| SavedPath::new(Path::new(name)));
        });
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        cx.simulate_keystrokes(find);
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository.is_none(), "{when}: still read");
            assert!(app.repository_tabs.restore_lands_in_compare(), "{when}");
        });
        assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}: kept");
        drop(held);
        if failed {
            // The snapshot lands, and the saved commit's changed files
            // are read without its tree.
            let held = hold_reads(&app, cx);
            cx.executor().run_until_parked();
            app.read_with(cx, |app, _| {
                assert_eq!(app.loading, Some("Reading changed files…"), "{when}");
                assert!(app.repository_tabs.restoring.is_some(), "{when}");
            });
            let output = std::process::Command::new("git")
                .args(["rev-parse", "HEAD^{tree}"])
                .current_dir(repo.path())
                .env(
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
                )
                .output()
                .unwrap();
            let tree = String::from_utf8(output.stdout).unwrap();
            let tree = tree.trim();
            std::fs::remove_file(
                repo.path()
                    .join(".git/objects")
                    .join(&tree[..2])
                    .join(&tree[2..]),
            )
            .unwrap();
            drop(held);
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
            app.read_with(cx, |app, _| assert!(app.error.is_some(), "{when}"));
        }
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
            assert!(
                app.page == AppPage::Repository && app.mode == WorkspaceMode::History,
                "{when}: History shows"
            );
        });
        assert_eq!(drawn_focus(&app, cx), Some(search.clone()), "{when}");
    }
}

/// History's search, asked for while a cold tab's snapshot is read,
/// opens where the restore's search for its saved query ends with no
/// page, failed or dropped: that ends the restore in History, short of
/// the Compare an older session's bookmark was bound for
/// (`continue_history_search`). Held for a Compare that never came, the
/// search was lost, and focus stayed on History's list.
#[gpui::test]
async fn a_search_asked_for_while_a_restores_search_fails_opens_in_history(
    cx: &mut TestAppContext,
) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, search) = app.read_with(cx, |app, cx| {
        (app.focus.clone(), app.search.read(cx).focus_handle(cx))
    });
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
    let bookmark = app.read_with(cx, |app, _| app.repository_tabs.tabs[1].saved.clone());
    for (round, when) in ["its search failed", "its search dropped"]
        .into_iter()
        .enumerate()
    {
        let failed = when == "its search failed";
        if round > 0 {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx))
            });
            settle_tab_test(&app, cx).await;
            draw_tab_frames(cx);
        }
        app.update(cx, |app, _| {
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = Bookmark {
                comparison: None,
                compare: true,
                query: "second".into(),
                // A commit the repository no longer has, the saved
                // search's scope, fails its search.
                pinned: failed.then(|| SavedHistoryScope::Commit("1".repeat(40))),
                offset: 0,
                ..bookmark.clone()
            };
        });
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        cx.simulate_keystrokes(find);
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository.is_none(), "{when}: still read");
            assert!(app.repository_tabs.restore_lands_in_compare(), "{when}");
        });
        assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}: kept");
        // The snapshot lands, and the saved query is searched once its
        // typing pause is over, its page read while the reader is held.
        drop(held);
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(app.repository.is_some(), "{when}: landed");
            assert!(app.repository_tabs.restoring.is_some(), "{when}");
            assert!(app.history_search_pending(), "{when}: searched");
        });
        let held = hold_reads(&app, cx);
        cx.executor()
            .advance_clock(crate::history_search::SEARCH_DEBOUNCE);
        cx.executor().run_until_parked();
        app.read_with(cx, |app, _| {
            assert_eq!(app.loading, Some("Searching repository history…"), "{when}");
            assert!(app.repository_tabs.restoring.is_some(), "{when}");
        });
        if !failed {
            // Dropped unanswered, as a newer read drops one waiting.
            app.read_with(cx, |app, _| app.worker.cancel());
        }
        drop(held);
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
        app.read_with(cx, |app, _| {
            assert!(!app.history_search_pending(), "{when}: answered");
            assert_eq!(
                app.history_search_empty().map(|(title, _)| title),
                Some(if failed {
                    "Search could not complete"
                } else {
                    "Search paused"
                }),
                "{when}"
            );
        });
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
            assert!(
                app.page == AppPage::Repository && app.mode == WorkspaceMode::History,
                "{when}: History shows"
            );
        });
        assert_eq!(drawn_focus(&app, cx), Some(search.clone()), "{when}");
    }
}

/// History's search, asked for while a cold tab's snapshot is read,
/// opens where a restore bound for Compare, as an older session's
/// bookmark with no captured comparison is, finds no saved commit to
/// select in its saved query's results or its saved page, and no saved
/// selection: the restore ends there in History
/// (`restore_tab_selection`). Held for a Compare that never came, the
/// search was lost, and focus stayed on History's list.
#[gpui::test]
async fn a_search_asked_for_while_a_restore_finds_no_commit_opens_in_history(
    cx: &mut TestAppContext,
) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, search) = app.read_with(cx, |app, cx| {
        (app.focus.clone(), app.search.read(cx).focus_handle(cx))
    });
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
    let bookmark = app.read_with(cx, |app, _| app.repository_tabs.tabs[1].saved.clone());
    let tip = bookmark.selected_oid.clone().expect("the tip is selected");
    for (round, when) in ["its query's results", "its saved page"]
        .into_iter()
        .enumerate()
    {
        let searched = round == 0;
        if round > 0 {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx))
            });
            settle_tab_test(&app, cx).await;
            draw_tab_frames(cx);
        }
        app.update(cx, |app, _| {
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = Bookmark {
                comparison: None,
                compare: true,
                selection: None,
                // The tip, which neither the search for the older
                // commit nor the page past the tip lists.
                selected_oid: Some(tip.clone()),
                query: if searched {
                    "first".into()
                } else {
                    String::new()
                },
                pinned: (!searched).then(|| SavedHistoryScope::Commit(tip.clone())),
                offset: usize::from(!searched),
                ..bookmark.clone()
            };
        });
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        cx.simulate_keystrokes(find);
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository.is_none(), "{when}: still read");
            assert!(app.repository_tabs.restore_lands_in_compare(), "{when}");
        });
        assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}: kept");
        drop(held);
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
        assert!(
            app.read_with(cx, |app, _| app.repository.is_some()),
            "{when}: landed"
        );
        if searched {
            // The saved query is searched once its typing pause is over.
            assert!(
                app.read_with(cx, |app, _| app.repository_tabs.restoring.is_some()),
                "{when}: restoring"
            );
            cx.executor()
                .advance_clock(crate::history_search::SEARCH_DEBOUNCE);
        }
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
            assert!(!app.commits.is_empty(), "{when}: its rows are listed");
            assert_eq!(app.selected_commit, None, "{when}: no saved commit");
            assert!(
                app.page == AppPage::Repository && app.mode == WorkspaceMode::History,
                "{when}: History shows"
            );
        });
        assert_eq!(drawn_focus(&app, cx), Some(search.clone()), "{when}");
    }
}

/// A read the person starts while a cold tab's restore bound for
/// Compare still reads, Down in History's list, ends the restore and
/// drops History's search asked for while the snapshot was read
/// (`end_replaced_restore`): the later action wins, and focus stays on
/// the list, on the commit Down chose. Held, the search waited for a
/// Compare the restore no longer reached, to open over the person's
/// choice at some later landing.
#[gpui::test]
async fn a_read_the_person_starts_during_a_restore_drops_the_held_search(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let list = app.read_with(cx, |app, _| app.focus.clone());
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
    app.update(cx, |app, _| {
        let saved = &mut app.repository_tabs.tabs[1].saved;
        saved.comparison = None;
        assert!(saved.compare, "a bookmark in Compare");
    });
    let held = hold_reads(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    draw_tab_frames(cx);
    cx.simulate_keystrokes(find);
    draw_tab_frames(cx);
    assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "kept");
    drop(held);
    // The snapshot lands, and the saved commit's changed files are read
    // while the reader is held.
    let held = hold_reads(&app, cx);
    cx.executor().run_until_parked();
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.loading, Some("Reading changed files…"));
        assert!(app.repository_tabs.restore_lands_in_compare(), "restoring");
        assert!(app.repository_tabs.pending_search.is_some(), "held");
        assert_eq!(app.selected_commit, Some(0), "the saved commit");
    });
    assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "on the list");
    cx.simulate_keystrokes("down");
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.restoring.is_none(), "Down ends it");
        assert!(app.repository_tabs.pending_search.is_none(), "and drops it");
    });
    drop(held);
    settle_tab_test(&app, cx).await;
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.selected_commit, Some(1), "the commit Down chose");
        assert!(app.page == AppPage::Repository && app.mode == WorkspaceMode::History);
    });
    assert_eq!(drawn_focus(&app, cx), Some(list), "focus stays on the list");
}

/// A cold tab's restore whose saved page lies past the end, as after a
/// fetch at a shallower depth cut its saved scope's history to the
/// snapshot's own rows, shows the newest page in its place
/// (`receive_history_page`), and with no saved commit for that page to
/// list ends in History there, where History's search asked for while
/// the snapshot was read opens. So does one whose last page, asked for
/// in that page's place, a write starting meanwhile refuses, one whose
/// page is refused while a write runs, one whose saved query, past
/// 4 KiB, the search refuses (`finish_tab_snapshot`),
/// and one whose saved query a write running as its typing pause ends
/// keeps from being searched (`continue_history_search`). Left set with
/// no read under way, the restore never ended, and the search it held
/// never opened.
#[gpui::test]
async fn a_restore_with_no_page_to_read_ends_and_opens_the_held_search(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, search) = app.read_with(cx, |app, cx| {
        (app.focus.clone(), app.search.read(cx).focus_handle(cx))
    });
    let find = if cfg!(target_os = "macos") {
        "cmd-f"
    } else {
        "ctrl-f"
    };
    leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
    let bookmark = app.read_with(cx, |app, _| app.repository_tabs.tabs[1].saved.clone());
    let tip = bookmark.selected_oid.clone().expect("the tip is selected");
    for (round, when) in [
        "its page past the end",
        "its page refused",
        "its query past 4 KiB",
        "its search refused while a write runs",
        "its last page refused",
    ]
    .into_iter()
    .enumerate()
    {
        let refused = round == 1;
        let long_query = round == 2;
        let search_refused = round == 3;
        let last_refused = round == 4;
        if round > 0 {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx))
            });
            settle_tab_test(&app, cx).await;
            draw_tab_frames(cx);
        }
        app.update(cx, |app, _| {
            // The snapshot reads the tab's two commits as a full page,
            // so the next one starts at the saved offset.
            app.limit = 2;
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = if long_query || search_refused {
                Bookmark {
                    comparison: None,
                    compare: true,
                    query: if long_query {
                        "x".repeat(4097)
                    } else {
                        "first".into()
                    },
                    pinned: None,
                    offset: 0,
                    ..bookmark.clone()
                }
            } else {
                Bookmark {
                    comparison: None,
                    compare: true,
                    // No saved commit for the page shown to list.
                    selection: None,
                    selected_oid: None,
                    pinned: Some(SavedHistoryScope::Commit(tip.clone())),
                    offset: 2,
                    ..bookmark.clone()
                }
            };
        });
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        cx.simulate_keystrokes(find);
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository.is_none(), "{when}: still read");
            assert!(app.repository_tabs.restore_lands_in_compare(), "{when}");
        });
        assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "{when}: kept");
        if refused {
            // A write runs as the snapshot lands.
            app.update(cx, |app, _| app.operation_busy = Some("Committing…"));
        }
        drop(held);
        app.read_with(cx, |app, _| app.worker.wait_idle());
        // The snapshot lands, and its saved page waits for the reader.
        let page_held = last_refused.then(|| app.read_with(cx, |app, _| app.worker.hold()));
        cx.executor().run_until_parked();
        if let Some(page_held) = page_held {
            app.read_with(cx, |app, _| {
                assert!(app.repository_tabs.restoring.is_some(), "{when}: restoring");
                assert_eq!(app.loading, Some("Reading older history…"), "{when}");
            });
            // A write starts before the empty page at the end lands, and
            // refuses the last page the window asks for in its place:
            // the restore ends there with the snapshot's rows.
            app.update(cx, |app, _| app.operation_busy = Some("Committing…"));
            drop(page_held);
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
            app.read_with(cx, |app, _| {
                assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
                assert_eq!(app.loading, None, "{when}: nothing read");
                assert_eq!(
                    (app.history_paging.offset, app.visible.len()),
                    (0, 2),
                    "{when}: the snapshot's rows"
                );
            });
            app.update(cx, |app, _| app.operation_busy = None);
        }
        if refused {
            app.update(cx, |app, _| app.operation_busy = None);
        } else if long_query {
            assert_eq!(
                app.read_with(cx, |app, _| app
                    .history_search_empty()
                    .map(|(title, _)| title)),
                Some("Search could not complete"),
                "{when}: refused"
            );
        } else if search_refused {
            // The saved query waits out its typing pause, and a write
            // runs as it ends.
            app.read_with(cx, |app, _| {
                assert!(app.repository_tabs.restoring.is_some(), "{when}: restoring");
                assert!(app.history_search_pending(), "{when}: its pause");
            });
            app.update(cx, |app, _| app.operation_busy = Some("Committing…"));
            cx.executor()
                .advance_clock(crate::history_search::SEARCH_DEBOUNCE);
            cx.executor().run_until_parked();
            app.read_with(cx, |app, _| {
                assert!(!app.history_search_pending(), "{when}: not searched");
                assert_eq!(app.loading, None, "{when}: nothing read");
            });
            app.update(cx, |app, _| app.operation_busy = None);
        } else {
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
            // The newest page, which holds the whole history, shows in
            // the saved page's place.
            app.read_with(cx, |app, _| {
                assert_eq!(app.history_paging.offset, 0, "{when}: the newest page");
                assert_eq!(app.visible.len(), 2, "{when}: its rows");
            });
        }
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository.is_some(), "{when}: landed");
            assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
            assert!(
                app.page == AppPage::Repository && app.mode == WorkspaceMode::History,
                "{when}: History shows"
            );
        });
        assert_eq!(drawn_focus(&app, cx), Some(search.clone()), "{when}");
    }
}

/// A cold tab's restore whose saved page is not read, refused as a write
/// runs when its snapshot lands or failed as its saved scope's commit is
/// gone, leaves History's paging on the history the snapshot shows
/// (`request_history_page_in`), and Older then continues that history.
/// The saved scope, pinned as the page was asked for, stayed under the
/// snapshot's rows: Older read that scope's next page there, skipping
/// the commit between the two tips, or failed on every press where the
/// saved scope's commit was gone. Read, the page replaces the snapshot's
/// rows whatever its offset, since it lists another scope.
#[gpui::test]
async fn a_restores_unread_page_leaves_paging_on_the_shown_history(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    let root = tempfile::tempdir().unwrap();
    let repo = linear_history_fixture(root.path().join("history"), 3);
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    let listed = |app: &GitTurtle| {
        app.commits
            .iter()
            .map(|commit| commit.oid.clone())
            .collect::<Vec<_>>()
    };
    let (history, bookmark) = app.read_with(cx, |app, cx| (listed(app), app.tab_bookmark(cx)));
    assert_eq!(history.len(), 3, "the tab lists its history");
    for when in ["its page refused", "its page failed", "its page landed"] {
        let refused = when == "its page refused";
        let landed = when == "its page landed";
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        if landed {
            // A quiet read after the landing would replace rows at the
            // top of History with the snapshot's own.
            crate::views::tests::hold_quiet_reads_for_test(&app, cx);
        }
        app.update(cx, |app, _| {
            // The snapshot reads one row, which leaves Older a page.
            app.limit = 1;
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = Bookmark {
                comparison: None,
                compare: false,
                selection: None,
                selected_oid: None,
                selected_file: None,
                query: String::new(),
                // A page into the history saved while the middle commit
                // was the tip, or of a commit the repository lost since.
                pinned: Some(SavedHistoryScope::Commit(if refused || landed {
                    history[1].clone()
                } else {
                    "1".repeat(40)
                })),
                offset: 1,
                ..bookmark.clone()
            };
        });
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        if refused {
            // A write runs as the snapshot lands.
            app.update(cx, |app, _| app.operation_busy = Some("Committing…"));
        }
        drop(held);
        app.read_with(cx, |app, _| app.worker.wait_idle());
        cx.executor().run_until_parked();
        if refused {
            app.update(cx, |app, _| app.operation_busy = None);
        }
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        if landed {
            // The saved scope's page, offset 1 of the middle commit's
            // history, replaces the snapshot's row, whose offset it
            // would continue: appended, it listed the tip and then the
            // oldest commit, the middle one skipped at the seam.
            app.read_with(cx, |app, _| {
                assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
                assert_eq!(app.error, None, "{when}: read");
                assert_eq!(listed(app), history[2..], "{when}: its page alone");
                assert_eq!(app.history_paging.offset, 1, "{when}: at its offset");
                // The window takes the page's scope with its rows, and
                // the page's end: it ends that history, so Older stops.
                assert_eq!(
                    app.history_paging.scope,
                    Some(gitturtle_core::HistoryScope::FromCommit(history[1].clone())),
                    "{when}: in the saved scope"
                );
                assert_eq!(app.history_paging.next_offset, None, "{when}: at its end");
            });
            continue;
        }
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
            assert_eq!(listed(app), history[..1], "{when}: the snapshot's row");
            assert_eq!(app.history_paging.next_offset, Some(1), "{when}");
        });
        let older = cx.debug_bounds("load-more").expect("Older is drawn");
        cx.simulate_click(older.center(), Modifiers::default());
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert_eq!(app.error, None, "{when}: Older read");
            assert_eq!(listed(app), history, "{when}: Older continues it");
        });
    }
}

/// A cold tab's restore whose saved page lies at or past the end of its
/// saved scope's history, as after a fetch at a shallower depth, shows
/// the last page's worth of rows up to that end, in that
/// scope, and selects the saved commit where that page lists it
/// (`receive_history_page`). The empty page at the end emptied History's
/// window, and a page past it failed the restore's read, leaving the
/// snapshot's rows under an error.
#[gpui::test]
async fn a_restores_page_past_the_end_shows_the_last_page(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    let root = tempfile::tempdir().unwrap();
    let page = history_paging::PAGE_SIZE;
    let total = page + 20;
    let repo = linear_history_fixture(root.path().join("history"), total as u32);
    let path = repo.path().to_owned();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_tab(path, window, cx)));
    settle_tab_test(&app, cx).await;
    let listed = |app: &GitTurtle| {
        app.commits
            .iter()
            .map(|commit| commit.oid.clone())
            .collect::<Vec<_>>()
    };
    let (tip, bookmark) = app.read_with(cx, |app, cx| {
        assert_eq!(app.history_paging.next_offset, Some(page), "a page listed");
        (app.commits[0].oid.clone(), app.tab_bookmark(cx))
    });
    // The whole history, newest first.
    let history = repo
        .history(total + 1)
        .unwrap()
        .into_iter()
        .map(|commit| commit.oid)
        .collect::<Vec<_>>();
    assert_eq!(history.len(), total, "the fixture's history");
    let oldest = history[total - 1].clone();
    for (offset, when) in [(total, "at the end"), (total + page, "past the end")] {
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.update(cx, |app, _| {
            let tab = &mut app.repository_tabs.tabs[1];
            tab.warm = None;
            tab.saved = Bookmark {
                comparison: None,
                compare: false,
                selection: None,
                selected_oid: Some(oldest.clone()),
                selected_file: None,
                query: String::new(),
                pinned: Some(SavedHistoryScope::Commit(tip.clone())),
                offset,
                ..bookmark.clone()
            };
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{when}: ended");
            assert_eq!(app.error, None, "{when}: read");
            // A full page, whose end Older's empty read then confirms.
            assert_eq!(
                (app.history_paging.offset, app.history_paging.next_offset),
                (total - page, Some(total)),
                "{when}: the last page"
            );
            assert_eq!(listed(app), history[total - page..], "{when}: its rows");
            assert_eq!(app.visible.len(), page, "{when}: listed");
            assert_eq!(
                app.selected_commit
                    .map(|index| app.commits[index].oid.clone()),
                Some(oldest.clone()),
                "{when}: the saved commit"
            );
        });
    }
}

/// Another warm tab shown from Settings forgets the control Back would
/// have returned focus to in the tab Settings was opened from, as every
/// way out of Settings to a page that places focus itself does
/// (`forget_page_return`): the tab gives focus back to its own control.
/// The return once stayed set, the left tab's control, for no Back.
#[gpui::test]
async fn a_warm_tab_shown_from_settings_forgets_backs_return(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let list = app.read_with(cx, |app, _| {
        assert_eq!(app.repository_tabs.active, Some(1));
        assert!(
            app.repository_tabs.tabs[0].warm.is_some(),
            "the first is warm"
        );
        app.focus.clone()
    });
    cx.update(|window, cx| window.focus(&list, cx));
    draw_tab_frames(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert!(app.page == AppPage::Settings, "Settings shows");
        assert_eq!(app.page_return_focus, Some(list.clone()), "Back's return");
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert_eq!(app.repository_tabs.active, Some(0), "the first tab shows");
        assert!(app.page == AppPage::Repository, "on the repository page");
        assert!(app.page_return_focus.is_none(), "forgotten");
    });
}

/// A comparison whose preview landed while Settings showed, its tab then
/// left from Settings and shown again, draws its text in the frame that
/// draws the tab, as Back builds it (`resume_repository_page`): built only
/// by Back, the tab came back reading "Loading text…" until the file's
/// next read.
#[gpui::test]
async fn a_preview_landed_under_settings_draws_as_its_tab_returns(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, fixture_repository, history_window, settle};
    let (fixture, app, cx) = history_window(cx).await;
    let other = fixture_repository(fixture.path().join("other"));
    let held = app.read_with(cx, |app, _| app.worker.hold());
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_settings(window, cx)));
    draw(cx);
    drop(held);
    app.read_with(cx, |app, _| app.worker.wait_idle());
    settle(&app, cx).await;
    draw(cx);
    app.read_with(cx, |app, _| {
        assert!(
            app.page == AppPage::Settings
                && app.content.is_some()
                && app.text_mode == crate::TextMode::Unified,
            "the preview lands while Settings shows"
        );
        assert!(
            app.patch_editor.is_none(),
            "with no editor on a hidden page"
        );
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(other.path().to_owned(), window, cx)
        })
    });
    settle(&app, cx).await;
    draw(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    // The frame that draws the tab.
    crate::width_walk::frame(cx);
    app.read_with(cx, |app, _| {
        assert!(
            app.page == AppPage::Repository && app.mode == WorkspaceMode::Compare,
            "the tab returns to its comparison"
        );
        assert!(
            app.patch_editor.is_some(),
            "its text is built in the frame that draws the tab"
        );
    });
}

/// A menu opened while a cold tab's snapshot is read, by a click on the
/// tab strip's Workspaces button, which leaves focus where it was, keeps
/// focus as the restore lands in Compare. Closed by Escape after that,
/// it gives focus back to what it was opened from, History's commit
/// list, which Compare does not draw, and focus goes on to the
/// changed-file list as the landing puts it, so the next Escape goes
/// back to History. Given back to History's list alone, focus rested on
/// nothing drawn and keys reached none of the window's shortcuts.
#[gpui::test]
async fn a_menu_closed_after_a_cold_restore_lands_leaves_focus_drawn(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, files) = app.read_with(cx, |app, _| (app.focus.clone(), app.file_focus.clone()));
    let item = "menu-item: Manage saved workspaces… · MenuItem";
    // Focus leaving a control reaches its listeners only in the active
    // window, as the person's is.
    cx.update(|window, _| window.activate_window());
    leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
    let held = hold_reads(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    draw_tab_frames(cx);
    assert_eq!(drawn_focus(&app, cx), Some(list.clone()), "its snapshot");
    let trigger = cx
        .debug_bounds("repository-workspaces")
        .expect("the Workspaces button");
    cx.simulate_click(trigger.center(), Modifiers::default());
    draw_tab_frames(cx);
    assert!(cx.debug_bounds(item).is_some(), "the menu opened");
    let menu = drawn_focus(&app, cx).expect("the menu holds focus");
    assert!(menu != list && menu != files, "the menu holds focus");
    drop(held);
    settle_tab_test(&app, cx).await;
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.restoring.is_none(), "restored");
        assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
    });
    assert!(cx.debug_bounds(item).is_some(), "the menu stays open");
    assert_eq!(drawn_focus(&app, cx), Some(menu), "the menu keeps focus");
    cx.simulate_keystrokes("escape");
    draw_tab_frames(cx);
    assert!(cx.debug_bounds(item).is_none(), "Escape closed the menu");
    assert_eq!(
        drawn_focus(&app, cx),
        Some(files),
        "on the changed-file list"
    );
    cx.simulate_keystrokes("escape");
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert!(app.mode == WorkspaceMode::History, "Escape goes back");
    });
    assert_eq!(drawn_focus(&app, cx), Some(list), "History's list");
}

/// A dialog, Local workspaces, or the Workspaces menu, opened in the
/// update a cold tab's restore lands in Compare, before any frame has
/// drawn it, keeps focus through the frames that draw Compare: the
/// landing finds focus on what opened, which no frame has drawn yet,
/// rather than on History's list, where showing the tab put it. Closed,
/// each gives focus back to History's list, which Compare does not
/// draw, and focus goes on to the changed-file list. The landing once
/// took focus no frame had drawn for stranded and moved it to that list
/// at once: the dialog lost its focus to the page under it, and the
/// menu, which takes focus again as the next frame builds it, gave it
/// back on Escape to History's list with nothing watching it, where no
/// key reached the window's shortcuts.
#[gpui::test]
async fn what_opens_in_the_update_a_cold_restore_lands_keeps_focus(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, files) = app.read_with(cx, |app, _| (app.focus.clone(), app.file_focus.clone()));
    let item = "menu-item: Manage saved workspaces… · MenuItem";
    // Focus leaving a control reaches its listeners only in the active
    // window, as the person's is.
    cx.update(|window, _| window.activate_window());
    for opened in ["dialog", "menu"] {
        leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(
                app.repository_tabs.restoring.is_none(),
                "{opened}: restored"
            );
            assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
        });
        let position = cx
            .debug_bounds("repository-workspaces")
            .expect("the Workspaces button")
            .center();
        // The landing's update, with focus where it finds it: on
        // History's list, where showing the tab put it, and then on
        // what opened since the last frame.
        let held = cx.update(|window, cx| {
            window.focus(&list, cx);
            if opened == "dialog" {
                app.update(cx, |app, cx| app.open_repository_library(window, cx));
            } else {
                let (button, modifiers) = (MouseButton::Left, Modifiers::default());
                window.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        button,
                        position,
                        modifiers,
                        click_count: 1,
                        first_mouse: false,
                    }),
                    cx,
                );
                window.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        button,
                        position,
                        modifiers,
                        click_count: 1,
                    }),
                    cx,
                );
            }
            let held = window.focused(cx).expect("what opened takes focus");
            assert!(
                held != list && window.context_stack().is_empty(),
                "{opened}: focus on what no frame has drawn yet"
            );
            app.update(cx, |app, cx| app.land_restore_focus(window, cx));
            held
        });
        draw_tab_frames(cx);
        let kept = cx.update(|window, cx| {
            held.contains_focused(window, cx) && !window.context_stack().is_empty()
        });
        assert!(
            kept,
            "{opened}: keeps focus through the frames that draw Compare"
        );
        if opened == "dialog" {
            assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
            cx.update(|window, cx| window.close_dialog(cx));
        } else {
            assert!(cx.debug_bounds(item).is_some(), "the menu opened");
            assert!(
                drawn_focus(&app, cx).is_some_and(|focus| focus != list && focus != files),
                "the menu holds focus"
            );
            cx.simulate_keystrokes("escape");
        }
        draw_tab_frames(cx);
        assert!(cx.debug_bounds(item).is_none(), "{opened}: closed");
        assert_eq!(
            drawn_focus(&app, cx),
            Some(files.clone()),
            "{opened}: closed, on the changed-file list"
        );
    }
}

/// A cold tab whose bookmark is in Compare without a captured
/// comparison, as an older session saved it, restores its file in
/// Compare from the saved commit's changes (`restore_tab_file`). A
/// dialog opened over the restore, Local workspaces, keeps focus as the
/// file is chosen: the file is still selected and shown, and closing
/// the dialog gives focus to the changed-file list. The restore once
/// chose the file as a click does and focused that list under the
/// dialog, whose keys then reached the page behind it.
#[gpui::test]
async fn restoring_a_tabs_file_leaves_focus_in_an_open_dialog(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let files = app.read_with(cx, |app, _| app.file_focus.clone());
    leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
    app.update(cx, |app, _| {
        let saved = &mut app.repository_tabs.tabs[1].saved;
        saved.comparison = None;
        assert!(saved.compare, "a bookmark in Compare");
    });
    // Shown, it reads its snapshot while the dialog opens.
    let held = hold_reads(&app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    draw_tab_frames(cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_repository_library(window, cx)));
    draw_tab_frames(cx);
    let dialog = cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx), "the dialog opened");
        window.focused(cx).expect("the dialog holds focus")
    });
    assert!(dialog != files, "the dialog holds focus");
    drop(held);
    settle_tab_test(&app, cx).await;
    draw_tab_frames(cx);
    app.read_with(cx, |app, _| {
        assert!(app.repository_tabs.restoring.is_none(), "restored");
        assert!(app.mode == WorkspaceMode::Compare, "its file is chosen");
        let file = app.selected_file.and_then(|index| app.files.get(index));
        assert_eq!(file.map(FileChange::path), Some(Path::new("notes.txt")));
        assert!(app.content.is_some(), "and shown");
    });
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx), "the dialog stays open");
        assert_eq!(window.focused(cx), Some(dialog), "the dialog keeps focus");
        window.close_dialog(cx);
    });
    draw_tab_frames(cx);
    assert_eq!(
        drawn_focus(&app, cx),
        Some(files),
        "closed, on the changed-file list"
    );
}

/// Settings or Projects shown over the restore of a cold tab whose
/// bookmark is in Compare without a captured comparison keeps focus on
/// its control as the file is chosen from the saved commit's changes
/// (`restore_tab_file`), as it does over a captured comparison's
/// restore: the file is still selected and shown, and Back from the
/// page focuses the changed-file list, not History's list, where
/// showing the tab put focus. The restore once chose the file as a
/// click does and focused that list under the page, which draws none
/// of it, so keys reached no drawn control.
#[gpui::test]
async fn restoring_a_tabs_file_leaves_focus_on_the_page_shown_over_it(cx: &mut TestAppContext) {
    let (_first, app, cx) = crate::views::tests::history_window(cx).await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    let root = tempfile::tempdir().unwrap();
    let _repo = open_compared_tab(&app, root.path(), cx).await;
    let (list, files) = app.read_with(cx, |app, _| (app.focus.clone(), app.file_focus.clone()));
    for (page, name) in [
        (AppPage::Settings, "Settings"),
        (AppPage::Projects, "Projects"),
    ] {
        leave_tab_cold_on(&app, 0, "notes.txt", true, cx).await;
        app.update(cx, |app, _| {
            let saved = &mut app.repository_tabs.tabs[1].saved;
            saved.comparison = None;
            assert!(saved.compare, "{name}: a bookmark in Compare");
        });
        // Shown, it reads its snapshot while the page is shown over it.
        let held = hold_reads(&app, cx);
        cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
        draw_tab_frames(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                if page == AppPage::Settings {
                    app.show_settings(window, cx);
                } else {
                    app.show_projects(window, cx);
                }
            })
        });
        draw_tab_frames(cx);
        assert!(app.read_with(cx, |app, _| app.page == page), "{name} shown");
        let control = drawn_focus(&app, cx).expect("the page's control holds focus");
        assert!(
            control != files && control != list,
            "{name}: its own control"
        );
        drop(held);
        settle_tab_test(&app, cx).await;
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.repository_tabs.restoring.is_none(), "{name}: restored");
            assert!(app.page == page, "{name}: still shown");
            assert!(
                app.mode == WorkspaceMode::Compare,
                "{name}: its file chosen"
            );
            let file = app.selected_file.and_then(|index| app.files.get(index));
            assert_eq!(file.map(FileChange::path), Some(Path::new("notes.txt")));
            assert!(app.content.is_some(), "{name}: and shown");
        });
        assert_eq!(
            drawn_focus(&app, cx),
            Some(control),
            "{name}: its control keeps focus"
        );
        app.read_with(cx, |app, _| {
            assert_eq!(
                app.page_return_focus,
                Some(files.clone()),
                "{name}: Back returns to the changed-file list itself"
            );
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
        draw_tab_frames(cx);
        app.read_with(cx, |app, _| {
            assert!(app.page == AppPage::Repository && app.mode == WorkspaceMode::Compare);
        });
        assert_eq!(
            drawn_focus(&app, cx),
            Some(files.clone()),
            "{name}: back, on the changed-file list"
        );
    }
}

/// A focus return that gives way as the frame ends, to a control the
/// frame drew nowhere in the tab, focuses Compare's changed-file list
/// with the pane it is: the window names the Files pane, as choosing a
/// file does, whatever pane it named before, and the next arrow key
/// moves the file selection. The fallback once focused the list and
/// left the pane named History, so the pane a File history or Blame
/// opened from there kept, and returned focus to, was History's commit
/// list, which Compare does not draw.
#[gpui::test]
async fn a_focus_return_giving_way_names_the_pane_it_focuses(cx: &mut TestAppContext) {
    let (_fixture, app, cx) = crate::views::tests::history_window_from(
        cx,
        "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 13\nfixture notes\nM 100644 inline notes.txt\ndata 6\nnotes\nM 100644 inline other.txt\ndata 6\nother\n\ndone\n",
    )
    .await;
    cx.update(|_, cx| crate::shortcuts::bind_keys(cx));
    cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
    settle_tab_test(&app, cx).await;
    draw_tab_frames(cx);
    let (files, navigation) = app.read_with(cx, |app, cx| {
        assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
        (
            app.file_focus.clone(),
            app.nav_search.read(cx).focus_handle(cx),
        )
    });
    // Focus returns, as a switch to this tab returns it, to the
    // navigation's filter, which Compare does not draw, with the window
    // naming History's pane.
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.pane = Pane::History;
            app.repository_tabs.focus_return = Some(FocusReturn {
                page: AppPage::Repository,
                path: app.path.clone(),
                held: app.app_focus.clone(),
                focus: Some(navigation.clone()),
            });
            app.app_focus.focus(window, cx);
        })
    });
    draw_tab_frames(cx);
    assert_eq!(drawn_focus(&app, cx), Some(files), "the changed-file list");
    app.read_with(cx, |app, _| {
        assert!(app.pane == Pane::Files, "the pane it focuses");
        assert_eq!(app.selected_file, Some(0));
    });
    cx.simulate_keystrokes("down");
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(app.selected_file, Some(1), "Down moves the file selection");
        assert!(app.pane == Pane::Files);
    });
}
