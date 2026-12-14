use super::*;
use ::core::prelude::v1::test;
use gitturtle_core::OperationKind;
use gitturtle_recovery_ui::recovery::{REVIEW_AMEND, REVIEW_STASH};

/// A recovery action refuses while an integration is paused from the
/// pause the window read last, which a change outside the app can end
/// unseen, as it does here: the test's local watch reports nothing,
/// like one whose read has not landed yet, or a retained tab's restored
/// pause. Review stash in an open Save changes to stash… form is
/// refused in the core's words and asks for a quiet read of the working
/// state; once it lands and finds the merge ended, the form's line says
/// so instead of refusing. Revert, as a keyboard's commit menu offers
/// it, is refused in the window's error and asks the same, and that
/// error ends with the merge. Nothing read the pause again: each try was
/// refused from the same stale pause until some other read landed, and
/// the form went on refusing after it.
#[gpui::test]
async fn a_paused_refusal_reads_the_pause_again_and_gives_way_once_it_ends(
    cx: &mut gpui::TestAppContext,
) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    let git = |arguments: &[&str]| {
        crate::views::tests::fixture_git(&repository, &[&identity[..], arguments].concat())
    };
    git(&["reset", "-q", "--hard"]);
    git(&["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "-q", "-m", "side"]);
    git(&["checkout", "-q", "main"]);
    let paused = |cx: &mut gpui::VisualTestContext| {
        app.read_with(cx, |app, _| app.integration_state.is_some())
    };
    let asked = |cx: &mut gpui::VisualTestContext| {
        app.read_with(cx, |app, _| app.automatic.quiet_read_requested())
    };

    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    read_pause(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stash_form(window, cx)));
    crate::views::tests::draw(cx);
    let form = app.read_with(cx, |app, _| app.recovery.stash.clone().expect("the form"));
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            form.name
                .update(cx, |name, cx| name.set_value("paused work", window, cx))
        })
    });
    // The merge ends in a terminal, unseen.
    git(&["merge", "--abort"]);
    // Review stash, as its button asks, with nothing run after it.
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
            cx,
        )
    });
    frame(cx);
    assert_eq!(
        form.read_with(cx, |form, _| form.error.clone()),
        Some(PAUSED_REFUSAL.into()),
        "Review stash is refused from the pause read last"
    );
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "the form reopens"
    );
    assert!(
        cx.debug_bounds("recovery-form-error").is_some(),
        "the form draws the refusal"
    );
    assert!(asked(cx), "the refusal asks for a quiet read");
    assert!(paused(cx), "the read has not landed");

    quiet_reads_land(&app, cx);
    frame(cx);
    assert!(!paused(cx), "the read finds the merge ended");
    assert_eq!(
        form.read_with(cx, |form, _| (form.error.clone(), form.pause_ended)),
        (None, Some(Some(OperationKind::Merge))),
        "the refusal gives way"
    );
    assert!(
        cx.debug_bounds("recovery-form-error").is_none(),
        "the form draws no refusal"
    );
    assert!(
        cx.debug_bounds("recovery-form-note").is_some(),
        "the form says the merge ended"
    );
    assert_eq!(
        crate::native_accessibility::written::announced("recovery-form-note")
            .map(|announced| announced.live),
        Some(gpui::accesskit::Live::Polite),
        "a status, heard once speech pauses"
    );
    cx.update(|window, cx| window.close_dialog(cx));
    crate::views::tests::draw(cx);

    // Revert, as Enter on a keyboard's commit menu chooses it.
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    read_pause(&app, cx).await;
    git(&["merge", "--abort"]);
    let commit = app.read_with(cx, |app, _| commit_target(&app.commits[0]));
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.choose_commit_recovery(RecoveryKind::Revert, commit, window, cx)
        })
    });
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_error_text()),
        Some(PAUSED_REFUSAL.into()),
        "Revert is refused in the window's error"
    );
    assert!(asked(cx), "the refusal asks for a quiet read");
    quiet_reads_land(&app, cx);
    assert!(!paused(cx), "the read finds the merge ended again");
    assert_eq!(
        app.read_with(cx, |app, _| app.operation_error_text()),
        None,
        "the window's refusal ends with the merge"
    );
    drop(fixture);
}

