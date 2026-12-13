use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

fn entered_fields() -> DraftFields {
    DraftFields {
        title: "Keep this title".into(),
        body: "Exact body\r\n  with spaces and café\n".into(),
        head: "topic/branch".into(),
        base: "main".into(),
    }
}

#[test]
fn destination_typing_persists_only_settled_draft_and_preserves_prior_destinations() {
    use std::{
        collections::HashMap,
        sync::{Arc, Mutex},
    };

    let executor = operations::SerialExecutor::new("github-deferred-draft-test");
    let saver = commit_drafts::CoalescingSaver::default();
    let stored = Arc::new(Mutex::new(HashMap::<String, Draft>::new()));
    let persist = |draft: Draft| {
        let output = stored.clone();
        // Deliberately drop the UI reply: accepted writes must survive it.
        let _ = saver.queue_with(&executor, draft.key(), draft, move |batch| {
            output.lock().unwrap().extend(batch.clone());
            Ok(())
        });
        futures::executor::block_on(executor.submit(|| Ok(())))
            .unwrap()
            .unwrap();
    };
    let capture = |destination: &str| {
        capture_draft(
            destination,
            true,
            true,
            ReviewEvent::Comment,
            None,
            entered_fields(),
        )
        .unwrap()
    };
    let previous = capture("gitturtle-fixture/previous");
    let previous_key = previous.key();
    persist(previous);

    let mut deferred = DeferredDraft::default();
    let mut old_ticket = None;
    let destination = "milestone-qa";
    for end in 1..=destination.len() {
        let ticket = deferred.replace(capture(&format!(
            "gitturtle-fixture/{}",
            &destination[..end],
        )));
        if let Some(old) = old_ticket {
            assert!(
                deferred.take(old).is_none(),
                "superseded timer published a prefix"
            );
        }
        old_ticket = Some(ticket);
        assert_eq!(stored.lock().unwrap().len(), 1);
    }
    assert_eq!(
        finished_save_status(
            Ok(capture("gitturtle-fixture/milestone-qa")),
            deferred.is_pending(),
            true,
        ),
        "Saving local draft…",
        "an earlier successful save must not mark a pending edit saved",
    );
    let final_draft = deferred.take(old_ticket.unwrap()).unwrap();
    let final_key = final_draft.key();
    persist(final_draft);
    assert!(!deferred.is_pending());
    let saved = stored.lock().unwrap();
    assert_eq!(
        saved.len(),
        2,
        "intermediate destinations must not consume recovery slots"
    );
    assert!(saved.contains_key(&previous_key));
    let Draft::Pull(final_draft) = &saved[&final_key] else {
        unreachable!()
    };
    assert_eq!(
        final_draft.repository.label(),
        "gitturtle-fixture/milestone-qa"
    );
    assert_eq!(final_draft.title, entered_fields().title);
    assert_eq!(final_draft.body, entered_fields().body);
}

#[test]
fn correcting_destination_captures_existing_text_and_distinguishes_missing_selection() {
    let fields = entered_fields();
    let capture = |destination, creating| {
        capture_draft(
            destination,
            creating,
            true,
            ReviewEvent::Comment,
            None,
            fields.clone(),
        )
    };
    for invalid in ["", "invalid destination", "owner"] {
        assert_eq!(capture(invalid, true).unwrap_err(), DraftIssue::Destination);
    }
    assert_eq!(
        capture("invalid destination", false).unwrap_err(),
        DraftIssue::Selection
    );
    assert_eq!(
        capture("fixture/repository", false).unwrap_err(),
        DraftIssue::Selection
    );
    let Draft::Pull(corrected) = capture("fixture/repository", true).unwrap() else {
        panic!("create form produces a pull request draft");
    };
    assert_eq!(corrected.repository.label(), "fixture/repository");
    assert_eq!(corrected.title, fields.title);
    assert_eq!(corrected.body, fields.body);
    assert_eq!(corrected.head, fields.head);
    assert_eq!(corrected.base, fields.base);
    assert!(corrected.draft);
    assert_eq!(corrected.expected_head, None);
    assert_eq!(corrected.expected_base, None);
}

#[test]
fn save_completion_keeps_invalid_destination_and_failed_storage_unsaved() {
    assert_eq!(
        finished_save_status(Err(DraftIssue::Destination), false, true),
        DraftIssue::Destination.save_message(),
    );
    let capture = || {
        capture_draft(
            "fixture/repository",
            true,
            true,
            ReviewEvent::Comment,
            None,
            entered_fields(),
        )
    };
    assert_eq!(
        finished_save_status(capture(), true, true),
        "Saving local draft…"
    );
    assert_eq!(
        finished_save_status(capture(), false, true),
        "Draft saved locally"
    );
    assert_eq!(
        finished_save_status(capture(), true, false),
        "Draft save failed — keep this window open or copy the text"
    );
}

#[test]
fn out_of_order_save_replies_cannot_replace_a_newer_failure_or_success() {
    let capture = || {
        capture_draft(
            "fixture/repository",
            true,
            true,
            ReviewEvent::Comment,
            None,
            entered_fields(),
        )
    };
    let mut status = SharedString::default();
    // The failing saver retains its unsaved batch; there is no scheduled
    // retry. An older success must not leave the form stuck on Saving.
    apply_save_completion(&mut status, 2, 2, capture(), true, false);
    let failure = status.clone();
    assert!(failure.contains("failed"));
    apply_save_completion(&mut status, 1, 2, capture(), true, true);
    assert_eq!(status, failure);

    apply_save_completion(&mut status, 3, 3, capture(), false, true);
    assert_eq!(status, "Draft saved locally");
    apply_save_completion(&mut status, 2, 3, capture(), false, false);
    assert_eq!(status, "Draft saved locally");
}

#[test]
fn shutdown_awaits_actual_coalesced_save_when_no_barrier_slot_is_available() {
    use std::sync::{Arc, Mutex, mpsc};

    let executor = operations::SerialExecutor::new("github-full-quit-queue-test");
    let (started, running) = mpsc::channel();
    let (release, gate) = mpsc::channel();
    let first = executor.submit(move || {
        started.send(())?;
        gate.recv()?;
        Ok(())
    });
    running.recv().unwrap();
    let queued: Vec<_> = (0..7).map(|_| executor.submit(|| Ok(()))).collect();
    let saver = commit_drafts::CoalescingSaver::default();
    let saved = Arc::new(Mutex::new(Vec::<String>::new()));
    let output = saved.clone();
    let capture = |body: &str| {
        let mut fields = entered_fields();
        fields.body = body.into();
        capture_draft(
            "fixture/repository",
            true,
            true,
            ReviewEvent::Comment,
            None,
            fields,
        )
        .unwrap()
    };
    let draft = capture("Before closing");
    let mut completion = None;
    let ui_reply = track_save_completion(
        &mut completion,
        saver.queue_with(&executor, draft.key(), draft, move |batch| {
            output
                .lock()
                .unwrap()
                .extend(batch.values().map(|draft| draft.text().to_owned()));
            Ok(())
        }),
    )
    .unwrap();
    drop(ui_reply);
    assert!(
        futures::executor::block_on(executor.submit(|| Ok(())))
            .unwrap()
            .is_err(),
        "the draft occupied the eighth slot, so an extra barrier must be refused",
    );
    let final_draft = capture("Last characters before closing");
    let response = saver.queue_with(&executor, final_draft.key(), final_draft, |_| {
        panic!("the close edit must join the already accepted save")
    });
    assert!(response.is_none());
    assert!(track_save_completion(&mut completion, response).is_none());
    // The panel and its UI reply can go away; the independent completion
    // still represents the entire coalesced job, without another queue slot.
    drop(saver);
    release.send(()).unwrap();
    assert!(futures::executor::block_on(completion.unwrap()));
    assert_eq!(
        *saved.lock().unwrap(),
        vec!["Last characters before closing"]
    );
    futures::executor::block_on(first).unwrap().unwrap();
    for response in queued {
        futures::executor::block_on(response).unwrap().unwrap();
    }
}

#[gpui::test]
fn window_close_completion_survives_removed_window_until_app_shutdown(cx: &mut TestAppContext) {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };

    // Shutdown excludes tasks from its own foreground session to avoid
    // reentering App. Preference completions come from the background.
    cx.executor().set_block_on_ticks(100..=100);
    let window = cx.add_window(|_, _| gpui::Empty);
    let (complete, response) = futures::channel::oneshot::channel();
    let mut response = Some(response);
    cx.update(|cx| {
        cx.on_window_closed(move |cx, id| {
            if id == window.window_id() {
                let completion = track_save_completion(&mut None, response.take()).unwrap();
                retain_window_close_completion(completion, cx);
            }
        })
        .detach();
        window
            .update(cx, |_, window, _| window.remove_window())
            .unwrap();
        assert!(cx.windows().is_empty());
    });
    assert!(
        !complete.is_canceled(),
        "closing the window dropped its final save completion",
    );
    let waited = Arc::new(AtomicBool::new(false));
    let completed = waited.clone();
    cx.executor()
        .spawn(async move {
            complete.send(Ok(())).unwrap();
            completed.store(true, Ordering::SeqCst);
        })
        .detach();
    assert!(!waited.load(Ordering::SeqCst));
    // This executes GPUI's real shutdown observer collection and bounded
    // future wait after the window and its view have already been released.
    cx.quit();
    assert!(waited.load(Ordering::SeqCst));
}

#[gpui::test]
async fn opening_github_from_an_active_repository_update_defers_local_reads(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = repository_window(cx);
    open_panel(&app, cx).await;
    cx.update(|window, cx| {
        assert!(window.has_active_dialog(cx));
        window.close_dialog(cx);
        assert!(!window.has_active_dialog(cx));
    });
}

/// A request the panel sends holds the window's operation executor, so
/// it runs as the window's busy spell, as a write does, labelled with
/// the panel's busy line: the header's progress says what runs once the
/// spell looks busy, Changes' Refresh is refused, and a working-state
/// read asked for meanwhile, as Settings asks on its return, waits for
/// the request rather than queueing behind it, and runs as it ends. Such
/// a read once queued behind a review being sent, with nothing saying
/// why, for as long as GitHub took to answer.
#[gpui::test]
async fn a_working_read_waits_for_a_github_request_and_says_why(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, history_script, history_window_from, settle};
    use crate::workspace::{BUSY_LOOK_DELAY, refusals};
    let (fixture, app, cx) = history_window_from(cx, history_script(2, 3)).await;
    // Wide enough that the header draws the busy look's progress label.
    cx.simulate_resize(size(px(1600.), px(900.)));
    let root = fixture.path().join("narrow");
    std::fs::write(root.join("draft.txt"), "draft\n").unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    let destination = "gitturtle-fixture/native-review";
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.review.fixture = true;
            panel.account = Some("offline-reviewer".into());
            panel
                .destination
                .update(cx, |input, cx| input.set_value(destination, window, cx));
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
        panel
    });
    settle_panel(&app, cx).await;
    let entries = |cx: &mut VisualTestContext| {
        app.read_with(cx, |app, _| {
            app.work_status.as_ref().map(|status| {
                status
                    .entries
                    .iter()
                    .map(|entry| entry.path.display().to_string())
                    .collect::<Vec<_>>()
            })
        })
        .unwrap_or_default()
    };
    type Request = fn(&mut Panel, &mut Window, &mut Context<Panel>);
    let requests: [(&str, Request, &str); 2] = [
        (
            "Refresh PRs",
            |panel, window, cx| panel.refresh(1, window, cx),
            RequestKind::Load.label(),
        ),
        (
            "a review comment",
            |panel, window, cx| {
                let repository = Repository::parse("gitturtle-fixture/native-review").unwrap();
                panel.confirm = Some(Confirmation {
                    action: Action::Comment {
                        pull: github::review::fixture_pull(false).capture(repository),
                        body: "Looks right.".into(),
                    },
                    account: "offline-reviewer".into(),
                });
                panel.submit(window, cx);
            },
            RequestKind::Send.label(),
        ),
    ];
    for (index, (request, send, label)) in requests.into_iter().enumerate() {
        // The request held as a slow network holds it.
        let held = app.update(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| panel.update(cx, |panel, cx| send(panel, window, cx)));
        assert!(
            panel.read_with(cx, |panel, _| panel.pending),
            "{request} is sent"
        );
        let later = format!("later-{index}.txt");
        std::fs::write(root.join(&later), "later\n").unwrap();
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        app.read_with(cx, |app, _| {
            assert!(
                app.status_task.is_none(),
                "{request}: no read queues behind it"
            );
            assert_eq!(
                app.operation_busy,
                Some(label),
                "{request}: the window is busy"
            );
            assert!(
                app.working_read_pending(),
                "{request}: the read waits for it"
            );
        });
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        draw(cx);
        assert!(
            cx.debug_bounds("operation-progress").is_some(),
            "{request}: the header says what runs"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_shown()),
            Some(label)
        );
        assert_eq!(
            refusals::get("refresh-working").map(|refusal| refusal.announced),
            Some(true),
            "{request}: Changes' Refresh is refused"
        );
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        cx.executor().run_until_parked();
        settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(app.operation_busy, None, "{request}: it ended");
            assert_eq!(app.working_read_deferred, None, "{request}");
        });
        assert!(
            !panel.read_with(cx, |panel, _| panel.pending),
            "{request}: it answered"
        );
        assert!(
            entries(cx).contains(&later),
            "{request}: the read asked for meanwhile ran as it ended"
        );
    }
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// [`busy_fixture_panel`] with a new PR's base, `main`, holding a PR template.
async fn templated_fixture_panel(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<GitTurtle>,
    Entity<Panel>,
    &mut VisualTestContext,
) {
    const MESSAGE: &str = "Add the PR template";
    const TEMPLATE: &str = "## What changes\n";
    let script = crate::views::tests::history_script(2, 3);
    let script = format!(
        "{}commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000002 +0000\n\
         data {}\n{MESSAGE}\nM 100644 inline .github/pull_request_template.md\ndata {}\n\
         {TEMPLATE}\ndone\n",
        script.strip_suffix("done\n").expect("the script's end"),
        MESSAGE.len(),
        TEMPLATE.len(),
    );
    busy_fixture_panel_from(cx, script).await
}

