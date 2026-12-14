//! Host integration for [`gitturtle_diff_ui::conflicts`].

use crate::*;
use gitturtle_core::{ConflictResolution, IntegrationCommand, MAX_DIFF_BYTES, WriteCommand};
pub use gitturtle_diff_ui::conflicts::*;
use std::sync::Arc;

impl GitTurtle {
    /// Builds the conflict view for `presentation` unless one is open.
    /// `activated` says the preview answers the person's explicit choice of
    /// the file, a click on its row or Enter on it
    /// ([`GitTurtle::activate_working_preview`]): the view's result draft,
    /// where it opens, takes focus. Any other preview shows the view and
    /// leaves focus where it is: one a passive read lands, as a quiet
    /// refresh or a write's status read does finding the selected file
    /// conflicted, and one an arrow key's selection lands, which selects
    /// rather than activates, so the next arrow moves on through the list
    /// rather than the draft's caret.
    pub(super) fn ensure_conflict_view(
        &mut self,
        presentation: Arc<Presentation>,
        activated: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.conflict_view.is_some() {
            return;
        }
        let draft_key = (
            self.path.clone().unwrap_or_default(),
            presentation.snapshot.path.clone(),
        );
        let persistent_key = recovery_drafts::Key::conflict(
            &draft_key.0,
            &draft_key.1,
            presentation.identity.durable.clone(),
        );
        let recovered = self.recovery_drafts.latest(&persistent_key);
        let draft = self
            .conflict_drafts
            .get(&draft_key)
            .filter(|draft| draft.identity.durable == presentation.identity.durable)
            .map(|draft| draft.text.clone());
        let retained_bytes = self
            .conflict_drafts
            .iter()
            .filter(|(key, _)| *key != &draft_key)
            .fold(0usize, |total, (_, draft)| {
                total.saturating_add(draft.text.len())
            });
        let draft_limit = MAX_RETAINED_DRAFT_BYTES
            .saturating_sub(retained_bytes)
            .min(MAX_DIFF_BYTES);
        let view = cx.new(|cx| {
            ConflictView::new(
                Arc::clone(&presentation),
                persistent_key.clone(),
                draft,
                draft_limit,
                window,
                cx,
            )
        });
        view.update(cx, |view, cx| {
            view.durable_status = self.recovery_drafts.status_for(&persistent_key);
            if let Some(recovered) = recovered {
                view.durable_saved = Some((recovered.key == persistent_key, recovered.text));
            }
            if activated {
                view.focus_resolution(window, cx);
            }
        });
        let snapshot = Arc::clone(&presentation.snapshot);
        let identity = presentation.identity.clone();
        let path = self.path.clone();
        self.conflict_subscription = Some(cx.subscribe_in(&view, window, move |this, _, event, window, cx| {
            if this.path != path { return; }
            // Draft text is local UI state and must survive an unrelated plan
            // read. Only executable actions are disabled while Git is busy.
            if let ConflictEvent::Draft(value) = event {
                this.conflict_drafts.insert(draft_key.clone(), Draft { identity: identity.clone(), text: value.clone() });
                this.persist_recovery_draft(persistent_key.clone(), Some(value.clone()), window, cx);
                return;
            }
            if this.operation_busy.is_some() { return; }
            match event {
                ConflictEvent::Draft(_) => unreachable!("drafts are saved before the operation guard"),
                ConflictEvent::RecoveryDrafts => this.open_recovery_drafts(window, cx),
                ConflictEvent::Resolve(resolution) => {
                    let file = snapshot.path.to_string_lossy();
                    let effect = match resolution {
                        ConflictResolution::Save { .. } => "Save the result draft to the working file without staging it. The file remains unresolved in the index.",
                        ConflictResolution::Manual { .. } => "Save the text you entered and stage this file.",
                        ConflictResolution::Current | ConflictResolution::Incoming => "Replace the working file with the selected complete version and stage it. Choosing an absent version deletes the file.",
                        ConflictResolution::MarkResolved => "Stage the working file exactly as reviewed. Ensure all conflict markers have been resolved.",
                    };
                    let save_only = matches!(resolution, ConflictResolution::Save { .. });
                    this.confirm_git_write(format!("{} {file}", if save_only { "Save draft for" } else { "Resolve" }), format!("{effect}\n\nOnly {file} is affected. A newer edit or operation state will require a fresh review."), if save_only { "Save draft" } else { "Resolve file" },
                        WriteCommand::Integration(IntegrationCommand::Resolve { expected: Arc::clone(&snapshot), resolution: resolution.clone() }), window, cx);
                }
                ConflictEvent::OpenEditor => {
                    let Some(repo) = this.repository.clone() else { return; };
                    let repo_root = repo.path().to_owned();
                    let editor = this.settings.external_editor.trim().to_owned();
                    let terminal = this.settings.external_terminal.trim().to_owned();
                    let snapshot = Arc::clone(&snapshot);
                    let response = this.operations.submit_read(move || {
                        let path = repo.conflict_editor_path(&snapshot)?;
                        let opened = crate::platform_polish::open_file_in_editor(
                            &editor,
                            &terminal,
                            &repo_root,
                            &path,
                            None,
                        )?;
                        Ok((path, opened))
                    });
                    cx.spawn_in(window, async move |this, cx| {
                        let result = response.await.unwrap_or_else(|_| Err(anyhow::anyhow!("Editor handoff interrupted")));
                        let _ = this.update_in(cx, |this, window, cx| {
                            match result {
                                Ok((_, Some(_))) => {
                                    this.operation_notice = Some("Edit and save the file, then refresh to review and stage the resolution.".into());
                                }
                                Ok((_, None)) => {
                                    this.show_settings(window, cx);
                                    this.operation_notice = Some(crate::platform_polish::EDITOR_NEEDED.into());
                                }
                                Err(error) => this.operation_error = Some(crate::views::OperationFailure::of(&error)),
                            }
                            cx.notify();
                        });
                    }).detach();
                }
            }
        }));
        self.conflict_view = Some(view);
    }