/// A recovery action refused from the pause the window read names the
/// paused operation and how to end it, in the core's words: a commit's
/// Revert and Save changes to stash…'s Review stash say so for a
/// cherry-pick and for a revert stopped on a conflict outside the app.
/// Every pause once read "Finish the current operation and resolve
/// conflicts before starting another recovery action", whatever had
/// paused. Once it ends, the form's line names the operation that ended
/// and the form's own button; it once read "The paused operation has
/// ended. Review again to continue.", naming neither.
#[gpui::test]
async fn a_paused_refusal_names_the_paused_operation(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
        "-c",
        "core.editor=true",
    ];
    let arguments = |rest: &[&'static str]| -> Vec<&'static str> { [&identity[..], rest].concat() };
    let git = |args: &[&str]| crate::views::tests::fixture_git(&repository, args);
    let commit = |text: &'static str| {
        std::fs::write(repository.join("conflict.txt"), text).unwrap();
        git(&arguments(&["add", "conflict.txt"]));
        git(&arguments(&["commit", "-q", "-m", text.trim()]));
    };
    git(&["reset", "-q", "--hard"]);
    git(&["checkout", "-q", "-b", "side"]);
    commit("side\n");
    git(&["checkout", "-q", "main"]);
    commit("one\n");
    commit("two\n");
    for (stop, end, kind, said, ended) in [
        (
            ["cherry-pick", "side"],
            "cherry-pick",
            gitturtle_core::OperationKind::CherryPick,
            "A cherry-pick is paused. Continue or abort it before another recovery action.",
            "The cherry-pick has ended. Choose Review stash to continue.",
        ),
        (
            ["revert", "HEAD~1"],
            "revert",
            gitturtle_core::OperationKind::Revert,
            "A revert is paused. Continue or abort it before another recovery action.",
            "The revert has ended. Choose Review stash to continue.",
        ),
    ] {
        let stopped = crate::views::tests::fixture_git_output(&repository, &arguments(&stop));
        assert!(!stopped.status.success(), "{kind:?} stops on a conflict");
        read_pause(&app, cx).await;
        assert_eq!(
            app.read_with(cx, |app, _| app
                .integration_state
                .as_ref()
                .map(|state| state.kind)),
            Some(kind)
        );
        let target = app.read_with(cx, |app, _| commit_target(&app.commits[0]));
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.choose_commit_recovery(RecoveryKind::Revert, target, window, cx)
            })
        });
        frame(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_error_text())
                .as_deref(),
            Some(said),
            "{kind:?}: the window's error names it"
        );
        cx.update(|window, cx| app.update(cx, |app, cx| app.open_stash_form(window, cx)));
        crate::views::tests::draw(cx);
        let form = app.read_with(cx, |app, _| app.recovery.stash.clone().expect("the form"));
        cx.update(|window, cx| {
            form.update(cx, |form, cx| {
                form.name
                    .update(cx, |name, cx| name.set_value("paused work", window, cx))
            })
        });
        cx.update(|window, cx| {
            window.dispatch_action(
                Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
                cx,
            )
        });
        frame(cx);
        assert_eq!(
            form.read_with(cx, |form, _| form.error.clone()).as_deref(),
            Some(said),
            "{kind:?}: Review stash is refused in the same words"
        );
        git(&[end, "--abort"]);
        cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
        crate::views::tests::settle(&app, cx).await;
        quiet_reads_land(&app, cx);
        crate::views::tests::draw(cx);
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_error_text()),
            None,
            "{kind:?}: the refusal ends with the pause"
        );
        assert_eq!(
            form.read_with(cx, |form, _| (form.error.clone(), form.pause_ended)),
            (None, Some(Some(kind))),
            "{kind:?}: the form's refusal gives way"
        );
        let note = crate::native_accessibility::written::get("recovery-form-note")
            .unwrap_or_else(|| panic!("{kind:?}: the form's note"));
        assert_eq!(
            note.node.label(),
            Some(ended),
            "{kind:?}: the note names the operation and Review stash"
        );
        cx.update(|window, cx| window.close_dialog(cx));
        crate::views::tests::draw(cx);
    }
    drop(fixture);
}