/// Send pressed while a Git write runs is refused: the panel says why
/// and sends nothing, and the confirmation stays, so Send sends it once
/// the write has ended. The refusal once took the confirmation with it,
/// and the submission had to be reviewed again before it could be sent.
#[gpui::test]
async fn a_confirmation_a_git_write_refuses_stays_to_send(cx: &mut TestAppContext) {
    use crate::views::tests::{draw, settle};
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Stage all, held as a slow disk holds it.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::StageAll,
                "Staging files…",
                window,
                cx,
            )
        })
    });
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.confirm = Some(confirmed_comment());
            panel.submit(window, cx);
        })
    });
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(!panel.pending, "nothing is sent");
        assert!(panel.confirm.is_some(), "the confirmation stays");
        assert_eq!(
            panel.error.as_deref(),
            Some("Wait for the current Git operation to finish, then try again.")
        );
    });
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        Some("Staging files…"),
        "the write still runs"
    );
    assert!(cx.debug_bounds("github-confirmation").is_some());
    assert!(cx.debug_bounds("github-error").is_some(), "it says why");
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle(&app, cx).await;
    // Send again, the write ended: the confirmed comment is sent.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.submit(window, cx)));
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert!(panel.pending, "the comment is sent");
        assert!(panel.confirm.is_none(), "its confirmation goes");
        assert_eq!(panel.error, None);
    });
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        Some(RequestKind::Send.label())
    );
    assert!(cx.debug_bounds("github-confirmation").is_none());
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    panel.read_with(cx, |panel, _| {
        assert!(!panel.pending, "it answered");
        assert_eq!(panel.error, None, "the fixture accepted it");
    });
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// Each kind of request the panel sends names itself in the panel's
/// busy line and the window's operation bar, and what the busy spell
/// refuses meanwhile gives that kind's reason: Projects' tooltip, and the
/// palette's and the Linux Main Menu's rows. Connecting the account and
/// Disconnect once read "Loading your requested PR context…", and the
/// refusals said to wait for "the current Git operation". A Git write's
/// refusals still name the Git operation.
#[gpui::test]
async fn each_github_request_names_itself_and_what_refusals_wait_for(cx: &mut TestAppContext) {
    use crate::command_palette::CommandId;
    use crate::views::tests::{draw, settle};
    use crate::workspace::{BUSY_LOOK_DELAY, BUSY_REASON, refusals};
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Projects' tooltip ends with its shortcut, after any reason.
    let projects_key = crate::shortcuts::label(crate::shortcuts::ShortcutId::Projects);
    // Wide enough that the header draws the busy look's progress label,
    // and Changes, whose header has Projects, where History's root has
    // Back to Projects.
    cx.simulate_resize(size(px(1600.), px(900.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    // Once the spell looks busy: Projects' tooltip and Tags' row.
    let refusals_once_busy = |cx: &mut VisualTestContext| {
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        draw(cx);
        (
            refusals::tooltip("projects").map(|tooltip| tooltip.to_string()),
            cx.update(|window, cx| {
                app.read(cx)
                    .menu_command_reason(CommandId::Tags, window, cx)
            }),
        )
    };
    let mut labels = Vec::new();
    for kind in RequestKind::ALL {
        // The request held as a slow network holds it.
        let held = app.update(cx, |app, _| app.operations.hold());
        let sent = cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.run(
                    kind,
                    |_| Ok(()),
                    |_: anyhow::Result<()>, _, _, _| {},
                    window,
                    cx,
                )
            })
        });
        assert!(sent, "{kind:?} is sent");
        let (tooltip, palette) = refusals_once_busy(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_shown()),
            Some(kind.label()),
            "{kind:?}: the operation bar names it"
        );
        assert!(cx.debug_bounds("operation-progress").is_some());
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.request.label()),
            kind.label(),
            "{kind:?}: so does the panel's busy line"
        );
        assert!(cx.debug_bounds("github-busy").is_some());
        assert_eq!(
            tooltip,
            Some(format!(
                "Open Projects · {} · {projects_key}",
                kind.reason()
            )),
            "{kind:?}: Projects waits for it"
        );
        assert_eq!(palette, Some(kind.reason()), "{kind:?}: so does Tags");
        labels.push(kind.label());
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
        assert_eq!(app.read_with(cx, |app, _| app.operation_busy), None);
    }
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(
        labels.len(),
        RequestKind::ALL.len(),
        "each kind has its own line"
    );
    // Stage all, held: its refusals name the Git operation.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::StageAll,
                "Staging files…",
                window,
                cx,
            )
        })
    });
    let (tooltip, palette) = refusals_once_busy(cx);
    assert_eq!(
        tooltip.as_deref(),
        Some(format!("Open Projects · {BUSY_REASON} · {projects_key}").as_str())
    );
    assert_eq!(palette, Some(BUSY_REASON));
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle(&app, cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// The panel's local work, started from the panel's own callers, names
/// itself in what the busy spell refuses meanwhile: a new PR's
/// templates, read from its base in the local repository, say to wait
/// for the pull request templates, and a PR's Changes, compared there,
/// for the pull request comparison, in Projects' tooltip and the
/// palette's and the Linux Main Menu's rows. Both once said to wait for
/// "the GitHub request", which neither sends, and the templates read
/// ran as a PR context load, "Loading your requested PR context…".
#[gpui::test]
async fn the_panels_local_work_names_itself_in_what_refusals_wait_for(cx: &mut TestAppContext) {
    use crate::command_palette::CommandId;
    use crate::views::tests::{draw, settle};
    use crate::workspace::{BUSY_LOOK_DELAY, refusals};
    type Start = fn(&mut Panel, &mut Window, &mut Context<Panel>);
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Wide enough that the header draws the busy look's progress label,
    // and Changes, whose header has Projects.
    cx.simulate_resize(size(px(1600.), px(900.)));
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    let pull = local_pull(&app, cx);
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.pull = Some(pull)));
    // The templates first: the comparison, once it lands, closes the
    // panel to show its changes.
    let work: [(&str, Start, &str, &str); 2] = [
        (
            "Templates",
            Panel::load_templates,
            "Reading the PR templates locally…",
            "Wait for the pull request templates to load",
        ),
        (
            "Changes",
            Panel::changes,
            "Comparing the PR's changes locally…",
            "Wait for the pull request comparison to finish",
        ),
    ];
    for (name, start, label, reason) in work {
        // Held as a large repository holds it.
        let held = app.update(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| panel.update(cx, |panel, cx| start(panel, window, cx)));
        cx.executor().advance_clock(BUSY_LOOK_DELAY);
        draw(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_shown()),
            Some(label),
            "{name}: the operation bar names it"
        );
        assert_eq!(
            refusals::tooltip("projects").map(|tooltip| tooltip.to_string()),
            Some(format!(
                "Open Projects · {reason} · {}",
                crate::shortcuts::label(crate::shortcuts::ShortcutId::Projects)
            )),
            "{name}: Projects waits for it"
        );
        assert_eq!(
            cx.update(|window, cx| {
                app.read(cx)
                    .menu_command_reason(CommandId::Tags, window, cx)
            }),
            Some(reason),
            "{name}: so does Tags"
        );
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_busy),
            None,
            "{name} ended"
        );
    }
}

