//! Native linear rebase review and interrupted-operation message editing.
use crate::*;
use gitturtle_core::WriteCommand;
#[cfg(test)]
use gitturtle_core::{RebaseAction, RebaseStep};
use gitturtle_recovery_ui::interactive_rebase::{
    InteractiveRebaseHost, MessageForm, RebaseForm, RebasePlanCallback, build_message_dialog,
    build_rebase_dialog,
};
#[cfg(test)]
use gitturtle_recovery_ui::interactive_rebase::{
    keyboard_help, keyboard_help_text, reordered_steps,
};
use gpui_kit::component::WindowExt;
use std::rc::Rc;

pub(crate) use gitturtle_recovery_ui::interactive_rebase::{PREPARING, init};

#[derive(Default)]
pub(super) struct State {
    generation: u64,
    task: Option<Task<()>>,
    dismissed: bool,
    asked_in_changes: bool,
    draft: Option<Entity<RebaseForm>>,
    message: Option<Entity<MessageForm>>,
}

struct AppInteractiveRebaseHost(WeakEntity<GitTurtle>);

impl InteractiveRebaseHost for AppInteractiveRebaseHost {
    fn dialog_refusal(&self, path: Option<&std::path::Path>, cx: &App) -> (bool, bool) {
        self.0
            .upgrade()
            .map_or((true, true), |this| this.read(cx).dialog_refusal(path))
    }

    fn close_rebase_dialog(
        &self,
        path: Option<&std::path::Path>,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.close_dialog(cx);
        window.refresh();
        let _ = self.0.update(cx, |this, cx| {
            if this.path.as_deref() == path && this.page == AppPage::Repository {
                this.cancel_interactive_rebase_action();
                this.read_deferred_working(window, cx);
                this.app_focus.focus(window, cx);
            }
        });
    }

    fn focus_ring_shows(&self, focus: &FocusHandle, cx: &App) -> bool {
        self.0
            .upgrade()
            .is_some_and(|owner| owner.read(cx).focus_ring.shows(focus))
    }

    fn read_rebase_plan(
        &self,
        path: Option<&std::path::Path>,
        base: String,
        on_done: RebasePlanCallback,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(owner) = self.0.upgrade() else {
            return false;
        };
        let path = path.map(std::path::Path::to_owned);
        owner.update(cx, |this, cx| {
            if this.path != path {
                return false;
            }
            this.read_rebase(
                move |repo| repo.interactive_rebase_plan(&base),
                move |result, _, window, cx| on_done(result, window, cx),
                window,
                cx,
            )
        })
    }

    fn confirm_rebase_start(
        &self,
        path: Option<&std::path::Path>,
        explanation: String,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(owner) = self.0.upgrade() else {
            return false;
        };
        let path = path.map(std::path::Path::to_owned);
        owner.update(cx, |this, cx| {
            if this.path == path && this.operation_busy.is_none() {
                window.close_dialog(cx);
                this.app_focus.focus(window, cx);
                this.confirm_git_write(
                    "Start interactive rebase".into(),
                    explanation,
                    "Start rebase",
                    command,
                    window,
                    cx,
                );
                window.refresh();
                true
            } else {
                false
            }
        })
    }

    fn persist_recovery_draft(
        &self,
        key: recovery_drafts::Key,
        value: Option<String>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |owner, cx| {
                owner.persist_recovery_draft(key, value, window, cx);
            });
        }
    }

    fn confirm_rebase_continue(
        &self,
        path: &std::path::Path,
        explanation: String,
        command: WriteCommand,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        let Some(owner) = self.0.upgrade() else {
            return false;
        };
        let path = path.to_owned();
        owner.update(cx, |this, cx| {
            if this.path.as_ref() == Some(&path) && this.operation_busy.is_none() {
                window.close_dialog(cx);
                this.app_focus.focus(window, cx);
                this.confirm_git_write(
                    "Continue interactive rebase".into(),
                    explanation,
                    "Continue rebase",
                    command,
                    window,
                    cx,
                );
                window.refresh();
                true
            } else {
                false
            }
        })
    }

    fn open_rewrite_review(&self, window: &mut Window, cx: &mut App) {
        if let Some(owner) = self.0.upgrade() {
            owner.update(cx, |owner, cx| owner.open_rewrite_review(window, cx));
        }
    }
}