/// The end of a paused integration ends the window's refusal for it, but
/// not one for conflicts left with no operation, which that end does not
/// resolve, as the forms already keep theirs; the window once cleared
/// both.
#[gpui::test]
async fn an_ended_pause_keeps_a_refusal_for_conflicts_alone(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(2, 1))
            .await;
    for (operation, kept) in [(None, true), (Some(OperationKind::Merge), false)] {
        let refusal = gitturtle_core::paused_recovery_refusal(operation);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.operation_error = Some(refusal.into());
                app.integration_ended(window, cx);
            })
        });
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_error_text()),
            kept.then(|| refusal.to_owned()),
            "{operation:?}"
        );
    }
    drop(fixture);
}

/// The recovery forms a paused integration refuses.
#[derive(Clone, Copy, Debug)]
enum PausedForm {
    /// Amend last commit…, its title edited.
    Amend,
    /// Save changes to stash…, named.
    Stash,
}

/// What `form` holds: why its review was refused, if it was, and the
/// field it was given.
fn paused_form(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    form: PausedForm,
) -> (Option<String>, String) {
    app.read_with(cx, |app, cx| match form {
        PausedForm::Amend => {
            let form = app
                .recovery
                .amend
                .as_ref()
                .expect("the amend form")
                .read(cx);
            let fields = form.fields.as_ref().expect("the amend fields");
            (
                form.error.clone(),
                fields.title.read(cx).value().to_string(),
            )
        }
        PausedForm::Stash => {
            let form = app
                .recovery
                .stash
                .as_ref()
                .expect("the stash form")
                .read(cx);
            (form.error.clone(), form.name.read(cx).value().to_string())
        }
    })
}

