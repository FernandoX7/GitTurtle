use super::*;
use ::core::prelude::v1::test;

/// A malformed saved `git_directories` degrades alone to none captured:
/// the session loads every tab and its library, a well-formed tab's
/// directories with them. Failing the whole file, it once dropped every
/// tab, the library and its groups.
#[test]
fn a_malformed_saved_git_directory_degrades_alone() {
    let file = isolated_session("malformed-directories.json");
    std::fs::create_dir_all(file.parent().expect("a folder")).unwrap();
    let session = serde_json::json!({
        "version": 1,
        "tabs": [
            { "path": "/a", "git_directories": 5 },
            { "path": "/b", "git_directories": { "git_dir": "/b/.git" } },
            { "path": "/c", "git_directories": { "git_dir": "/c/.git", "common": "/c/.git" } },
            { "path": "/d", "git_directories": { "git_dir": "/d/.git", "common": "/d/.git", "git_dir_inode": "x" } },
            { "path": "/e", "git_directories": { "git_dir": "/e/.git", "common": "/e/.git", "git_dir_inode": 7, "common_inode": 8 } },
        ],
        "active": 1,
        "library": [{ "path": "/b" }],
    });
    std::fs::write(&file, serde_json::to_vec(&session).unwrap()).unwrap();
    let loaded = Session::load_at(&file).expect("the session loads");
    assert_eq!(loaded.tabs.len(), 5);
    assert_eq!(loaded.active, 1);
    assert_eq!(loaded.library.len(), 1);
    for index in [0, 1, 3] {
        assert!(loaded.tabs[index].git_directories.is_none(), "{index}");
    }
    let state = State::from_session(loaded);
    assert_eq!(
        state.tabs[2].git_dir,
        Some(worker::GitDirectories {
            git_dir: "/c/.git".into(),
            common: "/c/.git".into(),
            inodes: worker::DirectoryInodes::default(),
            restored: true,
        }),
        "saved before inodes were kept: nothing to compare"
    );
    assert_eq!(
        state.tabs[4].git_dir.as_ref().map(|tab| tab.inodes),
        Some(worker::DirectoryInodes {
            git_dir: Some(7),
            common: Some(8),
            ..Default::default()
        })
    );
}

/// Each Git directory's identity, as the window compares a capture
/// with the repository its status was read from: its inode and, where
/// both opens read one, its birth time and its device, so an inode
/// number taken again after a delete, or the same number on another
/// filesystem, is another repository, and a filesystem that records no
/// birth time compares the inode alone. At other paths only these tell,
/// so both opens must have read the inodes: equal birth times without
/// them are not the same repository.
#[test]
fn a_git_directory_s_identity_is_its_inode_and_birth_time() {
    let directories = |at: &str, inode: Option<u64>, birth: Option<u64>| {
        let birth = birth.map(std::time::Duration::from_secs);
        worker::GitDirectories {
            git_dir: PathBuf::from(at).join(".git"),
            common: PathBuf::from(at).join(".git"),
            inodes: worker::DirectoryInodes {
                git_dir: inode,
                common: inode,
                git_dir_birth: birth,
                common_birth: birth,
                git_dir_device: Some(1),
                common_device: Some(1),
            },
            restored: false,
        }
    };
    let on_device = |at: &str, device: Option<u64>| {
        let mut directories = directories(at, Some(7), Some(100));
        directories.inodes.git_dir_device = device;
        directories.inodes.common_device = device;
        directories
    };
    let shown = directories("/x/repo", Some(7), Some(100));
    for (found, same, what) in [
        (
            directories("/x/repo", Some(7), Some(100)),
            true,
            "unchanged",
        ),
        (
            directories("/x/repo", Some(7), Some(200)),
            false,
            "an inode taken again",
        ),
        (
            directories("/x/repo", Some(7), None),
            true,
            "no birth time read",
        ),
        (
            directories("/x/repo", Some(8), Some(100)),
            false,
            "another inode",
        ),
        (
            directories("/x/repo", None, None),
            true,
            "nothing read to compare",
        ),
        (
            directories("/y/repo", Some(7), Some(100)),
            true,
            "moved and linked back",
        ),
        (
            directories("/y/repo", Some(7), Some(200)),
            false,
            "elsewhere, born later",
        ),
        (
            directories("/y/repo", Some(8), Some(100)),
            false,
            "another repository",
        ),
        (
            directories("/y/repo", Some(7), None),
            true,
            "elsewhere, no birth time read",
        ),
        (
            directories("/y/repo", None, None),
            false,
            "elsewhere, nothing read here",
        ),
        (
            on_device("/x/repo", Some(2)),
            false,
            "the same inode on another filesystem",
        ),
        (
            on_device("/y/repo", Some(2)),
            false,
            "elsewhere, the same inode on another filesystem",
        ),
        (
            on_device("/y/repo", None),
            true,
            "elsewhere, no device read",
        ),
    ] {
        assert_eq!(same_git_directories(&shown, &found), same, "{what}");
    }
    let unknown = directories("/x/repo", None, None);
    for (found, what) in [
        (
            directories("/y/repo", None, None),
            "elsewhere, nothing read either side",
        ),
        (
            directories("/y/repo", Some(7), Some(100)),
            "elsewhere, nothing read there",
        ),
    ] {
        assert!(!same_git_directories(&unknown, &found), "{what}");
    }
    let mut common_later = shown.clone();
    common_later.inodes.common_birth = Some(std::time::Duration::from_secs(200));
    assert!(
        !same_git_directories(&shown, &common_later),
        "the common directory's inode taken again"
    );
    let mut common_elsewhere = shown.clone();
    common_elsewhere.inodes.common_device = Some(2);
    assert!(
        !same_git_directories(&shown, &common_elsewhere),
        "the common directory's inode on another filesystem"
    );
    assert!(
        !same_git_directories(
            &directories("/x/repo", None, Some(100)),
            &directories("/y/repo", None, Some(100)),
        ),
        "elsewhere, a birth time without an inode"
    );
}

/// A session saved before birth times were kept restores its tabs and
/// compares their inodes, as it did: the tab opens where its repository
/// is the one it saved, and is marked where a re-clone at its path took
/// another inode. The birth times a session saves now are optional
/// fields such a session lacks.
#[cfg(unix)]
#[gpui::test]
async fn a_session_saved_before_birth_times_compares_the_inodes(cx: &mut TestAppContext) {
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
    let saved = saved_with_inodes(&repository, "before-births-saved.json");
    let mut older = serde_json::to_value(&saved).unwrap();
    let directories = &mut older["tabs"][0]["git_directories"];
    let fields = directories.as_object_mut().expect("saved with the tab");
    if repository.git_dir_birth().is_some() {
        assert!(fields.contains_key("git_dir_birth"), "{fields:?}");
    }
    fields.remove("git_dir_birth");
    fields.remove("common_birth");
    let older: Session = serde_json::from_value(older).unwrap();
    let directories = older.tabs[0].git_directories.as_ref().expect("loaded");
    assert_eq!(
        (directories.git_dir_birth, directories.common_birth),
        (None, None),
        "none saved"
    );
    assert_eq!(directories.git_dir_inode, repository.git_dir_inode());
    let restore = |cx: &mut TestAppContext, name: &str| {
        open_tab_window(
            cx,
            root.clone(),
            older.clone(),
            isolated_session(name),
            size(px(1000.), px(680.)),
        )
    };

    let (app, mut window_cx) = restore(cx, "before-births-first.json");
    settle_tab_test(&app, &mut window_cx).await;
    app.read_with(&window_cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        assert!(tab.error.is_none(), "{:?}", tab.error);
        assert_eq!(app.commits[0].subject, "Before");
    });

    // Moved aside rather than deleted, which could free the inode for
    // the new `.git` to take.
    std::fs::rename(&root, base.join("before")).unwrap();
    let cloned = fixture_repository(&root);
    fixture_git(cloned.path(), &["commit", "--allow-empty", "-m", "After"]);
    assert_ne!(cloned.git_dir_inode(), repository.git_dir_inode());
    let (app, mut window_cx) = restore(cx, "before-births-second.json");
    settle_tab_test(&app, &mut window_cx).await;
    assert_marked_for(&app, &mut window_cx, &root, cloned.git_dir());
}