impl GitTurtle {
    pub(super) fn refresh_rebase_message(&self, cx: &mut Context<Self>) {
        if let Some(message) = &self.interactive_rebase.message {
            let message = message.downgrade();
            let owner = cx.entity().downgrade();
            cx.defer(move |cx| {
                let (Some(owner), Some(message)) = (owner.upgrade(), message.upgrade()) else {
                    return;
                };
                let status = owner
                    .read(cx)
                    .recovery_drafts
                    .status_for(&message.read(cx).key);
                message.update(cx, |message, cx| {
                    message.durable_status = status;
                    cx.notify();
                });
            });
        }
    }

    pub(super) fn cancel_interactive_rebase_action(&mut self) {
        self.interactive_rebase.generation = self.interactive_rebase.generation.wrapping_add(1);
        self.interactive_rebase.task = None;
        self.interactive_rebase.dismissed = false;
        if self.operation_busy == Some(PREPARING) {
            self.operation_busy = None;
        }
    }

    pub(super) fn dismiss_interactive_rebase_action(&mut self, dismissed: bool) {
        self.interactive_rebase.dismissed = dismissed && self.interactive_rebase.task.is_some();
    }

    pub(super) fn interactive_rebase_asked_in_changes(&self) -> bool {
        self.interactive_rebase.task.is_some() && self.interactive_rebase.asked_in_changes
    }

