use super::*;
use crate::github::{
    self, Client, Repository,
    review::{self as model, UiTransport},
};
use core::prelude::v1::test;
use gitturtle_core::OperationControl;
use gpui_kit::component::Root;
use std::{cell::RefCell, rc::Rc, time::Duration};

#[gpui::test]
async fn native_review_keys_warm_context_and_destination_flush(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["-c", "init.templateDir=", "init", "--initial-branch=main"])
            .arg(fixture.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap()
            .status
            .success()
    );
    crate::views::tests::fixture_identity(fixture.path());
    let repo = GitRepository::open(fixture.path()).unwrap();
    let panel_repo = repo.clone();
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let output = captured.clone();
    crate::views::tests::init_app(cx);
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.page = AppPage::Repository;
            app.path = Some(repo.path().to_owned());
            app.repository = Some(repo);
            app
        });
        *output.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    cx.update(|_, cx| {
        gpui_kit::component::Theme::global_mut(cx).font_size = px(18.);
    });
    cx.simulate_resize(size(px(1000.), px(680.)));
    let app = captured.borrow().as_ref().unwrap().clone();
    let panel = cx.update(|window, cx| {
        cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                panel_repo,
                "main".into(),
                window,
                cx,
            )
        })
    });
    app.read_with(cx, |app, _| app.operations.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
    let pull = model::fixture_pull(false);
    let captured_pull = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured_pull, 1, &OperationControl::default())
        .unwrap()
        .items;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.pull = Some(pull);
            panel.review.files = files;
            panel.review.section = Section::Files;
            panel.review.show_list = false;
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        assert!(panel.read(cx).review.file_focus.is_focused(window));
    });
    cx.simulate_keystrokes("enter");
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.select_review_file(1, window, cx);
            panel.select_review_file(0, window, cx);
        })
    });
    // File preparation runs on the GPUI background executor.
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        assert_eq!(panel.read(cx).review.selected_file, Some(0));
        assert!(!panel.read(cx).review.preparing);
        assert!(!panel.read(cx).review.files[0].rows.is_empty());
        assert!(panel.read(cx).review.files[1].rows.is_empty());
        panel.update(cx, |panel, cx| {
            panel.select_review_line(3, false, window, cx)
        });
    });
    cx.simulate_keystrokes("shift-down enter");
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        let draft = panel.read(cx).review.composing.as_ref().unwrap();
        assert_eq!((draft.start_line, draft.line), (Some(2), 3));
        assert!(
            panel
                .read(cx)
                .review
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        panel.update(cx, |panel, cx| {
            panel.review.input.update(cx, |input, cx| {
                input.set_value(" Exact unfinished text before navigation\\n", window, cx);
                cx.emit(InputEvent::Change);
            });
        });
    });
    for _ in 0..3 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    let composer = cx
        .debug_bounds("github-inline-composer")
        .expect("rendered inline composer");
    // With the content running past it, the body takes the room the dialog's height cap
    // leaves it in this window: the dialog is as tall as its cap, neither shorter nor
    // taller. Its height rather than its foot, since the dialog may still be sliding in.
    let scroll = cx.read(|cx| panel.read(cx).review.body_scroll.clone());
    let viewport = scroll.bounds();
    assert!(
        scroll.max_offset().y > px(0.),
        "the content runs past the body"
    );
    let (dialog, _) = super::super::tests::dialog_frame(cx);
    let cap = cx.update(|window, _| appearance::dialog_max_height(window));
    assert!(
        (dialog.size.height - cap).abs() <= px(1.),
        "the dialog is {:?} tall, not its cap's {cap:?}",
        dialog.size.height
    );
    assert!(
        composer.size.height > px(100.) && composer.size.width > px(300.),
        "composer must retain useful native geometry"
    );
    // Its border and side padding together are the panel's text inset, as the
    // Conversations pane's are ([`super::bordered_pane`]), so its text starts there.
    let position = cx
        .debug_bounds("github-composer-position")
        .expect("the composer's position line");
    assert!(
        (position.left() - composer.left() - super::text_inset()).abs() <= px(0.25),
        "the inline composer's text {position:?} starts the panel's text inset inside \
         its frame {composer:?}"
    );
    assert!(
        composer.top() >= viewport.top() && composer.bottom() <= viewport.bottom(),
        "focused composer {composer:?} must be inside {viewport:?}"
    );
    cx.update(|window, cx| {
        panel
            .read(cx)
            .review
            .body_scroll
            .set_offset(point(px(0.), px(0.)));
        window.refresh();
    });
    for _ in 0..2 {
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.run_until_parked();
    }
    cx.read(|cx| {
        assert_eq!(
            panel.read(cx).review.body_scroll.offset().y,
            px(0.),
            "unchanged focus must not override manual scrolling"
        )
    });
    cx.update(|_, cx| assert!(panel.read(cx).deferred_draft.is_pending()));
    // This is a real InputEvent transition inside the typing quiet period.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/another-destination", window, cx);
                cx.emit(InputEvent::Change);
            })
        })
    });
    app.read_with(cx, |app, _| app.preferences_writer.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
    let saved = app
        .read_with(cx, |app, _| app.preferences_writer.submit(drafts::load))
        .await
        .unwrap()
        .unwrap();
    let stored = saved
        .into_iter()
        .find_map(|draft| match draft {
            Draft::Review(review) if review.pull == captured_pull => Some(review),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        stored.composing.as_ref().unwrap().body,
        " Exact unfinished text before navigation\\n"
    );
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.pull = Some(model::fixture_pull(false));
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.restore_review(Some(stored), window, cx);
            panel.review.section = Section::Review;
            panel.close(window, cx);
        })
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        assert!(panel.read(cx).review.section == Section::Review);
        assert_eq!(
            panel.read(cx).review.input.read(cx).value(),
            " Exact unfinished text before navigation\\n"
        );
        assert!(
            panel
                .read(cx)
                .review
                .input
                .read(cx)
                .focus_handle(cx)
                .is_focused(window)
        );
        panel.update(cx, |panel, cx| panel.close(window, cx));
    });
    let mut page = Client(UiTransport::Fixture { moved: false })
        .files(&captured_pull, 1, &OperationControl::default())
        .unwrap();
    let replacement = page.items.remove(1);
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.closed = false;
            panel.review.section = Section::Files;
            panel.receive_file_page(page);
            panel.select_review_file(0, window, cx);
            panel.receive_file_page(github::Page {
                items: vec![replacement],
                page: 2,
                has_next: false,
            });
        })
    });
    // File preparation runs on the GPUI background executor.
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            assert_eq!(panel.review.file_page, 2);
            assert_eq!(panel.review.files[0].filename, "docs/review/界面-guide.md");
            assert!(panel.review.files[0].rows.is_empty());
            assert!(!panel.review.preparing);
            assert!(panel.review.selected_file.is_none());
            panel.close(window, cx);
        })
    });
    app.read_with(cx, |app, _| app.preferences_writer.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
}
/// Source draws the supplied patch as plain text and takes the decorations the file's
/// background preparation made, read back through the handle Find masks: they reach the
/// editor whether Source opens before the preparation finishes or after it, equal Compare's
/// for the same text, follow a palette change and count in the retained bytes. A file
/// superseded before its preparation finished decorates nothing, neither its own Source
/// nor the next file's. `source_presentation_stops_at_compares_bounds` covers the bounds.