/// Opens `form` at rest and fills its field with `value`, then pauses a
/// merge outside the app and reads it, as the local watcher would, and
/// asks for the form's review, as its button does: the review is
/// refused in the core's words without reading a plan, and the form
/// opens again with that refusal beneath its fields and the value kept,
/// asking for a quiet read of the pause. The refusal is announced at
/// once, and asked for again while still paused, the form opens again
/// with it already there and announces it again by a fresh node.
async fn reopened_refused_while_paused(cx: &mut gpui::TestAppContext, form: PausedForm) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let identity = [
        "-c",
        "user.name=Fixture",
        "-c",
        "user.email=fixture@example.invalid",
    ];
    let git = |arguments: &[&str]| {
        crate::views::tests::fixture_git(&repository, &[&identity[..], arguments].concat())
    };
    git(&["reset", "-q", "--hard"]);
    git(&["checkout", "-q", "-b", "side"]);
    std::fs::write(repository.join("side.txt"), "side\n").unwrap();
    git(&["add", "side.txt"]);
    git(&["commit", "-q", "-m", "side"]);
    git(&["checkout", "-q", "main"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    let dialog_open =
        |cx: &mut gpui::VisualTestContext| cx.update(|window, cx| window.has_active_dialog(cx));

    // Opened at rest, its field filled.
    let value = match form {
        PausedForm::Amend => {
            let head = app.read_with(cx, |app, _| {
                app.work_status
                    .as_ref()
                    .and_then(|status| status.head.clone())
                    .expect("HEAD")
            });
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.prepare_commit_recovery(RecoveryKind::Amend, head, None, window, cx)
                })
            });
            let read = app.update(cx, |app, _| app.recovery.task.take());
            read.expect("the amend plan is read").await;
            crate::views::tests::draw(cx);
            let form = app.read_with(cx, |app, _| app.recovery.amend.clone().expect("the form"));
            cx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    let fields = form.fields.as_ref().expect("the amend fields");
                    fields.title.update(cx, |title, cx| {
                        title.set_value("Reworded while paused", window, cx)
                    })
                })
            });
            "Reworded while paused"
        }
        PausedForm::Stash => {
            cx.update(|window, cx| app.update(cx, |app, cx| app.open_stash_form(window, cx)));
            crate::views::tests::draw(cx);
            let form = app.read_with(cx, |app, _| app.recovery.stash.clone().expect("the form"));
            cx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    form.name
                        .update(cx, |name, cx| name.set_value("paused work", window, cx))
                })
            });
            "paused work"
        }
    };
    crate::views::tests::draw(cx);
    assert!(dialog_open(cx), "{form:?}: the form opened");
    assert_eq!(
        paused_form(&app, cx, form),
        (None, value.into()),
        "{form:?}: at rest"
    );

    // A merge pauses, and the window reads it.
    git(&["merge", "-q", "--no-commit", "--no-ff", "side"]);
    read_pause(&app, cx).await;
    assert!(
        dialog_open(cx),
        "{form:?}: the form stays open as the pause is read"
    );
    // Review, as its button asks.
    let nothing = app.update(cx, |app, _| app.operations.hold());
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
            cx,
        )
    });
    frame(cx);
    assert_eq!(
        paused_form(&app, cx, form),
        (Some(PAUSED_REFUSAL.into()), value.into()),
        "{form:?}: refused in the core's words, its field kept"
    );
    assert!(dialog_open(cx), "{form:?}: the form opens again");
    assert!(
        cx.debug_bounds("recovery-form-error").is_some(),
        "{form:?}: the form draws its refusal"
    );
    assert_eq!(
        app.read_with(cx, |app, _| (
            app.operation_busy,
            app.recovery.task.is_some()
        )),
        (None, false),
        "{form:?}: no plan is read"
    );
    assert!(
        app.read_with(cx, |app, _| app.automatic.quiet_read_requested()),
        "{form:?}: the refusal asks for a quiet read of the pause"
    );
    // Announced at once, as when it first appears in an open form.
    let first = refusal_announced(form);
    quiet_reads_land(&app, cx);
    assert!(
        app.read_with(cx, |app, _| app.integration_state.is_some()),
        "{form:?}: the read finds the merge still paused"
    );

    // Review again, still paused: the form opens again with the same
    // refusal already there, announced again by a fresh node.
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
            cx,
        )
    });
    frame(cx);
    assert_eq!(
        paused_form(&app, cx, form),
        (Some(PAUSED_REFUSAL.into()), value.into()),
        "{form:?}: refused again"
    );
    assert!(dialog_open(cx), "{form:?}: the form opens again once more");
    let second = refusal_announced(form);
    assert_ne!(
        first, second,
        "{form:?}: the refusal it opens with is a fresh node, announced again"
    );
    drop(nothing);
    quiet_reads_land(&app, cx);
    drop(fixture);
}

/// Why a recovery action refuses while conflicts remain with no
/// operation paused (`gitturtle_core::paused_recovery_refusal`).
const CONFLICTS_REFUSAL: &str = gitturtle_core::paused_recovery_refusal(None);

/// Saves an edit of notes.txt in a stash and commits another over it,
/// so that applying the stash outside the app ([`conflict_alone`])
/// leaves notes.txt conflicted.
fn clashing_stash(repository: &std::path::Path) {
    let git = |arguments: &[&str]| {
        let identity = [
            "-c",
            "user.name=Fixture",
            "-c",
            "user.email=fixture@example.invalid",
        ];
        crate::views::tests::fixture_git(repository, &[&identity[..], arguments].concat())
    };
    std::fs::write(repository.join("notes.txt"), "stashed\n").unwrap();
    git(&["stash", "push", "-q", "-m", "Clash"]);
    std::fs::write(repository.join("notes.txt"), "committed\n").unwrap();
    git(&["commit", "-q", "-am", "Clash"]);
}

/// Applies the stash `clashing_stash` saved outside the app, which
/// stops with notes.txt conflicted and no operation paused, as a
/// conflicted stash restoration leaves it.
fn conflict_alone(repository: &std::path::Path, stash: &str) {
    let applied =
        crate::views::tests::fixture_git_output(repository, &["stash", "apply", "-q", stash]);
    assert!(!applied.status.success(), "the stash clashes");
    let unmerged = crate::views::tests::fixture_git_output(repository, &["ls-files", "-u"]);
    assert!(!unmerged.stdout.is_empty(), "notes.txt is conflicted");
    assert!(
        !repository.join(".git").join("MERGE_HEAD").exists(),
        "no merge is paused"
    );
}

