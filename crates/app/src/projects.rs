use crate::{
    GitTurtle,
    preferences::{Preferences, directory_name},
};
use gpui_kit::component::{
    Disableable, WindowExt,
    button::ButtonVariants,
    dialog::{Cancel, Confirm, DialogFooter},
};
use gpui_kit::*;
#[cfg(test)]
use std::collections::HashMap;
use std::{
    path::{Path, PathBuf},
    rc::Rc,
};

#[cfg(test)]
pub(crate) use gitturtle_projects_ui::projects::location_drawn;
pub use gitturtle_projects_ui::projects::{
    ProjectEvent, ProjectHub, RenameProjectForm, RenameProjectHost,
};

struct AppRenameHost(WeakEntity<GitTurtle>);

impl RenameProjectHost for AppRenameHost {
    fn rename_project(
        &self,
        path: PathBuf,
        name: Option<String>,
        form: WeakEntity<RenameProjectForm>,
        window: &mut Window,
        cx: &mut App,
    ) -> bool {
        self.0
            .update(cx, |owner, cx| {
                owner.rename_project(path, name, form, window, cx)
            })
            .is_ok()
    }
}

impl GitTurtle {
    /// The name this project shows in the client. Everything that lists a
    /// repository goes through here, so a rename is consistent across the
    /// hub, tabs, menus and status text.
    pub(super) fn project_name(&self, path: &Path) -> String {
        self.project_names
            .get(path)
            .cloned()
            .unwrap_or_else(|| directory_name(path))
    }