/// A syntax error inside `git_directories` is a malformed file, reported
/// as a syntax error in any other field is; only a value that parses
/// but has the wrong shape degrades alone. Swallowed, a token that failed
/// part way let the rest of the file load as if the field were absent.
#[test]
fn a_syntax_error_in_saved_git_directories_is_a_malformed_file() {
    let file = isolated_session("malformed-syntax.json");
    std::fs::create_dir_all(file.parent().expect("a folder")).unwrap();
    for malformed in [
        br#"{"version":1,"tabs":[{"path":"/a","git_directories":tx}],"active":0}"#.as_slice(),
        br#"{"version":1,"tabs":[{"path":tx}],"active":0}"#,
    ] {
        std::fs::write(&file, malformed).unwrap();
        let error = Session::load_at(&file).expect_err("the file is malformed");
        assert!(
            error
                .downcast_ref::<serde_json::Error>()
                .is_some_and(serde_json::Error::is_syntax),
            "{error:#}"
        );
    }
}

/// A tab's captured Git directories are saved with the session and
/// named by its first reopen after a restart: a linked worktree's
/// `commondir` re-pointed at another repository, or a `.git` swapped for
/// a third repository's gitfile, while the app was closed marks the tab
/// and says what Git finds, rather than take the other repository's refs
/// and objects with the root unchanged. A session saved without them, as
/// every older one, loads as it did.
#[gpui::test]
async fn a_restored_tab_names_the_git_directories_it_saved(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let main = fixture_repository(fixture.path().join("main"));
    let linked = fixture.path().join("linked");
    fixture_git(
        main.path(),
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "linked",
            linked.to_str().expect("a UTF-8 fixture path"),
        ],
    );
    let linked = gitturtle_core::GitRepository::open(&linked).unwrap();
    let swapped = fixture_repository(fixture.path().join("swapped"));
    let other = fixture_repository(fixture.path().join("other"));
    let third = fixture_repository(fixture.path().join("third"));
    let tab = |path: &Path| serde_json::json!({ "path": path.to_str().expect("UTF-8") });
    let older: Session = serde_json::from_value(serde_json::json!({
        "version": 1,
        "tabs": [tab(linked.path()), tab(swapped.path())],
        "active": 0,
    }))
    .unwrap();
    assert!(older.tabs.iter().all(|tab| tab.git_directories.is_none()));
    let mut state = State::from_session(older);
    assert!(
        state
            .tabs
            .iter()
            .all(|tab| tab.resolved && tab.git_dir.is_none()),
        "an older session loads as it did"
    );
    state.tabs[0].git_dir = Some(worker::GitDirectories::of(&linked));
    state.tabs[1].git_dir = Some(worker::GitDirectories::of(&swapped));
    let file = isolated_session("saved-directories.json");
    state.saved().save_at(&file).unwrap();
    let saved = Session::load_at(&file).unwrap();
    assert!(
        saved.tabs.iter().all(|tab| tab.git_directories.is_some()),
        "saved with each tab"
    );

    std::fs::write(
        linked.git_dir().join("commondir"),
        format!("{}\n", other.git_dir().display()),
    )
    .unwrap();
    std::fs::rename(
        swapped.path().join(".git"),
        fixture.path().join("swapped-git-away"),
    )
    .unwrap();
    std::fs::write(
        swapped.path().join(".git"),
        format!("gitdir: {}\n", third.git_dir().display()),
    )
    .unwrap();
    let (app, mut window_cx) = open_tab_window(
        cx,
        linked.path().to_owned(),
        saved,
        isolated_session("saved-directories-after.json"),
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    settle_tab_test(&app, cx).await;
    let marked = |cx: &mut VisualTestContext, index: usize, root: &Path, found: &Path| {
        app.read_with(cx, |app, _| {
            assert_eq!(app.repository_tabs.active, Some(index));
            let tab = &app.repository_tabs.tabs[index];
            assert_eq!(tab.path, root);
            assert!(app.tab_label(tab).0.ends_with(" · unavailable"), "marked");
            let error = app.error.clone().expect("the window says why");
            assert!(
                error.starts_with(&format!("The repository at {} is gone.", root.display()))
                    && error.contains(&found.display().to_string()),
                "{error}"
            );
            assert!(app.commits.is_empty(), "nothing of the other repository");
        });
    };
    marked(cx, 0, linked.path(), other.git_dir());
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(1, window, cx)));
    settle_tab_test(&app, cx).await;
    marked(cx, 1, swapped.path(), third.git_dir());
}

/// `app`'s only tab, marked for `found`, shows nothing of it.
#[cfg(unix)]
fn assert_marked_for(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    root: &Path,
    found: &Path,
) {
    app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        assert_eq!(tab.path, root);
        assert!(app.tab_label(tab).0.ends_with(" · unavailable"), "marked");
        let error = app.error.clone().expect("the window says why");
        assert!(
            error.starts_with(&format!("The repository at {} is gone.", root.display()))
                && error.contains(&found.display().to_string()),
            "{error}"
        );
        assert!(app.commits.is_empty(), "nothing of the other repository");
    });
}

/// A folder above a restored tab's root, re-pointed while the app was
/// closed to another of the person's repositories with the root's folder
/// name, reaches the same paths and is told by the inodes the session
/// saved: the tab is marked as for a swapped `.git`, with the same
/// words, and shows none of that repository. Compared by path alone,
/// it took the other repository, writes following it.
#[cfg(unix)]
#[gpui::test]
async fn a_restored_tab_whose_folder_above_was_re_pointed_is_marked(cx: &mut TestAppContext) {
    use crate::views::tests::{fixture_git, fixture_repository};
    cx.executor().allow_parking();
    crate::views::tests::init_app(cx);
    let fixture = tempfile::tempdir().unwrap();
    let base = fixture.path().canonicalize().unwrap();
    for folder in ["projects", "elsewhere"] {
        std::fs::create_dir(base.join(folder)).unwrap();
    }
    let repository = fixture_repository(base.join("projects/shared-name"));
    let other = fixture_repository(base.join("elsewhere/shared-name"));
    for (repository, subject) in [(&repository, "Own fixture"), (&other, "Other fixture")] {
        fixture_git(
            repository.path(),
            &["commit", "--allow-empty", "-m", subject],
        );
    }
    let root = repository.path().to_owned();
    let saved = saved_with_inodes(&repository, "folder-above-saved.json");
    std::fs::rename(base.join("projects"), base.join("projects-away")).unwrap();
    std::os::unix::fs::symlink(base.join("elsewhere"), base.join("projects")).unwrap();
    let (app, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        saved,
        isolated_session("folder-above-after.json"),
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    settle_tab_test(&app, cx).await;
    assert_marked_for(&app, cx, &root, other.git_dir());
}

/// A repository cloned again at a restored tab's path has new inodes and
/// is refused as a re-pointed folder is, which it cannot be told from.
/// Closing the tab and opening the folder adopts it: a fresh open has
/// no saved fields, and the tab it makes holds the new repository's.
#[cfg(unix)]
#[gpui::test]
async fn a_restored_tab_refuses_a_re_clone_until_its_folder_is_opened_again(
    cx: &mut TestAppContext,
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
    let saved = saved_with_inodes(&repository, "re-clone-saved.json");
    // Moved aside rather than deleted, which could free the inode for
    // the new `.git` to take.
    std::fs::rename(&root, base.join("before")).unwrap();
    let cloned = fixture_repository(&root);
    fixture_git(cloned.path(), &["commit", "--allow-empty", "-m", "After"]);
    assert_ne!(cloned.git_dir_inode(), repository.git_dir_inode());
    let (app, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        saved,
        isolated_session("re-clone-after.json"),
        size(px(1000.), px(680.)),
    );
    let cx = &mut window_cx;
    settle_tab_test(&app, cx).await;
    assert_marked_for(&app, cx, &root, cloned.git_dir());

    cx.update(|window, cx| app.update(cx, |app, cx| app.close_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.repository_tabs.tabs.is_empty()));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(root.clone(), window, cx)
        })
    });
    settle_tab_test(&app, cx).await;
    app.read_with(cx, |app, _| {
        let tab = &app.repository_tabs.tabs[0];
        assert_eq!(tab.path, root);
        assert!(tab.error.is_none(), "unmarked");
        assert!(!app.tab_label(tab).0.ends_with(" · unavailable"));
        assert_eq!(app.error, None);
        assert_eq!(
            app.commits
                .iter()
                .map(|commit| commit.subject.as_str())
                .collect::<Vec<_>>(),
            ["After"]
        );
        assert_eq!(
            tab.git_dir.as_ref(),
            Some(&worker::GitDirectories::of(&cloned)),
            "it holds the new repository's, as a tab of this run does"
        );
    });
}