#[gpui::test]
async fn warm_reopen_retries_interrupted_local_read_and_template_payload_evicts(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["-c", "init.templateDir=", "init", "--initial-branch=main"])
            .arg(fixture.path())
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap()
            .status
            .success()
    );
    assert!(
        std::process::Command::new("git")
            .arg("-C")
            .arg(fixture.path())
            .args([
                "remote",
                "add",
                "origin",
                "https://github.com/gitturtle-fixture/held-read.git"
            ])
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap()
            .status
            .success()
    );
    crate::views::tests::fixture_identity(fixture.path());
    let repo = GitRepository::open(fixture.path()).unwrap();
    let panel_repo = repo.clone();
    let observed: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let output = observed.clone();
    crate::views::tests::init_app(cx);
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.page = AppPage::Repository;
            app.repository = Some(repo);
            app
        });
        *output.borrow_mut() = Some(app.clone());
        Root::new(app, window, cx)
    });
    let app = observed.borrow().as_ref().unwrap().clone();
    let stored = Draft::Pull(NewPull {
        repository: Repository::parse("gitturtle-fixture/held-read").unwrap(),
        title: "Recover this title".into(),
        body: "Exact stored recovery".into(),
        head: "feature".into(),
        base: "main".into(),
        draft: true,
        expected_head: None,
        expected_base: None,
    });
    let key = stored.key();
    app.read_with(cx, |app, _| {
        app.preferences_writer.submit(move || drafts::save(stored))
    })
    .await
    .unwrap()
    .unwrap();
    let (release, gate) = std::sync::mpsc::channel();
    let (started, running) = std::sync::mpsc::channel();
    let held = app.read_with(cx, |app, _| {
        app.operations.submit(move || {
            started.send(())?;
            gate.recv()?;
            Ok(())
        })
    });
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    let panel = cx.update(|window, cx| {
        cx.new(|cx| {
            Panel::new(
                Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                panel_repo.clone(),
                "main".into(),
                window,
                cx,
            )
        })
    });
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            assert!(panel.local_loading);
            assert!(!panel.local_loaded);
            panel.close(window, cx);
        })
    });
    release.send(()).unwrap();
    held.await.unwrap().unwrap();
    app.read_with(cx, |app, _| app.operations.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
    cx.read(|cx| assert!(!panel.read(cx).local_loaded));
    let (release, gate) = std::sync::mpsc::channel();
    let (started, running) = std::sync::mpsc::channel();
    let held = app.read_with(cx, |app, _| {
        app.operations.submit(move || {
            started.send(())?;
            gate.recv()?;
            Ok(())
        })
    });
    running.recv_timeout(Duration::from_secs(5)).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            assert!(panel.local_loading);
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/user-edited", window, cx)
            });
            panel.title.update(cx, |input, cx| {
                input.set_value("Unsaved edited title", window, cx)
            });
        })
    });
    release.send(()).unwrap();
    held.await.unwrap().unwrap();
    app.read_with(cx, |app, _| app.operations.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            assert!(panel.local_loaded);
            assert!(panel.saved.iter().any(|draft| draft.key() == key));
            assert_eq!(
                panel.destination.read(cx).value(),
                "gitturtle-fixture/user-edited"
            );
            assert_eq!(panel.title.read(cx).value(), "Unsaved edited title");
            panel.close(window, cx);
        })
    });
    // Each actual panel owns the maximum supported template payload. The
    // count limit alone would retain four; the payload limit must evict.
    cx.update(|window, cx| {
        let mut warm = WarmPanels::default();
        for index in 0..4 {
            let form = cx.new(|cx| {
                let mut panel = Panel::new(
                    Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                    panel_repo.clone(),
                    "main".into(),
                    window,
                    cx,
                );
                panel.closed = true;
                panel.templates = (0..32)
                    .map(|n| github::Template {
                        path: format!(".github/PULL_REQUEST_TEMPLATE/{n}.md"),
                        revision: "1".repeat(40),
                        body: "x".repeat(github::MAX_TEXT),
                    })
                    .collect();
                panel.attempts.push(drafts::Attempt {
                    completed_reply_sha256: None,
                    destination: "fixture attempt".into(),
                    outcome: "Observed result".repeat(200),
                });
                panel
            });
            let bytes = form.read(cx).retained_review_bytes(cx);
            assert!(bytes > 8 * 1024 * 1024);
            warm.retain(WarmPanel {
                owner: app.entity_id(),
                worktree: std::path::PathBuf::from(format!("logical-fixture-{index}")),
                panel: form,
                bytes,
                unsaved: false,
            });
        }
        assert_eq!(warm.0.len(), 3);
        assert_eq!(
            warm.0[0].worktree,
            std::path::PathBuf::from("logical-fixture-1")
        );
        assert!(warm.0.iter().map(|entry| entry.bytes).sum::<usize>() <= 32 * 1024 * 1024);
    });
    app.read_with(cx, |app, _| app.preferences_writer.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
}