    pub(super) fn open_interactive_rebase(
        &mut self,
        base: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.repository.is_none() || self.operation_busy.is_some() {
            return;
        }
        let host: Rc<dyn InteractiveRebaseHost> =
            Rc::new(AppInteractiveRebaseHost(cx.entity().downgrade()));
        let path = self.path.clone();
        let draft = self
            .interactive_rebase
            .draft
            .as_ref()
            .filter(|draft| draft.read(cx).path == path && base.is_none())
            .cloned()
            .unwrap_or_else(|| {
                let host = Rc::clone(&host);
                let path = path.clone();
                cx.new(|cx| {
                    RebaseForm::new(
                        host,
                        path,
                        base.unwrap_or_else(|| "HEAD~1".into()),
                        window,
                        cx,
                    )
                })
            });
        self.interactive_rebase.draft = Some(draft.clone());
        let (sequence, first) = draft.update(cx, |draft, cx| {
            draft.pending = false;
            draft.closed = false;
            draft.body.reveal_next_focus();
            draft.fit.reveal.set(true);
            (draft.focus.clone(), draft.first_focus(cx))
        });
        self.dialog_hints
            .register(&sequence, shortcuts::DialogKeys::RebaseSequence);
        let review_path = self.path.clone();
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            build_rebase_dialog(
                dialog,
                Rc::clone(&host),
                review_path.clone(),
                draft.clone(),
                window,
                cx,
            )
        });
        first.focus(window, cx);
        window.refresh();
    }

    fn read_rebase<T: Send + 'static>(
        &mut self,
        prepare: impl FnOnce(GitRepository) -> anyhow::Result<T> + Send + 'static,
        receive: impl FnOnce(anyhow::Result<T>, &mut Self, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.operation_busy.is_some() || self.page != AppPage::Repository {
            return false;
        }
        let Some(repo) = self.repository.clone() else {
            return false;
        };
        let path = repo.path().to_owned();
        self.cancel_interactive_rebase_action();
        let generation = self.interactive_rebase.generation;
        self.interactive_rebase.asked_in_changes = self.mode == WorkspaceMode::Working;
        self.operation_busy = Some(PREPARING);
        let response = self.operations.submit_read(move || prepare(repo));
        self.interactive_rebase.task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "Rebase preparation was interrupted. Review the sequence again."
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                if this.interactive_rebase.generation != generation {
                    return;
                }
                this.interactive_rebase.task = None;
                if this.operation_busy == Some(PREPARING) {
                    this.operation_busy = None;
                }
                this.read_deferred_working(window, cx);
                if this.path.as_ref() == Some(&path)
                    && this.page == AppPage::Repository
                    && !this.interactive_rebase.dismissed
                {
                    receive(result, this, window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
        true
    }

    pub(super) fn prepare_interactive_rebase_continue(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.read_rebase(
            |repo| {
                let expected = repo.interactive_rebase_resume()?;
                let key = recovery_drafts::Key::message(&expected);
                Ok((expected, key))
            },
            |result, this, window, cx| match result {
                Ok((expected, key)) => {
                    let recovered = this.recovery_drafts.latest(&key);
                    let status = this.recovery_drafts.status_for(&key);
                    let host: Rc<dyn InteractiveRebaseHost> =
                        Rc::new(AppInteractiveRebaseHost(cx.entity().downgrade()));
                    let retained = this
                        .interactive_rebase
                        .message
                        .as_ref()
                        .filter(|form| {
                            let form = form.read(cx);
                            form.key == key
                        })
                        .cloned();
                    let form = if let Some(form) = retained {
                        form.update(cx, |form, _| form.expected = expected);
                        form
                    } else {
                        cx.new(|cx| MessageForm::new(host, expected, key, recovered, window, cx))
                    };
                    form.update(cx, |form, _| {
                        form.closed = false;
                        form.durable_status = status;
                    });
                    this.interactive_rebase.message = Some(form.clone());
                    window.open_alert_dialog(cx, move |dialog, window, _| {
                        build_message_dialog(dialog, form.clone(), window)
                    });
                    window.refresh();
                }
                Err(error) => {
                    this.operation_error = Some(crate::views::OperationFailure::of(&error))
                }
            },
            window,
            cx,
        );
    }
}

#[cfg(test)]
pub(crate) fn rebase_message(app: &GitTurtle, cx: &App) -> Option<Entity<TextareaState>> {
    let form = app.interactive_rebase.message.as_ref()?;
    form.read(cx).editor.clone()
}

#[cfg(test)]
pub(crate) async fn open_loaded(app: &Entity<GitTurtle>, cx: &mut gpui::VisualTestContext) {
    cx.update(|window, cx| app.update(cx, |app, cx| app.open_interactive_rebase(None, window, cx)));
    let form = app.read_with(cx, |app, _| {
        app.interactive_rebase.draft.clone().expect("the form")
    });
    cx.update(|window, cx| form.update(cx, |form, cx| form.load(window, cx)));
    let read = app.update(cx, |app, _| app.interactive_rebase.task.take());
    read.expect("the plan is read").await;
    cx.executor().run_until_parked();
    form.read_with(cx, |form, _| {
        assert!(form.plan.is_some(), "the plan loaded: {:?}", form.error)
    });
}

#[cfg(test)]
pub(crate) fn form_changed(app: &GitTurtle, cx: &App) -> bool {
    app.interactive_rebase.draft.as_ref().is_some_and(|form| {
        let form = form.read(cx);
        form.error.is_some() || form.pending || form.closed
    })
}

#[cfg(test)]
#[path = "interactive_rebase_drag_tests.rs"]
mod drag_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::tests::{draw, tagged_repository, window};
    use core::prelude::v1::test;

    #[gpui::test]
    fn the_keyboard_help_keeps_its_key_names_and_separators_whole(cx: &mut TestAppContext) {
        let keys = [
            "↑/↓".to_owned(),
            shortcuts::key_label("alt-up"),
            shortcuts::key_label("alt-down"),
            "P/R/E/S/F/D".to_owned(),
        ];
        let runs: Vec<SharedString> = crate::phrase_runs(&keyboard_help_text())
            .into_iter()
            .flat_map(|phrase| phrase.runs)
            .collect();
        crate::phrase_tests::sweep(
            cx,
            ("rebase-keyboard-help", "rebase-keyboard-help"),
            &keyboard_help_text(),
            &keys,
            move |window| {
                crate::phrase_tests::widest(&runs, crate::appearance::ui_text(11.), window)
            },
            || {
                keyboard_help()
                    .text_size(crate::appearance::ui_text(11.))
                    .into_any_element()
            },
        );
    }

    #[gpui::test]
    async fn the_status_bar_names_the_dialogs_keys_and_never_the_pages(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let repo = tagged_repository(directory.path());
        let (app, cx) = window(cx, &repo);
        let hints = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| app.update(cx, |app, cx| app.status_hints(window, cx)))
        };
        let drawn = |cx: &mut VisualTestContext| cx.debug_bounds("status-hints").is_some();
        let escape = |cx: &mut VisualTestContext, hints: &str| {
            let verb = hints
                .rsplit_once("Esc ")
                .and_then(|(_, rest)| rest.split(" · ").next())
                .unwrap_or_default()
                .to_owned();
            let button = cx
                .debug_bounds(format!("dialog-dismiss: {verb}").leak())
                .is_some();
            (verb, button)
        };
        let page = hints(cx).expect("History names its keys");
        assert!(
            page.contains(&format!("{}F Search", primary_label())),
            "{page}"
        );
        assert!(drawn(cx));

        cx.update(|window, cx| app.update(cx, |app, cx| app.open_reflog_browser(window, cx)));
        draw(cx);
        assert!(cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(hints(cx), None, "the Reflog");
        assert!(!drawn(cx), "the Reflog");
        cx.update(|window, cx| window.close_dialog(cx));
        draw(cx);
        assert_eq!(hints(cx).as_ref(), Some(&page), "after the Reflog");

        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_interactive_rebase(None, window, cx))
        });
        draw(cx);
        assert_eq!(hints(cx), None, "the base field");
        assert!(!drawn(cx), "the base field");

        let form = app.read_with(cx, |app, _| app.interactive_rebase.draft.clone().unwrap());
        cx.update(|window, cx| form.update(cx, |form, cx| form.load(window, cx)));
        let read = app.update(cx, |app, _| app.interactive_rebase.task.take());
        read.expect("the plan is read").await;
        draw(cx);
        assert!(cx.update(|window, cx| form.read(cx).focus.is_focused(window)));
        assert_eq!(
            hints(cx),
            Some(format!(
                "↑↓ Select · {} / {} Reorder · Esc Close",
                shortcuts::key_label("alt-up"),
                shortcuts::key_label("alt-down")
            )),
            "the rebase sequence"
        );
        assert!(drawn(cx), "the rebase sequence");
        let sequence = hints(cx).unwrap();
        assert_eq!(
            escape(cx, &sequence),
            ("Close".to_owned(), true),
            "the rebase sequence's Escape and its button"
        );

        cx.simulate_keystrokes("escape");
        draw(cx);
        assert!(!cx.update(|window, cx| window.has_active_dialog(cx)));
        assert_eq!(hints(cx).as_ref(), Some(&page), "after the rebase dialog");

        for (keys, open, verb, help) in [
            (
                shortcuts::DialogKeys::Palette,
                GitTurtle::open_command_palette
                    as fn(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>),
                "Cancel",
                "Escape cancels",
            ),
            (
                shortcuts::DialogKeys::QuickOpen,
                GitTurtle::open_quick_file,
                "Cancel",
                "Escape cancels",
            ),
            (
                shortcuts::DialogKeys::Shortcuts,
                GitTurtle::shortcut_help,
                "Close",
                "Escape closes",
            ),
        ] {
            cx.update(|window, cx| app.update(cx, |app, cx| open(app, window, cx)));
            let help = format!("dialog-help-escape: {help}").leak();
            for _ in 0..20 {
                cx.executor()
                    .advance_clock(std::time::Duration::from_millis(150));
                std::thread::sleep(std::time::Duration::from_millis(5));
                draw(cx);
                if cx.debug_bounds(help).is_some() {
                    break;
                }
            }
            assert!(cx.debug_bounds(help).is_some(), "{keys:?}: {help}");
            let named = hints(cx);
            assert_eq!(named, Some(keys.key_hints().whole()), "{keys:?}");
            let named = named.unwrap();
            assert!(!named.contains("Search"), "{keys:?}");
            assert!(drawn(cx), "{keys:?}");
            assert_eq!(
                escape(cx, &named),
                (verb.to_owned(), true),
                "{keys:?}: {named}"
            );
            cx.simulate_keystrokes("escape");
            draw(cx);
            assert!(
                !cx.update(|window, cx| window.has_active_dialog(cx)),
                "{keys:?}"
            );
            assert_eq!(hints(cx).as_ref(), Some(&page), "after {keys:?}");
        }
        assert!(
            shortcuts::DialogKeys::Palette
                .key_hints()
                .whole()
                .contains(shortcuts::ENTER)
        );
    }

    #[gpui::test]
    async fn changes_after_load_commits_ends_drops_no_plan(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().unwrap();
        let repo = tagged_repository(directory.path());
        let (app, cx) = window(cx, &repo);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| app.open_interactive_rebase(None, window, cx))
        });
        let form = app.read_with(cx, |app, _| {
            app.interactive_rebase.draft.clone().expect("the form")
        });
        cx.update(|window, cx| form.update(cx, |form, cx| form.load(window, cx)));
        assert_eq!(
            app.read_with(cx, |app, _| app.operation_busy),
            Some(PREPARING)
        );
        app.read_with(cx, |app, _| app.operations.drain());
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(app.operation_busy, None, "the preparation ended");
            assert!(app.interactive_rebase.task.is_none(), "it no longer runs");
        });
        form.read_with(cx, |form, _| {
            assert!(form.plan.is_some(), "the plan loaded")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
        assert!(
            !app.read_with(cx, |app, _| app.interactive_rebase.dismissed),
            "Changes drops no plan"
        );
    }
}