/// QA-107: a tab marked as it is restored cold, from a saved session
/// whose repository was cloned again while the app was closed, opens
/// Projects on the selected action tab with its ring whole, at 13 pt in
/// a full window and 18 pt in a 461 × 490 half tile, as every other way
/// onto the page does. Focus stayed on History's list, which Projects
/// does not draw, so the page showed no focus and a screen reader was
/// left on the window itself.
#[cfg(unix)]
#[gpui::test]
async fn a_marked_tab_restored_cold_opens_projects_on_its_ringed_first_stop(
    cx: &mut TestAppContext,
) {
    use crate::appearance::{ThemeChoice, custom::ThemeSelection};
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
    let saved = saved_with_inodes(&repository, "first-stop-saved.json");
    // Moved aside rather than deleted, which could free the inode for
    // the new `.git` to take.
    std::fs::rename(&root, base.join("before")).unwrap();
    let cloned = fixture_repository(&root);
    for (text, width, height) in [(13, 1280., 800.), (18, 461., 490.)] {
        let at = format!("{text} pt in {width} × {height}");
        let (app, mut window_cx) = open_tab_window(
            cx,
            root.clone(),
            saved.clone(),
            isolated_session(&format!("first-stop-after-{text}.json")),
            size(px(width), px(height)),
        );
        let cx = &mut window_cx;
        cx.update(|window, cx| {
            cx.set_reduce_motion(true);
            app.update(cx, |app, cx| {
                app.settings.theme = ThemeSelection::BuiltIn(ThemeChoice::Midnight);
                app.settings.follow_system = false;
                app.apply_appearance(window, cx);
            });
            crate::appearance::apply_text_sizes(text, 12, window, cx);
        });
        settle_tab_test(&app, cx).await;
        assert_marked_for(&app, cx, &root, cloned.git_dir());
        crate::tags::tests::draw(cx);
        cx.update(|window, cx| {
            let app = app.read(cx);
            assert!(app.page == AppPage::Projects, "{at}");
            assert!(
                app.hub.read(cx).selected_mode_focused(window),
                "{at}: the selected action tab holds focus"
            );
            assert!(
                app.app_focus.contains_focused(window, cx),
                "{at}: inside the window's handlers"
            );
        });
        crate::tags::tests::assert_ring_painted(cx, "project-mode-Open", &at);
        crate::tags::tests::assert_rings_whole(cx, &["project-mode-Open"]);
        // The reason begins in the view the ring leaves it.
        let reason = crate::tags::tests::rendered(cx, "project-hub-error");
        let view = app.read_with(cx, |app, cx| app.hub.read(cx).body_scroll().bounds());
        assert!(
            reason.top() < view.bottom() && reason.top() >= view.top(),
            "{at}: the reason {reason:?} begins in {view:?}"
        );
    }
}

/// A session saved on a repository whose `.git` was then swapped for a
/// gitfile to a third repository while the app was closed, and a file
/// added to its folder, restored cold in a window that opens Projects on
/// its first stop with the mark's reason, the tab's folder among the
/// recent projects. Returns the fixture, the window and the third
/// repository's Git directory.
#[cfg(unix)]
async fn restored_marked_with_its_row(
    cx: &mut TestAppContext,
    name: &str,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    VisualTestContext,
    PathBuf,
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
    let saved = saved_with_inodes(&repository, &format!("{name}-saved.json"));
    let third = fixture_repository(base.join("third"));
    fixture_git(third.path(), &["commit", "--allow-empty", "-m", "Third"]);
    let third_git = third.git_dir().to_owned();
    std::fs::rename(root.join(".git"), base.join("away-git")).unwrap();
    std::fs::write(
        root.join(".git"),
        format!("gitdir: {}\n", third_git.display()),
    )
    .unwrap();
    // A change for the header to count once the tab is captured afresh
    // ([`assert_recaptured`]).
    std::fs::write(root.join("untracked.txt"), "new\n").unwrap();
    let (app, mut window_cx) = open_tab_window(
        cx,
        root.clone(),
        saved,
        isolated_session(&format!("{name}-after.json")),
        size(px(1280.), px(800.)),
    );
    settle_tab_test(&app, &mut window_cx).await;
    let hub = app.read_with(&window_cx, |app, _| app.hub.clone());
    window_cx.update(|_, cx| hub.update(cx, |hub, cx| hub.set_recent(vec![root], cx)));
    crate::views::tests::draw(&mut window_cx);
    (fixture, app, window_cx, third_git)
}

/// Enter going down in the window, a held key's repeat where `is_held`.
fn enter_down(cx: &mut VisualTestContext, is_held: bool) {
    cx.simulate_event(gpui_kit::KeyDownEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
        is_held,
        prefer_character_input: false,
    });
    crate::views::tests::draw(cx);
}

fn enter_up(cx: &mut VisualTestContext) {
    cx.simulate_event(gpui_kit::KeyUpEvent {
        keystroke: gpui_kit::Keystroke::parse("enter").unwrap(),
    });
    crate::views::tests::draw(cx);
}

/// A restored marked tab's Projects page as it opened: focus on
/// `focus`, the mark's reason said, the tab still marked and nothing
/// opened or captured.
#[cfg(unix)]
fn assert_nothing_opened(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    focus: Option<&FocusHandle>,
    third_git: &Path,
    at: &str,
) {
    cx.update(|window, cx| {
        let app = app.read(cx);
        let hub = app.hub.read(cx);
        assert_eq!(app.page, AppPage::Projects, "{at}");
        match focus {
            Some(focus) => assert!(focus.is_focused(window), "{at}: focus stays"),
            None => assert!(hub.selected_mode_focused(window), "{at}: focus stays"),
        }
        assert!(hub.shown_error().is_some(), "{at}: the reason stays");
        assert!(!hub.shown_busy(), "{at}: nothing opens");
        let tab = &app.repository_tabs.tabs[0];
        assert!(tab.error.is_some(), "{at}: still marked");
        assert_ne!(
            tab.git_dir.as_ref().map(|dirs| dirs.git_dir.as_path()),
            Some(third_git),
            "{at}: nothing captured"
        );
    });
}

/// Enter or Space on a restored marked tab's first stop, the action tab
/// already selected, does nothing: it cleared the mark's reason and moved
/// focus to the recent search, where a held Enter's next repeat opened
/// the first recent project, the marked tab, a fresh capture nobody
/// asked for. Held as repeats marked held (macOS, Wayland) or as fresh
/// presses (X11), with an unpaired release among them, the key presses
/// nothing that moves focus.
#[cfg(unix)]
#[gpui::test]
async fn a_held_enter_on_a_restored_marked_tab_s_first_stop_opens_nothing(cx: &mut TestAppContext) {
    let (_fixture, app, mut window_cx, third_git) =
        restored_marked_with_its_row(cx, "held-first-stop").await;
    let cx = &mut window_cx;
    assert_nothing_opened(&app, cx, None, &third_git, "at launch");
    cx.simulate_keystrokes("space");
    crate::views::tests::draw(cx);
    assert_nothing_opened(&app, cx, None, &third_git, "Space");
    enter_down(cx, false);
    for _ in 0..4 {
        enter_down(cx, true);
    }
    assert_nothing_opened(&app, cx, None, &third_git, "held, its repeats marked");
    enter_up(cx);
    settle_tab_test(&app, cx).await;
    assert_nothing_opened(&app, cx, None, &third_git, "released");
    for _ in 0..4 {
        enter_down(cx, false);
    }
    // X11's unpaired auto-release, its next press a fresh one.
    enter_up(cx);
    enter_down(cx, false);
    enter_down(cx, false);
    enter_up(cx);
    settle_tab_test(&app, cx).await;
    assert_nothing_opened(&app, cx, None, &third_git, "X11's repeats");
}