fn review_panel(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut gpui_kit::VisualTestContext,
) {
    review_panel_styled(cx, |root| root)
}

/// [`review_panel`] with the window's root styled by `style`.
fn review_panel_styled(
    cx: &mut TestAppContext,
    style: impl FnOnce(Root) -> Root + 'static,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut gpui_kit::VisualTestContext,
) {
    cx.executor().allow_parking();
    let fixture = tempfile::tempdir().unwrap();
    assert!(
        std::process::Command::new("git")
            .args(["-c", "init.templateDir=", "init", "--initial-branch=main"])
            .arg(fixture.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap()
            .status
            .success()
    );
    crate::views::tests::fixture_identity(fixture.path());
    let repo = GitRepository::open(fixture.path()).unwrap();
    let panel_repo = repo.clone();
    let captured: Rc<RefCell<Option<Entity<GitTurtle>>>> = Default::default();
    let output = captured.clone();
    crate::views::tests::init_app(cx);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
    });
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let app = cx.new(|cx| {
            let mut app = GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            );
            app.page = AppPage::Repository;
            app.path = Some(repo.path().to_owned());
            app.repository = Some(repo);
            app
        });
        *output.borrow_mut() = Some(app.clone());
        style(Root::new(app, window, cx))
    });
    let app = captured.borrow().as_ref().unwrap().clone();
    let panel = cx.update(|window, cx| {
        cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                panel_repo,
                "main".into(),
                window,
                cx,
            )
        })
    });
    app.read_with(cx, |app, _| app.operations.drain());
    cx.run_until_parked();
    (fixture, app, panel, cx)
}