    pub(super) fn open_rename_project(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let current = self.project_names.get(&path).cloned();
        // Each opening starts with the saved value, including after Cancel.
        let owner: Rc<dyn RenameProjectHost> = Rc::new(AppRenameHost(cx.entity().downgrade()));
        let form = cx.new(|cx| RenameProjectForm::new(owner, path, current, window, cx));
        let focus_form = form.downgrade();
        self.rename_project = Some(form.clone());
        window.open_alert_dialog(cx, move |dialog, window, cx| {
            let submit = form.clone();
            let cancel = form.clone();
            let pending = form.read(cx).pending;
            dialog
                .title("Rename project")
                .width(crate::appearance::dialog_width(px(520.), window))
                .max_h(crate::appearance::dialog_max_height(window))
                .child(form.clone())
                .keyboard(!pending)
                .footer(
                    DialogFooter::new()
                        .child(
                            crate::button("cancel-rename-project", "Cancel", "", false)
                                .disabled(pending)
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(Cancel), cx)
                                }),
                        )
                        .child(
                            crate::button(
                                "save-project-name",
                                if pending { "Saving…" } else { "Save name" },
                                "",
                                false,
                            )
                            .primary()
                            .disabled(pending)
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                            }),
                        ),
                )
                .on_ok(move |_, window, cx| {
                    submit.update(cx, |form, cx| form.submit(window, cx));
                    false
                })
                .on_cancel(move |_, _, cx| {
                    cancel.update(cx, |form, _| {
                        if form.pending {
                            return false;
                        }
                        form.visible = false;
                        true
                    })
                })
        });
        window.refresh();
        window.on_next_frame(move |window, cx| {
            let _ = focus_form.update(cx, |form, cx| {
                if form.visible {
                    form.input.update(cx, |input, cx| {
                        input.focus(window, cx);
                        input.select_all(window, cx);
                    });
                }
            });
        });
    }

    /// App data only. `None` restores the folder name. The write shares the
    /// serialized preference executor with settings and recents.
    pub(super) fn rename_project(
        &mut self,
        path: PathBuf,
        name: Option<String>,
        form: WeakEntity<RenameProjectForm>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let response = self
            .preferences_writer
            .submit(move || Preferences::save_project_name(&path, name.as_deref()));
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!(
                    "The settings writer stopped before reporting a result"
                ))
            });
            let _ = this.update_in(cx, |this, window, cx| {
                this.finish_project_rename(form, result, window, cx);
            });
        })
        .detach();
    }

    fn finish_project_rename(
        &mut self,
        form: WeakEntity<RenameProjectForm>,
        result: anyhow::Result<Preferences>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let visible = self.rename_project.as_ref().is_some_and(|current| {
            current.entity_id() == form.entity_id() && current.read(cx).visible
        });
        match result {
            Ok(preferences) => {
                self.project_names = preferences.project_names;
                let names = self.project_names.clone();
                self.hub.update(cx, |hub, cx| hub.set_names(names, cx));
                self.rebuild_navigation(cx);
                self.rebuild_project_rows();
                let _ = form.update(cx, |form, cx| {
                    form.pending = false;
                    form.visible = false;
                    cx.notify();
                });
                if visible {
                    window.close_dialog(cx);
                    self.rename_project = None;
                }
            }
            Err(error) => {
                let _ = form.update(cx, |form, cx| {
                    form.pending = false;
                    form.refuse(format!("Could not save the project name: {error:#}"));
                    cx.notify();
                });
            }
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;
    use gitturtle_projects_ui::projects::{
        HUB_ICON_PATHS, RECENT_COUNTS_BUILT, RECENT_ROWS_BUILT, RECENT_TEXT,
    };
    use std::{cell::RefCell, rc::Rc};

    /// Projects opens with focus on its selected action tab, whose ring the
    /// first frame draws whole, at 13 pt in a full window and 18 pt in a
    /// 461 × 490 half tile, and the application's keys still reach the
    /// window. It opened with focus on the window's root, which draws
    /// nothing, so the page showed no focus until a Tab landed on Menu.
    #[gpui::test]
    async fn projects_open_with_the_selected_action_tab_focused_and_ringed(
        cx: &mut TestAppContext,
    ) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        crate::focus_ring::sweep::prepare(&app, cx);
        for (text, width, height) in [(13, 1280., 800.), (18, 461., 490.)] {
            let at = format!("{text} pt in {width} × {height}");
            cx.update(|window, cx| crate::appearance::apply_text_sizes(text, 12, window, cx));
            cx.simulate_resize(size(px(width), px(height)));
            cx.update(|window, cx| app.update(cx, |app, cx| app.show_projects(window, cx)));
            crate::tags::tests::draw(cx);
            cx.update(|window, cx| {
                let app = app.read(cx);
                assert!(app.page == crate::AppPage::Projects, "{at}");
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
            cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
            crate::tags::tests::draw(cx);
        }
        cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// The hub draws every icon from the path the shared helpers keep for
    /// its symbol ([`hub_icon_path`]): frames at rest find each icon's path
    /// without an allocation, on Open, its tabs', its panel's, its two
    /// features' and each recent row's, and on Clone, whose panel and submit
    /// draw the tab's own symbol, which a mode change formats again nowhere;
    /// with the kept paths forgotten, the next frame formats each symbol
    /// once, however many icons draw it, and frames after it none. The hub
    /// formatted every icon's path in every frame, at least eleven on Open.
    #[gpui::test]
    fn the_hub_formats_no_icon_path_at_rest(cx: &mut TestAppContext) {
        // Empty, as a GPUI test's seeds share the thread and its cache.
        gitturtle_projects_ui::projects::register_alloc_probe(crate::test_support::allocations);
        crate::forget_symbol_text();
        cx.update(gpui_kit::init);
        let recent = vec![
            PathBuf::from("/projects/turtle-client"),
            PathBuf::from("/projects/turtle-core"),
        ];
        let captured = Rc::new(RefCell::new(None));
        let observed = captured.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let hub =
                cx.new(|cx| ProjectHub::new(recent, HashMap::new(), "main".into(), window, cx));
            *captured.borrow_mut() = Some(hub.clone());
            gpui_kit::component::Root::new(hub, window, cx)
        });
        let hub = observed.borrow_mut().take().unwrap();
        cx.simulate_resize(size(px(1280.), px(800.)));
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        };
        let formatted = || crate::SYMBOL_TEXT_FORMATTED.get();
        let kept = || crate::SYMBOL_TEXT.with_borrow(|kept| kept.len());
        // The icon paths each frame at rest draws, none allocating or
        // formatting.
        let at_rest = |at: &str, cx: &mut VisualTestContext| {
            let before = formatted();
            HUB_ICON_PATHS.set((0, 0));
            for _ in 0..3 {
                hub.update(cx, |_, cx| cx.notify());
                draw(cx);
            }
            let (paths, allocations) = HUB_ICON_PATHS.get();
            assert_eq!(paths % 3, 0, "{at}: each frame draws the same icons");
            assert_eq!(allocations, 0, "{at}: frames at rest allocate no icon path");
            assert_eq!(formatted(), before, "{at}: frames at rest format no symbol");
            paths / 3
        };
        draw(cx);
        assert!(formatted() > 0, "the first frame formats the hub's symbols");
        let open = at_rest("Open", cx);
        assert!(
            open >= 11,
            "each frame draws at least Open's three tabs', its panel's, two \
             features', the recent heading's and two rows' two icons each: {open}"
        );

        let before = formatted();
        cx.update(|window, cx| hub.update(cx, |hub, cx| hub.select_clone_mode(window, cx)));
        draw(cx);
        assert_eq!(
            formatted(),
            before + 1,
            "Clone's panel and submit reuse its tab's symbol; only the disclosure chevron is new"
        );
        let clone = at_rest("Clone", cx);
        assert!(
            clone >= 10,
            "each frame draws at least Clone's three tabs', its panel's, its \
             submit's, the recent heading's and two rows' two icons each: {clone}"
        );

        gitturtle_projects_ui::projects::register_alloc_probe(crate::test_support::allocations);
        crate::forget_symbol_text();
        let before = formatted();
        HUB_ICON_PATHS.set((0, 0));
        draw(cx);
        let (paths, allocations) = HUB_ICON_PATHS.get();
        assert!(allocations > 0, "forgotten, the paths are formatted again");
        assert_eq!(
            formatted() - before,
            kept(),
            "each symbol drawn is formatted once"
        );
        assert!(
            paths > kept(),
            "though some symbols draw more than one icon: {paths} paths, {} symbols",
            kept()
        );
        assert_eq!(at_rest("Clone again", cx), clone);
        assert_eq!(
            gitturtle_projects_ui::projects::hub_icon_path("remote").as_ref(),
            "icons/remote.svg",
            "a symbol's kept path"
        );
    }

    /// A recent row's text is kept for its project ([`ProjectHub::row_text`])
    /// and the list's count with its label ([`ProjectHub::count_text`]):
    /// with three recent projects, one renamed, the first frame builds each
    /// row's text and the count once, and frames at rest build none of it,
    /// their lookups allocating nothing; renaming another project rebuilds
    /// that row's text once and no other, and a project newly opened builds
    /// its own row's text and the count once, the others kept; with one
    /// project dropped as another opens, the dropped one's text goes and
    /// every row is still drawn; and a search every project matches, one
    /// that narrows the list and a cleared one each build the count and its
    /// label once and no row's text. Each row's text is kept as it now
    /// reads, and the count's label is written to its node as it now reads.
    /// Every frame formatted each row's location and its controls' names,
    /// cloned its path twice, and formatted the count.
    #[gpui::test]
    fn the_hub_builds_a_recent_row_s_text_only_when_its_project_changes(cx: &mut TestAppContext) {
        gitturtle_projects_ui::projects::register_alloc_probe(crate::test_support::allocations);
        cx.update(gpui_kit::init);
        let client = PathBuf::from("/projects/turtle-client");
        let core = PathBuf::from("/projects/turtle-core");
        let docs = PathBuf::from("/projects/turtle-docs");
        let recent = vec![client.clone(), core.clone(), docs.clone()];
        let names = HashMap::from([(client.clone(), "Shell".to_owned())]);
        let captured = Rc::new(RefCell::new(None));
        let observed = captured.clone();
        let built = || (RECENT_ROWS_BUILT.get(), RECENT_COUNTS_BUILT.get());
        let before = built();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let hub = cx.new(|cx| ProjectHub::new(recent, names, "main".into(), window, cx));
            *captured.borrow_mut() = Some(hub.clone());
            gpui_kit::component::Root::new(hub, window, cx)
        });
        let hub = observed.borrow_mut().take().unwrap();
        cx.simulate_resize(size(px(1280.), px(800.)));
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        };
        let since = |before: (usize, usize)| {
            let after = built();
            (after.0 - before.0, after.1 - before.1)
        };
        let at_rest = |at: &str, rows: usize, cx: &mut VisualTestContext| {
            let before = built();
            RECENT_TEXT.set((0, 0));
            for _ in 0..3 {
                hub.update(cx, |_, cx| cx.notify());
                draw(cx);
            }
            let (lookups, allocations) = RECENT_TEXT.get();
            assert!(
                lookups >= 3 * (rows + 1),
                "{at}: each frame draws every row's text and the count: {lookups}"
            );
            assert_eq!(allocations, 0, "{at}: frames at rest allocate none of it");
            assert_eq!(
                since(before),
                (0, 0),
                "{at}: frames at rest build none of it"
            );
        };
        // A row's name, location and controls' names, and the count's label,
        // as drawn.
        let row = |path: &Path, cx: &mut VisualTestContext| {
            hub.read_with(cx, |hub, _| {
                hub.kept_row_text(path).expect("the row's text")
            })
        };
        // The count as drawn, and its label as its node was last written.
        let count = |cx: &mut VisualTestContext| {
            let drawn = hub.read_with(cx, |hub, _| hub.kept_count_text());
            let label = crate::native_accessibility::written::get("recent-projects-count")
                .and_then(|written| written.node.label().map(str::to_owned));
            (drawn, label)
        };
        let recent_label =
            |recent: usize| crate::counted(recent, "recent project", "recent projects");
        // Types `query` into the search, which narrows the list.
        let search = |query: &'static str, cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                hub.update(cx, |hub, cx| {
                    hub.search_recent(query, window, cx);
                })
            });
            draw(cx);
        };
        draw(cx);
        assert_eq!(since(before), (3, 1), "each row's text and the count once");
        assert_eq!(
            row(&client, cx),
            (
                "Shell".to_owned(),
                "turtle-client · /projects".to_owned(),
                "Open Shell, /projects/turtle-client".to_owned(),
                "Rename Shell, /projects/turtle-client".to_owned(),
            )
        );
        assert_eq!(row(&core, cx).1, "/projects", "a folder's own name");
        at_rest("three recent projects", 3, cx);

        let before = built();
        hub.update(cx, |hub, cx| {
            hub.set_names(
                HashMap::from([
                    (client.clone(), "Shell".to_owned()),
                    (core.clone(), "Engine".to_owned()),
                ]),
                cx,
            )
        });
        draw(cx);
        assert_eq!(since(before), (1, 0), "the renamed row's text once");
        assert_eq!(
            row(&core, cx),
            (
                "Engine".to_owned(),
                "turtle-core · /projects".to_owned(),
                "Open Engine, /projects/turtle-core".to_owned(),
                "Rename Engine, /projects/turtle-core".to_owned(),
            )
        );
        at_rest("a project renamed", 3, cx);

        let site = PathBuf::from("/projects/turtle-site");
        let before = built();
        hub.update(cx, |hub, cx| {
            hub.set_recent(
                vec![site.clone(), client.clone(), core.clone(), docs.clone()],
                cx,
            )
        });
        draw(cx);
        assert_eq!(
            since(before),
            (1, 1),
            "the new row's text and the count once"
        );
        assert_eq!(row(&site, cx).2, "Open turtle-site, /projects/turtle-site");
        assert_eq!(count(cx), (Some("4".to_owned()), Some(recent_label(4))));
        at_rest("a project opened", 4, cx);

        // One project dropped and another opened: the row built for the new
        // one leaves only the recent projects' text kept, and every row the
        // list draws is still drawn.
        let blog = PathBuf::from("/projects/turtle-blog");
        let shown = vec![blog.clone(), site.clone(), client.clone(), core.clone()];
        let before = built();
        hub.update(cx, |hub, cx| hub.set_recent(shown.clone(), cx));
        draw(cx);
        assert_eq!(since(before), (1, 0), "the new row's text once");
        let kept = hub.read_with(cx, |hub, _| {
            let mut kept: Vec<PathBuf> = hub.row_text.borrow().keys().cloned().collect();
            kept.sort();
            kept
        });
        let mut recent = shown.clone();
        recent.sort();
        assert_eq!(kept, recent, "the dropped project's text goes");
        let rows = [
            "recent-project-0",
            "recent-project-1",
            "recent-project-2",
            "recent-project-3",
        ];
        for (row, path) in rows.into_iter().zip(&shown) {
            assert!(
                cx.debug_bounds(row).is_some(),
                "the row of {path:?} is drawn"
            );
        }
        assert_eq!(row(&blog, cx).2, "Open turtle-blog, /projects/turtle-blog");
        at_rest("a project dropped", 4, cx);

        // A search that every project matches, one that narrows the list and
        // a cleared one each build the count and its label once, and no row.
        let matching = |matching: usize| {
            format!(
                "{} out of {}",
                crate::counted(matching, "matching project", "matching projects"),
                recent_label(4)
            )
        };
        for (query, rows, expected) in [
            ("turtle", 4, (Some("4 of 4".to_owned()), Some(matching(4)))),
            ("core", 1, (Some("1 of 4".to_owned()), Some(matching(1)))),
            ("", 4, (Some("4".to_owned()), Some(recent_label(4)))),
        ] {
            let before = built();
            search(query, cx);
            assert_eq!(since(before), (0, 1), "{query:?}: the count once");
            assert_eq!(count(cx), expected, "{query:?}");
            at_rest(query, rows, cx);
        }
    }

    /// An Open the worker drops unanswered, with no newer read in its
    /// place, fails as an interrupted read does (`GitTurtle::request`): the
    /// window returns to the hub, which is no longer busy, so its actions
    /// are available again, and says why, announced at once, as the window
    /// does. Ended as any other dropped read is, it left the window on the
    /// repository page with nothing read and nothing to say why, and the
    /// hub busy behind it, its actions refused.
    #[gpui::test]
    async fn an_open_dropped_unanswered_fails_as_interrupted(cx: &mut TestAppContext) {
        use crate::native_accessibility::written;
        let (fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let other = crate::views::tests::fixture_repository(fixture.path().join("other"));
        cx.update(|window, cx| app.update(cx, |app, cx| app.show_projects(window, cx)));
        crate::views::tests::draw(cx);
        let hub = app.read_with(cx, |app, _| app.hub.clone());
        let reader = app.read_with(cx, |app, _| app.worker.hold());
        hub.update(cx, |hub, cx| {
            hub.emit_operation(ProjectEvent::Open(other.path().to_owned()), cx)
        });
        cx.executor().run_until_parked();
        assert!(
            app.read_with(cx, |app, _| app.loading.is_some())
                && hub.read_with(cx, |hub, _| hub.shown_busy()),
            "the Open waits on the held reader, the hub busy"
        );
        // Dropped unanswered, as a cancel that leaves the read's generation
        // as it was drops it.
        app.read_with(cx, |app, _| app.worker.cancel());
        drop(reader);
        cx.executor().run_until_parked();
        written::forget();
        crate::views::tests::draw(cx);
        assert!(
            app.read_with(cx, |app, _| app.loading.is_none()),
            "the Open ended"
        );
        assert!(
            !hub.read_with(cx, |hub, _| hub.shown_busy()),
            "the hub is no longer busy"
        );
        assert!(
            app.read_with(cx, |app, _| app.page == crate::AppPage::Projects),
            "the window is back on the hub"
        );
        let error = hub.read_with(cx, |hub, _| hub.shown_error().map(str::to_owned));
        assert_eq!(
            error.as_deref(),
            Some("Repository read was interrupted. Open the repository again to retry."),
            "the hub says why"
        );
        assert_eq!(
            app.read_with(cx, |app, _| app.error.clone()),
            error,
            "and so does the window"
        );
        let announced = written::announced_from("project-hub-error");
        assert!(
            announced.len() == 1 && announced[0].1 == written::Announced::ASSERTIVE,
            "announced at once: {announced:?}"
        );
    }
}

#[cfg(test)]
mod rename_tests;