/// Connect GitHub CLI account and Disconnect GitTurtle, pressed in the
/// panel, each name themselves in the window's operation bar and the
/// panel's busy line: their own buttons choose the request's kind, which
/// a test sending each kind through `Panel::run` cannot tell. Both once
/// read "Loading your requested PR context…". Cancelled from the panel
/// before they run, neither reaches the account: the account stays and
/// the panel says it was cancelled, where Disconnect's removal once
/// ignored Cancel. A test build reaches the account's stand-in
/// (`account`), which would connect it or empty it, so a guard that
/// regressed fails here rather than reading a developer's GitHub CLI
/// token or removing their stored authorization.
#[gpui::test]
async fn connect_and_disconnect_name_themselves_from_their_buttons(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Dialogs slide in on the wall clock, which the test clock does not
    // hold; opened at rest, every frame draws the panel in place. The
    // offline fixture leaves Connect and Disconnect unavailable.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.review.fixture = false);
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    for (button, kind) in [
        ("github-connect", RequestKind::Connect),
        ("github-disconnect", RequestKind::Disconnect),
    ] {
        // Held as a slow GitHub CLI or secure store holds it.
        let held = app.update(cx, |app, _| app.operations.hold());
        click(cx, button);
        draw(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_busy),
            Some(kind.label()),
            "{button}: the operation bar names it"
        );
        assert_eq!(
            panel.read_with(cx, |panel, _| panel.request.label()),
            kind.label(),
            "{button}: so does the panel's busy line"
        );
        click(cx, "github-cancel");
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
        draw(cx);
        panel.read_with(cx, |panel, _| {
            assert!(!panel.pending, "{button}: it answered");
            assert_eq!(
                panel.account.as_deref(),
                Some("offline-reviewer"),
                "{button}: the account stays"
            );
            assert_eq!(
                (panel.error.as_deref(), panel.cancelled),
                (None, kind.cancelled(true)),
                "{button}: the panel says it was cancelled"
            );
        });
    }
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// Connect stopped by Cancel leaves the account as it was and says so: with an account
/// connected, "Cancelled · the account is unchanged", where it once said no account was
/// connected while the toolbar named the connected one; with none, that none was.
#[gpui::test]
async fn a_cancelled_connect_says_what_it_left_of_the_account(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Opened at rest, so a click lands where the last frame drew its button. The offline
    // fixture leaves Connect unavailable.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.review.fixture = false);
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    for (account, says) in [
        (
            Some("offline-reviewer"),
            "Cancelled · the account is unchanged",
        ),
        (None, "Cancelled · no account was connected"),
    ] {
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.account = account.map(str::to_owned);
                cx.notify();
            })
        });
        draw(cx);
        // Held as a slow GitHub CLI holds it, then the panel's Cancel.
        let held = app.update(cx, |app, _| app.operations.hold());
        click(cx, "github-connect");
        draw(cx);
        click(cx, "github-cancel");
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
        draw(cx);
        assert_eq!(
            panel.read_with(cx, |panel, _| (panel.account.clone(), panel.cancelled)),
            (account.map(str::to_owned), Some(says)),
            "{account:?}: the account stays and the panel says so"
        );
        assert!(
            cx.debug_bounds("github-cancelled").is_some(),
            "{account:?}: on the panel's top line"
        );
    }
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// The panel's own Cancel says what it asked for in the request's own words
/// (`RequestKind::requested`), as the operation bar's Cancel does in its tooltip: it said
/// "Your review draft is retained" while Connect, Disconnect or a comparison ran, where no
/// review draft is involved. Connect's success names the platform's store from one place
/// (`SecureStore::NAME`): it named macOS Keychain on every platform.
#[gpui::test]
async fn the_panel_says_what_its_cancel_and_connect_did(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.review.fixture = false);
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    for kind in RequestKind::ALL {
        let held = app.update(cx, |app, _| app.operations.hold());
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.run(
                    kind,
                    |_| Ok(()),
                    |_: anyhow::Result<()>, _, _, _| {},
                    window,
                    cx,
                )
            })
        });
        draw(cx);
        click(cx, "github-cancel");
        let notice = panel.read_with(cx, |panel, _| panel.notice.clone());
        assert_eq!(notice.as_deref(), Some(kind.requested()), "{kind:?}");
        if kind == RequestKind::Connect {
            // What a stopped Connect may have left, in this notice and the operation
            // bar's tooltip: macOS Keychain and the desktop keyring on Linux can hold the
            // authorization.
            for line in [notice.as_deref().unwrap_or_default(), kind.cancel().1] {
                if cfg!(any(target_os = "macos", target_os = "linux")) {
                    assert!(
                        line.ends_with(
                            "Authorization may already be stored; Disconnect removes it."
                        ),
                        "{line}"
                    );
                } else {
                    assert!(
                        line.ends_with("GitTurtle stores no authorization on this platform.")
                            && !line.contains("may already be stored"),
                        "nothing can be stored here: {line}"
                    );
                }
            }
        }
        if matches!(
            kind,
            RequestKind::Connect | RequestKind::Disconnect | RequestKind::Compare
        ) {
            assert!(
                !kind.requested().contains("review draft"),
                "{kind:?} involves no review draft"
            );
        }
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
    }

    // Connect, reaching the test build's stand-in for the account.
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    click(cx, "github-connect");
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    let notice = panel.read_with(cx, |panel, _| panel.notice.clone().unwrap_or_default());
    assert_eq!(
        notice,
        format!(
            "Connected as {}; authorization is stored in {}.",
            account::LOGIN,
            SecureStore::NAME
        )
    );
    #[cfg(target_os = "linux")]
    {
        assert_eq!(
            notice,
            format!(
                "Connected as {}; authorization is stored in your desktop keyring.",
                account::LOGIN
            )
        );
        assert!(!misnames_the_linux_store(&notice), "{notice}");
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    assert!(
        !notice.contains("Keychain"),
        "no Keychain outside macOS: {notice}"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// Disconnect reaches the account with its request's own control (`account::remove`), so
/// the panel's Cancel reaches the keyring's prompt on Linux, where a fresh control would
/// leave the prompt waiting for its two-minute bound. The stand-in records the control it
/// got; cancelling the request's control then shows there.
#[gpui::test]
async fn disconnect_reaches_the_account_with_its_own_cancel(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.review.fixture = false);
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    // Held, so the request's control can be read before the removal runs.
    let held = app.update(cx, |app, _| app.operations.hold());
    click(cx, "github-disconnect");
    draw(cx);
    let control = panel
        .read_with(cx, |panel, _| panel.control.clone())
        .expect("Disconnect runs with its own control");
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    panel.read_with(cx, |panel, _| {
        assert_eq!(
            (panel.account.as_deref(), panel.error.as_deref()),
            (None, None),
            "the stand-in emptied the store"
        );
    });
    let got = account::removed_with();
    assert_eq!(got.len(), 1, "Disconnect reached the stand-in once");
    assert!(
        !got[0].is_cancelled(),
        "nothing cancelled the removal's control"
    );
    control.cancel();
    assert!(
        got[0].is_cancelled(),
        "the removal got the request's own control, which its Cancel reaches"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// What the panel shows and names for assistive technology through Connect, Disconnect
/// and a failed stored read (Refresh PRs, which a test build refuses for want of a stored
/// account, where a locked or missing keyring refuses it with its own line) names the
/// store from one place and, on Linux, never Keychain, encryption or secure storage:
/// every label the window wrote, and the names, values and descriptions of the panel's
/// lines. A test build's panel reaches no token; the keyring's own messages, in the forms
/// the panel shows them, carry none
/// (`secret_service::tests::an_accounts_life_in_the_keyring_shows_its_token_nowhere`).
#[gpui::test]
async fn the_account_pane_names_only_the_desktop_keyring(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::native_accessibility::written;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.review.fixture = false);
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    let mut texts = Vec::new();
    for step in ["connect", "disconnect", "refresh"] {
        match step {
            "connect" => click(cx, "github-connect"),
            "disconnect" => click(cx, "github-disconnect"),
            _ => cx.update(|window, cx| panel.update(cx, |panel, cx| panel.refresh(1, window, cx))),
        }
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
        written::forget();
        draw(cx);
        draw(cx);
        let (notice, error) =
            panel.read_with(cx, |panel, _| (panel.notice.clone(), panel.error.clone()));
        match step {
            "connect" => assert_eq!(
                notice,
                Some(format!(
                    "Connected as {}; authorization is stored in {}.",
                    account::LOGIN,
                    SecureStore::NAME
                ))
            ),
            "disconnect" => assert!(
                notice
                    .as_deref()
                    .is_some_and(|notice| notice.starts_with("GitTurtle authorization removed.")),
                "{notice:?}"
            ),
            _ => assert!(
                error
                    .as_deref()
                    .is_some_and(|error| error.starts_with("A test build has no GitHub account")),
                "the stored read failed: {error:?}"
            ),
        }
        texts.extend(notice.into_iter().chain(error));
        for (_, name) in written::labels() {
            texts.extend(name);
        }
        for id in ["github-notice", "github-error", "github-connection-help"] {
            if let Some(line) = written::get(id) {
                let node = line.node;
                texts.extend(
                    [node.label(), node.value(), node.description()]
                        .into_iter()
                        .flatten()
                        .map(str::to_owned),
                );
            }
        }
    }
    assert!(
        texts.iter().any(|text| text.contains(SecureStore::NAME)),
        "the panel names its store: {texts:?}"
    );
    #[cfg(target_os = "linux")]
    for text in &texts {
        assert!(!misnames_the_linux_store(text), "{text}");
    }
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// While a request of the panel runs, the operation bar's Cancel, labelled
/// or as its icon, is named after what it cancels and its tooltip says
/// what stops, from the request's kind (`RequestKind::cancel`): it was
/// named "Cancel the running Git operation" and said it stopped "Git and
/// its child processes" while the panel connected an account. A Git
/// write's Cancel still names the Git operation. A new PR's templates,
/// read in the local repository, stop at the bar's Cancel, as its name
/// says: none shows and the panel says the read was cancelled, where the
/// read once ran to its end and showed them. The fixture's base holds a
/// template, which the read finds uncancelled: with none, a read that
/// ignored Cancel showed nothing all the same.
#[gpui::test]
async fn the_operation_bars_cancel_names_what_it_cancels(cx: &mut TestAppContext) {
    use crate::authentication::{CANCEL_LABELS, CANCEL_NAME, CANCEL_TOOLTIP};
    let (_fixture, app, panel, cx) = templated_fixture_panel(cx).await;
    // Cancel as the window would build it now, labelled or as its icon:
    // its accessible name and its tooltip.
    let cancel = |icon: bool, cx: &mut VisualTestContext| {
        let owner = app.clone();
        let node = crate::views::tests::view_node(cx, move |window, cx| {
            use gpui::Element as _;
            let button = owner
                .update(cx, |app, cx| app.operation_cancel(icon, cx))
                .expect("Cancel")
                .base(window, cx);
            let element = RenderOnce::render(button, window, cx).into_element();
            let mut node = gpui::accesskit::Node::new(element.a11y_role().expect("Cancel's role"));
            element.write_a11y_info(&mut node);
            node
        });
        let tooltip = crate::views::CONTROL_TOOLTIPS
            .with(|tooltips| tooltips.borrow().get("cancel-git-operation").cloned());
        (node.label().map(str::to_owned), tooltip)
    };
    let says = |name: &str, stops: &str, icon: bool| {
        let tooltip = if icon {
            format!("{} · {stops}", CANCEL_LABELS[0])
        } else {
            stops.to_owned()
        };
        (Some(name.to_owned()), Some(tooltip))
    };
    for kind in RequestKind::ALL {
        // The request held as a slow network holds it.
        let held = app.update(cx, |app, _| app.operations.hold());
        let sent = cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.run(
                    kind,
                    |_| Ok(()),
                    |_: anyhow::Result<()>, _, _, _| {},
                    window,
                    cx,
                )
            })
        });
        assert!(sent, "{kind:?} is sent");
        let (name, stops) = kind.cancel();
        for icon in [false, true] {
            assert_eq!(
                cancel(icon, cx),
                says(name, stops, icon),
                "{kind:?}: Cancel{} names what it cancels",
                if icon { " as its icon" } else { "" }
            );
        }
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
    }
    // A Git write's Cancel names the Git operation.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.write(
                gitturtle_core::WriteCommand::StageAll,
                "Staging files…",
                window,
                cx,
            )
        })
    });
    for icon in [false, true] {
        assert_eq!(
            cancel(icon, cx),
            says(CANCEL_NAME, CANCEL_TOOLTIP, icon),
            "a Git write"
        );
    }
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    crate::views::tests::settle(&app, cx).await;

    // The templates read finds the base's template.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.load_templates(window, cx)));
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    assert_eq!(
        panel.read_with(cx, |panel, _| panel
            .templates
            .iter()
            .map(|template| template.path.clone())
            .collect::<Vec<_>>()),
        [".github/pull_request_template.md"],
        "the base holds a template"
    );
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.templates.clear()));

    // The templates read, held, then the bar's Cancel.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.load_templates(window, cx)));
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        Some(RequestKind::Templates.label()),
        "the templates read runs as the busy spell"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.cancel_operation(window, cx)));
    assert!(
        panel.read_with(cx, |panel, _| panel
            .local_control
            .as_ref()
            .is_some_and(HistoryCancellation::is_cancelled)),
        "the bar's Cancel stops the templates read"
    );
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    assert_eq!(app.read_with(cx, |app, _| app.operation_busy), None);
    panel.read_with(cx, |panel, _| {
        assert!(panel.templates.is_empty(), "no template shows");
        assert_eq!(
            (panel.error.as_deref(), panel.cancelled),
            (None, RequestKind::Templates.cancelled(false)),
            "the panel says the read was cancelled"
        );
    });
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// The operation bar's Cancel (`GitTurtle::cancel_operation`) stops a
/// PR's Changes, as the panel's own Cancel does: the comparison reads
/// through its own cancellation, which the bar's Cancel once never
/// reached, so the comparison ran on and opened.
#[gpui::test]
async fn the_operation_bars_cancel_stops_a_prs_changes(cx: &mut TestAppContext) {
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    let pull = local_pull(&app, cx);
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.pull = Some(pull)));
    // Changes, held as a large comparison holds it, then the bar's Cancel.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.changes(window, cx)));
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_busy),
        Some(RequestKind::Compare.label()),
        "Changes runs as the busy spell"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.cancel_operation(window, cx)));
    assert!(
        panel.read_with(cx, |panel, _| panel
            .local_control
            .as_ref()
            .is_some_and(HistoryCancellation::is_cancelled)),
        "the bar's Cancel stops the comparison"
    );
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    app.read_with(cx, |app, _| {
        assert_eq!(app.operation_busy, None, "Changes ended");
        assert!(!app.revision_inspection.is_active(), "no comparison opens");
    });
    assert_eq!(
        panel.read_with(cx, |panel, _| (panel.error.clone(), panel.cancelled)),
        (None, RequestKind::Compare.cancelled(false)),
        "the panel says it did not compare, as cancelled"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// A PR's Changes stopped by Cancel, the panel's own or the operation
/// bar's, says so in the failure's place: "Cancelled", muted, a status
/// the window says politely rather than as an alert, since the person
/// asked for it, until the next request clears it as it clears a
/// failure. It once showed the failure telling the person to Fetch. A
/// failure the comparison met before the cancel reached it, as a
/// captured revision Git cannot take, still shows its error there.
#[gpui::test]
async fn a_cancelled_prs_changes_say_they_were_cancelled(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::{alerted, announced, click};
    use crate::native_accessibility::written;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Opened at rest, so a click lands where the last frame drew its button.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| panel.pull = Some(pull.clone()));
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    let line = RequestKind::Compare
        .cancelled(false)
        .expect("Changes says it was cancelled");

    // Changes, held as a large comparison holds it, then the panel's Cancel.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.changes(window, cx)));
    draw(cx);
    click(cx, "github-cancel");
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert!(
        !app.read_with(cx, |app, _| app.revision_inspection.is_active()),
        "no comparison opens"
    );
    assert_eq!(
        panel.read_with(cx, |panel, _| (panel.error.clone(), panel.cancelled)),
        (None, Some(line)),
        "it says it was cancelled, not that it failed"
    );
    assert!(cx.debug_bounds("github-error").is_none(), "no failure line");
    let cancelled = cx
        .debug_bounds("github-cancelled")
        .expect("the cancel's line");
    assert_eq!(
        written::get("github-cancelled").map(|line| line.node.role()),
        Some(Role::Status),
        "a status"
    );
    assert_eq!(
        announced(cx).map(|(_, text)| text).as_deref(),
        Some(line),
        "said politely"
    );
    assert_eq!(alerted(cx), None, "not as an alert");

    // A captured base Git cannot take fails before the bar's Cancel reaches the
    // comparison. Sending it clears the cancel's line, as it clears a failure.
    let mut broken = pull;
    broken.base.sha = String::new();
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.pull = Some(broken)));
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.changes(window, cx)));
    draw(cx);
    assert!(
        cx.debug_bounds("github-cancelled").is_none(),
        "the next request clears the cancel's line"
    );
    cx.update(|window, cx| app.update(cx, |app, cx| app.cancel_operation(window, cx)));
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.cancelled),
        None,
        "a failure is no cancel"
    );
    let failure = cx
        .debug_bounds("github-error")
        .expect("the failure it met shows");
    assert_eq!(
        failure.top(),
        cancelled.top(),
        "the cancel's line stood in the failure's place"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// The sign-in command's copy button, drawn by the panel's own view in
/// the dialog layer, reads Copied in its own bounds and restores: a copy
/// redraws the whole window, not only the view that owns its button.
#[gpui::test]
async fn the_sign_in_command_reads_copied_inside_the_panel(cx: &mut TestAppContext) {
    use crate::copy_feedback::{RESTORE_AFTER, tests::*};
    let (_fixture, app, cx) = repository_window(cx);
    // Dialogs slide in on the wall clock, which the test clock does not
    // hold: a loaded host let the panel move between the frame that
    // measured a button and the frame its press drew, and the click
    // missed. They open at rest, where every frame draws them in place.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    open_panel(&app, cx).await;
    crate::commit_message::tests::draw(cx);
    click(cx, "github-account-options");
    cx.run_until_parked();
    let bounds = |cx: &mut VisualTestContext| cx.debug_bounds("github-sign-in-help").unwrap();
    let rest = bounds(cx);
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Rest);

    click(cx, "github-sign-in-help");
    assert_eq!(
        clipboard(cx),
        "gh auth login --hostname github.com --web --skip-ssh-key"
    );
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Copied);
    assert_eq!(bounds(cx), rest);
    assert_eq!(announced(cx).unwrap().1, "Copied sign-in command");

    wait(cx, RESTORE_AFTER);
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Rest);
    assert_eq!(bounds(cx), rest);
    assert_eq!(announced(cx), None);
    cx.update(|window, cx| window.close_dialog(cx));
}

/// Escape closes the panel and focus returns to what opened it, drawn as
/// keyboard focus is drawn there: the header's Pull requests button, full
/// or compact, takes the Button ring; from the command palette, opened by
/// the shortcut or a menu's Command Palette item, the control the palette
/// opened over takes it back, and with only the window's root focused,
/// which shows nothing, History's list takes it with its accent outline.
#[gpui::test]
async fn escape_returns_visible_focus_to_what_opened_the_panel(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    cx.update(|window, cx| {
        shortcuts::bind_keys(cx);
        app.update(cx, |app, cx| app.apply_appearance(window, cx));
    });
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let focused = |cx: &mut VisualTestContext, handle: fn(&GitTurtle) -> &FocusHandle| {
        cx.update(|window, cx| handle(app.read(cx)).is_focused(window))
    };
    let full = cx.debug_bounds("pull-requests").unwrap().size.width;

    // The header's button, which a click leaves unfocused.
    for height in [980., 360.] {
        cx.simulate_resize(size(px(1480.), px(height)));
        draw(cx);
        let compact = cx.debug_bounds("pull-requests").unwrap().size.width < full;
        assert_eq!(compact, height < 980., "the {height} px header's button");
        crate::copy_feedback::tests::click(cx, "pull-requests");
        settle_panel(&app, cx).await;
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!focused(cx, |app| &app.pull_requests_focus));
        escape(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            focused(cx, |app| &app.pull_requests_focus),
            "the {height} px header's Pull requests button takes focus back"
        );
        assert!(ringed(cx, "pull-requests"), "the {height} px header's ring");
    }
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);

    // The palette, from History's list and from the window's root.
    for root in [false, true] {
        cx.update(|window, cx| {
            let focus = if root {
                app.read(cx).app_focus.clone()
            } else {
                app.read(cx).focus.clone()
            };
            window.focus(&focus, cx);
        });
        draw(cx);
        cx.dispatch_action(ShowCommandPalette);
        draw(cx);
        cx.simulate_input("GitHub pull requests");
        cx.simulate_keystrokes("enter");
        settle_panel(&app, cx).await;
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(!focused(cx, |app| &app.focus));
        escape(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert!(
            focused(cx, |app| &app.focus),
            "from the {} History's list takes focus",
            if root { "root" } else { "list" }
        );
        assert!(outlined(cx, "history-pane"), "History's accent outline");
    }
}