/// The recent search's Enter opens only for a press that began in the
/// field and is not held: an Enter that began on another control, its
/// X11 repeat arriving as a fresh press once focus moved to the search,
/// and a held repeat open nothing; a fresh press there opens the first
/// recent project.
#[cfg(unix)]
#[gpui::test]
async fn the_recent_search_opens_only_for_an_enter_that_began_in_it(cx: &mut TestAppContext) {
    let (_fixture, app, mut window_cx, third_git) =
        restored_marked_with_its_row(cx, "search-enter").await;
    let cx = &mut window_cx;
    let search = app.read_with(cx, |app, cx| app.hub.read(cx).search_focus(cx));
    // Begun on the first stop, then focus moves to the search, as a
    // press that moves focus does.
    enter_down(cx, false);
    cx.update(|window, cx| search.focus(window, cx));
    crate::views::tests::draw(cx);
    enter_down(cx, false);
    assert_nothing_opened(&app, cx, Some(&search), &third_git, "an X11 repeat");
    enter_down(cx, true);
    assert_nothing_opened(&app, cx, Some(&search), &third_git, "a marked repeat");
    enter_up(cx);
    settle_tab_test(&app, cx).await;
    // Held from the field itself, its repeats open nothing either.
    enter_down(cx, true);
    assert_nothing_opened(&app, cx, Some(&search), &third_git, "held in the field");
    enter_up(cx);
    settle_tab_test(&app, cx).await;
    // A fresh press in the field opens the first recent project.
    enter_down(cx, false);
    enter_up(cx);
    settle_tab_test(&app, cx).await;
    let root = app.read_with(cx, |app, _| app.repository_tabs.tabs[0].path.clone());
    assert_recaptured(&app, cx, 0, &root, &third_git);
}

/// The recent search opens nothing for a modified Enter, which its
/// field reports as another Enter or not at all, nor for an Enter that
/// goes down while an input method composes there, which commits the
/// composition; a plain press, its text committed, then opens the first
/// recent project. Acted on as a raw key-down that checked neither, each
/// opened it. A modified press leaves nothing noted for a plain Enter
/// the field reports with no key-down: noted for it, and taken only by
/// the plain Enter, it opened the project then.
#[cfg(unix)]
#[gpui::test]
async fn the_recent_search_opens_nothing_for_a_modified_or_composing_enter(
    cx: &mut TestAppContext,
) {
    use gpui::EntityInputHandler as _;
    let (_fixture, app, mut window_cx, third_git) =
        restored_marked_with_its_row(cx, "search-modified-enter").await;
    let cx = &mut window_cx;
    let (search, field) = app.read_with(cx, |app, cx| {
        let hub = app.hub.read(cx);
        (hub.search_focus(cx), hub.search_field())
    });
    cx.update(|window, cx| search.focus(window, cx));
    crate::views::tests::draw(cx);
    let press = |cx: &mut VisualTestContext, keys: &str| {
        let keystroke =
            gpui_kit::Keystroke::parse_with_os(keys, crate::shortcuts::host_os()).unwrap();
        cx.simulate_event(gpui_kit::KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held: false,
            prefer_character_input: false,
        });
        crate::views::tests::draw(cx);
        cx.simulate_event(gpui_kit::KeyUpEvent { keystroke });
        crate::views::tests::draw(cx);
    };
    for keys in ["ctrl-enter", "cmd-enter", "alt-enter", "shift-enter"] {
        press(cx, keys);
        settle_tab_test(&app, cx).await;
        assert_nothing_opened(&app, cx, Some(&search), &third_git, keys);
        // A plain Enter the field reports with no key-down of its own.
        cx.update(|_, cx| {
            field.update(cx, |_, cx| {
                cx.emit(gpui_kit::component::input::InputEvent::PressEnter {
                    secondary: false,
                    shift: false,
                })
            })
        });
        crate::views::tests::draw(cx);
        settle_tab_test(&app, cx).await;
        let after = format!("{keys}, then a reported Enter");
        assert_nothing_opened(&app, cx, Some(&search), &third_git, &after);
    }
    // "repo" composing, which the recent project's folder matches.
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.replace_and_mark_text_in_range(None, "repo", None, window, cx)
        })
    });
    crate::views::tests::draw(cx);
    press(cx, "enter");
    settle_tab_test(&app, cx).await;
    assert_nothing_opened(&app, cx, Some(&search), &third_git, "composing");
    cx.update(|window, cx| field.update(cx, |field, cx| field.unmark_text(window, cx)));
    crate::views::tests::draw(cx);
    press(cx, "enter");
    settle_tab_test(&app, cx).await;
    let root = app.read_with(cx, |app, _| app.repository_tabs.tabs[0].path.clone());
    assert_recaptured(&app, cx, 0, &root, &third_git);
}

/// A window on a whole tab that has switched to `gone`, a cold tab whose
/// repository is no longer there, its read held so the test can act
/// before it fails and the window shows Projects.
fn switch_to_gone_cold_tab(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    gone: PathBuf,
) -> crate::worker::ReaderHeld {
    let index = app.update(cx, |app, _| {
        app.repository_tabs.tabs.push(Tab {
            path: gone,
            resolved: true,
            git_dir: None,
            saved: Bookmark::default(),
            warm: None,
            error: None,
            before_mark: None,
        });
        app.repository_tabs.tabs.len() - 1
    });
    let held = hold_reads(app, cx);
    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(index, window, cx)));
    crate::views::tests::draw(cx);
    assert!(
        app.read_with(cx, |app, _| app.repository.is_none()),
        "the cold tab is read with no repository in the window"
    );
    held
}

/// Lets the held read of [`switch_to_gone_cold_tab`] fail, and draws
/// Projects, which the window shows in its place.
async fn fail_held_read(
    app: &Entity<GitTurtle>,
    cx: &mut VisualTestContext,
    held: crate::worker::ReaderHeld,
) {
    drop(held);
    settle_tab_test(app, cx).await;
    crate::views::tests::draw(cx);
    assert_eq!(app.read_with(cx, |app, _| app.page), AppPage::Projects);
}

/// Focus the person moved while the tab was read stays theirs only
/// where Projects draws it: a tab strip control keeps focus, and the
/// navigation's filter, which Projects does not draw, gives way to the
/// selected action tab as the frame that draws the page ends. Left
/// there, focus rested on a control no frame drew and no key reached.
#[gpui::test]
async fn a_failed_cold_restore_keeps_only_the_focus_projects_draws(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let held = switch_to_gone_cold_tab(&app, cx, fixture.path().join("gone-filter"));
    cx.update(|window, cx| {
        app.read(cx)
            .nav_search
            .read(cx)
            .focus_handle(cx)
            .focus(window, cx)
    });
    crate::views::tests::draw(cx);
    fail_held_read(&app, cx, held).await;
    cx.update(|window, cx| {
        assert!(
            app.read(cx).hub.read(cx).selected_mode_focused(window),
            "the filter gives way to the page's first stop"
        );
    });

    cx.update(|window, cx| app.update(cx, |app, cx| app.switch_repository_tab(0, window, cx)));
    settle_tab_test(&app, cx).await;
    crate::views::tests::draw(cx);
    let held = switch_to_gone_cold_tab(&app, cx, fixture.path().join("gone-menu"));
    let strip_control = cx.update(|window, cx| {
        let root = app.read(cx).app_focus.clone();
        root.focus(window, cx);
        window.focus_next(cx);
        window.focused(cx).expect("Tab reaches the tab strip")
    });
    crate::views::tests::draw(cx);
    fail_held_read(&app, cx, held).await;
    cx.update(|window, _| {
        assert!(
            strip_control.is_focused(window),
            "Projects draws the tab strip, whose control keeps focus"
        );
    });
}