    /// Activates the open conflict view, as the person's choice of its file
    /// does: its result draft, where it is open, takes focus. Returns
    /// whether a view was open.
    pub(super) fn activate_conflict_view(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(view) = self.conflict_view.clone() else {
            return false;
        };
        view.update(cx, |view, cx| view.focus_resolution(window, cx));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tags::tests::rendered;
    use core::prelude::v1::test;
    use gitturtle_ui::test_support::draw as settle;
    /// The review's controls, by the debug selector each is drawn under,
    /// which is also the id its Button tracks focus under.
    const REVIEW_CONTROLS: [&str; 19] = [
        "saved-conflict-drafts",
        "conflict-branches",
        "conflict-base",
        "conflict-block-mode",
        "conflict-whole-mode",
        "external-conflict-editor",
        "previous-conflict-block",
        "next-conflict-block",
        "accept-current-block",
        "accept-incoming-block",
        "accept-both-block",
        "copy-saved-conflict",
        "restore-saved-conflict",
        "resolve-current",
        "resolve-incoming",
        "manual-resolution",
        "mark-conflict-resolved",
        "save-conflict-draft",
        "save-conflict-resolution",
    ];

    /// The control of the review holding focus: a Button by its selector,
    /// the result draft as `conflict-result-draft`, a version's text as
    /// `base-version`, `current-version` or `incoming-version`.
    fn focused_control(
        cx: &mut VisualTestContext,
        view: &Entity<ConflictView>,
    ) -> Option<&'static str> {
        cx.update(|window, cx| {
            let view = view.read(cx);
            if let Some(id) = view.body_handle().focused(window) {
                return REVIEW_CONTROLS
                    .into_iter()
                    .find(|control| ElementId::from(*control) == id);
            }
            if view.resolution_focused(window, cx) {
                return Some("conflict-result-draft");
            }
            view.reader_editors()
                .iter()
                .enumerate()
                .find_map(|(side, reader)| {
                    reader
                        .as_ref()
                        .filter(|reader| reader.focus_handle(cx).contains_focused(window, cx))
                        .map(|_| ["base-version", "current-version", "incoming-version"][side])
                })
        })
    }