/// Scrolls the body so the notice's top lies at `top`, as far as the body scrolls.
fn scroll_notice_to(cx: &mut VisualTestContext, scroll: &ScrollHandle, top: Pixels) {
    let notice = cx.debug_bounds("github-notice").expect("the notice");
    let offset = (scroll.offset().y + (top - notice.top())).clamp(-scroll.max_offset().y, px(0.));
    scroll.set_offset(point(px(0.), offset));
    crate::tags::tests::draw(cx);
    crate::tags::tests::draw(cx);
}

/// Whether two rectangles in physical pixels agree to half a pixel.
fn same_rect(a: gpui::accesskit::Rect, b: gpui::accesskit::Rect) -> bool {
    [(a.x0, b.x0), (a.y0, b.y0), (a.x1, b.x1), (a.y1, b.y1)]
        .into_iter()
        .all(|(a, b)| (a - b).abs() <= 0.5)
}

/// Every node an assistive technology reaches in the window's tree as the next frame
/// writes it, through AccessKit's filter, the dialog's own node added for the dialog.
fn reachable_nodes(cx: &mut VisualTestContext) -> Vec<native_accessibility::Reachable> {
    use crate::native_accessibility::{reachable, written};
    written::forget();
    crate::tags::tests::draw(cx);
    let size = cx.update(|window, _| window.viewport_size());
    let window = physical_rect(cx, Bounds::new(point(px(0.), px(0.)), size));
    let tree = written::Assembly::default()
        .node("dialog", gpui::accesskit::Node::new(Role::Dialog), None)
        .everything(Some("dialog"))
        .tree(window, None);
    reachable(tree)
}

/// The panel's notice, a status, reports the part of itself the panel's scrolling body
/// draws, one pixel inside the body at its fold where the body draws less than a pixel of
/// it, and where the body draws none of it, its layout: where it lies. It reported its
/// layout where the body cut it, so at 18 pt in a 461 × 490 window AT-SPI gave a notice
/// the fold cut y 569–731, over Back to repository; then an empty rectangle on the body's
/// edge where the body drew none of it, which AccessKit keeps as the child past the fold
/// and AT-SPI reported 0 px tall at y 557; then, half a pixel above the fold, its layout
/// over Back to repository again, showing. On Linux the notice the body draws none of is
/// visible but not showing on AT-SPI, at the extents of its layout, and one it draws some
/// of shows: reported where it lies and showing, it read as shown over Back to repository.
#[gpui::test]
async fn the_notice_reports_the_part_the_panel_draws(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    // The notice's node, the part of the body the window draws and the notice's layout,
    // as the next frame writes them.
    let measure = |cx: &mut VisualTestContext| {
        written::forget();
        crate::tags::tests::draw(cx);
        let body = native_accessibility::clipping_node("github-panel")
            .expect("the body clips what it holds")
            .bounds()
            .expect("bounds");
        let node = written::get("github-notice")
            .expect("the notice writes its node")
            .node;
        assert_eq!(node.role(), Role::Status);
        let layout = cx.debug_bounds("github-notice").expect("the notice");
        (
            node.bounds().expect("bounds"),
            body,
            physical_rect(cx, layout),
        )
    };
    let mut cut = 0;
    for sizes in [(13, 461., 490.), (18, 461., 490.), (13, 1480., 980.)] {
        let (interface, width, height) = sizes;
        let at = format!("{interface} pt in {width} × {height}");
        open_notice_panel(&app, &panel, sizes, cx).await;
        let scale = pixel(cx);
        let (notice, body, layout) = measure(cx);
        let (top, bottom) = (layout.y0.max(body.y0), layout.y1.min(body.y1));
        #[cfg(target_os = "linux")]
        {
            use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
            use accesskit_atspi_common::State;
            let found = reached(next_frame(cx));
            // The notice's own node, not the window's announcement of it,
            // which the test's tree records without bounds.
            let shown = found
                .iter()
                .find(|found| {
                    found.name == OFFLINE && found.extents != accesskit_atspi_common::Rect::INVALID
                })
                .unwrap_or_else(|| panic!("{at}: AT-SPI reaches the notice"));
            assert_eq!(
                (shown.extents.y, shown.extents.y + shown.extents.height),
                (notice.y0 as i32, notice.y1 as i32),
                "{at}: AT-SPI reports the notice at its node's bounds"
            );
            assert_eq!(
                (
                    shown.state.contains(State::Visible),
                    shown.state.contains(State::Showing)
                ),
                (true, bottom > top),
                "{at}: the notice is visible, and shows only where the body draws it: {:?}",
                shown.state
            );
        }
        if bottom - top >= scale {
            assert!(
                (notice.y0 - top).abs() <= 0.5 && (notice.y1 - bottom).abs() <= 0.5,
                "{at}: the notice reports {notice:?}, not the part of it the body draws, \
                 {top}–{bottom}"
            );
        } else if bottom > top {
            assert!(
                (notice.y1 - notice.y0 - scale).abs() <= 0.01
                    && notice.y0 >= body.y0 - 0.01
                    && notice.y1 <= body.y1 + 0.01,
                "{at}: the notice the body draws less than a pixel of reports {notice:?}, \
                 not one pixel inside the body"
            );
        } else {
            assert!(
                same_rect(notice, layout),
                "{at}: the notice the body draws none of reports {notice:?}, not where it \
                 lies, {layout:?}"
            );
        }
        if layout.y0 >= body.y1 {
            // Below the fold. Scrolled so the fold cuts it 10 px below its top, it reports
            // those 10 px, while its layout runs on past the fold.
            let fold = px((body.y1 / scale) as f32);
            scroll_notice_to(cx, &scroll, fold - px(10.));
            let (notice, body, layout) = measure(cx);
            assert!(
                layout.y1 > body.y1 + scale,
                "{at}: the fold cuts the notice"
            );
            assert!(
                (notice.y0 - layout.y0).abs() <= 0.5
                    && (notice.y1 - body.y1).abs() <= 0.5
                    && (notice.y1 - notice.y0 - 10. * scale).abs() <= 0.5,
                "{at}: the notice the fold cuts reports {notice:?}, not its 10 px above \
                 the fold at {}",
                body.y1
            );
            // Half a pixel above the fold, it reports one pixel inside the body at the
            // fold, where the body draws it, and shows; its layout runs on over Back to
            // repository.
            scroll_notice_to(cx, &scroll, fold - px(0.5));
            let (notice, body, layout) = measure(cx);
            assert!(
                layout.y0 < body.y1 && body.y1 - layout.y0 < scale,
                "{at}: the body draws less than a pixel of the notice {layout:?}, above its \
                 fold at {}",
                body.y1
            );
            assert!(
                (notice.y0 - (body.y1 - scale)).abs() <= 0.01
                    && (notice.y1 - body.y1).abs() <= 0.01,
                "{at}: the notice half a pixel above the fold reports {notice:?}, not one \
                 pixel inside the body at its fold, {}",
                body.y1
            );
            #[cfg(target_os = "linux")]
            {
                use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
                use accesskit_atspi_common::State;
                let found = reached(next_frame(cx));
                // The notice's own node, not the window's announcement.
                let shown = found
                    .iter()
                    .find(|found| {
                        found.name == OFFLINE
                            && found.extents != accesskit_atspi_common::Rect::INVALID
                    })
                    .unwrap_or_else(|| panic!("{at}: AT-SPI reaches the notice"));
                assert_eq!(
                    (shown.extents.y, shown.extents.y + shown.extents.height),
                    (notice.y0 as i32, notice.y1 as i32),
                    "{at}: AT-SPI reports the notice half a pixel above the fold inside the \
                     body"
                );
                assert!(
                    shown.state.contains(State::Visible | State::Showing),
                    "{at}: the notice the body draws half a pixel of shows: {:?}",
                    shown.state
                );
            }
            cut += 1;
        }
        escape(cx);
    }
    assert!(
        cut > 0,
        "the body's fold lies above the notice at some size"
    );
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// No node an assistive technology reaches in the panel reports an empty rectangle, or one
/// less than a pixel across, at 13 and 18 pt in a 461 × 490 window: with the notice, which
/// at 18 pt lies below the body's fold, the child past it that AccessKit keeps, and
/// reports where it lies; without it, where the pull request list is that child; and with
/// a failure's alert, which is announced at once as it appears. Each undrawn one reported
/// an empty rectangle on the body's edge (y 557 at 18 pt), as the pager's "Page 1 · up to
/// 50 PRs" did at 13 pt. The alert's own node is no live region: the window's alert says it.
/// The list past the fold reports a pixel beyond a corner, so no platform's filter reaches
/// its pull requests: reported at its layout, it kept #42 and #43 reachable, showing on
/// AT-SPI and activatable, though the body draws neither.
#[gpui::test]
async fn no_panel_node_reports_an_empty_rectangle(cx: &mut TestAppContext) {
    use crate::native_accessibility::written;
    const FAILURE: &str = "Could not read repository remotes and saved drafts.";
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let reach = |cx: &mut VisualTestContext, at: &str| {
        let found = reachable_nodes(cx);
        let scale = pixel(cx);
        for node in &found {
            if let Some(bounds) = node.bounds {
                assert!(
                    bounds.x1 - bounds.x0 >= scale - 0.01 && bounds.y1 - bounds.y0 >= scale - 0.01,
                    "{at}: {:?} {:?} is reached at {bounds:?}, less than a pixel across",
                    node.role,
                    node.name
                );
            }
        }
        found
    };
    // A node reached past the fold of its clipping ancestor.
    let past_fold = |node: &native_accessibility::Reachable| {
        node.bounds
            .zip(node.clip)
            .is_some_and(|(bounds, clip)| bounds.y0 >= clip.y1 - 0.01)
    };
    for sizes in [(13, 461., 490.), (18, 461., 490.)] {
        let (interface, width, height) = sizes;
        let at = format!("{interface} pt in {width} × {height}");
        cx.update(|_, cx| {
            panel.update(cx, |panel, _| {
                panel.notice = Some(OFFLINE.into());
                panel.error = None;
            })
        });
        open_notice_panel(&app, &panel, sizes, cx).await;
        let found = reach(cx, &format!("{at}, with the notice"));
        // The notice's own line, no live region, not the window's
        // announcement of it.
        let notice = found.iter().find(|node| {
            node.name.as_deref() == Some(OFFLINE) && node.live == gpui::accesskit::Live::Off
        });
        if interface == 18 {
            let notice = notice.unwrap_or_else(|| panic!("{at}: AccessKit keeps the notice"));
            assert!(
                past_fold(notice),
                "{at}: the notice reports where it lies, past the fold: {notice:?}"
            );
        }

        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.notice = None;
                if interface == 18 {
                    let pull = github::review::fixture_pull(false);
                    let mut other = pull.clone();
                    other.number = 43;
                    panel.rows = vec![pull, other];
                }
                cx.notify();
            })
        });
        let found = reach(cx, &format!("{at}, without the notice"));
        if interface == 18 {
            assert!(
                found
                    .iter()
                    .any(|node| node.role == Role::ScrollView && past_fold(node)),
                "{at}: the pull request list is kept past the fold where it lies: {found:?}"
            );
            // The body draws none of the list, which reports a pixel beyond a corner,
            // outside which its rows lie, so no platform's filter reaches a row.
            let scale = pixel(cx);
            let list = native_accessibility::clipping_node("github-pr-list")
                .and_then(|node| node.bounds())
                .expect("the list clips its rows");
            let layout = cx.debug_bounds("github-pr-list").expect("the list");
            let layout = physical_rect(cx, layout);
            assert!(
                native_accessibility::beyond_a_corner(list, layout, scale),
                "{at}: the list the body draws none of reports {list:?}, not a pixel \
                 beyond a corner of its {layout:?}"
            );
            let rows = panel.read_with(cx, |panel, _| {
                panel
                    .rows
                    .iter()
                    .map(|pull| format!("#{} · {}", pull.number, pull.title))
                    .collect::<Vec<_>>()
            });
            assert!(
                !rows.is_empty() && cx.debug_bounds("github-pr-42").is_some(),
                "{at}: the list lays out its pull requests"
            );
            for row in &rows {
                assert!(
                    !found.iter().any(|node| node.name.as_deref() == Some(row)),
                    "{at}: {row}, which the body does not draw, is out of reach: {found:?}"
                );
            }
            #[cfg(target_os = "linux")]
            {
                use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
                use accesskit_atspi_common::State;
                for node in reached(next_frame(cx))
                    .iter()
                    .filter(|node| rows.contains(&node.name))
                {
                    assert!(
                        node.state.contains(State::Visible) && !node.state.contains(State::Showing),
                        "{at}: AT-SPI reports {} showing: {:?}",
                        node.name,
                        node.state
                    );
                }
            }
            cx.update(|_, cx| panel.update(cx, |panel, _| panel.rows.clear()));
        }

        #[cfg(target_os = "linux")]
        let mut bus = {
            use crate::native_accessibility::atspi_state_tests::{Bus, next_frame};
            Bus::new(next_frame(cx))
        };
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.error = Some(FAILURE.into());
                cx.notify();
            })
        });
        // The frame that draws the failure's line, before the window's alert.
        let found = reach(cx, &format!("{at}, with a failure"));
        assert_eq!(
            written::announced("github-error"),
            None,
            "{at}: the failure's line is no live region of its own"
        );
        assert!(
            found
                .iter()
                .any(|node| node.role == Role::Status && node.name.as_deref() == Some(FAILURE)),
            "{at}: the failure's line is in reach"
        );
        crate::tags::tests::draw(cx);
        assert_eq!(
            crate::copy_feedback::tests::alerted(cx)
                .map(|(_, text)| text)
                .as_deref(),
            Some(FAILURE),
            "{at}: the window's alert says the failure"
        );
        #[cfg(target_os = "linux")]
        {
            use crate::native_accessibility::atspi_state_tests::next_frame;
            bus.update(next_frame(cx));
            assert_eq!(
                bus.announced()
                    .iter()
                    .filter(|text| *text == FAILURE)
                    .count(),
                1,
                "{at}: AT-SPI announces the failure once, from the window's alert"
            );
        }
        cx.update(|_, cx| panel.update(cx, |panel, _| panel.error = None));
        escape(cx);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// The window's announcement says the panel's notice as the panel opens with it, again as
