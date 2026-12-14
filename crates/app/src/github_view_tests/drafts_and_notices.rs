use super::super::*;
use super::helpers::*;
use core::prelude::v1::test;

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
        let panel = cx.new(|cx| {
            Panel::new(
                std::rc::Rc::new(crate::github_view::AppGithubHost::new(&app, cx)),
                repo,
                "main".into(),
                window,
                cx,
            )
        });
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

#[cfg(target_os = "linux")]
#[gpui::test]
async fn linux_plaintext_keyring_note_dismisses_persists_and_restores_focus(
    cx: &mut TestAppContext,
) {
    let (_fixture, app, cx) = repository_window(cx);
    let panel = closed_panel(&app, cx);
    open_panel(&app, cx).await;
    cx.update(|window, cx| {
        panel.update(cx, |panel, cx| {
            panel.review.connection_open = true;
            panel.plaintext_keyring_note = true;
            cx.notify();
        });
        window.refresh();
    });
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("github-plaintext-keyring-note").is_some(),
        "keyring note should render when connection pane is expanded"
    );
    let dismiss_bounds = cx
        .debug_bounds("github-plaintext-keyring-dismiss")
        .expect("dismiss button should be rendered");
    cx.simulate_click(dismiss_bounds.center(), gpui_kit::Modifiers::none());
    cx.run_until_parked();

    assert!(
        cx.debug_bounds("github-plaintext-keyring-note").is_none(),
        "keyring note should disappear after dismissal"
    );
    let (dismissed, note_flag, connection_focused) = cx.update(|window, cx| {
        (
            app.read(cx).settings.linux_plaintext_keyring_note_dismissed,
            panel.read(cx).plaintext_keyring_note,
            panel.read(cx).review.connection_focus.is_focused(window),
        )
    });
    assert!(dismissed, "dismissal must persist to AppSettings");
    assert!(!note_flag);
    assert!(
        connection_focused,
        "dismissing the keyring note must return focus to connection_focus"
    );
}