const LARGE_LINES: usize = 8_000;
fn large_file(name: &str, fill: char) -> PullFile {
    let mut patch = format!("@@ -1,{LARGE_LINES} +1,{LARGE_LINES} @@\n");
    for marker in ['-', '+'] {
        for line in 0..LARGE_LINES {
            patch.push(marker);
            patch.push_str(&format!("{line:08} "));
            patch.extend(std::iter::repeat_n(fill, 510));
            patch.push('\n');
        }
    }
    assert!(patch.len() <= github::MAX_RESPONSE && patch.len() > 8_000_000);
    PullFile {
        filename: name.into(),
        previous_filename: None,
        status: "modified".into(),
        additions: LARGE_LINES as u32,
        deletions: LARGE_LINES as u32,
        patch: Some(patch.into()),
        rows: Vec::new(),
        unavailable: None,
    }
}

/// The UI-thread time of `select_review_file` between two files whose patches are just
/// under the 8 MiB response bound: after the previous file finished preparing, and while it
/// is still preparing. Only the handler is timed; preparation runs untimed between samples.
#[gpui::test]
#[ignore = "Opt-in release benchmark: set GITTURTLE_REVIEW_SELECT_BENCH_OUTPUT and run with --release --ignored"]
async fn select_review_file_release_benchmark(cx: &mut TestAppContext) {
    const WARMUPS: usize = 5;
    const SAMPLES: usize = 60;
    assert!(
        !std::hint::black_box(cfg!(debug_assertions)),
        "performance evidence requires --release"
    );
    let output = std::env::var_os("GITTURTLE_REVIEW_SELECT_BENCH_OUTPUT")
        .expect("the runner supplies the result destination");
    let (_fixture, app, panel, cx) = review_panel(cx);
    let first = large_file("src/first.rs", 'a');
    let patch_bytes = first.patch.as_deref().map_or(0, str::len);
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.review.files = vec![first, large_file("src/second.rs", 'b')];
            panel.review.section = Section::Files;
        })
    });
    let select = |index: usize, cx: &mut gpui_kit::VisualTestContext| {
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                let started = std::time::Instant::now();
                panel.select_review_file(index, window, cx);
                started.elapsed().as_secs_f64() * 1000.
            })
        })
    };
    let mut series = Vec::new();
    for (name, prepared) in [("after_preparation", true), ("while_preparing", false)] {
        select(0, cx);
        cx.run_until_parked();
        let mut samples = Vec::new();
        for attempt in 0..WARMUPS + SAMPLES {
            let index = (attempt + 1) % 2;
            let milliseconds = select(index, cx);
            if prepared {
                cx.run_until_parked();
                cx.read(|cx| {
                    let review = &panel.read(cx).review;
                    assert!(!review.preparing);
                    assert_eq!(review.files[index].rows.len(), 2 * LARGE_LINES + 1);
                });
            } else {
                cx.read(|cx| assert!(panel.read(cx).review.preparing));
            }
            if attempt >= WARMUPS {
                samples.push(milliseconds);
            }
        }
        cx.run_until_parked();
        series.push(serde_json::json!({"name": name, "milliseconds": samples}));
    }
    let result = serde_json::json!({
        "schema": 1,
        "warmups_per_series": WARMUPS,
        "samples_per_series": SAMPLES,
        "patch_bytes": patch_bytes,
        "rows_per_file": 2 * LARGE_LINES + 1,
        "boundary": "One `select_review_file` call on the UI thread, from before the call to its return; excludes GPUI's effect flush, rendering and the background preparation.",
        "series": series,
    });
    std::fs::write(output, serde_json::to_vec_pretty(&result).unwrap()).unwrap();
    app.read_with(cx, |app, _| app.preferences_writer.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.run_until_parked();
}