/// it reopens with it unchanged, and as it changes, wherever the body has scrolled it:
/// Move fixture head changes it from the banner while, at 18 pt in a 461 × 490 window, it
/// lies below the fold. Scrolling the body to it announces nothing, and the notice is no
/// live region of its own. A copy button keeps reading Copied for its 1.5 s through a
/// notice, which announced as a confirmation without a button would end it at once.
#[gpui::test]
async fn the_window_announces_the_panels_notice(cx: &mut TestAppContext) {
    use crate::copy_feedback::{
        RESTORE_AFTER,
        tests::{Shows, announced, click, shows, wait},
    };
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    for sizes in [(13, 461., 490.), (18, 461., 490.)] {
        let (interface, width, height) = sizes;
        let at = format!("{interface} pt in {width} × {height}");
        cx.update(|_, cx| {
            panel.update(cx, |panel, _| {
                panel.notice = Some(OFFLINE.into());
                panel.review.fixture_moved = false;
            })
        });
        open_notice_panel(&app, &panel, sizes, cx).await;
        assert_eq!(
            announced(cx).map(|(_, text)| text).as_deref(),
            Some(OFFLINE),
            "{at}: the panel announces the notice it opens with"
        );
        assert_eq!(
            written::announced("github-notice"),
            None,
            "{at}: the notice is no live region of its own"
        );

        click(cx, "github-fixture-move");
        draw(cx);
        draw(cx);
        let (heard, notice) = announced(cx).expect("an announcement");
        assert_eq!(notice, MOVED, "{at}: the changed notice is announced");
        let body = cx.debug_bounds("github-panel").expect("the body");
        let shown = cx.debug_bounds("github-notice").expect("the notice");
        assert_eq!(
            shown.top() < body.bottom(),
            interface == 13,
            "{at}: the body draws the changed notice at 13 pt only"
        );

        scroll_notice_to(cx, &scroll, body.top());
        assert_eq!(
            announced(cx).map(|(id, _)| id),
            Some(heard.clone()),
            "{at}: scrolling the notice into view announces nothing"
        );

        // Closed until the announcement has gone, and reopened with the notice unchanged.
        escape(cx);
        wait(cx, RESTORE_AFTER);
        assert_eq!(announced(cx), None, "{at}: the announcement has gone");
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_github(window, cx)));
        settle_panel(&app, cx).await;
        draw(cx);
        draw(cx);
        let (again, notice) = announced(cx).expect("an announcement");
        assert_eq!(
            (notice.as_str(), again != heard),
            (MOVED, true),
            "{at}: the reopened panel announces its notice afresh"
        );
        escape(cx);
    }

    // A copy, then a notice.
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.notice = Some(OFFLINE.into());
            panel.review.fixture_moved = false;
        })
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    click(cx, "github-sign-in-help");
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Copied);
    click(cx, "github-fixture-move");
    draw(cx);
    draw(cx);
    assert_eq!(
        announced(cx).map(|(_, text)| text).as_deref(),
        Some(MOVED),
        "the notice is announced"
    );
    assert_eq!(
        shows(cx, "github-sign-in-help"),
        Shows::Copied,
        "the sign-in command still reads Copied"
    );
    wait(cx, RESTORE_AFTER);
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Rest);
    assert_eq!(announced(cx), None);
    escape(cx);
}

/// The window's alert says the panel's failure and refused input at once, as they appear
/// or change, wherever the body has scrolled their lines, which are no live regions of
/// their own. A failure the body draws is announced once, from the window's alert alone,
/// and drawing the panel again says nothing more. A failure landing while the body has
/// scrolled far past its line, which AccessKit's filter leaves out, was never announced.
/// A copy button keeps reading Copied for its 1.5 s through an alert. The lines are
/// statuses rather than alerts: AT-SPI reports a line becoming showing as the body
/// scrolls it into view, and Orca presents an alert, a notification there, when it does.
#[gpui::test]
async fn the_window_alerts_the_panels_failures(cx: &mut TestAppContext) {
    use crate::copy_feedback::{
        RESTORE_AFTER,
        tests::{Shows, alerted, click, shows, wait},
    };
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    const FAILURE: &str = "Could not read repository remotes and saved drafts.";
    const LATER: &str = "Conversations could not be loaded.";
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let fail = |cx: &mut VisualTestContext, error: Option<&str>| {
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.error = error.map(str::to_owned);
                cx.notify();
            })
        });
    };

    // At 13 pt in a 461 × 490 window the body draws the failure's line.
    open_notice_panel(&app, &panel, (13, 461., 490.), cx).await;
    #[cfg(target_os = "linux")]
    let mut bus = {
        use crate::native_accessibility::atspi_state_tests::{Bus, next_frame};
        Bus::new(next_frame(cx))
    };
    fail(cx, Some(FAILURE));
    draw(cx);
    draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-error").expect("the failure's line");
    assert!(
        line.top() < body.bottom() && line.bottom() > body.top(),
        "the body draws the failure's line"
    );
    let (heard, text) = alerted(cx).expect("an alert");
    assert_eq!(text, FAILURE, "the window's alert says the failure");
    assert_eq!(
        written::announced("github-error"),
        None,
        "the failure's line is no live region of its own"
    );
    assert_eq!(
        written::get("github-error").map(|line| line.node.role()),
        Some(Role::Status),
        "the failure's line is a status, no alert"
    );
    #[cfg(target_os = "linux")]
    {
        use crate::native_accessibility::atspi_state_tests::{next_frame, reached};
        use accesskit_atspi_common::Role as AtspiRole;
        let frame = next_frame(cx);
        let roles: Vec<AtspiRole> = reached(frame.clone())
            .into_iter()
            .filter(|node| node.name == FAILURE)
            .map(|node| node.role)
            .collect();
        assert!(
            roles.contains(&AtspiRole::StatusBar)
                && roles
                    .iter()
                    .filter(|role| **role == AtspiRole::Notification)
                    .count()
                    <= 1,
            "the failure's line is a status bar on AT-SPI, and only the window's alert a \
             notification, which Orca presents as it becomes showing: {roles:?}"
        );
        bus.update(frame);
        assert_eq!(
            bus.announced(),
            vec![FAILURE.to_owned()],
            "AT-SPI announces the failure once"
        );
    }
    cx.update(|_, cx| panel.update(cx, |_, cx| cx.notify()));
    draw(cx);
    draw(cx);
    assert_eq!(
        alerted(cx).map(|(id, _)| id),
        Some(heard),
        "drawing the panel again alerts nothing new"
    );
    #[cfg(target_os = "linux")]
    {
        use crate::native_accessibility::atspi_state_tests::next_frame;
        bus.update(next_frame(cx));
        assert_eq!(bus.announced(), Vec::<String>::new(), "nor on AT-SPI");
    }

    // Refused input is said at once too.
    cx.update(|_, cx| {
        panel.update(cx, |panel, cx| {
            panel.draft_issue = Some(DraftIssue::Destination);
            cx.notify();
        })
    });
    draw(cx);
    draw(cx);
    assert_eq!(
        alerted(cx).map(|(_, text)| text).as_deref(),
        Some(DraftIssue::Destination.message()),
        "the window's alert says the refused input"
    );
    assert_eq!(written::announced("github-draft-validation"), None);
    assert_eq!(
        written::get("github-draft-validation").map(|line| line.node.role()),
        Some(Role::Status),
        "the refused input's line is a status, no alert"
    );
    escape(cx);
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.error = None;
            panel.draft_issue = None;
        })
    });

    // A PR's Overview at 18 pt, the body scrolled to its end, far below the failure's line.
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(github::review::fixture_pull(false));
            panel.review.section = Section::Overview;
            panel.review.show_list = false;
        })
    });
    open_notice_panel(&app, &panel, (18, 461., 490.), cx).await;
    scroll.set_offset(point(px(0.), -scroll.max_offset().y));
    draw(cx);
    draw(cx);
    fail(cx, Some(LATER));
    let found = reachable_nodes(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx.debug_bounds("github-error").expect("the failure's line");
    assert!(
        line.bottom() < body.top(),
        "the body has scrolled past the failure's line: {line:?} above {body:?}"
    );
    assert!(
        !found
            .iter()
            .any(|node| node.bounds.is_some() && node.name.as_deref() == Some(LATER)),
        "AccessKit's filter leaves out the failure's line"
    );
    draw(cx);
    assert_eq!(
        alerted(cx).map(|(_, text)| text).as_deref(),
        Some(LATER),
        "the window's alert says the failure the body has scrolled past"
    );
    escape(cx);
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.error = None;
            panel.pull = None;
        })
    });

    // A copy, then a failure.
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    cx.run_until_parked();
    draw(cx);
    click(cx, "github-sign-in-help");
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Copied);
    fail(cx, Some(FAILURE));
    draw(cx);
    draw(cx);
    assert_eq!(alerted(cx).map(|(_, text)| text).as_deref(), Some(FAILURE));
    assert_eq!(
        shows(cx, "github-sign-in-help"),
        Shows::Copied,
        "the sign-in command still reads Copied"
    );
    wait(cx, RESTORE_AFTER);
    assert_eq!(shows(cx, "github-sign-in-help"), Shows::Rest);
    assert_eq!(alerted(cx), None);
    escape(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// While a reply is open, the failure of what was asked from its composer, or that Cancel
/// stopped it ([`Origin::Reply`]), stands in the reply's own composer, under the draft and
/// above Review reply…, where the reader writing the reply looks and where a sent reply's
/// refusal answers: beside the draft, never over it, whole in view with it wherever the
/// composer fits the body, at 13 pt in a 461 × 490 window and 18 pt in a 1,480 × 800 one.
/// The line at the panel's top, far above the conversation, is not drawn then. The window
/// says the failure once, as an alert, and the cancel politely.
#[gpui::test]
async fn a_failure_stands_in_the_reply_composer(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::{alerted, announced};
    use crate::tags::tests::draw;
    const FAILURE: &str = "The captured reply context is unavailable or changed.";
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.conversations.active = Some(target.clone());
        })
    });
    let set = |cx: &mut VisualTestContext, error: Option<&str>, cancelled| {
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                // As a request from the reply's composer answers.
                panel.origin = Origin::Reply(Box::new(target.clone()));
                panel.error = error.map(str::to_owned);
                panel.cancelled = cancelled;
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);
    };
    let beside_the_draft = |cx: &mut VisualTestContext, id: &'static str, at: &str| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        let composer = cx
            .debug_bounds("github-reply-composer")
            .expect("the reply's composer");
        let context = cx
            .debug_bounds("github-reply-context")
            .expect("the reply's context");
        let line = cx.debug_bounds(id).expect("the line");
        let draft = cx.update(|_, _| appearance::ui_size(100.));
        assert!(
            composer.top() <= line.top() && line.bottom() <= composer.bottom(),
            "{at}: {id} {line:?} stands in the composer {composer:?}"
        );
        assert!(
            line.top() >= context.bottom() + draft,
            "{at}: {id} {line:?} lies under the draft, below {context:?} by its {draft:?}"
        );
        assert!(
            body.top() <= context.bottom() && line.bottom() <= body.bottom(),
            "{at}: {id} {line:?} is whole in view with the draft below {context:?} in \
             {body:?}"
        );
        assert!(
            cx.debug_bounds("github-error").is_none()
                && cx.debug_bounds("github-cancelled").is_none(),
            "{at}: the panel's top line is not drawn"
        );
    };
    for (interface, width, height) in [(13, 461., 490.), (18, 1480., 800.)] {
        let at = format!("{interface} pt in {width} × {height}");
        open_notice_panel(&app, &panel, (interface, width, height), cx).await;
        // The reader is writing the reply.
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                // As Reply does, which reveals the draft.
                *panel.review.revealed_focus.borrow_mut() = Default::default();
                let input = panel.conversations.input.read(cx).focus_handle(cx);
                window.focus(&input, cx);
                cx.notify();
            })
        });
        draw(cx);
        draw(cx);

        set(cx, Some(FAILURE), None);
        beside_the_draft(cx, "github-reply-error", &at);
        let (heard, text) = alerted(cx).expect("an alert");
        assert_eq!(text, FAILURE, "{at}: the window says the failure");
        cx.update(|_, cx| panel.update(cx, |_, cx| cx.notify()));
        draw(cx);
        draw(cx);
        assert_eq!(
            alerted(cx).map(|(id, _)| id),
            Some(heard),
            "{at}: and says it once"
        );

        let line = RequestKind::Compare.cancelled(false);
        set(cx, None, line);
        beside_the_draft(cx, "github-reply-cancelled", &at);
        assert_eq!(
            announced(cx).map(|(_, text)| text).as_deref(),
            line,
            "{at}: the cancel is said politely"
        );
        escape(cx);
        set(cx, None, None);
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// While a reply is open, an outcome answers on the control the person touched
/// ([`Origin`]): a PR's Changes, asked for from Overview's Open captured local comparison
/// and stopped by the panel's Cancel, says it was cancelled on the panel's top line, above
/// the conversation, where every outcome once answered under the reply's draft while a
/// conversation was open; a reply's Send that is refused still answers in the reply's
/// composer, under its draft.
#[gpui::test]
async fn outcomes_answer_where_they_were_asked_for_while_a_reply_is_open(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    // Opened at rest, so a click lands where the last frame drew its button.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|window, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, cx| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.conversations.active = Some(target.clone());
            panel
                .conversations
                .input
                .update(cx, |input, cx| input.set_value("Exact reply", window, cx));
        })
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    let composer = cx
        .debug_bounds("github-reply-composer")
        .expect("the reply is open");

    // Open captured local comparison, held as a large comparison holds it, then the
    // panel's Cancel.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.changes(window, cx)));
    draw(cx);
    click(cx, "github-cancel");
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert_eq!(
        panel.read_with(cx, |panel, _| (panel.error.clone(), panel.cancelled)),
        (None, RequestKind::Compare.cancelled(false)),
        "Changes was cancelled"
    );
    let line = cx
        .debug_bounds("github-cancelled")
        .expect("the cancel answers on the panel's top line");
    assert!(
        line.bottom() <= composer.top(),
        "the line {line:?} stands above the conversation, not in the reply {composer:?}"
    );
    assert!(
        cx.debug_bounds("github-reply-cancelled").is_none(),
        "nothing answers under the draft"
    );

    // The reply's Send, refused: the fixture's head moved.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.fixture_moved = true;
            panel.confirm = Some(Confirmation {
                account: target.account.clone(),
                action: Action::Reply {
                    target: target.clone(),
                    body: "Exact reply".into(),
                },
            });
            panel.submit(window, cx);
        })
    });
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    draw(cx);
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.error.is_some()),
        "the reply is refused"
    );
    let composer = cx
        .debug_bounds("github-reply-composer")
        .expect("the reply stays open");
    let line = cx
        .debug_bounds("github-reply-error")
        .expect("the refusal answers in the reply's composer");
    assert!(
        composer.top() <= line.top() && line.bottom() <= composer.bottom(),
        "the refusal {line:?} stands in the composer {composer:?}"
    );
    assert!(
        cx.debug_bounds("github-error").is_none() && cx.debug_bounds("github-cancelled").is_none(),
        "the panel's top line is not drawn"
    );
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
}