/// A dialog open as the read fails keeps focus, and its close lands on
/// the page's first stop rather than the list the tab was read with,
/// which Projects does not draw.
#[gpui::test]
async fn a_failed_cold_restore_under_a_dialog_returns_to_the_first_stop(cx: &mut TestAppContext) {
    let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
    let held = switch_to_gone_cold_tab(&app, cx, fixture.path().join("gone"));
    cx.update(|window, cx| window.open_dialog(cx, |dialog, _, _| dialog.title("Probe")));
    crate::views::tests::draw(cx);
    fail_held_read(&app, cx, held).await;
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx), "the dialog stays open");
        assert!(
            !app.read(cx).hub.read(cx).selected_mode_focused(window),
            "and keeps focus"
        );
        window.close_dialog(cx);
    });
    crate::views::tests::draw(cx);
    crate::views::tests::draw(cx);
    cx.update(|window, cx| {
        assert!(
            app.read(cx).hub.read(cx).selected_mode_focused(window),
            "its close lands on the page's first stop"
        );
    });
}

#[gpui::test]
fn fractional_list_scaling_preserves_cold_and_restoring_bookmarks(cx: &mut TestAppContext) {
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let bookmark = Bookmark {
            history_y: -3400.,
            file_y: -4400.,
            ..Default::default()
        };
        let mut state = State {
            tabs: vec![Tab {
                path: PathBuf::from("fixture"),
                resolved: true,
                git_dir: None,
                saved: bookmark.clone(),
                warm: None,
                error: None,
                before_mark: None,
            }],
            restoring: Some(bookmark.clone()),
            document_restore: Some(bookmark),
            ..Default::default()
        };
        let mut previous = 1.;
        for scale in [1.25, 1.15, 1.] {
            let scales = settings::ListScales::new(
                previous,
                scale,
                appearance::Density::Comfortable,
                window,
            );
            state.rescale_text_viewports(scales, 1., cx);
            for saved in [
                &state.tabs[0].saved,
                state.restoring.as_ref().unwrap(),
                state.document_restore.as_ref().unwrap(),
            ] {
                let history = -100. * f32::from(window.pixel_snap(px(34. * scale)));
                let files = -100. * f32::from(window.pixel_snap(px(44. * scale)));
                assert!((saved.history_y - history).abs() < 0.01);
                assert!((saved.file_y - files).abs() < 0.01);
            }
            previous = scale;
        }
    });
}

#[gpui::test]
async fn desktop_scale_updates_each_window_and_retained_tab_once(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    crate::views::tests::init_app(cx);
    let mut windows = Vec::new();
    let mut apps = Vec::new();
    let mut editors = Vec::new();
    for index in 0..2 {
        let repository =
            crate::views::tests::fixture_repository(fixture.path().join(format!("repo-{index}")));
        let saved = isolated_session(&format!("session-{index}.json"));
        let mut captured = None;
        let window = cx.add_window(|window, cx| {
            let app = cx.new(|cx| {
                GitTurtle::new(
                    None,
                    Preferences::default(),
                    Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            captured = Some(app.clone());
            gpui_kit::component::Root::new(app, window, cx)
        });
        let app = captured.unwrap();
        let pair = cx.update(|cx| {
            window
                .update(cx, |_, window, cx| {
                    app.update(cx, |app, cx| {
                        app.repository_tabs.save_path = Some(saved);
                        app.repository = Some(repository);
                        let retained = text::editor("retained source\n", "text", None, window, cx);
                        retained.update(cx, |editor, cx| {
                            editor.set_selected_range(1..5, cx);
                            editor.set_scroll_offset(point(px(-40.), px(-400.)), cx);
                        });
                        app.before_editor = Some(retained.clone());
                        app.history_scroll
                            .0
                            .borrow()
                            .base_handle
                            .set_offset(point(px(-10.), px(-200.)));
                        app.history_list_layout = Some((size(px(600.), px(400.)), px(34.)));
                        assert!(app.retain_active_tab(window, cx));
                        let active = text::editor("active source\n", "text", None, window, cx);
                        active.update(cx, |editor, cx| {
                            editor.set_selected_range(2..6, cx);
                            editor.set_scroll_offset(point(px(-20.), px(-300.)), cx);
                        });
                        app.before_editor = Some(active.clone());
                        app.history_scroll
                            .0
                            .borrow()
                            .base_handle
                            .set_offset(point(px(-15.), px(-100.)));
                        (active, retained)
                    })
                })
                .unwrap()
        });
        windows.push(window);
        apps.push(app);
        editors.push(pair);
    }
    cx.executor().run_until_parked();
    // Publish the same per-App notification used by the Linux bridge,
    // without changing process-wide font globals shared by parallel tests.
    cx.update(|cx| {
        cx.set_global(appearance::DesktopTextScale(1.25));
        cx.set_global(appearance::DesktopTextScale(1.5));
    });
    cx.update(|cx| cx.set_global(appearance::DesktopTextScale(1.5)));
    for (factor, scale) in [(1.5, 1.5), (1., 1.)] {
        cx.update(|cx| cx.set_global(appearance::DesktopTextScale(scale)));
        cx.update(|cx| {
            for (app, (active, retained)) in apps.iter().zip(&editors) {
                let app = app.read(cx);
                assert_eq!(app.before_editor.as_ref(), Some(active));
                assert_eq!(
                    active.read(cx).scroll_offset(),
                    point(px(-20. * factor), px(-300. * factor))
                );
                assert_eq!(active.read(cx).selected_range(), 2..6);
                assert_eq!(
                    retained.read(cx).scroll_offset(),
                    point(px(-40. * factor), px(-400. * factor))
                );
                assert_eq!(retained.read(cx).selected_range(), 1..5);
                assert_eq!(
                    app.history_scroll.0.borrow().base_handle.offset(),
                    point(px(-15.), px(-100. * factor))
                );
                let tab = &app.repository_tabs.tabs[0];
                let warm = tab.warm.as_ref().unwrap();
                assert_eq!(
                    warm.workspace
                        .history_scroll
                        .0
                        .borrow()
                        .base_handle
                        .offset(),
                    point(px(-10.), px(-200. * factor))
                );
                assert_eq!(tab.saved.history_y, -200. * factor);
                assert!(warm.workspace.history_list_layout.is_none());
                assert_eq!(
                    app.settings.interface_text_size,
                    appearance::DEFAULT_INTERFACE_TEXT_SIZE
                );
                assert_eq!(
                    app.settings.code_text_size,
                    appearance::DEFAULT_CODE_TEXT_SIZE
                );
            }
        });
    }
    for (window, app) in windows.into_iter().zip(apps) {
        cx.update(|cx| {
            window
                .update(cx, |_, window, _| window.remove_window())
                .unwrap()
        });
        let (saved, preferences) = cx.update(|cx| {
            (
                app.read(cx)
                    .repository_tabs
                    .save_completion
                    .clone()
                    .unwrap(),
                app.read(cx).preferences_writer.submit_read(|| Ok(())),
            )
        });
        saved.await.unwrap();
        preferences.await.unwrap().unwrap();
    }
    cx.executor().run_until_parked();
}

#[gpui::test]
async fn new_tab_and_latest_bookmark_survive_actual_window_close_with_full_save_queue(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::Root;
    use std::{
        cell::RefCell,
        rc::Rc,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
    };

    cx.executor().allow_parking();
    cx.executor().set_block_on_ticks(100..=100);
    let fixture = tempfile::tempdir().unwrap();
    let first = crate::views::tests::fixture_repository(fixture.path().join("first"));
    let second = crate::views::tests::fixture_repository(fixture.path().join("new-tab"));
    let first_path = first.path().canonicalize().unwrap();
    let second_path = second.path().canonicalize().unwrap();
    let save_path = isolated_session("isolated-session.json");
    let saved = Session {
        version: 1,
        active: 0,
        tabs: vec![SavedTab {
            path: SavedPath::new(&first_path),
            bookmark: Bookmark::default(),
            unresolved: false,
            git_directories: None,
        }],
        ..Default::default()
    };
    saved.clone().save_at(&save_path).unwrap();
    crate::views::tests::init_app(cx);
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let destination = save_path.clone();
    let (root_view, window_cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(first_path),
                Preferences::default(),
                saved,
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
    window_cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_repository_tab(second_path.clone(), window, cx);
        })
    });
    settle_tab_test(&app, window_cx).await;
    // Opening and accepting metadata must save both tabs even if no switch,
    // reorder, group action or later close ever occurs.
    let persisted = Session::load_at(&save_path).unwrap();
    assert_eq!(persisted.tabs.len(), 2);
    assert_eq!(persisted.tabs[persisted.active].path.path(), second_path);
    assert!(persisted.tabs[persisted.active].bookmark.query.is_empty());

    let (release, gate) = mpsc::channel();
    let (started, running) = futures::channel::oneshot::channel();
    let blocker = app.read_with(window_cx, |app, _| {
        app.preferences_writer.submit(move || {
            let _ = started.send(());
            gate.recv()?;
            Ok(())
        })
    });
    running.await.unwrap();
    let queued = app.read_with(window_cx, |app, _| {
        (0..7)
            .map(|_| app.preferences_writer.submit(|| Ok(())))
            .collect::<Vec<_>>()
    });
    let accepted = window_cx.update(|_, cx| {
        app.update(cx, |app, cx| {
            // The accepted session snapshot occupies the eighth queue slot.
            app.queue_session_snapshot(cx)
        })
    });
    let refused = app.read_with(window_cx, |app, _| app.preferences_writer.submit(|| Ok(())));
    assert!(refused.await.unwrap().is_err());
    let search = app.read_with(window_cx, |app, _| app.search.clone());
    let weak = app.downgrade();
    drop(app);
    drop(root_view);
    window_cx.update(|window, cx| {
        // The shared widget value changes immediately before the window is
        // removed. The earlier accepted snapshot does not contain it.
        search.update(cx, |input, cx| {
            input.set_value("last query before closing", window, cx)
        });
        window.open_dialog(cx, |dialog, _, _| {
            dialog.title("Open dialog during window close")
        });
        assert!(window.has_active_dialog(cx));
        window.remove_window();
    });
    window_cx.cx.update(|cx| assert!(cx.windows().is_empty()));
    assert!(
        weak.upgrade().is_none(),
        "the window and GitTurtle view must really be released"
    );
    assert!(
        Session::load_at(&save_path).unwrap().tabs[1]
            .bookmark
            .query
            .is_empty()
    );
    // Resolve the real executor from a background task during GPUI's actual
    // shutdown wait. The removed window cannot own the final completion.
    let released = Arc::new(AtomicBool::new(false));
    let during_shutdown = released.clone();
    window_cx
        .executor()
        .spawn(async move {
            release.send(()).unwrap();
            during_shutdown.store(true, Ordering::SeqCst);
        })
        .detach();
    cx.quit();
    // Shutdown steps this task only while a quit future is still pending.
    assert!(
        released.load(Ordering::SeqCst),
        "shutdown must wait on the accepted session save"
    );
    blocker.await.unwrap().unwrap();
    for response in queued {
        response.await.unwrap().unwrap();
    }
    // GPUI stops waiting after 200 ms of real time, so slow disk I/O can
    // still be writing the coalesced close snapshot when quit returns.
    accepted.await.unwrap();
    let restored = Session::load_at(&save_path).unwrap();
    assert_eq!(restored.tabs.len(), 2);
    assert_eq!(restored.tabs[restored.active].path.path(), second_path);
    assert_eq!(
        restored.tabs[restored.active].bookmark.query,
        "last query before closing"
    );
    let restored_state = State::from_session(restored);
    assert_eq!(restored_state.active_path(), Some(second_path.as_path()));
    assert_eq!(
        restored_state.tabs[restored_state.active.unwrap()]
            .saved
            .query,
        "last query before closing"
    );
}