    /// With the body at its top and focus on its first control, presses
    /// `key` until focus reaches the result draft, which keeps Tab and
    /// Shift+Tab for indenting, or comes back to a control it has visited,
    /// and returns the controls focus lay on in order, the first control
    /// among them for Tab. After each press the focused control, grown by its
    /// ring's room, lies inside the review's body as drawn, and so it does in
    /// every frame painted after the press, the first that draws the focus
    /// included.
    fn walk(
        cx: &mut VisualTestContext,
        view: &Entity<ConflictView>,
        key: &str,
        at: &str,
    ) -> Vec<&'static str> {
        const FIRST: &str = "saved-conflict-drafts";
        let body = cx.read(|cx| view.read(cx).body.clone());
        let room = cx.read(crate::appearance::button_ring_room);
        let slack = px(0.01);
        cx.update(|window, cx| {
            body.scroll().set_offset(Point::default());
            body.focus(FIRST, cx).focus(window, cx);
        });
        settle(cx);
        assert_eq!(focused_control(cx, view), Some(FIRST), "{at}");
        let mut visited = Vec::new();
        if key == "tab" {
            visited.push(FIRST);
        }
        for _ in 0..REVIEW_CONTROLS.len() + 4 {
            body.take_painted();
            cx.simulate_keystrokes(key);
            settle(cx);
            let control = focused_control(cx, view)
                .unwrap_or_else(|| panic!("{at}: {key} focuses a control of the review"));
            if visited.contains(&control) {
                break;
            }
            let review = cx.debug_bounds("conflict-review").expect("the review");
            let drawn = match control {
                "conflict-result-draft" => cx.debug_bounds(control),
                control if control.ends_with("-version") => None,
                control => cx.debug_bounds(control),
            };
            if let Some(drawn) = drawn {
                let ring = drawn.dilate(room);
                assert!(
                    ring.top() + slack >= review.top() && ring.bottom() <= review.bottom() + slack,
                    "{at}: after {key}, {control} with its ring, {ring:?}, lies outside the \
                     review's body, {review:?}"
                );
            }
            let frames = body.take_painted();
            assert!(
                !frames.is_empty(),
                "{at}: {key} onto {control} paints the body"
            );
            for (index, frame) in frames.iter().enumerate() {
                let ring = frame
                    .control
                    .unwrap_or_else(|| panic!("{at}: frame {index} after {key} draws {control}"))
                    .dilate(room);
                assert!(
                    ring.top() + slack >= frame.viewport.top()
                        && ring.bottom() <= frame.viewport.bottom() + slack,
                    "{at}: frame {index} after {key} paints {control} with its ring, {ring:?}, \
                     outside the body, {:?}",
                    frame.viewport
                );
            }
            visited.push(control);
            if control == "conflict-result-draft" {
                break;
            }
        }
        visited
    }

    /// The whole window, built as the app opens its own
    /// ([`crate::views::tests::history_window_from`]): its tab strip,
    /// header, Git actions and status bar around the page, in Midnight. It
    /// shows Working Changes, its rows read, on a merge stopped by a conflict
    /// in notes.txt, so the merge banner stands above the page too. Every
    /// text run is marked as the width walk marks it
    /// ([`crate::width_walk::text_mark`]), so a test finds a run its clip
    /// cuts among the painted quads. Keep the returned directory until the
    /// test ends.
    async fn merge_window(
        cx: &mut TestAppContext,
    ) -> (tempfile::TempDir, Entity<GitTurtle>, &mut VisualTestContext) {
        use crate::views::tests::{
            fixture_git, fixture_git_output, history_script, styled_history_window,
        };
        let script = history_script(3, 3);
        let (fixture, app, cx) = styled_history_window(cx, script.as_bytes(), |root| {
            root.text_bg(crate::width_walk::text_mark())
        })
        .await;
        let repository = fixture.path().join("narrow");
        let committing = |arguments: &[&str]| {
            let identity = [
                "-c",
                "user.name=Fixture",
                "-c",
                "user.email=fixture@example.invalid",
            ];
            fixture_git_output(&repository, &[&identity[..], arguments].concat())
        };
        fixture_git(&repository, &["reset", "--hard", "--quiet"]);
        fixture_git(&repository, &["checkout", "-q", "-b", "side"]);
        std::fs::write(repository.join("notes.txt"), "side\n").unwrap();
        assert!(
            committing(&["commit", "-q", "-am", "side"])
                .status
                .success()
        );
        fixture_git(&repository, &["checkout", "-q", "main"]);
        std::fs::write(repository.join("notes.txt"), "main\n").unwrap();
        assert!(
            committing(&["commit", "-q", "-am", "main"])
                .status
                .success()
        );
        assert!(
            !committing(&["merge", "-q", "side"]).status.success(),
            "the merge stops on notes.txt"
        );
        cx.update(|window, cx| {
            window.activate_window();
            crate::appearance::ThemeChoice::Midnight.apply(None, cx);
            app.update(cx, |app, cx| app.show_working(window, cx));
        });
        for _ in 0..8 {
            cx.executor().run_until_parked();
            let tasks = app.update(cx, |app, _| {
                [app.task.take(), app.status_task.take()]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
            });
            for task in tasks {
                task.await;
            }
            // The rows are built on the path filter's own thread, which
            // `run_until_parked` cannot wait for.
            app.update(cx, |app, _| app.file_paths.executor().drain());
            cx.executor().run_until_parked();
            if !app.read_with(cx, |app, _| app.working_paths.pending) {
                break;
            }
        }
        assert!(
            app.read_with(cx, |app, _| app.integration_state.is_some()),
            "the merge banner stands above the page"
        );
        (fixture, app, cx)
    }

    /// Clicks notes.txt's row in [`merge_window`], choosing the file, and
    /// waits for its conflict view, which the preview's read builds on the
    /// worker's thread, or focuses again once it is open.
    fn choose_notes(app: &Entity<GitTurtle>, cx: &mut VisualTestContext) -> Entity<ConflictView> {
        let position = app.read_with(cx, |app, _| {
            let status = app.work_status.as_ref().expect("a status");
            app.actionable_working_rows()
                .iter()
                .position(|row| {
                    matches!(row, crate::workspace::WorkingRow::File(index, _)
                        if status.entries[*index].path == std::path::Path::new("notes.txt"))
                })
                .expect("notes.txt's row")
        });
        let selector: &'static str = format!("working-row-{position}").leak();
        let row = cx.debug_bounds(selector).expect(selector);
        cx.simulate_click(row.center(), Modifiers::default());
        for _ in 0..8 {
            let chosen = cx.update(|window, cx| {
                app.read(cx)
                    .conflict_view
                    .as_ref()
                    .is_some_and(|view| view.read(cx).resolution_focused(window, cx))
            });
            if chosen {
                break;
            }
            app.read_with(cx, |app, _| app.worker.wait_idle());
            cx.executor().run_until_parked();
        }
        crate::views::tests::draw(cx);
        app.read_with(cx, |app, _| app.conflict_view.clone())
            .expect("the file's conflict view")
    }

    /// Whether the focused result draft is drawn whole with its ring's
    /// `room` inside the review's body, and if so how many whole lines of
    /// `pitch` it is tall.
    fn draft_shown(
        cx: &mut VisualTestContext,
        view: &Entity<ConflictView>,
        room: Pixels,
        pitch: Pixels,
        after: &str,
    ) -> f32 {
        assert_eq!(
            focused_control(cx, view),
            Some("conflict-result-draft"),
            "{after}: the draft holds focus"
        );
        let review = rendered(cx, "conflict-review");
        let draft = rendered(cx, "conflict-result-draft");
        let ring = draft.dilate(room);
        let slack = px(0.01);
        assert!(
            ring.top() + slack >= review.top() && ring.bottom() <= review.bottom() + slack,
            "{after}: the draft with its ring, {ring:?}, lies outside the review's body, \
             {review:?}"
        );
        let lines = (draft.size.height - px(18.)) / pitch;
        assert_eq!(
            lines,
            lines.round(),
            "{after}: the draft is whole lines tall"
        );
        lines
    }

    /// In the window the app opens, a 461 × 490 half tile leaves the conflict
    /// review's body about 145 px beneath the tab strip, the header, the Git
    /// actions, the merge banner and the review's own header, and above its
    /// footer and the status bar. The result draft takes the whole lines that
    /// body shows with its ring, so wherever it takes focus, opening the file
    /// from its row, Edit result, Tab or Shift+Tab, it is drawn whole with
    /// its ring, at 13 pt with 12 pt code and at 18 pt with 18 pt code. Kept
    /// at its eight lines, 162 and 234 px, it was taller than that body and
    /// showed from its top with its foot and its ring cut. In a 1,480 × 800
    /// window it keeps its eight lines.
    #[gpui::test]
    async fn the_focused_draft_is_whole_in_a_half_tile_window(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = merge_window(cx).await;
        let room = cx.read(crate::appearance::button_ring_room);
        for (interface, code, pitch) in [(13, 12, px(18.)), (18, 18, px(27.))] {
            let at = format!("461 × 490, {interface} pt, code {code} pt");
            cx.update(|window, cx| {
                crate::appearance::apply_text_sizes(interface, code, window, cx);
                window.blur(cx);
            });
            cx.simulate_resize(size(px(461.), px(490.)));
            crate::views::tests::draw(cx);
            let view = choose_notes(&app, cx);
            let body = cx.read(|cx| view.read(cx).body.clone());
            let opened = draft_shown(cx, &view, room, pitch, &format!("{at}: opened"));
            assert!(
                (LEAST_DRAFT_LINES..DRAFT_LINES).contains(&opened),
                "{at}: the draft gives way to the body's room, to {opened} lines"
            );

            // Tab from the review's first control reaches every control and
            // then the draft, each drawn whole with its ring in every frame.
            let stops = walk(cx, &view, "tab", &at);
            assert_eq!(
                stops.last(),
                Some(&"conflict-result-draft"),
                "{at}: {stops:?}"
            );
            draft_shown(cx, &view, room, pitch, &format!("{at}: Tab"));

            // Shift+Tab from Save draft…, the stop after the draft.
            cx.update(|window, cx| {
                body.focus("save-conflict-draft", cx).focus(window, cx);
            });
            settle(cx);
            assert_eq!(
                focused_control(cx, &view),
                Some("save-conflict-draft"),
                "{at}"
            );
            body.take_painted();
            cx.simulate_keystrokes("shift-tab");
            settle(cx);
            draft_shown(cx, &view, room, pitch, &format!("{at}: Shift+Tab"));
            for (index, frame) in body.take_painted().into_iter().enumerate() {
                let ring = frame
                    .control
                    .expect("the frame draws the draft")
                    .dilate(room);
                assert!(
                    ring.top() + px(0.01) >= frame.viewport.top()
                        && ring.bottom() <= frame.viewport.bottom() + px(0.01),
                    "{at}: frame {index} after Shift+Tab paints the draft with its ring, \
                     {ring:?}, outside the body, {:?}",
                    frame.viewport
                );
            }

            // Edit result, revealed by the keyboard and clicked.
            cx.update(|window, cx| {
                body.focus("manual-resolution", cx).focus(window, cx);
            });
            settle(cx);
            let edit = rendered(cx, "manual-resolution");
            cx.simulate_click(edit.center(), Modifiers::default());
            settle(cx);
            draft_shown(cx, &view, room, pitch, &format!("{at}: Edit result"));
        }

        // Where the review has the room, the draft keeps its eight lines.
        cx.simulate_resize(size(px(1480.), px(800.)));
        for (interface, code, pitch) in [(13, 12, px(18.)), (18, 18, px(27.))] {
            let at = format!("1,480 × 800, {interface} pt, code {code} pt");
            cx.update(|window, cx| {
                crate::appearance::apply_text_sizes(interface, code, window, cx)
            });
            crate::views::tests::draw(cx);
            let view = choose_notes(&app, cx);
            assert_eq!(
                draft_shown(cx, &view, room, pitch, &at),
                DRAFT_LINES,
                "{at}: the draft keeps its eight lines"
            );
        }
        cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// Every frame the review's body painted with focus on the result
    /// draft of `view` since `body` was last read draws the draft whole with
    /// its ring's `room` inside the body, where the last of them draws it.
    /// Frames before the draft took focus, as the one a click's press
    /// paints with focus on Edit result, are left out.
    fn assert_drawn_where_it_stays(
        cx: &mut VisualTestContext,
        view: &Entity<ConflictView>,
        room: Pixels,
        after: &str,
    ) {
        let (body, draft) = cx.read(|cx| {
            let view = view.read(cx);
            let draft = view
                .resolution
                .as_ref()
                .map(|editor| editor.focus_handle(cx));
            (view.body_handle().clone(), draft)
        });
        let draft = draft.unwrap_or_else(|| panic!("{after}: the draft is open"));
        let frames: Vec<_> = body
            .take_painted()
            .into_iter()
            .filter(|frame| frame.focus.as_ref().is_some_and(|focus| *focus == draft))
            .collect();
        let last = frames
            .last()
            .and_then(|frame| frame.control)
            .unwrap_or_else(|| panic!("{after}: a frame draws the draft"));
        for (index, frame) in frames.iter().enumerate() {
            let draft = frame
                .control
                .unwrap_or_else(|| panic!("{after}: frame {index} draws the draft"));
            let ring = draft.dilate(room);
            assert!(
                ring.top() + px(0.01) >= frame.viewport.top()
                    && ring.bottom() <= frame.viewport.bottom() + px(0.01),
                "{after}: frame {index} of {} paints the draft with its ring, {ring:?}, outside \
                 the body, {:?}",
                frames.len(),
                frame.viewport
            );
            let moved = (draft.origin - last.origin).map(f32::from);
            assert!(
                moved.x.abs() < 0.01
                    && moved.y.abs() < 0.01
                    && (draft.size.width - last.size.width).abs() < px(0.01),
                "{after}: frame {index} of {} paints the draft at {draft:?}, not where it stays, \
                 {last:?}",
                frames.len()
            );
        }
    }

    /// In a 461 × 490 half tile, at 13 pt with 12 pt code and at 18 pt with
    /// 18 pt code, the review overflows, and the first frame that draws the
    /// result draft focused, opening the file or after Edit result opens the
    /// draft, lays the body out with its scrollbar's gutter and scrolled to
    /// the draft, so every frame draws the draft whole with its ring where
    /// it stays. Laid out without the gutter, from the overflow the last
    /// frame kept, and scrolled only after painting, from the draft's bounds
    /// in that frame, the first frame drew the draft at the body's top
    /// offset, below its foot, and the next rewrapped the controls above it
    /// into the narrower column and moved it down past the foot again.
    #[gpui::test]
    async fn the_first_frame_draws_the_draft_where_it_stays(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = merge_window(cx).await;
        let room = cx.read(crate::appearance::button_ring_room);
        for (interface, code) in [(13, 12), (18, 18)] {
            let at = format!("461 × 490, {interface} pt, code {code} pt");
            cx.update(|window, cx| {
                crate::appearance::apply_text_sizes(interface, code, window, cx);
                window.blur(cx);
            });
            cx.simulate_resize(size(px(461.), px(490.)));
            crate::views::tests::draw(cx);
            // Opened from its row the first time, and as the preview that
            // answers that choice opens it again for the second.
            let view = if app.read_with(cx, |app, _| app.conflict_view.is_none()) {
                choose_notes(&app, cx)
            } else {
                cx.update(|window, cx| {
                    app.update(cx, |app, cx| {
                        app.conflict_view = None;
                        app.conflict_subscription = None;
                        app.prepare_editor(true, window, cx);
                    })
                });
                crate::views::tests::draw(cx);
                app.read_with(cx, |app, _| app.conflict_view.clone())
                    .expect("the file's conflict view")
            };
            let body = cx.read(|cx| view.read(cx).body.clone());
            assert_drawn_where_it_stays(cx, &view, room, &format!("{at}: opened"));
            assert!(
                body.scroll().max_offset().y > Pixels::ZERO,
                "{at}: the review overflows"
            );

            // Edit result in a review whose draft is not open, as a file
            // without blocks opens.
            cx.update(|window, cx| {
                view.update(cx, |view, cx| {
                    view.clear_resolution_for_test();
                    cx.notify();
                });
                body.reveal_next_focus();
                body.focus("manual-resolution", cx).focus(window, cx);
            });
            settle(cx);
            let edit = rendered(cx, "manual-resolution");
            body.take_painted();
            cx.simulate_click(edit.center(), Modifiers::default());
            settle(cx);
            assert_eq!(
                focused_control(cx, &view),
                Some("conflict-result-draft"),
                "{at}: Edit result focuses the draft"
            );
            assert_drawn_where_it_stays(cx, &view, room, &format!("{at}: Edit result"));
        }
        cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// The text runs painted in `region` that cross the left or right side
    /// of their clip, marked as [`merge_window`] marks them: text cut
    /// mid-glyph, where a run that ends in an ellipsis ends inside it. Code,
    /// which scrolls sideways in its editor, lies in `code` and is left out.
    fn cut_runs(
        cx: &mut VisualTestContext,
        region: Bounds<Pixels>,
        code: &[Bounds<Pixels>],
    ) -> Vec<String> {
        let text = gpui_kit::Background::from(crate::width_walk::text_mark());
        let (scale, quads) = cx.update(|window, _| (window.scale_factor(), window.painted_quads()));
        let logical = |value: gpui_kit::ScaledPixels| px(value.0 / scale);
        let slack = gpui_kit::ScaledPixels(0.5);
        quads
            .into_iter()
            .filter(|quad| quad.background == text)
            .filter_map(|quad| {
                let (drawn, clip) = (quad.bounds, quad.content_mask.bounds);
                if drawn.left() >= clip.left() - slack && drawn.right() <= clip.right() + slack {
                    return None;
                }
                let shown = drawn.intersect(&clip);
                let middle = point(
                    logical(shown.left() + shown.size.width / 2.),
                    logical(shown.top() + shown.size.height / 2.),
                );
                (region.contains(&middle) && !code.iter().any(|code| code.contains(&middle))).then(
                    || {
                        format!(
                            "{:.1}..{:.1} beside a clip of {:.1}..{:.1}, {:.1} px down",
                            f32::from(logical(drawn.left())),
                            f32::from(logical(drawn.right())),
                            f32::from(logical(clip.left())),
                            f32::from(logical(clip.right())),
                            f32::from(logical(drawn.top())),
                        )
                    },
                )
            })
            .collect()
    }

    /// At 18 pt in a 461 × 490 half tile, nothing in the merge banner or the
    /// conflict review is cut without an ellipsis: the banner's actions
    /// become their icons, each named by its label with it as its tooltip,
    /// inside the banner and the window, and the review's saved draft
    /// status ends in an ellipsis, with its whole text as its tooltip and
    /// its name. Labelled, the banner's actions ran past the window's edge,
    /// Keep files… drawn as "Ke", and the status was cut at the review's
    /// side as "Saved draft matches this operat". At 13 pt there the
    /// actions are icons too, so the title and its detail are whole beside
    /// them; in a 1,480 px window they keep their labels.
    #[gpui::test]
    async fn nothing_in_the_merge_banner_or_the_review_is_cut_in_a_half_tile(
        cx: &mut TestAppContext,
    ) {
        const ACTIONS: [(&str, &str, &str); 4] = [
            ("review-conflicts", "Review files", "changes"),
            ("continue-operation", "Complete merge", "check"),
            ("abort-operation", "Abort…", "reset"),
            ("stop-operation", "Keep files…", "leave"),
        ];
        const SAVED: &str = "Saved draft matches this operation, index stages and working file.";
        let (_fixture, app, cx) = merge_window(cx).await;
        for (interface, code) in [(18, 18), (13, 12)] {
            // Each pass reads only what its own frames drew: cleared once
            // before the first, the 13 pt pass read the names, tooltips and
            // icons the 18 pt pass had drawn.
            crate::views::COMPACT_NAMES.with(|names| names.borrow_mut().clear());
            crate::views::CONTROL_TOOLTIPS.with(|tips| tips.borrow_mut().clear());
            crate::views::CONTROL_ICONS.with(|icons| icons.borrow_mut().clear());
            let at = format!("461 × 490, {interface} pt, code {code} pt");
            cx.update(|window, cx| {
                crate::appearance::apply_text_sizes(interface, code, window, cx)
            });
            cx.simulate_resize(size(px(461.), px(490.)));
            crate::views::tests::draw(cx);
            let view = choose_notes(&app, cx);
            // A matching saved draft offered, as after a restart, its row
            // shown in the review's body.
            let body = cx.update(|_, cx| {
                view.update(cx, |view, cx| {
                    view.durable_saved = Some((true, "saved\n".into()));
                    cx.notify();
                    view.body_handle().clone()
                })
            });
            crate::views::tests::draw(cx);
            cx.update(|window, cx| {
                body.reveal_next_focus();
                body.focus("copy-saved-conflict", cx).focus(window, cx);
            });
            crate::views::tests::draw(cx);

            let banner = rendered(cx, "operation-banner");
            let window = cx.update(|window, _| window.viewport_size());
            for (selector, label, symbol) in ACTIONS {
                let control = rendered(cx, selector);
                assert!(
                    control.left() >= banner.left()
                        && control.right() <= banner.right().min(window.width)
                        && control.bottom() <= banner.bottom(),
                    "{at}: {selector}, {control:?}, lies inside the banner, {banner:?}"
                );
                // Its icon alone, no wider than an icon's square.
                let drawn =
                    crate::views::CONTROL_ICONS.with(|icons| icons.borrow().get(selector).cloned());
                assert_eq!(
                    drawn,
                    Some(crate::icon_path(symbol)),
                    "{at}: {selector} draws its icon"
                );
                assert!(
                    control.size.width <= crate::appearance::ui_size(28.) + px(0.5),
                    "{at}: {selector}, {control:?}, draws no label beside its icon"
                );
                let name =
                    crate::views::COMPACT_NAMES.with(|names| names.borrow().get(selector).copied());
                assert_eq!(name, Some(label), "{at}: {selector}'s accessible name");
                let tooltip = crate::views::CONTROL_TOOLTIPS
                    .with(|tips| tips.borrow().get(selector).cloned());
                assert_eq!(
                    tooltip.as_deref(),
                    Some(label),
                    "{at}: {selector}'s tooltip"
                );
            }
            let cut = cut_runs(cx, banner, &[]);
            assert!(
                cut.is_empty(),
                "{at}: the banner cuts text\n{}",
                cut.join("\n")
            );
            // One row: the title and the actions on one line, the banner
            // as tall as the taller of them inside its padding and border.
            let (title, first) = (
                rendered(cx, "operation-banner-title"),
                rendered(cx, "review-conflicts"),
            );
            let padding = cx.update(|window, _| window.pixel_snap(window.rem_size() * 0.5));
            let row = title.size.height.max(first.size.height) + padding * 2. + px(1.);
            assert!(
                first.top() < title.bottom() && (banner.size.height - row).abs() < px(0.01),
                "{at}: the banner, {banner:?}, is one row, {row:?}, its title {title:?} beside \
                 its actions from {first:?}"
            );

            // The body scrolled to the status's line.
            let review = rendered(cx, "conflict-review");
            let state = rendered(cx, "conflict-saved-draft-state");
            cx.update(|window, _| {
                let offset = body.scroll().offset().y + (review.top() - state.top());
                body.scroll().set_offset(point(px(0.), offset.min(px(0.))));
                window.refresh();
            });
            crate::views::tests::draw(cx);
            let code = [rendered(cx, "conflict-result-draft")];
            let state = rendered(cx, "conflict-saved-draft-state");
            assert!(
                state.top() >= review.top() && state.bottom() <= review.bottom(),
                "{at}: the saved draft's status, {state:?}, is shown in the body, {review:?}"
            );
            let cut = cut_runs(cx, review, &code);
            assert!(
                cut.is_empty(),
                "{at}: the review cuts text\n{}",
                cut.join("\n")
            );
            let tooltip = crate::views::CONTROL_TOOLTIPS
                .with(|tips| tips.borrow().get("conflict-saved-draft-state").cloned());
            assert_eq!(
                tooltip.as_deref(),
                Some(SAVED),
                "{at}: the status's tooltip"
            );
            // Its name, the whole sentence however it ends on screen: a
            // label's value, which adapters read as its name.
            let written = crate::native_accessibility::written::get("conflict-saved-draft-state")
                .unwrap_or_else(|| panic!("{at}: the status writes its node"));
            assert_eq!(
                (written.node.role(), written.node.value()),
                (Role::Label, Some(SAVED)),
                "{at}: the status's accessible name"
            );
            // At 18 pt it ends in an ellipsis.
            let whole = cx.update(|window, _| {
                crate::views::shaped_width(
                    SAVED,
                    crate::appearance::ui_text(11.),
                    window.text_style().font_weight,
                    window,
                )
            });
            if interface == 18 {
                assert!(
                    state.size.width < whole,
                    "{at}: the status, {state:?}, ends in an ellipsis short of its {whole:?}"
                );
            }
        }

        // Where the title, its detail and the labelled actions fit, the
        // actions keep their labels.
        cx.simulate_resize(size(px(1480.), px(800.)));
        crate::views::COMPACT_NAMES.with(|names| names.borrow_mut().clear());
        for (interface, code) in [(13, 12), (18, 18)] {
            cx.update(|window, cx| {
                crate::appearance::apply_text_sizes(interface, code, window, cx)
            });
            crate::views::tests::draw(cx);
            for (selector, ..) in ACTIONS {
                let name =
                    crate::views::COMPACT_NAMES.with(|names| names.borrow().get(selector).copied());
                assert_eq!(name, None, "{interface} pt: {selector} keeps its label");
                assert!(
                    rendered(cx, selector).size.width > crate::appearance::ui_size(28.),
                    "{interface} pt: {selector} is wider than its icon"
                );
            }
        }
        cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// Where the merge banner's actions, as icons, have no room beside the
    /// title's least, at 18 pt in a window 420 or 400 px wide, they stand on
    /// a line of their own below the title whose first icon stands on the
    /// title's edge, its ghost frame its icon inset before it, each action
    /// whole inside the banner. They wrapped at the banner's padding, under
    /// the warning icon, a left edge of their own. At 440 px they stand
    /// beside the title.
    #[gpui::test]
    async fn the_banners_wrapped_actions_start_on_the_titles_edge(cx: &mut TestAppContext) {
        const ACTIONS: [&str; 4] = [
            "review-conflicts",
            "continue-operation",
            "abort-operation",
            "stop-operation",
        ];
        let (_fixture, _app, cx) = merge_window(cx).await;
        cx.update(|window, cx| crate::appearance::apply_text_sizes(18, 18, window, cx));
        for width in [440., 420., 400.] {
            let at = format!("{width} × 490, 18 pt");
            cx.simulate_resize(size(px(width), px(490.)));
            crate::views::tests::draw(cx);
            let banner = rendered(cx, "operation-banner");
            let title = rendered(cx, "operation-banner-title");
            let first = rendered(cx, ACTIONS[0]);
            for selector in ACTIONS {
                let control = rendered(cx, selector);
                assert!(
                    control.left() >= banner.left()
                        && control.right() <= banner.right()
                        && control.top() >= banner.top()
                        && control.bottom() <= banner.bottom(),
                    "{at}: {selector}, {control:?}, lies inside the banner, {banner:?}"
                );
                assert_eq!(
                    control.top(),
                    first.top(),
                    "{at}: {selector} shares the first action's line"
                );
            }
            if width > 430. {
                assert!(
                    first.top() < title.bottom(),
                    "{at}: the actions, {first:?}, stand beside the title, {title:?}"
                );
                continue;
            }
            assert!(
                first.top() >= title.bottom(),
                "{at}: the actions, {first:?}, wrap below the title, {title:?}"
            );
            let inset = cx.update(|window, _| {
                window.pixel_snap(crate::appearance::ui_size(crate::ICON_INSET))
            });
            assert!(
                (first.left() - (title.left() - inset)).abs() < px(0.01),
                "{at}: Review files' frame, {first:?}, stands its icon inset, {inset:?}, before \
                 the title's edge, {title:?}, so its icon stands on it"
            );
        }
        cx.update(|window, cx| crate::appearance::apply_text_sizes(13, 12, window, cx));
    }
}