/// Resolves notes.txt outside the app and has the window read it
/// quietly, as the local watcher would.
fn conflict_resolved(
    app: &Entity<GitTurtle>,
    cx: &mut gpui::VisualTestContext,
    repository: &std::path::Path,
) {
    std::fs::write(repository.join("notes.txt"), "resolved\n").unwrap();
    crate::views::tests::fixture_git(repository, &["add", "notes.txt"]);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.queue_automatic_refresh(
                local_refresh::LocalChange {
                    worktree: true,
                    ..Default::default()
                },
                window,
                cx,
            )
        })
    });
    quiet_reads_land(app, cx);
    frame(cx);
    let unmerged = crate::views::tests::fixture_git_output(repository, &["ls-files", "-u"]);
    assert!(unmerged.stdout.is_empty(), "notes.txt is resolved");
}

/// Opens `form` at rest and fills its field, then has a stash restored
/// outside the app leave notes.txt conflicted with no operation paused,
/// and asks for the form's review: the core refuses it for conflicts
/// alone, and the form opens again with that refusal. It stays while a
/// read finds the conflict left and gives way in the frame a read finds
/// none, as the window's error does, to the line that says none remain,
/// naming the form's button, a status heard once speech pauses
/// (`GitTurtle::conflicts_ended`). A refusal that names a paused merge
/// stays through such a read. The form's refusal once stayed after the
/// conflicts were resolved, though the window's error had gone.
async fn refused_for_conflicts_alone(cx: &mut gpui::TestAppContext, form: PausedForm) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::fixture_git(&repository, &["reset", "-q", "--hard"]);
    clashing_stash(&repository);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    let review = match form {
        PausedForm::Amend => {
            let head = app.read_with(cx, |app, _| {
                app.work_status
                    .as_ref()
                    .and_then(|status| status.head.clone())
                    .expect("HEAD")
            });
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.prepare_commit_recovery(RecoveryKind::Amend, head, None, window, cx)
                })
            });
            let read = app.update(cx, |app, _| app.recovery.task.take());
            read.expect("the amend plan is read").await;
            REVIEW_AMEND
        }
        PausedForm::Stash => {
            cx.update(|window, cx| app.update(cx, |app, cx| app.open_stash_form(window, cx)));
            crate::views::tests::draw(cx);
            let form = app.read_with(cx, |app, _| app.recovery.stash.clone().expect("the form"));
            cx.update(|window, cx| {
                form.update(cx, |form, cx| {
                    form.name
                        .update(cx, |name, cx| name.set_value("conflicted work", window, cx))
                })
            });
            REVIEW_STASH
        }
    };
    crate::views::tests::draw(cx);
    let ended = |cx: &mut gpui::VisualTestContext| {
        app.read_with(cx, |app, cx| match form {
            PausedForm::Amend => app.recovery.amend.as_ref().map(|f| f.read(cx).pause_ended),
            PausedForm::Stash => app.recovery.stash.as_ref().map(|f| f.read(cx).pause_ended),
        })
        .expect("the form")
    };

    conflict_alone(&repository, "stash@{0}");
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
            cx,
        )
    });
    recovery_lands(&app, cx);
    assert_eq!(
        paused_form(&app, cx, form).0.as_deref(),
        Some(CONFLICTS_REFUSAL),
        "{form:?}: refused in the core's words for conflicts alone"
    );
    assert!(
        cx.debug_bounds("recovery-form-error").is_some(),
        "{form:?}: the form draws its refusal"
    );
    // The read the refusal asks for finds the conflict left.
    quiet_reads_land(&app, cx);
    frame(cx);
    assert!(app.read_with(cx, |app, _| app.integration_state.is_none()));
    assert_eq!(
        paused_form(&app, cx, form).0.as_deref(),
        Some(CONFLICTS_REFUSAL),
        "{form:?}: the refusal stays while the conflict does"
    );

    conflict_resolved(&app, cx, &repository);
    assert_eq!(
        (paused_form(&app, cx, form).0, ended(cx)),
        (None, Some(None)),
        "{form:?}: the refusal gives way in the frame the read finds no conflict"
    );
    assert!(
        cx.debug_bounds("recovery-form-error").is_none(),
        "{form:?}: the form draws no refusal"
    );
    let line = format!("No conflicts remain. Choose {review} to continue.");
    let note = crate::native_accessibility::written::get("recovery-form-note")
        .unwrap_or_else(|| panic!("{form:?}: the form's note"));
    assert_eq!(
        note.node.label(),
        Some(line.as_str()),
        "{form:?}: says none remain"
    );
    assert_eq!(
        crate::native_accessibility::written::announced("recovery-form-note")
            .map(|announced| announced.live),
        Some(gpui::accesskit::Live::Polite),
        "{form:?}: a status, heard once speech pauses"
    );

    // A refusal that names a paused merge stays through a read that
    // finds no conflict and no pause.
    app.update(cx, |app, cx| match form {
        PausedForm::Amend => {
            app.recovery
                .amend
                .clone()
                .expect("the form")
                .update(cx, |form, cx| {
                    form.error = Some(PAUSED_REFUSAL.into());
                    cx.notify();
                })
        }
        PausedForm::Stash => {
            app.recovery
                .stash
                .clone()
                .expect("the form")
                .update(cx, |form, cx| {
                    form.error = Some(PAUSED_REFUSAL.into());
                    cx.notify();
                })
        }
    });
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    frame(cx);
    assert_eq!(
        paused_form(&app, cx, form).0.as_deref(),
        Some(PAUSED_REFUSAL),
        "{form:?}: a refusal naming a paused merge stays"
    );
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    drop(fixture);
}