#[gpui::test]
async fn cold_legacy_quick_source_restores_history_without_inventing_a_file_change(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let repo = crate::views::tests::fixture_repository(fixture.path().join("history"));
    let output = std::process::Command::new("git")
        .arg("-C")
        .arg(repo.path())
        .args([
            "-c",
            "user.name=Session Fixture",
            "-c",
            "user.email=session@example.invalid",
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--allow-empty",
            "-m",
            "A commit with no changed files",
        ])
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
    let selected = repo.history(1).unwrap().remove(0);
    let source_path = PathBuf::from("lfs-corrupt.glb");
    let source = FileChange {
        old_path: None,
        new_path: Some(source_path.clone()),
        old_oid: None,
        new_oid: None,
        old_mode: "000000".into(),
        new_mode: "100644".into(),
        status: gitturtle_core::ChangeStatus::Added,
    };
    let destination = isolated_session("isolated-session.json");
    let saved = Session {
        version: 1,
        tabs: vec![SavedTab {
            path: SavedPath::new(repo.path()),
            bookmark: Bookmark {
                selected_oid: Some(selected.oid.clone()),
                selection: Some(SavedCommit::new(&selected)),
                comparison: Some(SavedFile::new(&source)),
                selected_file: Some(SavedPath::new(&source_path)),
                compare: true,
                ..Default::default()
            },
            unresolved: false,
            git_directories: None,
        }],
        ..Default::default()
    };
    // Reproduce a session written by the older Quick Open path, then use
    // the production loader and cold startup rather than constructing a
    // pre-sanitized in-memory bookmark.
    std::fs::write(&destination, serde_json::to_vec(&saved).unwrap()).unwrap();
    let restored = Session::load_at(&destination).unwrap();
    crate::views::tests::init_app(cx);
    let initial = repo.path().to_owned();
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let observed = captured.clone();
    let (_, window_cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                Some(initial),
                Preferences::default(),
                restored,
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
    window_cx.read(|cx| {
        let app = app.read(cx);
        assert!(app.mode == WorkspaceMode::History);
        assert_eq!(app.commits[app.selected_commit.unwrap()].oid, selected.oid);
        assert!(app.files.is_empty(), "the selected commit has no changes");
        assert!(app.selected_file.is_none());
        assert!(app.content.is_none());
        assert!(app.repository_tabs.restoring.is_none());
        let bookmark = app.tab_bookmark(cx);
        assert!(!bookmark.compare);
        assert!(bookmark.comparison.is_none());
        assert!(bookmark.selected_file.is_none());
    });
}

#[gpui::test]
async fn startup_installs_root_before_restoring_six_tabs_and_respects_initial_path(
    cx: &mut TestAppContext,
) {
    use gpui_kit::component::Root;
    use std::{cell::RefCell, rc::Rc};

    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    let settings = preferences::settings_path().unwrap();
    // In a directory of this test process's root, never the user's settings.
    assert!(
        settings
            .parent()
            .and_then(Path::parent)
            .unwrap()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .starts_with("gitturtle-app-tests-")
    );
    let paths: Vec<_> = (0..7)
        .map(|index| fixture.path().join(format!("repository-{index}")))
        .collect();
    for path in [&paths[3], &paths[6]] {
        let repo = crate::views::tests::fixture_repository(path);
        let output = std::process::Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args([
                "-c",
                "user.name=Startup Fixture",
                "-c",
                "user.email=startup@example.invalid",
                "-c",
                "core.hooksPath=/dev/null",
                "-c",
                "commit.gpgsign=false",
                "commit",
                "--allow-empty",
                "-m",
                "Initial fixture commit",
            ])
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
    }
    crate::views::tests::init_app(cx);
    // The first initial path is the saved active repository; the second
    // represents an explicit CLI path that takes precedence over that tab.
    for initial_index in [3, 6] {
        let mut saved = Session {
            version: 1,
            active: 3,
            tabs: paths[..6]
                .iter()
                .map(|path| SavedTab {
                    path: SavedPath::new(path),
                    bookmark: Bookmark::default(),
                    unresolved: false,
                    git_directories: None,
                })
                .collect(),
            ..Default::default()
        };
        saved.tabs[3].bookmark.scope = Some((
            "Saved main scope".into(),
            SavedScope::Branch {
                name: "main".into(),
                remote: false,
            },
        ));
        let initial = paths[initial_index].clone();
        let expected = initial.canonicalize().unwrap();
        let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
        let observed = captured.clone();
        let (_, window_cx) = cx.add_window_view(move |window, cx| {
            let app = cx.new(|cx| {
                let app = GitTurtle::new(
                    Some(initial),
                    Preferences::default(),
                    saved,
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                );
                assert!(app.path.is_none(), "opening must wait for the actual Root");
                app
            });
            *captured.borrow_mut() = Some(app.clone());
            Root::new(app, window, cx)
        });
        let app = observed.borrow().as_ref().unwrap().clone();
        window_cx.executor().run_until_parked();
        window_cx.update(|window, cx| {
            assert!(!window.has_active_dialog(cx));
            app.update(cx, |app, _| {
                assert_eq!(
                    app.path.as_ref().map(|path| path.canonicalize().unwrap()),
                    Some(expected.clone())
                );
                assert_eq!(
                    app.repository_tabs.tabs.len(),
                    if initial_index == 3 { 6 } else { 7 }
                );
                assert_eq!(
                    app.scope.as_ref().map(|scope| scope.0.as_str()),
                    if initial_index == 3 {
                        Some("Saved main scope")
                    } else {
                        None
                    }
                );
            });
        });
        // Drain actual worker replies and persistence before destroying the
        // test platform; it must not receive wakes from an old executor.
        for _ in 0..8 {
            let tasks = window_cx.update(|_, cx| {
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
            window_cx.executor().run_until_parked();
        }
        window_cx.update(|_, cx| {
            app.update(cx, |app, _| {
                assert_eq!(
                    app.repository
                        .as_ref()
                        .map(|repo| repo.path().canonicalize().unwrap()),
                    Some(expected.clone())
                );
                app.automatic.reset();
                app._display_preferences_task = None;
            })
        });
        let (operations, preferences, worker) = app.read_with(window_cx, |app, _| {
            (
                app.operations.submit_read(|| Ok(())),
                app.preferences_writer.submit_read(|| Ok(())),
                app.worker.submit(Job::ReleaseHistory),
            )
        });
        operations.await.unwrap().unwrap();
        preferences.await.unwrap().unwrap();
        worker.await.unwrap().unwrap();
        window_cx.executor().run_until_parked();
    }
}

#[gpui::test]
fn shared_inputs_start_empty_for_new_tabs_and_restore_independent_warm_queries(
    cx: &mut TestAppContext,
) {
    struct Probe([Entity<InputState>; 6]);
    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Input::new(&self.0[0])
        }
    }
    cx.update(gpui_kit::init);
    let (probe, cx) = cx.add_window_view(|window, cx| {
        Probe(std::array::from_fn(|_| {
            cx.new(|cx| InputState::new(window, cx))
        }))
    });
    cx.update(|window, cx| {
        let inputs = probe.read(cx).0.clone();
        for (input, value) in inputs.iter().zip([
            "change 11000",
            "feature/",
            "src/",
            "draft-branch",
            "origin",
            "main",
        ]) {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        let first_tab = TabInputs::capture(inputs.each_ref(), window, cx);
        TabInputs::default().restore(inputs.each_ref(), window, cx);
        assert!(inputs.iter().all(|input| input.read(cx).value().is_empty()));

        // Editing the new repository must not change the retained first tab.
        inputs[0].update(cx, |input, cx| {
            input.set_value("new repository query", window, cx)
        });
        let second_tab = TabInputs::capture(inputs.each_ref(), window, cx);
        first_tab.restore(inputs.each_ref(), window, cx);
        assert_eq!(inputs[0].read(cx).value().as_ref(), "change 11000");
        assert_eq!(inputs[1].read(cx).value().as_ref(), "feature/");
        let first_tab = TabInputs::capture(inputs.each_ref(), window, cx);
        second_tab.restore(inputs.each_ref(), window, cx);
        assert_eq!(inputs[0].read(cx).value().as_ref(), "new repository query");
        assert!(
            inputs[1..]
                .iter()
                .all(|input| input.read(cx).value().is_empty())
        );
        first_tab.restore(inputs.each_ref(), window, cx);
        assert_eq!(inputs[0].read(cx).value().as_ref(), "change 11000");
    });
}

#[test]
fn reorder_and_roundtrip_keep_active_repository_and_independent_bookmarks() {
    let mut saved = session(&["/fixture/one", "/fixture/two", "/fixture/three"], 1);
    saved.tabs[0].bookmark.query = "one query".into();
    saved.tabs[1].bookmark.query = "two query".into();
    saved.tabs[1].bookmark.parent = 1;
    let mut tabs = State::from_session(saved);
    tabs.reorder(1, 0);
    tabs.reorder(2, 1);
    assert_eq!(tabs.active_path(), Some(Path::new("/fixture/two")));
    let output: Session =
        serde_json::from_slice(&serde_json::to_vec(&tabs.saved()).unwrap()).unwrap();
    assert_eq!(output.active, 0);
    assert_eq!(output.tabs[0].bookmark.query, "two query");
    assert_eq!(output.tabs[0].bookmark.parent, 1);
    assert_eq!(output.tabs[2].bookmark.query, "one query");
    assert!(tabs.tabs.iter().all(|tab| tab.warm.is_none()));
}

#[test]
fn normalization_preserves_active_identity_when_invalid_and_duplicate_entries_are_removed() {
    let mut saved = session(
        &["relative", "/fixture/one", "/fixture/one", "/fixture/two"],
        3,
    );
    saved.tabs[3].bookmark.query = "界".repeat(2000);
    saved.tabs[3].bookmark.history_y = f32::NAN;
    saved.tabs[3].bookmark.zoom = -1.;
    saved.tabs[3].bookmark.inspector_width = Some(f32::INFINITY);
    saved.normalize();
    assert_eq!(saved.tabs.len(), 2);
    assert_eq!(saved.active, 1);
    let bookmark = &saved.tabs[1].bookmark;
    assert!(bookmark.query.len() <= 4096);
    assert!(bookmark.query.chars().all(|character| character == '界'));
    assert_eq!(bookmark.history_y, 0.);
    assert_eq!(bookmark.zoom, 1.);
    assert_eq!(bookmark.inspector_width, None);
}

#[test]
fn loading_session_is_bounded_and_keeps_unavailable_repositories_for_recovery() {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("session.json");
    let unavailable = fixture.path().join("removed-worktree");
    let mut saved = session(&[], 0);
    saved.tabs.push(SavedTab {
        path: SavedPath::new(&unavailable),
        bookmark: Bookmark::default(),
        unresolved: false,
        git_directories: None,
    });
    std::fs::write(&path, serde_json::to_vec(&saved).unwrap()).unwrap();
    let loaded = Session::load_at(&path).unwrap();
    assert_eq!(loaded.tabs[0].path.path(), unavailable);
    assert!(!unavailable.exists());
    let file = std::fs::File::create(&path).unwrap();
    file.set_len(MAX_SESSION_BYTES as u64 + 1).unwrap();
    assert!(
        Session::load_at(&path)
            .unwrap_err()
            .to_string()
            .contains("exceeds")
    );
    std::fs::write(&path, br#"{"version":999}"#).unwrap();
    assert!(
        Session::load_at(&path)
            .unwrap_err()
            .to_string()
            .contains("version")
    );
}

#[test]
fn saving_a_session_preserves_corrupt_and_unsupported_restart_data() {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("session.json");
    for original in [b"{truncated".as_slice(), br#"{"version":999}"#] {
        std::fs::write(&path, original).unwrap();
        // Startup may show an empty/default view, but a later navigation
        // or quit save cannot replace the original recovery material.
        let recovered = Session::load_at(&path).unwrap_or_default();
        assert!(recovered.save_at(&path).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), original);
    }
    std::fs::remove_file(&path).unwrap();
    session(&["/fixture/one"], 0).save_at(&path).unwrap();
    session(&["/fixture/two"], 0).save_at(&path).unwrap();
    assert_eq!(
        Session::load_at(&path).unwrap().tabs[0].path.path(),
        Path::new("/fixture/two")
    );
}

#[test]
fn library_pins_and_groups_survive_closing_tabs_without_becoming_open_readers() {
    let mut saved = session(&["/fixture/one", "/fixture/two"], 0);
    saved.groups = vec!["Related projects".into()];
    saved.library = vec![LibraryEntry {
        path: SavedPath::Text("/fixture/one".into()),
        pinned: true,
        group: Some("Related projects".into()),
    }];
    let mut tabs = State::from_session(saved);
    tabs.tabs.clear();
    tabs.active = None;
    let mut restored: Session =
        serde_json::from_slice(&serde_json::to_vec(&tabs.saved()).unwrap()).unwrap();
    restored.normalize();
    assert!(restored.tabs.is_empty());
    assert_eq!(restored.groups, ["Related projects"]);
    assert!(restored.library[0].pinned);
    assert_eq!(
        restored.library[0].group.as_deref(),
        Some("Related projects")
    );
}

#[test]
fn normalization_bounds_open_tabs_library_and_group_memberships() {
    let mut saved = session(&[], 0);
    saved.tabs = (0..12)
        .map(|index| SavedTab {
            path: SavedPath::Text(format!("/fixture/{index}")),
            bookmark: Bookmark::default(),
            unresolved: false,
            git_directories: None,
        })
        .collect();
    saved.active = 11;
    saved.groups = (0..20).map(|index| format!("group-{index}")).collect();
    saved.groups.push("invalid\nname".into());
    saved.library = (0..150)
        .map(|index| LibraryEntry {
            path: SavedPath::Text(format!("/fixture/{index}")),
            pinned: true,
            group: Some("group-19".into()),
        })
        .collect();
    saved.normalize();
    assert_eq!(saved.tabs.len(), MAX_TABS);
    assert_eq!(saved.active, 0);
    assert_eq!(saved.groups.len(), MAX_GROUPS);
    assert_eq!(saved.library.len(), MAX_LIBRARY);
    assert!(saved.library.iter().all(|entry| entry.group.is_none()));
}

#[test]
fn selected_identity_outside_window_is_retained_once_without_replacing_visible_commits() {
    let target = commit("captured-selection");
    let saved = Bookmark {
        selected_oid: Some(target.oid.clone()),
        selection: Some(SavedCommit::new(&target)),
        parent: 1,
        ..Default::default()
    };
    let mut commits = vec![commit("visible-first"), commit("visible-second")];
    let mut graph = vec![graph::GraphRow::default(); 2];
    let mut retained = None;
    assert_eq!(
        restore_selected_identity(&saved, &mut commits, &mut graph, &mut retained),
        Some(2)
    );
    assert_eq!(retained, Some(2));
    assert_eq!(commits[0].oid, "visible-first");
    assert_eq!(commits[2].parents[1], "second-parent");
    assert_eq!(
        restore_selected_identity(&saved, &mut commits, &mut graph, &mut retained),
        Some(2)
    );
    assert_eq!(commits.len(), 3);
    assert_eq!(graph.len(), 3);
    let mismatched = Bookmark {
        selected_oid: Some("different".into()),
        ..saved
    };
    assert_eq!(
        restore_selected_identity(&mismatched, &mut commits, &mut graph, &mut retained),
        None
    );
    assert_eq!(commits.len(), 3);
}

#[test]
fn captured_comparison_roundtrip_preserves_each_blob_mode_parent_and_document_choice() {
    let old = PathBuf::from("before name.pdf");
    let new = PathBuf::from("after name.pdf");
    let file = FileChange {
        old_path: Some(old),
        new_path: Some(new),
        old_oid: Some("before-blob".into()),
        new_oid: Some("after-blob".into()),
        old_mode: "100644".into(),
        new_mode: "100755".into(),
        status: gitturtle_core::ChangeStatus::Renamed,
    };
    let saved = Bookmark {
        selected_oid: Some("merge".into()),
        selection: Some(SavedCommit::new(&commit("merge"))),
        comparison: Some(SavedFile::new(&file)),
        origins: [Some("parent-2".into()), Some("merge".into())],
        model: [
            Some(model_view::Bookmark {
                target: [1., 2., 3.],
                yaw: -std::f64::consts::FRAC_PI_4,
                pitch: 0.6,
                span: 42.,
                linked: false,
                wireframe: true,
            }),
            Some(model_view::Bookmark {
                target: [-1., -2., -3.],
                yaw: 1.2,
                pitch: -0.2,
                span: 13.,
                linked: false,
                wireframe: false,
            }),
        ],
        parent: 1,
        zoom: 2.5,
        text_mode: "markdown".into(),
        compare: true,
        ..Default::default()
    };
    let mut session = session(&["/fixture"], 0);
    session.tabs[0].bookmark = saved.clone();
    let mut restored: Session =
        serde_json::from_slice(&serde_json::to_vec(&session).unwrap()).unwrap();
    restored.normalize();
    let restored = &restored.tabs[0].bookmark;
    assert_eq!(restored.comparison.as_ref().unwrap().file(), file);
    assert_eq!(
        restored.selection.as_ref().unwrap().commit(),
        commit("merge")
    );
    assert_eq!(restored.origins, saved.origins);
    assert_eq!(restored.parent, 1);
    assert_eq!(restored.zoom, 2.5);
    assert_eq!(restored.text_mode, "markdown");
    assert!(restored.compare);
    assert_eq!(
        serde_json::to_value(&restored.model).unwrap(),
        serde_json::to_value(&saved.model).unwrap()
    );
}

#[test]
fn captured_added_and_deleted_comparisons_keep_their_absent_side_on_restart() {
    for added in [false, true] {
        let file = FileChange {
            old_path: (!added).then(|| PathBuf::from("model.glb")),
            new_path: added.then(|| PathBuf::from("model.glb")),
            old_oid: (!added).then(|| "deleted-blob".into()),
            new_oid: added.then(|| "added-blob".into()),
            old_mode: if added { "000000" } else { "100644" }.into(),
            new_mode: if added { "100644" } else { "000000" }.into(),
            status: if added {
                gitturtle_core::ChangeStatus::Added
            } else {
                gitturtle_core::ChangeStatus::Deleted
            },
        };
        let mut saved = session(&["/fixture"], 0);
        saved.tabs[0].bookmark = Bookmark {
            comparison: Some(SavedFile::new(&file)),
            compare: true,
            ..Default::default()
        };
        let mut restored: Session =
            serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
        restored.normalize();
        assert!(restored.tabs[0].bookmark.compare);
        assert_eq!(
            restored.tabs[0]
                .bookmark
                .comparison
                .as_ref()
                .unwrap()
                .file(),
            file
        );
    }
}

#[test]
#[cfg(unix)]
fn session_preserves_non_utf8_repository_and_comparison_paths() {
    use std::os::unix::ffi::OsStringExt;
    let path = PathBuf::from(std::ffi::OsString::from_vec(
        b"/fixture/byte-\xff\n\t".to_vec(),
    ));
    let file = FileChange {
        old_path: Some(path.clone()),
        new_path: None,
        old_oid: Some("deleted".into()),
        new_oid: None,
        old_mode: "120000".into(),
        new_mode: "000000".into(),
        status: gitturtle_core::ChangeStatus::Deleted,
    };
    let mut saved = session(&[], 0);
    saved.tabs.push(SavedTab {
        path: SavedPath::new(&path),
        bookmark: Bookmark {
            comparison: Some(SavedFile::new(&file)),
            ..Default::default()
        },
        unresolved: false,
        git_directories: None,
    });
    let mut restored: Session =
        serde_json::from_slice(&serde_json::to_vec(&saved).unwrap()).unwrap();
    restored.normalize();
    assert_eq!(restored.tabs[0].path.path(), path);
    assert_eq!(
        restored.tabs[0]
            .bookmark
            .comparison
            .as_ref()
            .unwrap()
            .file(),
        file
    );
}