/// A reply refused on one conversation stays that conversation's ([`Origin::Reply`]):
/// Reply on another opens its composer with nothing under its draft, and the refusal,
/// whose composer is no longer drawn, stands on the panel's top line, said once. It once
/// stood under the other conversation's draft, which no one had reviewed.
#[gpui::test]
async fn a_refused_reply_stays_with_its_conversation(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::alerted;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let open = page
        .items
        .iter()
        .filter(|thread| thread.reply_available())
        .map(|thread| thread.target.clone())
        .collect::<Vec<_>>();
    let [first, second, ..] = &open[..] else {
        panic!("two of the fixture's conversations accept a reply");
    };
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
        })
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;

    // Reply on the first, then Review reply… with nothing written: refused there.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.begin_reply(first.clone(), window, cx);
            panel.review_reply(window, cx);
        })
    });
    draw(cx);
    draw(cx);
    let refusal = panel
        .read_with(cx, |panel, _| panel.error.clone())
        .expect("an empty reply is refused");
    assert!(
        cx.debug_bounds("github-reply-error").is_some(),
        "the refusal answers in the first conversation's composer"
    );
    let (heard, text) = alerted(cx).expect("an alert");
    assert_eq!(text, refusal, "the window says the refusal");

    // Reply on the second.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.begin_reply(second.clone(), window, cx)
        })
    });
    draw(cx);
    draw(cx);
    assert_eq!(
        panel.read_with(cx, |panel, _| panel.conversations.active.clone()),
        Some(second.clone()),
        "the second conversation's composer is open"
    );
    assert!(
        cx.debug_bounds("github-reply-error").is_none()
            && cx.debug_bounds("github-reply-cancelled").is_none(),
        "nothing answers under the second conversation's draft"
    );
    assert!(
        cx.debug_bounds("github-error").is_some(),
        "the first conversation's refusal stands on the panel's top line"
    );
    assert_eq!(
        alerted(cx).map(|(id, _)| id),
        Some(heard),
        "and is said once"
    );
    escape(cx);
}

/// A Files row whose preparation fails says so on the panel's top line, though the last
/// outcome before it, a refused Review reply…, answered in the open reply's composer: no
/// request carried the preparation, so it takes none's origin. It once kept that origin
/// and stood under the reply's draft.
#[gpui::test]
async fn a_file_preparation_failure_answers_on_the_top_line(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Files;
            panel.receive_threads(page, None);
            // GitHub returned a path the panel refuses to prepare.
            panel.review.files = vec![github::review::PullFile {
                filename: "../outside".into(),
                previous_filename: None,
                status: "modified".into(),
                additions: 1,
                deletions: 0,
                patch: Some("@@ -0,0 +1 @@\n+line\n".into()),
                rows: Vec::new(),
                unavailable: None,
            }];
        })
    });
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;

    // Review reply… with nothing written: refused in the reply's composer.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.begin_reply(target.clone(), window, cx);
            panel.review_reply(window, cx);
        })
    });
    draw(cx);
    draw(cx);
    assert!(
        cx.debug_bounds("github-reply-error").is_some(),
        "the refusal answers in the reply's composer"
    );

    // The file, chosen, fails to prepare off the UI thread.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.select_review_file(0, window, cx)));
    cx.run_until_parked();
    draw(cx);
    draw(cx);
    assert_eq!(
        panel
            .read_with(cx, |panel, _| panel.error.clone())
            .as_deref(),
        Some("GitHub returned an invalid changed-file path"),
        "the preparation failed"
    );
    assert!(
        cx.debug_bounds("github-error").is_some(),
        "its failure stands on the panel's top line"
    );
    assert!(
        cx.debug_bounds("github-reply-error").is_none(),
        "nothing answers under the reply's draft"
    );
    escape(cx);
}

/// The connection pane's help says what Connect does on this platform, from whether its
/// store holds GitTurtle's authorization (`SecureStore::HOLDS`): on a Mac it saves it in
/// macOS Keychain, and on Linux in your desktop keyring, which it never calls Keychain,
/// encrypted or secure storage; elsewhere, where the store saves none, it names no storage
/// and says Connect cannot finish there. Linux once said Connect saved it in secure
/// storage, then that GitTurtle stored no authorization there.
#[gpui::test]
async fn the_connection_help_says_what_connect_keeps(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::click;
    use crate::native_accessibility::written;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    open_notice_panel(&app, &panel, (13, 1480., 980.), cx).await;
    click(cx, "github-account-options");
    draw(cx);
    draw(cx);
    let help = written::get("github-connection-help")
        .map(|line| line.node)
        .and_then(|node| node.label().or(node.value()).map(str::to_owned))
        .expect("the connection pane says what Connect does");
    assert!(
        help.starts_with("Connect uses your current GitHub CLI account"),
        "{help}"
    );
    #[cfg(target_os = "macos")]
    assert!(
        help.contains("saves GitTurtle authorization in macOS Keychain."),
        "Connect saves the authorization where it says: {help}"
    );
    #[cfg(target_os = "linux")]
    {
        assert!(
            help.contains("saves GitTurtle authorization in your desktop keyring."),
            "Connect saves the authorization where it says: {help}"
        );
        assert!(!misnames_the_linux_store(&help), "{help}");
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    {
        for storage in ["saves", "storage", "Keychain"] {
            assert!(
                !help.contains(storage),
                "no storage where nothing is stored ({storage}): {help}"
            );
        }
        assert!(
            help.contains("GitTurtle stores no authorization on this platform"),
            "it says nothing is stored: {help}"
        );
    }
    escape(cx);
}

/// While a conversation is open, the panel's top line stands above the body
/// ([`Panel::pin_top_line`]), and as it appears, changes or clears, nothing drawn in the
/// conversation moves, in the very frame it changes: a PR's Changes asked for while a reply
/// is being written, its busy row appearing, then the operation bar's Cancel and the
/// "Cancelled" line in place of the row, and the line clearing, at 18 pt in a 461 × 490
/// window, whose body is about 265 px tall, and at 13 pt in a 1,480 × 980 one. Focus stays
/// in the draft, and the body scrolled to its top shows its first row whole below the
/// line. Among the content under the toolbar, the line pushed the conversation, the draft
/// included, down by its height.
#[gpui::test]
async fn the_top_line_moves_nothing_in_an_open_conversation(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    // The conversation's rows, in the order the body draws them, and its draft's composer.
    const ROWS: [&str; 10] = [
        "github-fixture-mode",
        "github-destination",
        "github-pull-title",
        "github-branch-context",
        "github-captured-identities",
        "github-threads",
        "github-open-changes",
        "github-reply-composer",
        "github-reply-context",
        "github-recovery-toggle",
    ];
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
        })
    });
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    // Where the body places its content: its top with its scroll, which the rows lie below
    // by their places in the content.
    let placed = |scroll: &ScrollHandle| scroll.bounds().top() + scroll.offset().y;
    // `change`, then the frame that draws it, in one update, and where that frame placed
    // the body's content, read before anything the frame deferred runs. A test window draws
    // itself as an update ends, and again after what that frame deferred, so a scroll moved
    // a frame late, after a frame drawn without it, would be drawn by the time the frame's
    // bounds could be read.
    let frame = |cx: &mut VisualTestContext,
                 change: &dyn Fn(&mut Panel, &mut Window, &mut Context<Panel>)| {
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                change(panel, window, cx);
                cx.notify();
            });
            window.simulate_next_frame(cx);
            window.draw(cx).clear(cx);
            placed(&scroll)
        })
    };
    let rows = |cx: &mut VisualTestContext| {
        ROWS.map(|row| (row, cx.debug_bounds(row).expect("the row is drawn")))
    };
    let in_draft = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let input = panel.read(cx).conversations.input.read(cx).focus_handle(cx);
            input.is_focused(window)
        })
    };
    for (interface, width, height) in [(18, 461., 490.), (13, 1480., 980.)] {
        let at = format!("{interface} pt in {width} × {height}");
        // As the request that loaded the PR leaves the line: empty.
        cx.update(|_, cx| {
            panel.update(cx, |panel, _| {
                panel.notice = None;
                panel.cancelled = None;
            })
        });
        open_notice_panel(&app, &panel, (interface, width, height), cx).await;
        // Reply, written in its draft, with the body scrolled to show the draft from its
        // context line at the body's top, so the scroll has room to move either way.
        cx.update(|window, cx| {
            panel.update(cx, |panel, cx| {
                panel.begin_reply(target.clone(), window, cx);
                panel
                    .conversations
                    .input
                    .update(cx, |input, cx| input.set_value("Exact reply", window, cx));
            })
        });
        draw(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let context = cx
            .debug_bounds("github-reply-context")
            .expect("the draft's context");
        scroll.set_offset(point(
            px(0.),
            (scroll.offset().y - (context.top() - body.top()))
                .clamp(-scroll.max_offset().y, px(0.)),
        ));
        draw(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let context = cx
            .debug_bounds("github-reply-context")
            .expect("the draft's context");
        assert!(
            context.top() >= body.top() && context.bottom() <= body.bottom(),
            "{at}: the draft's context {context:?} is in view in {body:?}"
        );
        assert!(
            cx.debug_bounds("github-top-line").is_none(),
            "{at}: the line has nothing to say"
        );
        assert!(in_draft(cx), "{at}: the draft holds focus");
        let first = ROWS
            .into_iter()
            .find(|row| {
                cx.debug_bounds(row)
                    .is_some_and(|bounds| bounds.bottom() > body.top())
            })
            .expect("a row is in view");
        let still = rows(cx);
        let content = placed(&scroll);
        let in_frame = |drawn: Pixels, after: &str| {
            assert_eq!(
                drawn, content,
                "{at}: {after}, the frame placed the body's content where it was"
            );
        };
        let unmoved = |cx: &mut VisualTestContext, after: &str| {
            assert_eq!(
                rows(cx),
                still,
                "{at}: {after}, nothing in the conversation moved, its first row in view \
                 {first} included"
            );
            assert!(in_draft(cx), "{at}: {after}, focus stays in the draft");
        };

        // Open captured local comparison, held as a large comparison holds it: the line
        // appears with the busy row.
        let held = app.update(cx, |app, _| app.operations.hold());
        let drawn = frame(cx, &|panel, window, cx| panel.changes(window, cx));
        in_frame(drawn, "in the frame the busy row appears");
        assert!(
            cx.debug_bounds("github-busy").is_some(),
            "{at}: the busy row stands on the line"
        );
        unmoved(cx, "in the frame the busy row appears");

        // The operation bar's Cancel, which leaves focus where it is; the "Cancelled"
        // line replaces the busy row as the comparison answers.
        cx.update(|window, cx| app.update(cx, |app, cx| app.cancel_operation(window, cx)));
        drop(held);
        app.read_with(cx, |app, _| app.operations.drain());
        settle_panel(&app, cx).await;
        assert!(
            panel.read_with(cx, |panel, _| !panel.pending && panel.cancelled.is_some()),
            "{at}: Changes was cancelled"
        );
        // The answer lands in a task, and the window draws it as the task's update ends.
        draw(cx);
        let body = cx.debug_bounds("github-panel").expect("the body");
        let cancelled = cx
            .debug_bounds("github-cancelled")
            .unwrap_or_else(|| panic!("{at}: the cancel answers on the panel's top line"));
        assert!(
            cancelled.bottom() <= body.top() && cx.debug_bounds("github-busy").is_none(),
            "{at}: the line {cancelled:?} stands above the body {body:?}"
        );
        unmoved(cx, "in the frame the cancel answers");
        draw(cx);
        unmoved(cx, "in the frames after it");

        // The body's top, under the line, is still the body's.
        let offset = scroll.offset();
        scroll.set_offset(point(px(0.), px(0.)));
        draw(cx);
        let line = cx.debug_bounds("github-top-line").expect("the line");
        let body = cx.debug_bounds("github-panel").expect("the body");
        let top = cx.debug_bounds(ROWS[0]).expect("the body's first row");
        assert!(
            top.top() >= line.bottom() && top.top() >= body.top(),
            "{at}: scrolled to its top, the body shows its first row {top:?} below the \
             line {line:?}"
        );
        scroll.set_offset(offset);
        draw(cx);
        unmoved(cx, "scrolled back");

        // The line clears, as the next request clears it.
        let drawn = frame(cx, &|panel, _, _| panel.cancelled = None);
        in_frame(drawn, "in the frame the line clears");
        assert!(
            cx.debug_bounds("github-top-line").is_none(),
            "{at}: the line cleared"
        );
        unmoved(cx, "in the frame the line clears");
        cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
        settle_panel(&app, cx).await;
    }
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A reply closing while the panel's top line stands above the body takes the line back
/// among the content ([`Panel::unpin_top_line`]), and the conversation drawn below the
/// line stays where it was in the frame the reply closes, the body scrolled partway: for
/// a "Cancelled", for the moved-head notice and for a notice long enough that the line
/// caps it above the body, at 13 and 18 pt in a 461 × 490 window and at 13 pt in a
/// 1,000 × 680 one, where the body still overflows once the composer has gone (in a
/// 1,480 × 980 window it fits then, and the body scrolls back to its top, moving the
/// conversation as any view does whose content ends above its fold). With no
/// adjustment in that frame, the rows moved by the room the line
/// takes among the content less the height it stood above the body: the divider's pixel,
/// or all of a capped line's hidden text.
#[gpui::test]
async fn closing_a_reply_keeps_the_conversation_where_it_was(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    // Rows of the conversation below the line, above the composer that closes.
    const ROWS: [&str; 5] = [
        "github-pull-title",
        "github-branch-context",
        "github-captured-identities",
        "github-threads",
        "github-open-changes",
    ];
    let long = format!("{MOVED} {MOVED} {MOVED} {MOVED}");
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
        })
    });
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let text = panel.read_with(cx, |panel, _| panel.review.top_line_scroll.clone());
    let placed = |scroll: &ScrollHandle| scroll.bounds().top() + scroll.offset().y;
    let rows = |cx: &mut VisualTestContext| {
        ROWS.map(|row| cx.debug_bounds(row).expect("the row is drawn").top())
    };
    let mut capped = false;
    for (interface, width, height) in [(13, 461., 490.), (18, 461., 490.), (13, 1000., 680.)] {
        for (said, notice, cancelled) in [
            ("a cancel", None, RequestKind::Compare.cancelled(false)),
            ("the notice", Some(MOVED.to_owned()), None),
            ("a long notice", Some(long.clone()), None),
        ] {
            let at = format!("{said} at {interface} pt in {width} × {height}");
            cx.update(|_, cx| {
                panel.update(cx, |panel, _| {
                    panel.conversations.active = Some(target.clone());
                    panel.notice = notice.clone();
                    panel.cancelled = cancelled;
                })
            });
            open_notice_panel(&app, &panel, (interface, width, height), cx).await;
            assert!(
                cx.debug_bounds("github-top-line").is_some(),
                "{at}: the line stands above the body beside the open reply"
            );
            capped |= text.max_offset().y > px(0.);
            // The body scrolled partway: the PR's identities at its top.
            let body = cx.debug_bounds("github-panel").expect("the body");
            let identities = cx
                .debug_bounds("github-captured-identities")
                .expect("the identities");
            scroll.set_offset(point(
                px(0.),
                (scroll.offset().y - (identities.top() - body.top()))
                    .clamp(-scroll.max_offset().y, px(0.)),
            ));
            draw(cx);
            let before = rows(cx);
            let content = placed(&scroll);

            // The reply closes, and the frame that draws it.
            let closed = cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.conversations.active = None;
                    cx.notify();
                });
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                placed(&scroll)
            });
            assert!(
                cx.debug_bounds("github-top-line").is_none(),
                "{at}: the line moved back among the content"
            );
            let after = rows(cx);
            let now = placed(&scroll);
            let drawn = after.map(|top| top - now + closed);
            assert_eq!(
                drawn, before,
                "{at}: the rows {ROWS:?} stayed where they were as the reply closed \
                 (content placed at {content:?}, then {closed:?})"
            );
            cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
            settle_panel(&app, cx).await;
        }
    }
    assert!(capped, "some layout caps the long notice above the body");
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.conversations.active = None;
            panel.notice = None;
            panel.cancelled = None;
            panel.close(window, cx);
        });
        appearance::apply_text_sizes(13, 12, window, cx)
    });
}