/// Amend last commit…'s refusal for conflicts alone gives way once a
/// read finds them resolved.
#[gpui::test]
async fn the_amend_forms_refusal_for_conflicts_goes_as_they_are_resolved(
    cx: &mut gpui::TestAppContext,
) {
    refused_for_conflicts_alone(cx, PausedForm::Amend).await;
}

/// Save changes to stash…'s refusal for conflicts alone gives way once
/// a read finds them resolved.
#[gpui::test]
async fn the_stash_forms_refusal_for_conflicts_goes_as_they_are_resolved(
    cx: &mut gpui::TestAppContext,
) {
    refused_for_conflicts_alone(cx, PausedForm::Stash).await;
}

/// A refusal for conflicts alone stays through a read asked for before
/// it was raised, which may have read the working state before the
/// conflict came: a read asked for, and made, before a stash is
/// restored outside the app, held while Save changes to stash… and a
/// commit's Revert are refused for the conflict it left, then landing
/// with no conflict, leaves the form's line and the window's error
/// standing. The read the refusals ask for finds the conflict left, and
/// both go once a later read finds it resolved. A read from before the
/// refusal once replaced them with "No conflicts remain" while the
/// conflict stood (`GitTurtle::conflicts_ended`).
#[gpui::test]
async fn a_read_from_before_a_refusal_for_conflicts_keeps_it(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    crate::views::tests::fixture_git(&repository, &["reset", "-q", "--hard"]);
    clashing_stash(&repository);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_stash_form(window, cx)));
    crate::views::tests::draw(cx);
    let form = app.read_with(cx, |app, _| app.recovery.stash.clone().expect("the form"));
    cx.update(|window, cx| {
        form.update(cx, |form, cx| {
            form.name
                .update(cx, |name, cx| name.set_value("conflicted work", window, cx))
        })
    });
    crate::views::tests::draw(cx);
    let refusals = |cx: &mut gpui::VisualTestContext| {
        (
            form.read_with(cx, |form, _| (form.error.clone(), form.pause_ended)),
            app.read_with(cx, |app, _| app.operation_error_text()),
        )
    };
    let standing = (
        (Some(CONFLICTS_REFUSAL.to_owned()), None),
        Some(CONFLICTS_REFUSAL.to_owned()),
    );

    // The read held across the refusals, asked for and made before the
    // stash is restored.
    let (requested, held) = app.update(cx, |app, _| {
        let requested = app.request_status_read();
        let repo = app.repository.clone().expect("the repository");
        (
            requested,
            crate::worker::WorkingState::read(&repo).expect("the working state"),
        )
    });
    assert!(
        !held.status.entries.iter().any(|entry| entry.conflicted),
        "the held read finds no conflict"
    );
    conflict_alone(&repository, "stash@{0}");
    cx.update(|window, cx| {
        window.dispatch_action(
            Box::new(gpui_kit::component::dialog::Confirm { secondary: false }),
            cx,
        )
    });
    recovery_lands(&app, cx);
    let head = app.read_with(cx, |app, _| {
        app.work_status
            .as_ref()
            .and_then(|status| status.head.clone())
            .expect("HEAD")
    });
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.prepare_commit_recovery(RecoveryKind::Revert, head, None, window, cx)
        })
    });
    recovery_lands(&app, cx);
    assert_eq!(refusals(cx), standing, "both refused for conflicts alone");

    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.apply_worktree_state(held, true, false, requested, window, cx)
        })
    });
    frame(cx);
    assert_eq!(
        refusals(cx),
        standing,
        "the read from before the refusals leaves them standing"
    );
    assert!(
        cx.debug_bounds("recovery-form-error").is_some(),
        "the form draws its refusal"
    );

    // The read the refusals asked for finds the conflict left.
    quiet_reads_land(&app, cx);
    frame(cx);
    assert_eq!(refusals(cx), standing, "they stay while the conflict does");

    conflict_resolved(&app, cx, &repository);
    assert_eq!(
        refusals(cx),
        ((None, Some(None)), None),
        "both go in the frame a later read finds no conflict"
    );
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    drop(fixture);
}