/// The focus sweep (`focus_ring::sweep`) over the panel on the offline
/// fixture, at the default and the largest interface size: its pull
/// request list, then a pull request's Overview with the first page of
/// its conversations, as the native review loads it, its Files with the
/// first file's patch open, and its Review. Tab shows every stop whole:
/// the conversations pane fits inside the body, and the conversation list
/// scrolls to the actions Tab moves onto. Review's first stop once drew
/// no ring at 18 pt, with a frame drawn before the walk too: a long draft
/// status pushed Review submission… past the panel's right edge, so the
/// product, not the walk, was at fault
/// (`github_view::tests::the_draft_status_gives_way_to_review_submission`).
#[gpui::test]
async fn the_panel_draws_a_whole_ring_at_every_stop(cx: &mut TestAppContext) {
    use crate::focus_ring::sweep;
    let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
    sweep::prepare(&app, cx);
    let repo = cx.read(|cx| app.read(cx).repository.clone().unwrap());
    let panel = cx.update(|window, cx| {
        cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        })
    });
    app.read_with(cx, |app, _| app.operations.submit(|| Ok(())))
        .await
        .unwrap()
        .unwrap();
    cx.executor().run_until_parked();
    let pull = model::fixture_pull(false);
    let captured = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let files = Client(UiTransport::Fixture { moved: false })
        .files(&captured, 1, &OperationControl::default())
        .unwrap()
        .items;
    let threads = Client(UiTransport::Fixture { moved: false })
        .review_threads(&captured, None, &OperationControl::default())
        .unwrap();
    assert!(
        !threads.items.is_empty(),
        "the fixture's first page of conversations"
    );
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.rows = vec![pull.clone()];
            panel.review.fixture = true;
            panel.account = Some("offline-reviewer".into());
            panel.receive_threads(threads, None);
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
    });
    cx.executor().run_until_parked();
    let mut failures = Vec::new();
    for interface in sweep::SIZES {
        sweep::interface_size(cx, interface);
        // Each change of view moves focus as the panel's own transitions
        // do, so no walk starts on a pane the panel no longer draws.
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.pull = None;
                panel.review.show_list = true;
                panel.focus_visible_section(window, cx);
                cx.notify();
            })
        });
        cx.executor().run_until_parked();
        sweep::walk(
            &app,
            cx,
            "the GitHub panel's list",
            interface,
            &mut failures,
        );
        for (section, name) in [
            (Section::Overview, "the GitHub panel's Overview"),
            (Section::Files, "the GitHub panel's Files"),
            (Section::Review, "the GitHub panel's Review"),
        ] {
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.pull = Some(pull.clone());
                    panel.review.files = files.clone();
                    panel.review.section = section;
                    panel.review.show_list = false;
                    if section == Section::Files {
                        panel.select_review_file(0, window, cx);
                    }
                    panel.focus_visible_section(window, cx);
                    cx.notify();
                })
            });
            cx.executor().run_until_parked();
            sweep::walk(&app, cx, name, interface, &mut failures);
        }
    }
    sweep::assert_whole(failures);
}

/// Changes' range hint, laid out in a box swept from 461 px down to its widest run at 13
/// and 18 pt, breaks only between whole words: no line starts with a phrase's "·" and no
/// key name breaks across two lines, its lines read as its text does inside the box, and
/// its accessible text is the whole hint. Where only a phrase's trailing space ran past the
/// line, the "·" before it wrapped onto a line of its own, and where the second phrase
/// wrapped, GPUI broke "Shift+Down" before its "+" (review of FU30-D2).
#[gpui::test]
fn the_range_hint_keeps_its_key_names_and_separators_whole(cx: &mut TestAppContext) {
    let keys = [
        shortcuts::SHIFT_CLICK.to_owned(),
        shortcuts::key_label("shift-up"),
        shortcuts::key_label("shift-down"),
        shortcuts::ENTER.to_owned(),
    ];
    let runs: Vec<SharedString> = crate::phrase_runs(&range_hint())
        .into_iter()
        .flat_map(|phrase| phrase.runs)
        .collect();
    crate::phrase_tests::sweep(
        cx,
        ("github-range-hint", "github-range-hint"),
        &range_hint(),
        &keys,
        move |window| crate::phrase_tests::widest(&runs, appearance::ui_text(12.), window),
        || super::super::phrases("github-range-hint", range_hint()).into_any_element(),
    );
}