/// Reply opened while the panel's top line says something takes the line from among the
/// content ([`Panel::flow_top_line`]): a "Cancelled" moves above the body
/// ([`Panel::pin_top_line`]), and a notice from before goes (`Panel::begin_reply`). Either
/// way the conversation drawn below the line stays where it was in the frame the reply
/// opens, the body scrolled partway, at 13 pt in a 461 × 490 window and in a 1,480 × 980
/// one. The panel once took the line above the body for a new line,
/// though its room among the content went with it, and scrolled the conversation up by
/// the line's whole height (65 px for the fixture's notice at 461 × 490).
#[gpui::test]
async fn opening_a_reply_keeps_the_conversation_where_it_was(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    // Rows of the conversation below the line, above the composer that opens.
    const ROWS: [&str; 5] = [
        "github-pull-title",
        "github-branch-context",
        "github-captured-identities",
        "github-threads",
        "github-open-changes",
    ];
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = local_pull(&app, cx);
    let identity = github::review::fixture_pull(false)
        .capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
        })
    });
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let placed = |scroll: &ScrollHandle| scroll.bounds().top() + scroll.offset().y;
    let rows = |cx: &mut VisualTestContext| {
        ROWS.map(|row| cx.debug_bounds(row).expect("the row is drawn").top())
    };
    for (interface, width, height) in [(13, 461., 490.), (13, 1480., 980.)] {
        for (said, notice, cancelled) in [
            ("the notice", Some(OFFLINE), None),
            ("a cancel", None, RequestKind::Compare.cancelled(false)),
        ] {
            let at = format!("{said} at {interface} pt in {width} × {height}");
            cx.update(|_, cx| {
                panel.update(cx, |panel, _| {
                    panel.conversations.active = None;
                    panel.notice = notice.map(str::to_owned);
                    panel.cancelled = cancelled;
                    // Reply saves the drafts and says so under the section tabs, which the
                    // status already says here, so only the line changes as it opens.
                    panel.save_status = "Saving local draft…".into();
                })
            });
            open_notice_panel(&app, &panel, (interface, width, height), cx).await;
            // The body scrolled partway: the line among the content above its top, the
            // PR's identities at it.
            let body = cx.debug_bounds("github-panel").expect("the body");
            let identities = cx
                .debug_bounds("github-captured-identities")
                .expect("the identities");
            scroll.set_offset(point(
                px(0.),
                (scroll.offset().y - (identities.top() - body.top()))
                    .clamp(-scroll.max_offset().y, px(0.)),
            ));
            draw(cx);
            assert!(
                panel.read_with(cx, |panel, _| panel.conversations.active.is_none()),
                "{at}: no reply is open"
            );
            let before = rows(cx);
            let content = placed(&scroll);

            // Reply, and the frame that draws it, read before the composer's reveal,
            // which the frame defers, scrolls on to the draft.
            let opened = cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.begin_reply(target.clone(), window, cx)
                });
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
                placed(&scroll)
            });
            // Reply clears a notice from before; a "Cancelled" moves above the body.
            assert_eq!(
                cx.debug_bounds("github-top-line").is_some(),
                notice.is_none(),
                "{at}: the line stands above the body only for the cancel"
            );
            // Each row where the frame that opened the reply drew it: where the content
            // places it, from where that frame placed the content.
            let after = rows(cx);
            let now = placed(&scroll);
            let drawn = after.map(|top| top - now + opened);
            assert_eq!(
                drawn, before,
                "{at}: the rows {ROWS:?} stayed where they were as the reply opened \
                 (content placed at {content:?}, then {opened:?})"
            );
            cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
            settle_panel(&app, cx).await;
        }
    }
    cx.update(|window, cx| {
        panel.update(cx, |panel, _| panel.conversations.active = None);
        appearance::apply_text_sizes(13, 12, window, cx)
    });
}

/// Reply says why where the person is looking: opening a conversation's composer clears a
/// notice from before that is not about that conversation, a resolved conversation's here,
/// and a reply refused there shows its failure within the body, with focus still in the
/// draft, at 13 pt in a 461 × 490 window. A notice about the conversation Reply opens, its
/// reply just sent, stays. Pinned above the body for as long as the reply was open, the
/// stale notice kept room the composer needed, and the failure stood below the body's clip.
#[gpui::test]
async fn reply_clears_a_stale_notice_and_shows_its_refusal(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let open = page
        .items
        .iter()
        .filter(|thread| thread.reply_available())
        .map(|thread| thread.target.clone())
        .collect::<Vec<_>>();
    let [resolved, other, ..] = &open[..] else {
        panic!("two of the fixture's conversations accept a reply");
    };
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
        })
    });
    open_notice_panel(&app, &panel, (13, 461., 490.), cx).await;
    let in_draft = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            let input = panel.read(cx).conversations.input.read(cx).focus_handle(cx);
            input.is_focused(window)
        })
    };

    // One conversation resolved, as Send to GitHub finishes it; then Reply on another.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            let action = Action::SetThreadResolved {
                target: resolved.clone(),
                resolved: true,
            };
            panel.finish_conversation_action(&action, window, cx);
        })
    });
    draw(cx);
    assert!(
        cx.debug_bounds("github-notice").is_some(),
        "the panel says the conversation was resolved"
    );
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| panel.begin_reply(other.clone(), window, cx))
    });
    draw(cx);
    assert!(
        cx.debug_bounds("github-notice").is_none() && cx.debug_bounds("github-top-line").is_none(),
        "the resolved conversation's notice went as Reply opened another"
    );

    // Review reply… with nothing written: refused in the composer, shown in the body.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.review_reply(window, cx)));
    draw(cx);
    draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx
        .debug_bounds("github-reply-error")
        .expect("the refusal answers in the composer");
    assert!(
        body.top() <= line.top() && line.bottom() <= body.bottom(),
        "the refusal {line:?} stands within the body {body:?}"
    );
    assert!(in_draft(cx), "focus stays in the draft");

    // The reply sent, as Send to GitHub finishes it: Reply on the same conversation keeps
    // the notice about it.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            let action = Action::Reply {
                target: other.clone(),
                body: panel.conversations.input.read(cx).value().to_string(),
            };
            panel.finish_conversation_action(&action, window, cx);
            panel.begin_reply(other.clone(), window, cx);
        })
    });
    draw(cx);
    assert!(
        cx.debug_bounds("github-notice").is_some(),
        "the notice about the reply sent on this conversation stays"
    );
    escape(cx);
}

/// The top line's text, where it is taller than its room above an open conversation, scrolls
/// within the line, and the line's scrollbar cues the rest, its thumb in a gutter clear of
/// the text: the fixture's notice with a long failure at 18 pt in a 461 × 490 window. A
/// short line keeps the same gutter, the body's right inset, and paints no thumb. The text
/// once scrolled with no sign of more, a long remedy cut at the line's edge.
#[gpui::test]
async fn the_top_lines_long_text_cues_its_scrollbar(cx: &mut TestAppContext) {
    use crate::tags::tests::{draw, painted_thumb};
    use gpui_kit::component::scroll::Scrollbar;
    const FAILURE: &str = "PR changes need their captured head, base, and common ancestor \
                           locally. Use an explicit Fetch if needed, then reopen the PR. \
                           The comparison could not find the captured base revision in \
                           the local repository, nor the captured head revision, nor a \
                           common ancestor of the two.";
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.conversations.active = Some(target);
        })
    });
    let bar = Scrollbar::width();
    for (interface, width, height, failure, cued) in [
        (18, 461., 490., Some(FAILURE), true),
        (13, 1480., 980., None, false),
    ] {
        let at = format!("{interface} pt in {width} × {height}");
        cx.update(|_, cx| {
            panel.update(cx, |panel, _| {
                // A failure of a request from the panel, which answers on its top line.
                panel.origin = Origin::Panel;
                panel.error = failure.map(str::to_owned);
            })
        });
        open_notice_panel(&app, &panel, (interface, width, height), cx).await;
        draw(cx);
        let text = cx
            .debug_bounds("github-top-line-scroll")
            .expect("the line's text");
        let notice = cx.debug_bounds("github-notice").expect("the notice");
        let gutter = crate::tags::ScrollCue::gutter();
        assert!(
            (text.right() - gutter - notice.right()).abs() < px(0.5),
            "{at}: the notice {notice:?} keeps the gutter {gutter:?} in {text:?}"
        );
        // The scrollbar's viewport, which its track fills.
        let track = Bounds::new(
            point(text.right() - bar - px(4.), text.top()),
            size(bar + px(4.), text.size.height),
        );
        let thumb = painted_thumb(cx, track);
        assert_eq!(
            thumb.is_some(),
            cued,
            "{at}: a scrollbar ({thumb:?}) only where the line's text is taller than its room"
        );
        escape(cx);
    }
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.error = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Send to GitHub starting from a reply's confirmation shows nothing new in the composer,
/// so the body does not scroll to its draft: the conversation stays where the person
/// pressed, the draft partly above the body's top, at 13 pt in a 461 × 490 window. A
/// request starting from the composer clears its last outcome, and that once counted as an
/// outcome to reveal, scrolling the body back to the draft as Send started.
#[gpui::test]
async fn send_from_a_reply_scrolls_nothing_as_it_starts(cx: &mut TestAppContext) {
    use crate::views::tests::draw;
    let (_fixture, app, panel, cx) = busy_fixture_panel(cx).await;
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.close(window, cx)));
    settle_panel(&app, cx).await;
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        cx.set_reduce_motion(true);
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            // Earlier attempts under the composer, so the body scrolls on past it.
            panel.review.recovery_open = true;
            panel.attempts = (0..10)
                .map(|index| drafts::Attempt {
                    destination: format!("github.com/gitturtle-fixture/native-review #{index}"),
                    outcome: "Sent".into(),
                    completed_reply_sha256: None,
                })
                .collect();
        })
    });
    open_notice_panel(&app, &panel, (13, 461., 490.), cx).await;
    // Reply, written, then Review reply…, which opens its confirmation.
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.begin_reply(target.clone(), window, cx);
            panel
                .conversations
                .input
                .update(cx, |input, cx| input.set_value("Exact reply", window, cx));
            panel.review_reply(window, cx);
        })
    });
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.confirm.is_some()),
        "the reply is ready to send"
    );
    // The draft partly above the body's top, as the confirmation's reveal leaves it.
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    let body = cx.debug_bounds("github-panel").expect("the body");
    let context = cx
        .debug_bounds("github-reply-context")
        .expect("the draft's context");
    scroll.set_offset(point(
        px(0.),
        (scroll.offset().y - (context.bottom() + px(30.) - body.top()))
            .clamp(-scroll.max_offset().y, px(0.)),
    ));
    draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let composer = cx
        .debug_bounds("github-reply-composer")
        .expect("the composer");
    assert!(
        composer.top() < body.top() && composer.bottom() > body.top(),
        "the draft {composer:?} lies partly above the body {body:?}"
    );

    // Send to GitHub, held as a slow request is.
    let held = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.submit(window, cx)));
    draw(cx);
    draw(cx);
    assert!(
        panel.read_with(cx, |panel, _| panel.pending),
        "Send is under way"
    );
    assert_eq!(
        cx.debug_bounds("github-reply-composer"),
        Some(composer),
        "the composer stays where it was as Send starts"
    );
    drop(held);
    app.read_with(cx, |app, _| app.operations.drain());
    settle_panel(&app, cx).await;
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.conversations.active = None;
            panel.attempts.clear();
            panel.review.recovery_open = false;
        })
    });
}