/// Stashes' Review restore…, refused for a conflict a restoration
/// outside the app left with no operation paused, keeps that refusal in
/// its note while a read finds the conflict left, and in the frame a
/// read finds none the note says none remain, naming Review restore…,
/// which the window's announcement says once (`conflicts_ended`), as
/// at the end of a pause. The refusal once stayed until another stash
/// was chosen, saying conflicts remained after they were resolved.
#[gpui::test]
async fn stashes_refusal_for_conflicts_goes_as_they_are_resolved(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) =
        crate::views::tests::history_window_from(cx, crate::views::tests::history_script(3, 3))
            .await;
    cx.update(|_, cx| cx.set_reduce_motion(true));
    let repository = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
    let _git = two_stashes(&repository);
    clashing_stash(&repository);
    conflict_alone(&repository, "stash@{0}");
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    crate::views::tests::settle(&app, cx).await;
    assert!(app.read_with(cx, |app, _| app.integration_state.is_none()));
    open_selected_stash(&app, cx).await;
    let stashes = app
        .read_with(cx, |app, _| app.recovery.browser.clone())
        .and_then(|browser| browser.upgrade())
        .expect("Stashes is open");
    press_review_restore(&stashes, cx);
    recovery_lands(&app, cx);
    quiet_reads_land(&app, cx);
    crate::views::tests::draw(cx);
    assert_eq!(
        stashes
            .read_with(cx, |stashes, _| stashes.restore_line.clone())
            .as_deref(),
        Some(CONFLICTS_REFUSAL),
        "refused for conflicts alone, which a read finds left"
    );
    let mut heard = Heard::start(cx);
    conflict_resolved(&app, cx, &repository);
    crate::views::tests::draw(cx);
    let line = pause_ended_line(None, REVIEW_RESTORE);
    assert_eq!(
        stashes.read_with(cx, |stashes, _| (
            stashes.restore_line.clone(),
            stashes.pause_ended
        )),
        (None, Some(None)),
        "the refusal gives way in the frame the read finds no conflict"
    );
    assert!(
        cx.debug_bounds("stash-restore-ended").is_some(),
        "the note says none remain"
    );
    let found = reached(cx);
    assert_eq!(
        said_from_the_window(&found, &line, gpui::accesskit::Live::Polite),
        1,
        "the window's announcement says none remain: {found:?}"
    );
    if let Some(heard) = heard.next(cx) {
        assert!(
            heard.iter().filter(|said| **said == *line).count() == 1,
            "AT-SPI announces it once: {heard:?}"
        );
    }
    drop(stashes);
    cx.update(|window, cx| window.close_all_dialogs(cx));
    crate::views::tests::draw(cx);
    drop(fixture);
}

/// The node that announces the open recovery form's refusal: one, at
/// once.
fn refusal_announced(form: PausedForm) -> String {
    let mut announced =
        crate::native_accessibility::written::announced_from("recovery-form-error-");
    assert_eq!(
        announced.len(),
        1,
        "{form:?}: one refusal announced: {announced:?}"
    );
    let (node, how) = announced.pop().expect("the refusal");
    assert_eq!(
        how,
        crate::native_accessibility::written::Announced::ASSERTIVE,
        "{form:?}: the refusal is announced at once"
    );
    // Its name, which AT-SPI announces, and its value, which macOS does.
    let written = crate::native_accessibility::written::get(&node).expect("the refusal's node");
    assert_eq!(
        (written.node.label(), written.node.value()),
        (Some(PAUSED_REFUSAL), Some(PAUSED_REFUSAL)),
        "{form:?}: the refusal is its node's name and value"
    );
    node
}

/// Amend last commit…, opened at rest, is refused while a merge is
/// paused and opens again with the refusal and the reworded title.
#[gpui::test]
async fn the_amend_form_reopens_refused_while_paused(cx: &mut gpui::TestAppContext) {
    reopened_refused_while_paused(cx, PausedForm::Amend).await;
}

/// Save changes to stash…, opened at rest, is refused while a merge is
/// paused and opens again with the refusal and the stash's name.
#[gpui::test]
async fn the_stash_form_reopens_refused_while_paused(cx: &mut gpui::TestAppContext) {
    reopened_refused_while_paused(cx, PausedForm::Stash).await;
}

#[gpui::test]
async fn reset_dialog_guards_hard_enter_and_executes_soft_reset(cx: &mut gpui_kit::TestAppContext) {
    use crate::tags::tests::{draw, git, tagged_repository, window};
    let fixture = tempfile::tempdir().unwrap();
    let repo = tagged_repository(fixture.path());
    let base_oid = String::from_utf8(
        std::process::Command::new("git")
            .arg("-C")
            .arg(repo.path())
            .args(["rev-parse", "HEAD"])
            .env(
                crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
            )
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_owned();
    std::fs::write(repo.path().join("second.txt"), "second commit\n").unwrap();
    git(repo.path(), &["add", "second.txt"]);
    git(repo.path(), &["commit", "--quiet", "-m", "Second commit"]);

    let (app, cx) = window(cx, &repo);
    draw(cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.open_reset_commit(base_oid.clone(), window, cx)
        })
    });
    crate::views::tests::wait_until(cx, &app, "reset dialog opens", |app| {
        app.recovery.task.is_none()
    });
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "reset dialog opened"
    );

    // Selecting Hard mode suppresses accidental bare Enter confirmation.
    let hard = cx
        .debug_bounds("reset-mode-hard")
        .expect("Hard mode toggle drawn");
    cx.simulate_click(hard.center(), gpui::Modifiers::none());
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "bare Enter does not submit Hard reset"
    );

    // Switching to Soft and clicking Confirm resets HEAD while preserving staged files.
    let soft = cx
        .debug_bounds("reset-mode-soft")
        .expect("Soft mode toggle drawn");
    cx.simulate_click(soft.center(), gpui::Modifiers::none());
    draw(cx);
    let confirm = cx
        .debug_bounds("confirm-reset-branch")
        .expect("reset confirm button drawn");
    cx.simulate_click(confirm.center(), gpui::Modifiers::none());
    crate::views::tests::wait_until(cx, &app, "soft reset finishes", |app| {
        app.operation_busy.is_none() && app.commits.first().is_some_and(|c| c.oid == base_oid)
    });

    let status = repo.status().unwrap();
    assert!(
        status
            .entries
            .iter()
            .any(|e| e.path == std::path::Path::new("second.txt") && e.staged.is_some()),
        "soft reset preserves second.txt as staged"
    );
}