/// A reply refused in its composer shows its failure within the body, though the body was
/// scrolled to leave the draft's bottom at its edge, the failure's place below the clip,
/// at 18 pt in a 461 × 490 window with no notice above the body: the body scrolls it into
/// view with the draft, and focus stays in the draft. Scrolled away after, the body stays
/// where the wheel left it. With nothing to show the failure, it stood below the clip.
#[gpui::test]
async fn a_refused_reply_scrolls_into_view_below_the_draft(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.notice = None;
        })
    });
    open_notice_panel(&app, &panel, (18, 461., 490.), cx).await;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.begin_reply(target.clone(), window, cx)
        })
    });
    draw(cx);
    let wheel = |cx: &mut VisualTestContext, by: Pixels| {
        let body = cx.debug_bounds("github-panel").expect("the body");
        cx.simulate_event(ScrollEvent {
            position: body.center(),
            delta: ScrollDelta::Pixels(point(px(0.), by)),
            modifiers: Modifiers::default(),
            touch_phase: TouchPhase::Moved,
            source: Default::default(),
        });
        draw(cx);
    };
    // The draft's bottom at the body's bottom edge.
    let body = cx.debug_bounds("github-panel").expect("the body");
    let draft = cx.debug_bounds("github-reply-draft").expect("the draft");
    wheel(cx, body.bottom() - draft.bottom());
    let draft = cx.debug_bounds("github-reply-draft").expect("the draft");
    assert!(
        (draft.bottom() - body.bottom()).abs() < px(1.),
        "the draft {draft:?} ends at the body's edge {body:?}"
    );

    // Review reply… with nothing written: refused under the draft.
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.review_reply(window, cx)));
    draw(cx);
    draw(cx);
    let body = cx.debug_bounds("github-panel").expect("the body");
    let line = cx
        .debug_bounds("github-reply-error")
        .expect("the refusal answers in the composer");
    assert!(
        body.top() <= line.top() && line.bottom() <= body.bottom(),
        "the refusal {line:?} stands within the body {body:?}"
    );
    assert!(
        cx.update(|window, cx| {
            let input = panel.read(cx).conversations.input.read(cx).focus_handle(cx);
            input.is_focused(window)
        }),
        "focus stays in the draft"
    );

    // Scrolled away, the body stays where the wheel leaves it.
    let scroll = panel.read_with(cx, |panel, _| panel.review.body_scroll.clone());
    wheel(cx, px(80.));
    let left = scroll.offset();
    draw(cx);
    draw(cx);
    assert_eq!(scroll.offset(), left, "the failure is not shown again");
    escape(cx);
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// A notice wraps the same above an open conversation as among the content: pinned
/// ([`Panel::pin_top_line`]), the line keeps the body's right inset, the scroll gutter its
/// content always keeps, so the notice keeps its width and its wrapped lines, at 13 and
/// 18 pt in a 461 × 490 window and at 13 pt in a 1,480 × 980 one. Pinned at the panel's
/// full width, it was 19 px wider than among the content, and a long notice could
/// re-wrap as it moved above the body.
#[gpui::test]
async fn a_pinned_notice_wraps_as_it_did_among_the_content(cx: &mut TestAppContext) {
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.notice = Some(MOVED.into());
        })
    });
    for sizes in [(13, 461., 490.), (18, 461., 490.), (13, 1480., 980.)] {
        let mut drawn = Vec::new();
        for active in [None, Some(target.clone())] {
            cx.update(|window, cx| {
                panel.update(cx, |panel, cx| {
                    panel.close(window, cx);
                    panel.conversations.active = active.clone();
                })
            });
            open_notice_panel(&app, &panel, sizes, cx).await;
            assert_eq!(
                cx.debug_bounds("github-top-line").is_some(),
                active.is_some(),
                "{sizes:?}: the line stands above the body only beside a conversation"
            );
            let notice = cx.debug_bounds("github-notice").expect("the notice");
            // Counted at the height the notice's text draws its lines, a whole number of
            // them: the root style's line height is the interface size's, not the
            // notice's 12 pt, and rounds to a whole point.
            let lines = notice.size.height / label_line(cx);
            assert!(
                (lines - lines.round()).abs() < 0.05,
                "{sizes:?}: the notice {notice:?} is {lines} of its lines tall"
            );
            drawn.push((notice.size.width, lines.round(), notice.size.height));
        }
        assert!(
            drawn[0].1 > 1.,
            "{sizes:?}: the notice wraps among the content: {drawn:?}"
        );
        assert_eq!(
            drawn[1], drawn[0],
            "{sizes:?}: pinned, the notice keeps its width and wrapped lines \
             (width, lines, height)"
        );
    }
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.conversations.active = None;
            panel.close(window, cx);
        });
        appearance::apply_text_sizes(13, 12, window, cx)
    });
}

/// The top line's text, taller than its room above an open conversation and scrolled to
/// its end, shows a new failure from its first sentence, and the same failure answering a
/// press again too, at 18 pt in a 461 × 490 window. A new long failure once opened where
/// the last one had been scrolled to, its start out of view.
#[gpui::test]
async fn a_new_top_line_shows_from_its_first_sentence(cx: &mut TestAppContext) {
    use crate::tags::tests::draw;
    const FAILURE: &str = "PR changes need their captured head, base, and common ancestor \
                           locally. Use an explicit Fetch if needed, then reopen the PR. \
                           The comparison could not find the captured base revision in \
                           the local repository, nor the captured head revision.";
    let (_fixture, app, panel, cx) = notice_panel(cx);
    let pull = github::review::fixture_pull(false);
    let identity = pull.capture(Repository::parse("gitturtle-fixture/native-review").unwrap());
    let page = Client(UiTransport::Fixture { moved: false })
        .review_threads(&identity, None, &OperationControl::default())
        .unwrap();
    let target = page.items[0].target.clone();
    cx.update(|_, cx| {
        panel.update(cx, |panel, _| {
            panel.pull = Some(pull);
            panel.review.show_list = false;
            panel.review.section = Section::Overview;
            panel.receive_threads(page, None);
            panel.conversations.active = Some(target);
            panel.refuse(FAILURE);
        })
    });
    open_notice_panel(&app, &panel, (18, 461., 490.), cx).await;
    let text = panel.read_with(cx, |panel, _| panel.review.top_line_scroll.clone());
    let to_end = |cx: &mut VisualTestContext| {
        assert!(
            text.max_offset().y > px(0.),
            "the line's text is taller than its room"
        );
        text.set_offset(point(px(0.), -text.max_offset().y));
        draw(cx);
        assert!(
            text.offset().y < px(0.),
            "the line's text is scrolled to its end"
        );
    };
    for (press, failure) in [
        (
            "a new failure",
            "The repository window is unavailable. Reopen it and try again.",
        ),
        (
            "the same failure again",
            "The repository window is unavailable. Reopen it and try again.",
        ),
    ] {
        to_end(cx);
        cx.update(|_, cx| {
            panel.update(cx, |panel, cx| {
                panel.refuse(format!("{failure} {FAILURE}"));
                cx.notify();
            })
        });
        draw(cx);
        assert_eq!(
            text.offset().y,
            px(0.),
            "{press}: the line's text shows from its first sentence"
        );
    }
    escape(cx);
    cx.update(|_, cx| panel.update(cx, |panel, _| panel.error = None));
    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

/// Each press the panel refuses is said again, with a fresh alert node, though it refuses
/// it as it refused the one before: Review submission… pressed twice with no pull request
/// chosen. The lines alone stay the same, so the second press was silent.
#[gpui::test]
async fn the_window_alerts_each_refused_press(cx: &mut TestAppContext) {
    use crate::copy_feedback::tests::alerted;
    use crate::tags::tests::draw;
    let (_fixture, app, panel, cx) = notice_panel(cx);
    open_notice_panel(&app, &panel, (13, 461., 490.), cx).await;
    #[cfg(target_os = "linux")]
    let mut bus = {
        use crate::native_accessibility::atspi_state_tests::{Bus, next_frame};
        Bus::new(next_frame(cx))
    };
    let refused = DraftIssue::Selection.message();
    let mut heard = Vec::new();
    for press in ["first", "second"] {
        cx.update(|window, cx| panel.update(cx, |panel, cx| panel.review_submission(window, cx)));
        draw(cx);
        draw(cx);
        let (id, text) = alerted(cx).unwrap_or_else(|| panic!("the {press} press is said"));
        assert_eq!(text, refused, "the {press} press is refused");
        heard.push(id);
        #[cfg(target_os = "linux")]
        {
            use crate::native_accessibility::atspi_state_tests::next_frame;
            bus.update(next_frame(cx));
            assert_eq!(
                bus.announced(),
                vec![refused.to_owned()],
                "AT-SPI announces the {press} press"
            );
        }
    }
    assert_ne!(heard[0], heard[1], "each press is a fresh alert node");
    escape(cx);
}

/// A request that answers while keyboard focus is on the busy row's
/// Cancel takes the row away and hands focus to the section the panel
/// shows, before a PR is chosen its destination field, drawn with its
/// accent edge, and Escape still closes the panel. Focus stayed on the
/// Cancel no frame drew, where Escape reached nothing.
#[gpui::test]
async fn a_request_landing_while_its_cancel_holds_focus_leaves_focus_in_the_panel(
    cx: &mut TestAppContext,
) {
    use crate::tags::tests::draw;
    let (_fixture, app, cx) = repository_window(cx);
    cx.simulate_resize(size(px(1480.), px(980.)));
    draw(cx);
    let panel = cx.update(|window, cx| {
        let repo = app.read(cx).repository.clone().unwrap();
        let panel = cx.new(|cx| Panel::new(app.downgrade(), repo, "main".into(), window, cx));
        panel.update(cx, |panel, cx| {
            panel.review.fixture = true;
            panel.destination.update(cx, |input, cx| {
                input.set_value("gitturtle-fixture/native-review", window, cx)
            });
            panel.close(window, cx);
        });
        app.update(cx, |app, cx| app.open_github(window, cx));
        panel
    });
    settle_panel(&app, cx).await;
    cx.executor()
        .advance_clock(*gpui_kit::component::dialog::ANIMATION_DURATION);
    draw(cx);

    // Refresh while the operation thread is held, as by a slow request,
    // with keyboard focus on the busy row's Cancel.
    let held = app.read_with(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| panel.update(cx, |panel, cx| panel.refresh(1, window, cx)));
    draw(cx);
    let cancel = panel.read_with(cx, |panel, _| panel.cancel_request.handle().clone());
    cx.update(|window, cx| window.focus(&cancel, cx));
    draw(cx);
    assert!(cx.debug_bounds("github-cancel").is_some());
    assert!(
        !cx.update(|window, _| window.context_stack().is_empty()),
        "the Cancel holds focus, drawn"
    );

    drop(held);
    settle_panel(&app, cx).await;
    draw(cx);
    assert!(
        cx.debug_bounds("github-cancel").is_none(),
        "the reply takes the busy row away"
    );
    let (destination, text) = cx.read(|cx| {
        let field = panel.read(cx).destination.read(cx);
        (field.focus_handle(cx), field.input_bounds())
    });
    assert!(
        cx.update(|window, _| destination.is_focused(window)),
        "focus moves from the Cancel to the destination field"
    );
    assert!(
        !cx.update(|window, _| window.context_stack().is_empty()),
        "the frame draws the field that holds focus"
    );
    // The field's own accent edge shows its focus whole. The Button's
    // ring outside it is not what this reads: this window installs no
    // palette, so `button_focus_ring` keeps the kit's default, 3 px of
    // `ring` at half opacity with no gap, and the field draws that ring.
    // Its strips are `ring` at half, not the accent the match below asks
    // for exactly, so the field's 1 px edge is the one outline it finds.
    // With a palette installed, the Button's ring in the full accent
    // would match as well.
    let accent = cx.read(|cx| gpui_kit::component::Theme::global(cx).ring);
    let edges: Vec<_> = focus_ring::painted_outlines(cx, accent)
        .into_iter()
        .filter(|edge| edge.bounds.contains(&text.center()))
        .collect();
    assert!(
        matches!(edges[..], [edge] if edge.whole && edge.width == px(1.)),
        "the destination field draws its accent edge whole: {edges:?}"
    );

    escape(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape closes the panel"
    );
}
