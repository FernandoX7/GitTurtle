//! Text-review options UI and DiffView partial-staging/landing/refusal GPUI tests.

use crate::diff_view::{DiffView, DiffViewEvent, new_partial};
use crate::text::editor_with_decorations;
use crate::text_review::{MenuItem, *};
use core::prelude::v1::test;
use gitturtle_core::{
    ChangeArea, GitRepository, TextPreview, WriteCommand,
    test_fixture::{import_fast_import_repo, populate_working_tree},
};
use gitturtle_diff_model::{
    partial_view::{self, PartialActions},
    patch::PatchPresentation,
    text_review::next_change,
};
use gitturtle_ui::{
    a11y::written,
    controls::CONTROL_TOOLTIPS,
    copy_feedback,
    operations::{Held, SerialExecutor},
    shortcuts::SHIFT_CLICK,
    test_support::{draw, sweep},
};
use gpui_kit::{
    self as gpui,
    component::{Root, input::EditorState, input::RopeExt as _},
    *,
};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::Duration,
};

const BUSY_LOOK_DELAY: Duration = Duration::from_millis(200);

fn history_script(commits: usize, lines: usize) -> String {
    let mut input = String::new();
    for commit in 0..commits {
        let notes: String = if commit + 1 == commits {
            (1..=lines).map(|line| format!("note {line}\n")).collect()
        } else {
            format!("draft {commit}\n")
        };
        let message = format!("fixture notes {commit}");
        input.push_str(&format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> {} +0000\ndata {}\n{message}\nM 100644 inline notes.txt\ndata {}\n{notes}\n",
            1_700_000_000 + commit,
            message.len(),
            notes.len(),
        ));
    }
    input + "done\n"
}

fn parse_key(key: &str) -> Keystroke {
    match key {
        "enter" => Keystroke::parse("enter"),
        "space" => Keystroke::parse("space"),
        "tab" => Keystroke::parse("tab"),
        "shift-tab" => Keystroke::parse("shift-tab"),
        "down" => Keystroke::parse("down"),
        "up" => Keystroke::parse("up"),
        "escape" => Keystroke::parse("escape"),
        _ => Keystroke::parse(key.to_owned().leak()),
    }
    .unwrap()
}

struct TestReviewHost {
    repo: GitRepository,
    operations: SerialExecutor,
    operation_busy: Option<&'static str>,
    busy_shown: bool,
    operation_error: Option<String>,
    area: ChangeArea,
    path: PathBuf,
    has_outcome: bool,
    new_text: String,
    patch_editor: Option<Entity<EditorState>>,
    patch_view: Option<Entity<DiffView>>,
    partial: Option<Arc<PartialActions>>,
    presentation: Option<Arc<PatchPresentation>>,
    other_focus: FocusHandle,
    _subscription: Option<Subscription>,
}

impl TestReviewHost {
    fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let repo = GitRepository::open(&root).expect("fixture repository opens");
        Self {
            repo,
            operations: SerialExecutor::new_write("diff-ui-review-test"),
            operation_busy: None,
            busy_shown: false,
            operation_error: None,
            area: ChangeArea::Unstaged,
            path: PathBuf::from("notes.txt"),
            has_outcome: false,
            new_text: String::new(),
            patch_editor: None,
            patch_view: None,
            partial: None,
            presentation: None,
            other_focus: cx.focus_handle(),
            _subscription: None,
        }
    }

    fn load_preview(
        &self,
        path: &Path,
        area: ChangeArea,
    ) -> (
        String,
        String,
        Arc<PatchPresentation>,
        Option<Arc<PartialActions>>,
    ) {
        let Ok(status) = self.repo.status() else {
            let presentation = Arc::new(PatchPresentation::prepare(""));
            return (String::new(), String::new(), presentation, None);
        };
        let entry = status
            .entries
            .into_iter()
            .filter(|entry| match area {
                ChangeArea::Staged => entry.staged.is_some(),
                ChangeArea::Unstaged => entry.unstaged.is_some(),
            })
            .find(|entry| entry.path == path || entry.path.ends_with(path));
        let Some(entry) = entry else {
            let presentation = Arc::new(PatchPresentation::prepare(""));
            return (String::new(), String::new(), presentation, None);
        };
        let preview = self
            .repo
            .worktree_preview(&entry, area)
            .expect("worktree preview");
        let new_text = String::from_utf8_lossy(&preview.new).into_owned();
        let TextPreview::Patch(patch) = preview.preview else {
            let presentation = Arc::new(PatchPresentation::prepare(""));
            return (String::new(), new_text, presentation, None);
        };
        let presentation = Arc::new(PatchPresentation::prepare(&patch));
        let partial = preview.partial.and_then(|diff| {
            partial_view::prepare(&patch, &presentation, Arc::new(diff))
                .ok()
                .map(Arc::new)
        });
        (patch, new_text, presentation, partial)
    }

    fn select_working(
        &mut self,
        path: &Path,
        area: ChangeArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.area = area;
        self.path = path.to_path_buf();
        let (patch, new_text, presentation, partial) = self.load_preview(path, area);
        self.new_text = new_text;
        let (editor, _) = editor_with_decorations(&patch, "diff", Some(&presentation), window, cx);
        let view = if let Some(partial) = partial.clone() {
            new_partial(editor.clone(), &presentation, partial, window, cx)
        } else {
            crate::diff_view::new(editor.clone(), &presentation, window, cx)
        };
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &DiffViewEvent, window, cx| {
                let (command, diff_path, area, label) = match event {
                    DiffViewEvent::ApplyPartial { diff, selection } => (
                        WriteCommand::ApplyPartial {
                            diff: Arc::clone(diff),
                            selection: selection.clone(),
                        },
                        diff.path.clone(),
                        diff.area,
                        if diff.area == ChangeArea::Staged {
                            "Unstaging changes…"
                        } else {
                            "Staging changes…"
                        },
                    ),
                    DiffViewEvent::DiscardPartial { diff, selection } => (
                        WriteCommand::DiscardPartial {
                            diff: Arc::clone(diff),
                            selection: selection.clone(),
                        },
                        diff.path.clone(),
                        diff.area,
                        "Discarding changes…",
                    ),
                };
                this.operation_busy = Some(label);
                this.busy_shown = false;
                let repo = this.repo.clone();
                let rx = this.operations.submit(move || repo.execute(&command));
                let view = view.clone();
                let window_handle = window.window_handle();
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(BUSY_LOOK_DELAY).await;
                    let _ = this.update(cx, |this, cx| {
                        if this.operation_busy.is_some() {
                            this.busy_shown = true;
                            cx.notify();
                        }
                    });
                })
                .detach();
                cx.spawn(async move |this, cx| {
                    let result = rx.await;
                    let _ = window_handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            this.operation_busy = None;
                            this.busy_shown = false;
                            match result {
                                Ok(Ok(outcome)) => {
                                    this.operation_error = None;
                                    if area == ChangeArea::Unstaged {
                                        this.has_outcome = true;
                                    }
                                    copy_feedback::announce(window, cx, outcome.message);
                                    let (patch, new_text, presentation, partial) =
                                        this.load_preview(&diff_path, area);
                                    this.new_text = new_text;
                                    if patch.is_empty() && partial.is_none() {
                                        let opposite = match area {
                                            ChangeArea::Unstaged => ChangeArea::Staged,
                                            ChangeArea::Staged => ChangeArea::Unstaged,
                                        };
                                        let (opp_patch, _, _, _) =
                                            this.load_preview(&diff_path, opposite);
                                        if !opp_patch.is_empty() {
                                            this.select_working(&diff_path, opposite, window, cx);
                                            cx.notify();
                                            return;
                                        }
                                    }
                                    this.partial = partial.clone();
                                    this.presentation = Some(Arc::clone(&presentation));
                                    view.update(cx, |view, cx| {
                                        view.land(&patch, None, &presentation, partial, window, cx);
                                    });
                                }
                                Ok(Err(err)) => {
                                    this.operation_error = Some(err.to_string());
                                    let (patch, new_text, presentation, partial) =
                                        this.load_preview(&diff_path, area);
                                    this.new_text = new_text;
                                    this.partial = partial.clone();
                                    this.presentation = Some(Arc::clone(&presentation));
                                    view.update(cx, |view, cx| {
                                        view.land(&patch, None, &presentation, partial, window, cx);
                                    });
                                }
                                Err(_) => {
                                    this.operation_error = Some("cancelled".into());
                                    view.update(cx, |view, cx| view.restore_after_cancel(cx));
                                }
                            }
                            cx.notify();
                        });
                    });
                })
                .detach();
            },
        );
        self.partial = partial;
        self.presentation = Some(presentation);
        self.patch_editor = Some(editor);
        self.patch_view = Some(view);
        self._subscription = Some(subscription);
        cx.notify();
    }

    fn reload_in_place(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (patch, new_text, presentation, partial) = self.load_preview(&self.path, self.area);
        self.new_text = new_text;
        self.partial = partial.clone();
        self.presentation = Some(Arc::clone(&presentation));
        if let Some(view) = &self.patch_view {
            view.update(cx, |view, cx| {
                view.land(&patch, None, &presentation, partial, window, cx);
            });
        }
        cx.notify();
    }

    fn suspend_review(&mut self, cx: &mut Context<Self>) {
        if let Some(view) = &self.patch_view {
            view.update(cx, |view, cx| view.suspend_partial(cx));
        }
        cx.notify();
    }

    fn release_review(&mut self, cx: &mut Context<Self>) {
        if let (Some(view), Some(presentation)) = (&self.patch_view, &self.presentation) {
            let partial = self.partial.clone();
            view.update(cx, |view, cx| {
                view.refresh(presentation, partial, cx);
            });
        }
        cx.notify();
    }
}

impl Render for TestReviewHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some(view) = &self.patch_view {
            let busy = self.busy_shown;
            view.update(cx, |view, _| view.follow_busy_look(busy));
        }
        let top_room = px(if self.has_outcome { 324. } else { 300. });
        div()
            .size_full()
            .flex()
            .flex_row()
            .child(div().track_focus(&self.other_focus).w(px(320.)).h_full())
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.))
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(div().h(top_room).w_full())
                    .child(
                        div()
                            .flex_1()
                            .min_h(px(0.))
                            .w_full()
                            .children(self.patch_view.clone()),
                    ),
            )
            .children(
                self.operation_busy
                    .is_none()
                    .then(|| copy_feedback::announcement(window, cx))
                    .flatten(),
            )
    }
}

async fn settle(host: &Entity<TestReviewHost>, cx: &mut VisualTestContext) {
    host.read_with(cx, |host, _| host.operations.drain());
    cx.executor().run_until_parked();
    draw(cx);
}

fn native_frames(cx: &mut VisualTestContext) {
    for _ in 0..8 {
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.executor().run_until_parked();
        if asked == 0 {
            return;
        }
    }
}

fn settle_frames(cx: &mut VisualTestContext) {
    native_frames(cx);
    draw(cx);
}

fn press(cx: &mut VisualTestContext, keys: &str) {
    for key in keys.split(' ') {
        cx.simulate_keystrokes(key);
        let keystroke = parse_key(key);
        cx.simulate_event(KeyUpEvent { keystroke });
    }
    draw(cx);
}

fn shown_diff(
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
) -> (Entity<EditorState>, Entity<DiffView>) {
    host.read_with(cx, |host, _| {
        (
            host.patch_editor.clone().expect("the patch's editor"),
            host.patch_view.clone().expect("the Diff view"),
        )
    })
}

async fn working_diff_edited<'a>(
    cx: &'a mut TestAppContext,
    script: &str,
    edits: &[(&str, &str)],
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &'a mut VisualTestContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("narrow");
    import_fast_import_repo(&root, script.as_bytes()).unwrap();
    populate_working_tree(&root, &[], &[]).unwrap();
    for (rel, body) in edits {
        std::fs::write(root.join(rel), body).unwrap();
    }
    let first_path = PathBuf::from(edits.first().map(|(p, _)| *p).unwrap_or("notes.txt"));
    let captured: Rc<RefCell<Option<Entity<TestReviewHost>>>> = Default::default();
    let observed = Rc::clone(&captured);
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|cx| TestReviewHost::new(root, cx));
        *captured.borrow_mut() = Some(host.clone());
        Root::new(host, window, cx)
    });
    let host = observed.borrow_mut().take().unwrap();
    sweep::prepare_window(cx);
    cx.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.select_working(&first_path, ChangeArea::Unstaged, window, cx);
        });
    });
    draw(cx);
    (fixture, host, cx)
}

fn landing_notes() -> String {
    let mut text = String::new();
    for line in 1..=40 {
        match line {
            11 => text.push_str("added one\nadded two\nnote 11\n"),
            12 => text.push_str("twelve\n"),
            _ => text.push_str(&format!("note {line}\n")),
        }
    }
    for line in 0..60 {
        text.push_str(&format!("tail {line}\n"));
    }
    text
}

fn patch_row(editor: &Entity<EditorState>, cx: &mut VisualTestContext, line: &str) -> usize {
    editor.read_with(cx, |state, _| {
        state
            .text()
            .to_string()
            .lines()
            .position(|row| row == line)
            .unwrap_or_else(|| panic!("row {line:?} in:\n{}", state.text()))
    })
}

fn text_place(editor: &Entity<EditorState>, cx: &mut VisualTestContext) -> (usize, Point<Pixels>) {
    editor.read_with(cx, |state, _| {
        let caret = state.text().offset_to_point(state.cursor()).row;
        (caret, state.scroll_offset())
    })
}

struct Route {
    editor: Entity<EditorState>,
    view: Entity<DiffView>,
    caret: usize,
    scroll: Point<Pixels>,
}

impl Route {
    async fn press<'a>(
        cx: &'a mut TestAppContext,
        area: ChangeArea,
        notes: &str,
    ) -> (
        tempfile::TempDir,
        Entity<TestReviewHost>,
        &'a mut VisualTestContext,
        Route,
        Held,
    ) {
        let (fixture, host, cx) =
            working_diff_edited(cx, &history_script(1, 40), &[("notes.txt", notes)]).await;
        if area == ChangeArea::Staged {
            let root = fixture.path().join("narrow");
            populate_working_tree(&root, &[("notes.txt", notes.as_bytes())], &[]).unwrap();
            cx.update(|window, cx| {
                host.update(cx, |host, cx| {
                    host.select_working(Path::new("notes.txt"), area, window, cx)
                })
            });
            draw(cx);
        }
        cx.simulate_resize(size(px(1480.), px(973.)));
        sweep::interface_size(cx, 13);
        let (editor, view) = shown_diff(&host, cx);
        let first = patch_row(&editor, cx, "+added one");
        editor.update(cx, |state, cx| {
            let height = state.line_height().expect("the text is laid out");
            state.set_scroll_offset(point(px(0.), -height * first as f32), cx);
        });
        draw(cx);
        let (origin, height) = editor.read_with(cx, |state, _| {
            (
                state.text_bounds().expect("the text is painted").origin,
                state.line_height().expect("the text is laid out"),
            )
        });
        cx.simulate_click(
            point(origin.x + px(40.), origin.y + height * (first as f32 + 0.5)),
            Modifiers::default(),
        );
        draw(cx);
        assert_eq!(text_place(&editor, cx).0, first, "the click's line");
        press(cx, "space");
        press(cx, "down");
        press(cx, "space");
        assert_eq!(view.read_with(cx, |view, _| view.selected_lines()), 2);
        let apply = view.read_with(cx, |view, _| view.apply_focus_handle());
        press(cx, "tab");
        assert!(
            cx.update(|window, _| apply.is_focused(window)),
            "Tab reaches the action"
        );
        let (caret, scroll) = text_place(&editor, cx);
        assert_eq!(caret, first + 1, "Down's line");
        let held = host.read_with(cx, |host, _| host.operations.hold());
        written::forget();
        let enter = Keystroke::parse("enter").unwrap();
        cx.simulate_keystrokes("enter");
        cx.simulate_event(KeyUpEvent { keystroke: enter });
        (
            fixture,
            host,
            cx,
            Route {
                editor,
                view,
                caret,
                scroll,
            },
            held,
        )
    }

    fn assert_landed(
        &self,
        host: &Entity<TestReviewHost>,
        cx: &mut VisualTestContext,
        caret: &str,
        top: &str,
        said: &str,
    ) {
        host.read_with(cx, |host, _| {
            assert_eq!(host.operation_busy, None, "the write has ended");
            assert_eq!(host.patch_view.as_ref(), Some(&self.view), "the same view");
            assert_eq!(
                host.patch_editor.as_ref(),
                Some(&self.editor),
                "the same text"
            );
        });
        assert!(
            cx.update(|window, cx| self.view.read(cx).focus_handle(cx).is_focused(window)),
            "focus stays in the text, not on {:?}",
            cx.update(|window, cx| window.focused(cx))
        );
        let height = self
            .editor
            .read_with(cx, |state, _| state.line_height().expect("laid out"));
        let (row, scroll) = text_place(&self.editor, cx);
        assert_eq!(row, patch_row(&self.editor, cx, caret), "the caret's line");
        assert_eq!(
            scroll,
            point(px(0.), -height * patch_row(&self.editor, cx, top) as f32),
            "the first visible line"
        );
        self.view.read_with(cx, |view, _| {
            assert_eq!(
                view.selected_lines(),
                0,
                "the selection left with its lines"
            );
            assert!(!view.partial_suspended(), "the actions act again");
        });
        assert!(cx.debug_bounds("apply-partial-selection").is_none());
        let spoken: Vec<_> = written::announced_from("")
            .into_iter()
            .filter_map(|(id, _)| written::get(&id)?.node.label().map(str::to_owned))
            .collect();
        assert_eq!(spoken, [said], "one spoken result");
    }
}

async fn press_a_hunk(
    cx: &mut TestAppContext,
    area: ChangeArea,
    locked: bool,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &mut VisualTestContext,
    Route,
    usize,
    Held,
) {
    press_the_hunk(cx, area, &landing_notes(), 0, locked).await
}

async fn press_the_hunk<'a>(
    cx: &'a mut TestAppContext,
    area: ChangeArea,
    notes: &str,
    nth: usize,
    locked: bool,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &'a mut VisualTestContext,
    Route,
    usize,
    Held,
) {
    let (fixture, host, cx, route) = hunks_shown(cx, area, notes).await;
    let hunk = hunk_rows(&host, cx)[nth];
    if locked {
        std::fs::write(
            fixture
                .path()
                .join("narrow")
                .join(".git")
                .join("index.lock"),
            "",
        )
        .unwrap();
    }
    let held = host.read_with(cx, |host, _| host.operations.hold());
    let stage = cx
        .debug_bounds(format!("partial-hunk-{hunk}").leak())
        .expect("the hunk's Stage hunk is drawn");
    cx.simulate_click(stage.center(), Modifiers::default());
    draw(cx);
    assert!(
        host.read_with(cx, |host, _| host.operation_busy.is_some()),
        "the press starts the write"
    );
    (fixture, host, cx, route, hunk, held)
}

async fn hunks_shown<'a>(
    cx: &'a mut TestAppContext,
    area: ChangeArea,
    notes: &str,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &'a mut VisualTestContext,
    Route,
) {
    let (fixture, host, cx) =
        working_diff_edited(cx, &history_script(1, 40), &[("notes.txt", notes)]).await;
    if area == ChangeArea::Staged {
        let root = fixture.path().join("narrow");
        populate_working_tree(&root, &[("notes.txt", notes.as_bytes())], &[]).unwrap();
        cx.update(|window, cx| {
            host.update(cx, |host, cx| {
                host.select_working(Path::new("notes.txt"), area, window, cx)
            })
        });
        draw(cx);
    }
    cx.simulate_resize(size(px(1480.), px(973.)));
    sweep::interface_size(cx, 13);
    let (editor, view) = shown_diff(&host, cx);
    editor.update(cx, |state, cx| {
        state.set_scroll_offset(point(px(0.), px(0.)), cx)
    });
    let list = host.read_with(cx, |host, _| host.other_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    let (caret, scroll) = text_place(&editor, cx);
    let route = Route {
        editor,
        view,
        caret,
        scroll,
    };
    (fixture, host, cx, route)
}

fn hunk_rows(host: &Entity<TestReviewHost>, cx: &mut VisualTestContext) -> Vec<usize> {
    use gitturtle_diff_model::partial_view::PartialRow;
    host.read_with(cx, |host, _| {
        let partial = host
            .partial
            .as_ref()
            .expect("the diff offers partial actions");
        partial
            .rows
            .iter()
            .enumerate()
            .filter_map(|(row, kind)| matches!(kind, PartialRow::Hunk(_)).then_some(row))
            .collect()
    })
}

async fn fail_held_write(
    fixture: &tempfile::TempDir,
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    held: Held,
) {
    land_write(host, cx, held).await;
    std::fs::remove_file(
        fixture
            .path()
            .join("narrow")
            .join(".git")
            .join("index.lock"),
    )
    .unwrap();
    assert!(
        host.read_with(cx, |host, _| host.operation_error.is_some()),
        "the write failed"
    );
}

fn edit_outside(
    fixture: &tempfile::TempDir,
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    notes: &str,
) {
    std::fs::write(fixture.path().join("narrow").join("notes.txt"), notes).unwrap();
    quiet_read_lands(host, cx, false);
}

fn quiet_read_lands(host: &Entity<TestReviewHost>, cx: &mut VisualTestContext, _git: bool) {
    cx.update(|window, cx| host.update(cx, |host, cx| host.reload_in_place(window, cx)));
    draw(cx);
}

fn earlier_reads_land(_host: &Entity<TestReviewHost>, _cx: &mut VisualTestContext) {}

fn assert_text_focused(route: &Route, cx: &mut VisualTestContext, when: &str) {
    assert!(
        cx.update(|window, cx| route.view.read(cx).focus_handle(cx).is_focused(window)),
        "{when}: focus goes to the text, not {:?}",
        cx.update(|window, cx| window.focused(cx))
    );
}

async fn landing_diff_at_its_top(
    cx: &mut TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &mut VisualTestContext,
    Entity<EditorState>,
) {
    let (fixture, host, cx) = working_diff_edited(
        cx,
        &history_script(1, 40),
        &[("notes.txt", &landing_notes())],
    )
    .await;
    cx.simulate_resize(size(px(1480.), px(973.)));
    sweep::interface_size(cx, 13);
    let (editor, _) = shown_diff(&host, cx);
    editor.update(cx, |state, cx| {
        state.set_scroll_offset(point(px(0.), px(0.)), cx)
    });
    draw(cx);
    (fixture, host, cx, editor)
}

fn staged_hunks(fixture: &tempfile::TempDir) -> String {
    let repo = GitRepository::open(fixture.path().join("narrow")).unwrap();
    let status = repo.status().unwrap();
    let Some(entry) = status
        .entries
        .into_iter()
        .find(|entry| entry.staged.is_some())
    else {
        return String::new();
    };
    let preview = repo.worktree_preview(&entry, ChangeArea::Staged).unwrap();
    let TextPreview::Patch(patch) = preview.preview else {
        return String::new();
    };
    [
        ("five", 'A'),
        ("fourteen", 'B'),
        ("twenty-three", 'C'),
        ("thirty-two", 'D'),
    ]
    .into_iter()
    .filter(|(word, _)| patch.contains(&format!("+{word}\n")))
    .map(|(_, hunk)| hunk)
    .collect()
}

fn change_outside(
    fixture: &tempfile::TempDir,
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    area: ChangeArea,
    notes: &str,
) {
    let root = fixture.path().join("narrow");
    if area == ChangeArea::Staged {
        populate_working_tree(&root, &[("notes.txt", notes.as_bytes())], &[]).unwrap();
    } else {
        std::fs::write(root.join("notes.txt"), notes).unwrap();
    }
    quiet_read_lands(host, cx, area == ChangeArea::Staged);
}

fn partial_held(host: &TestReviewHost) -> Option<Arc<PartialActions>> {
    host.partial.clone()
}

fn as_the_read_lands(
    fixture: &tempfile::TempDir,
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    area: ChangeArea,
    notes: &str,
    events: Vec<PlatformInput>,
) {
    use std::{cell::Cell, rc::Rc};
    let before = host.read_with(cx, |host, _| partial_held(host));
    let window = cx.update(|window, _| window.window_handle());
    let sent = Rc::new(Cell::new(false));
    let subscription = cx.update(|_, cx| {
        let (sent, mut events) = (sent.clone(), Some(events));
        cx.observe(host, move |host, cx| {
            let read = match (&before, partial_held(host.read(cx))) {
                (Some(before), Some(now)) => !Arc::ptr_eq(before, &now),
                (None, None) => false,
                _ => true,
            };
            let Some(events) = events.take_if(|_| read) else {
                return;
            };
            window
                .update(cx, |_, window, cx| {
                    for event in events {
                        window.dispatch_event(event, cx);
                    }
                })
                .expect("the window takes the events");
            sent.set(true);
        })
    });
    let root = fixture.path().join("narrow");
    if area == ChangeArea::Staged {
        populate_working_tree(&root, &[("notes.txt", notes.as_bytes())], &[]).unwrap();
    } else {
        std::fs::write(root.join("notes.txt"), notes).unwrap();
    }
    cx.update(|window, cx| host.update(cx, |host, cx| host.reload_in_place(window, cx)));
    draw(cx);
    drop(subscription);
    assert!(sent.get(), "the events arrived as the read landed");
}

fn prepare_a_review(host: &Entity<TestReviewHost>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| host.update(cx, |host, cx| host.suspend_review(cx)));
    draw(cx);
}

fn staged_patch(fixture: &tempfile::TempDir) -> String {
    let repo = GitRepository::open(fixture.path().join("narrow")).unwrap();
    let status = repo.status().unwrap();
    let mut out = String::new();
    for entry in status
        .entries
        .into_iter()
        .filter(|entry| entry.staged.is_some())
    {
        if let Ok(preview) = repo.worktree_preview(&entry, ChangeArea::Staged)
            && let TextPreview::Patch(patch) = preview.preview
        {
            out.push_str(&patch);
        }
    }
    out
}

/// The collapsed Options menu carries each full-row button's state and
/// chooses what that button would.
#[test]
fn collapsed_options_menu_keeps_each_buttons_state() {
    let states =
        |menu: [MenuItem; 3]| menu.map(|item| (item.label, item.name, item.checked, item.disabled));
    let original = Options::default();
    assert_eq!(
        states(options_menu(original, false, true)),
        [
            ("Hide whitespace".into(), None, Some(false), false),
            (
                "More context (3 lines)".into(),
                Some("More context, 3 lines shown".into()),
                None,
                false
            ),
            ("Reset review".into(), None, None, true),
        ]
    );
    let hidden = Options {
        hide_whitespace: true,
        context: 3,
    };
    let [whitespace, context, reset] = options_menu(hidden, false, false);
    assert!(whitespace.checked == Some(true) && !reset.disabled);
    assert_eq!((whitespace.choose)(hidden), Some(original));
    assert_eq!(
        (context.choose)(hidden),
        Some(Options {
            context: 12,
            ..hidden
        })
    );
    assert_eq!((reset.choose)(hidden), Some(original));
    let widest = Options {
        hide_whitespace: false,
        context: 192,
    };
    let [_, context, _] = options_menu(widest, false, false);
    assert_eq!(
        (
            context.label.as_str(),
            context.name.as_deref(),
            context.disabled
        ),
        (
            "More context (192 lines)",
            Some("More context, 192 lines shown"),
            true
        )
    );
    assert_eq!((context.choose)(widest), None);
    assert!(
        options_menu(hidden, true, true)
            .iter()
            .all(|item| item.disabled)
    );
}
/// Each caption names what the content area shows, and every one but
/// the original diff's reads in the modified review's colour: a read
/// whose error replaces the diff says the review is unavailable, under
/// any options.
#[test]
fn captions_name_what_the_content_area_shows() {
    let hidden = Options {
        hide_whitespace: true,
        context: 3,
    };
    let expanded = Options {
        hide_whitespace: false,
        context: 12,
    };
    assert_eq!(
        review_caption(Options::default(), false),
        (ORIGINAL_CAPTION, false)
    );
    assert_eq!(
        review_caption(hidden, false),
        ("Review filter active · exact source retained", true)
    );
    assert_eq!(
        review_caption(expanded, false),
        ("Expanded context · partial staging unavailable", true)
    );
    for options in [Options::default(), hidden, expanded] {
        assert_eq!(
            review_caption(options, true),
            (UNAVAILABLE_CAPTION, true),
            "{options:?}"
        );
    }
}

/// list, and the hunk's own write moved nothing to the text.
async fn a_hunk_press_lands_focus_in_the_text(
    cx: &mut TestAppContext,
    area: gitturtle_core::ChangeArea,
) {
    let (fixture, host, cx, route, _, held) = press_a_hunk(cx, area, false).await;
    let hunk = route.view.read_with(cx, |view, _| view.hunk_focus_handle());
    assert!(
        cx.update(|window, _| hunk.is_focused(window)),
        "{area:?}: the press focuses its button, not {:?}",
        cx.update(|window, cx| window.focused(cx))
    );
    land_write(&host, cx, held).await;
    let staged = staged_patch(&fixture);
    assert_eq!(
        staged.contains("+added one\n+added two\n"),
        area == gitturtle_core::ChangeArea::Unstaged,
        "{area:?}: the hunk's write landed: {staged}"
    );
    assert_eq!(
        host.read_with(cx, |host, _| host.patch_view.clone()),
        Some(route.view.clone()),
        "{area:?}: the view stays, with the tail's hunk"
    );
    assert!(
        cx.update(|window, cx| route.view.read(cx).focus_handle(cx).is_focused(window)),
        "{area:?}: focus goes to the text, not {:?}",
        cx.update(|window, cx| window.focused(cx))
    );
}

#[gpui::test]
async fn a_stage_hunk_press_lands_focus_in_the_text(cx: &mut TestAppContext) {
    a_hunk_press_lands_focus_in_the_text(cx, gitturtle_core::ChangeArea::Unstaged).await;
}

#[gpui::test]
async fn an_unstage_hunk_press_lands_focus_in_the_text(cx: &mut TestAppContext) {
    a_hunk_press_lands_focus_in_the_text(cx, gitturtle_core::ChangeArea::Staged).await;
}

/// A Return held on the Stage hunk its press focused, through that
/// write, which fails and so keeps the view and focus there, starts no
/// write as it comes up, as a refused press stays refused for its whole
/// press. The next press acts, with the hunk scrolled out of view, where
/// its button stays built for the focus it holds: unbuilt, its focus
/// fell to the window frame and the press reached nothing.
#[gpui::test]
async fn a_return_held_on_a_pressed_stage_hunk_through_its_failed_write_starts_none(
    cx: &mut TestAppContext,
) {
    let (fixture, host, cx, route, row, held) =
        press_a_hunk(cx, gitturtle_core::ChangeArea::Unstaged, true).await;
    let hunk = route.view.read_with(cx, |view, _| view.hunk_focus_handle());
    cx.simulate_keystrokes("enter");
    repeat_key(cx, "enter", Repeats::Held, 2);
    drop(held);
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    settle_frames(cx);
    std::fs::remove_file(
        fixture
            .path()
            .join("narrow")
            .join(".git")
            .join("index.lock"),
    )
    .unwrap();
    assert!(
        host.read_with(cx, |host, _| host.operation_error.is_some()),
        "the write failed"
    );
    assert!(
        cx.update(|window, _| hunk.is_focused(window)),
        "focus stays on the Stage hunk the failure keeps, not {:?}",
        cx.update(|window, cx| window.focused(cx))
    );
    repeat_key(cx, "enter", Repeats::Held, 3);
    release_key(cx, "enter");
    assert_eq!(
        host.read_with(cx, |host, _| host.operation_busy),
        None,
        "the key-up starts no write"
    );
    assert!(staged_patch(&fixture).is_empty(), "nothing staged");
    route.editor.update(cx, |state, cx| {
        let height = state.line_height().expect("the text is laid out");
        state.set_scroll_offset(point(px(0.), -height * (row + 20) as f32), cx);
    });
    draw(cx);
    let text = route.editor.read_with(cx, |state, _| state.input_bounds());
    let stage = cx
        .debug_bounds(format!("partial-hunk-{row}").leak())
        .expect("the focused Stage hunk stays built");
    assert!(
        stage.bottom() <= text.top(),
        "its row is out of view: {stage:?} above {text:?}"
    );
    press(cx, "enter");
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    let staged = staged_patch(&fixture);
    assert!(
        staged.contains("+added one\n+added two\n") && staged.contains("+twelve"),
        "the next Return stages the hunk: {staged}"
    );
}

/// reverting it leaves the file, B and C move up by A's rows.
fn hunks_abc(a: bool, a_lines: usize) -> String {
    (1..=40)
        .map(|line| match line {
            5 if a => "five\n".to_owned(),
            6 if a && a_lines == 2 => "six\n".to_owned(),
            20 => "twenty\n".to_owned(),
            35 => "thirty-five\n".to_owned(),
            _ => format!("note {line}\n"),
        })
        .collect()
}

/// [`landing_notes`] without its first hunk, as an edit outside the app
/// reverting that hunk leaves it: the tail's hunk heads that hunk's row.
fn tail_notes() -> String {
    let mut text: String = (1..=40).map(|line| format!("note {line}\n")).collect();
    for line in 0..60 {
        text.push_str(&format!("tail {line}\n"));
    }
    text
}

/// read lands in the view in place, moving B and C up by A's rows, so C
/// heads B's row. That read ends the press focus, which goes to the
/// text, as a landing gives it: `key` then presses nothing, and nothing
/// is staged. The pressed row kept its focus, so C's Stage hunk took it,
/// and Return or Space staged C, a hunk never pressed (FU45-A7's
/// security review).
async fn a_quiet_read_moving_the_pressed_row_ends_its_focus(cx: &mut TestAppContext, key: &str) {
    let (fixture, host, cx, route, row, held) = press_the_hunk(
        cx,
        gitturtle_core::ChangeArea::Unstaged,
        &hunks_abc(true, 1),
        1,
        true,
    )
    .await;
    fail_held_write(&fixture, &host, cx, held).await;
    let hunk = route.view.read_with(cx, |view, _| view.hunk_focus_handle());
    assert!(
        cx.update(|window, _| hunk.is_focused(window)),
        "the failure keeps focus on B's Stage hunk"
    );
    edit_outside(&fixture, &host, cx, &hunks_abc(false, 1));
    assert_eq!(
        host.read_with(cx, |host, _| host.patch_view.clone()),
        Some(route.view.clone()),
        "the read lands in the view"
    );
    assert_eq!(
        (
            hunk_rows(&host, cx).contains(&row),
            patch_row(&route.editor, cx, "+thirty-five")
        ),
        (true, row + 5),
        "C's hunk heads B's row"
    );
    assert_text_focused(&route, cx, "the read moved the hunks");
    press(cx, key);
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    assert_eq!(
        host.read_with(cx, |host, _| host.operation_busy),
        None,
        "{key} starts no write"
    );
    assert!(staged_patch(&fixture).is_empty(), "{key} stages nothing");
}

#[gpui::test]
async fn a_quiet_read_moving_the_pressed_row_ends_its_focus_for_return(cx: &mut TestAppContext) {
    a_quiet_read_moving_the_pressed_row_ends_its_focus(cx, "enter").await;
}

#[gpui::test]
async fn a_quiet_read_moving_the_pressed_row_ends_its_focus_for_space(cx: &mut TestAppContext) {
    a_quiet_read_moving_the_pressed_row_ends_its_focus(cx, "space").await;
}

/// As above with A two lines long, so B's row lands on one of C's
/// context lines, which draws no Stage hunk: focus goes to the text,
/// and Return stages nothing. It rested on a handle no frame drew.
#[gpui::test]
async fn a_quiet_read_moving_the_pressed_row_onto_context_focuses_the_text(
    cx: &mut TestAppContext,
) {
    let (fixture, host, cx, route, row, held) = press_the_hunk(
        cx,
        gitturtle_core::ChangeArea::Unstaged,
        &hunks_abc(true, 2),
        1,
        true,
    )
    .await;
    fail_held_write(&fixture, &host, cx, held).await;
    edit_outside(&fixture, &host, cx, &hunks_abc(false, 2));
    assert_eq!(
        patch_row(&route.editor, cx, "+thirty-five"),
        row + 3,
        "B's row is C's second context line"
    );
    assert_eq!(
        cx.debug_bounds(format!("partial-hunk-{row}").leak()),
        None,
        "a context line draws no Stage hunk"
    );
    assert_text_focused(&route, cx, "the read moved the hunks");
    press(cx, "enter");
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    assert!(staged_patch(&fixture).is_empty(), "Return stages nothing");
}

/// The pressed hunk's write fails and an edit outside the app reverts
/// that hunk; its quiet read lands with the tail's hunk heading the
/// pressed row. Focus goes to the text, and Return stages nothing, nor
/// does it once that row is scrolled out of view, where no Stage hunk is
/// built for it. The tail's Stage hunk took the focus, built out of
/// view, and Return staged the tail there and in view.
#[gpui::test]
async fn a_quiet_read_reverting_the_pressed_hunk_stages_nothing_on_return(cx: &mut TestAppContext) {
    let (fixture, host, cx, route, row, held) =
        press_a_hunk(cx, gitturtle_core::ChangeArea::Unstaged, true).await;
    fail_held_write(&fixture, &host, cx, held).await;
    edit_outside(&fixture, &host, cx, &tail_notes());
    assert_eq!(hunk_rows(&host, cx), [row], "the tail's hunk heads the row");
    assert_text_focused(&route, cx, "the read took the pressed hunk away");
    press(cx, "enter");
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    assert!(staged_patch(&fixture).is_empty(), "Return stages nothing");
    route.editor.update(cx, |state, cx| {
        let height = state.line_height().expect("the text is laid out");
        state.set_scroll_offset(point(px(0.), -height * (row + 20) as f32), cx);
    });
    draw(cx);
    assert_eq!(
        cx.debug_bounds(format!("partial-hunk-{row}").leak()),
        None,
        "out of view, no Stage hunk is built for the row"
    );
    press(cx, "enter");
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    assert!(
        staged_patch(&fixture).is_empty(),
        "Return out of view stages nothing"
    );
}

/// A Return pressed on the Stage hunk a failed write left focused, held
/// while an edit outside the app reverts that hunk and its quiet read
/// lands, does nothing as it comes up: its press began before the read.
/// It came up on the tail's Stage hunk, which then held the focus, and
/// staged the tail.
#[gpui::test]
async fn a_return_held_across_a_quiet_read_does_nothing_as_it_comes_up(cx: &mut TestAppContext) {
    let (fixture, host, cx, route, _, held) =
        press_a_hunk(cx, gitturtle_core::ChangeArea::Unstaged, true).await;
    fail_held_write(&fixture, &host, cx, held).await;
    cx.simulate_keystrokes("enter");
    edit_outside(&fixture, &host, cx, &tail_notes());
    assert_text_focused(&route, cx, "the read came while Return was down");
    release_key(cx, "enter");
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    assert_eq!(
        host.read_with(cx, |host, _| host.operation_busy),
        None,
        "the key-up starts no write"
    );
    assert!(staged_patch(&fixture).is_empty(), "nothing staged");
}

/// notes 1 to 40 with each of hunks A (note 5), B (note 14), C (note 23)
/// and D (note 32) that `hunks` names changed: each hunk takes nine
/// rows, so reverting or staging one moves those after it up by nine,
/// the next hunk's header onto its row.
fn hunks_named(hunks: &str) -> String {
    (1..=40)
        .map(
            |line| match HUNKS.iter().find(|(_, note, _)| *note == line) {
                Some((name, _, text)) if hunks.contains(*name) => format!("{text}\n"),
                _ => format!("note {line}\n"),
            },
        )
        .collect()
}

/// [`hunks_named`]'s hunks: each one's name, the note it changes and
/// the text it changes it to.
const HUNKS: [(char, usize, &str); 4] = [
    ('A', 5, "five"),
    ('B', 14, "fourteen"),
    ('C', 23, "twenty-three"),
    ('D', 32, "thirty-two"),
];

fn drawn_stage_hunk(cx: &mut VisualTestContext, row: usize) -> Bounds<Pixels> {
    cx.debug_bounds(format!("partial-hunk-{row}").leak())
        .unwrap_or_else(|| panic!("row {row} draws its Stage hunk"))
}

/// The pointer's button goes down at `at`, and the window draws the
/// frame that asks for.
fn pointer_down(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    draw(cx);
}

/// The pointer's button comes up at `at`, with the operations executor
/// held across it so that a write it starts is still waiting as it is
/// read ([`press_drawn_stage`]): returns that write's label, if it
/// started one, once it has run and its reads have landed.
async fn pointer_up(
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
) -> Option<&'static str> {
    let held = host.read_with(cx, |host, _| host.operations.hold());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    let started = host.read_with(cx, |host, _| host.operation_busy);
    land_write(host, cx, held).await;
    started
}

/// The pointer goes down on the Stage hunk (Unstage hunk in `area`) of
/// B, of hunks A, B and C, and comes up there only after a change made
/// outside the app left `left` of them and its quiet read landed in the
/// view: another diff in the pressed one's place. That read ends the
/// pointer's press, as it ends a key's, so the button coming up starts
/// no write, whichever hunk's button the read drew under it: C's where A
/// or B went, B's own where C went. A complete click after it acts on
/// the hunk it presses. GPUI keeps a button's pending press by its
/// element, which is the button's row, so the press outlived the read
/// and its release wrote the hunk then on that row: C, which nobody
/// pressed (FU45-A8's security re-check, F1).
async fn a_pointer_press_ends_with_a_read_of_another_diff(
    cx: &mut TestAppContext,
    area: gitturtle_core::ChangeArea,
    left: &str,
) {
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let stage = drawn_stage_hunk(cx, row);
    let at = stage.center();
    pointer_down(cx, at);
    change_outside(&fixture, &host, cx, area, &hunks_named(left));
    assert_eq!(
        host.read_with(cx, |host, _| host.patch_view.clone()),
        Some(route.view.clone()),
        "{area:?} {left}: the read lands in the view"
    );
    assert_eq!(
        (hunk_rows(&host, cx).len(), drawn_stage_hunk(cx, row)),
        (2, stage),
        "{area:?} {left}: a hunk's button stands under the pointer still"
    );
    let unpressed = staged_hunks(&fixture);
    assert_eq!(
        (pointer_up(&host, cx, at).await, staged_hunks(&fixture)),
        (None, unpressed.clone()),
        "{area:?} {left}: the press ended with the read, and its release writes nothing"
    );
    let list = host.read_with(cx, |host, _| host.other_focus.clone());
    assert!(
        cx.update(|window, _| list.is_focused(window)),
        "{area:?} {left}: focus stays on the list, not {:?}",
        cx.update(|window, cx| window.focused(cx))
    );
    // The hunk that heads the pressed row now, which a fresh click
    // presses: staged from the unstaged area, unstaged from the staged.
    let under = &left[1..];
    let written = if area == gitturtle_core::ChangeArea::Staged {
        unpressed.replace(under, "")
    } else {
        under.to_owned()
    };
    pointer_down(cx, at);
    assert!(
        pointer_up(&host, cx, at).await.is_some(),
        "{area:?} {left}: a fresh click starts its write"
    );
    assert_eq!(
        staged_hunks(&fixture),
        written,
        "{area:?} {left}: and writes the hunk it pressed, {under}"
    );
}

#[gpui::test]
async fn a_pointer_press_on_stage_hunk_ends_as_a_read_moves_another_hunk_under_it(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    a_pointer_press_ends_with_a_read_of_another_diff(cx, area, "BC").await;
}

#[gpui::test]
async fn a_pointer_press_on_stage_hunk_ends_as_a_read_reverts_its_hunk(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    a_pointer_press_ends_with_a_read_of_another_diff(cx, area, "AC").await;
}

#[gpui::test]
async fn a_pointer_press_on_stage_hunk_ends_as_a_read_reverts_a_later_hunk(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    a_pointer_press_ends_with_a_read_of_another_diff(cx, area, "AB").await;
}

#[gpui::test]
async fn a_pointer_press_on_unstage_hunk_ends_as_a_read_moves_another_hunk_under_it(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Staged;
    a_pointer_press_ends_with_a_read_of_another_diff(cx, area, "BC").await;
}

#[gpui::test]
async fn a_pointer_press_on_unstage_hunk_ends_as_a_read_reverts_its_hunk(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Staged;
    a_pointer_press_ends_with_a_read_of_another_diff(cx, area, "AC").await;
}

/// The pointer goes down on B's Stage hunk, leaves the button for the
/// text with its button held, and comes back before it comes up: the
/// press is the one that went down, as on any button, so a read of
/// another diff meanwhile ends it and its release writes nothing, and
/// with no read between, as on the click after, it writes the hunk it
/// went down on.
#[gpui::test]
async fn a_pointer_press_that_leaves_stage_hunk_and_comes_back_is_the_same_press(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, _route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let stage = drawn_stage_hunk(cx, row);
    let (at, away) = (
        stage.center(),
        point(stage.right() + px(240.), stage.bottom() + px(60.)),
    );
    let leave_and_return = |cx: &mut VisualTestContext| {
        let held = Some(MouseButton::Left);
        cx.simulate_mouse_move(away, held, Modifiers::default());
        draw(cx);
        cx.simulate_mouse_move(at, held, Modifiers::default());
        draw(cx);
    };
    pointer_down(cx, at);
    cx.simulate_mouse_move(away, Some(MouseButton::Left), Modifiers::default());
    change_outside(&fixture, &host, cx, area, &hunks_named("BC"));
    assert_eq!(
        drawn_stage_hunk(cx, row),
        stage,
        "C's button takes B's place"
    );
    cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::default());
    draw(cx);
    assert_eq!(
        (pointer_up(&host, cx, at).await, staged_hunks(&fixture)),
        (None, String::new()),
        "back on the button after the read, the release writes nothing"
    );
    pointer_down(cx, at);
    leave_and_return(cx);
    assert!(
        pointer_up(&host, cx, at).await.is_some(),
        "a press that left and came back with no read between starts its write"
    );
    assert_eq!(staged_hunks(&fixture), "C", "of the hunk it went down on");
}

/// The pointer goes down on B's Stage hunk and comes up there after a
/// change made outside the app, to a line far from every hunk, in the
/// index and the worktree alike, and its quiet read landed: a read of
/// the same diff, hunk for hunk, in other text. It keeps the press, as
/// it keeps a key's, so the release stages B, the hunk pressed, alone.
#[gpui::test]
async fn a_pointer_press_on_stage_hunk_outlasts_a_read_of_the_same_diff(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let stage = drawn_stage_hunk(cx, row);
    pointer_down(cx, stage.center());
    // Earlier reads land first, so none reads this three-step change
    // part made, or the index from before it against the worktree after
    // it: another diff, which ends the press before the read asked for
    // below shows the same one again.
    earlier_reads_land(&host, cx);
    let root = fixture.path().join("narrow");
    let far = |notes: String| notes.replace("note 40\n", "forty\n");
    std::fs::write(root.join("notes.txt"), far(hunks_named(""))).unwrap();
    let empty = std::fs::read(root.join("notes.txt")).unwrap();
    populate_working_tree(&root, &[("notes.txt", &empty)], &[]).unwrap();
    std::fs::write(root.join("notes.txt"), far(hunks_named("ABC"))).unwrap();
    quiet_read_lands(&host, cx, true);
    let read = host.read_with(cx, |host, _| host.new_text.contains("forty\n"));
    assert_eq!(
        (
            read,
            host.read_with(cx, |host, _| host.patch_view.clone()),
            hunk_rows(&host, cx).len(),
            drawn_stage_hunk(cx, row),
            staged_hunks(&fixture)
        ),
        (true, Some(route.view.clone()), 3, stage, String::new()),
        "the read landed in the view with the same hunks on the same rows"
    );
    assert!(
        pointer_up(&host, cx, stage.center()).await.is_some(),
        "the press outlasts that read, and its release starts a write"
    );
    assert_eq!(staged_hunks(&fixture), "B", "of B alone");
}

/// The pointer goes down on B's Stage hunk while a write of A, pressed
/// just before, still runs, and comes up after that write has landed:
/// its landing changed the text, B's hunk moving up to A's row and C's
/// button onto the pressed row, and ended the press, so the release
/// stages nothing more. The window says the write's result in a row
/// above the text, which draws the rows lower, so the pointer, its
/// button still held, follows the pressed row's button down before it
/// comes up. A click after it stages C, which it presses.
#[gpui::test]
async fn a_pointer_press_on_stage_hunk_ends_as_another_write_lands(cx: &mut TestAppContext) {
    let (fixture, host, cx, route, _, held) = press_the_hunk(
        cx,
        gitturtle_core::ChangeArea::Unstaged,
        &hunks_named("ABC"),
        0,
        false,
    )
    .await;
    let row = hunk_rows(&host, cx)[1];
    let pressed = drawn_stage_hunk(cx, row);
    pointer_down(cx, pressed.center());
    land_write(&host, cx, held).await;
    let stage = drawn_stage_hunk(cx, row);
    assert_eq!(
        (
            host.read_with(cx, |host, _| host.patch_view.clone()),
            staged_hunks(&fixture),
            patch_row(&route.editor, cx, "+twenty-three"),
            stage.origin.x,
            stage.top() > pressed.top()
        ),
        (
            Some(route.view.clone()),
            "A".to_owned(),
            row + 5,
            pressed.origin.x,
            true
        ),
        "A's write landed in the view: C's button heads the pressed row, drawn lower"
    );
    cx.simulate_mouse_move(
        stage.center(),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    draw(cx);
    assert_eq!(
        (
            pointer_up(&host, cx, stage.center()).await,
            staged_hunks(&fixture)
        ),
        (None, "A".to_owned()),
        "the press ended with the landing, and its release writes nothing"
    );
    pointer_down(cx, stage.center());
    assert!(
        pointer_up(&host, cx, stage.center()).await.is_some(),
        "a fresh click starts its write"
    );
    assert_eq!(staged_hunks(&fixture), "AC", "of C, which it pressed");
}

/// The pointer goes down on the checkbox of B's removed line and comes
/// up there after a change made outside the app reverted A and its
/// quiet read landed: C's removed line then stands under it, with the
/// same place among the changed lines, which names its checkbox. That
/// read ends the press, so the release selects nothing: it selected C's
/// line, which nobody pressed, for the bar's action to stage. A click
/// after it selects the line it presses.
#[gpui::test]
async fn a_pointer_press_on_a_line_checkbox_ends_with_a_read_of_another_diff(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = patch_row(&route.editor, cx, "-note 14");
    let selector: &'static str = format!("partial-line-{row}").leak();
    let checkbox = cx.debug_bounds(selector).expect("the line's checkbox");
    pointer_down(cx, checkbox.center());
    change_outside(&fixture, &host, cx, area, &hunks_named("BC"));
    assert_eq!(
        (
            patch_row(&route.editor, cx, "-note 23"),
            cx.debug_bounds(selector)
        ),
        (row, Some(checkbox)),
        "C's removed line takes the pressed line's row and checkbox"
    );
    assert_eq!(
        (
            pointer_up(&host, cx, checkbox.center()).await,
            route.view.read_with(cx, |view, _| view.selected_lines()),
            cx.debug_bounds("apply-partial-selection")
        ),
        (None, 0, None),
        "the press ended with the read, and its release selects no line"
    );
    cx.simulate_click(checkbox.center(), Modifiers::default());
    draw(cx);
    assert_eq!(
        route.view.read_with(cx, |view, _| view.selected_lines()),
        1,
        "a fresh click selects the line it presses"
    );
}

/// The pointer's left button going down at `at` and coming up there,
/// each counted `count` by the platform, as it counts the presses of a
/// multi-click made within its double-click time and distance:
/// `simulate_click` always counts one.
fn click_events(at: Point<Pixels>, count: usize) -> [PlatformInput; 2] {
    let (button, modifiers) = (MouseButton::Left, Modifiers::default());
    [
        PlatformInput::MouseDown(MouseDownEvent {
            button,
            position: at,
            modifiers,
            click_count: count,
            first_mouse: false,
        }),
        PlatformInput::MouseUp(MouseUpEvent {
            button,
            position: at,
            modifiers,
            click_count: count,
        }),
    ]
}

/// The window shows hunks A, B and C with B's Stage hunk (Unstage hunk
/// in `area`) under the pointer, a change made outside the app reverts
/// A, and its quiet read lands: the view holds B and C, C's hunk on the
/// row B's button was drawn on, while the window still shows the frame
/// drawn before the read. Before the next frame the pointer clicks
/// there, down and up, as a tap or an assistive technology's click
/// does, or where `held` its button goes down there and comes up after
/// that frame, as a hand's does. Either is a press on B's button, which
/// belongs to a diff the view no longer shows, so nothing is written:
/// the click applied B's lines' places among the changed lines to the
/// diff read, where they are C's, and wrote C; the press was recorded
/// on the row, which the next frame drew C's button on, and its release
/// wrote C (PTR-B's security re-check, G1). A click once the frame is
/// drawn acts on the hunk it presses.
async fn a_press_before_the_frame_of_a_read_writes_nothing(
    cx: &mut TestAppContext,
    area: gitturtle_core::ChangeArea,
    held: bool,
) {
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let stage = drawn_stage_hunk(cx, row);
    let at = stage.center();
    let [down, up] = click_events(at, 1);
    let events = if held { vec![down] } else { vec![down, up] };
    as_the_read_lands(&fixture, &host, cx, area, &hunks_named("BC"), events);
    let staged = area == gitturtle_core::ChangeArea::Staged;
    let unpressed = if staged { "BC" } else { "" };
    // A write the click started has run before the index is read.
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    settle_frames(cx);
    assert_eq!(
        staged_hunks(&fixture),
        unpressed,
        "{area:?}: a press on a frame of another diff writes nothing"
    );
    assert_eq!(
        (
            host.read_with(cx, |host, _| host.patch_view.clone()),
            hunk_rows(&host, cx).len(),
            drawn_stage_hunk(cx, row)
        ),
        (Some(route.view.clone()), 2, stage),
        "{area:?}: the read landed in the view, and the frame after it draws C's button there"
    );
    if held {
        assert_eq!(
            (pointer_up(&host, cx, at).await, staged_hunks(&fixture)),
            (None, unpressed.to_owned()),
            "{area:?}: the press went down on a frame of another diff, and its release writes nothing"
        );
    }
    pointer_down(cx, at);
    assert!(
        pointer_up(&host, cx, at).await.is_some(),
        "{area:?}: a click on the frame drawn after the read starts its write"
    );
    assert_eq!(
        staged_hunks(&fixture),
        if staged { "B" } else { "C" },
        "{area:?}: of C, which it presses"
    );
}

#[gpui::test]
async fn a_click_on_stage_hunk_before_the_frame_of_a_read_stages_nothing(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    a_press_before_the_frame_of_a_read_writes_nothing(cx, area, false).await;
}

#[gpui::test]
async fn a_press_on_stage_hunk_before_the_frame_of_a_read_stages_nothing(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    a_press_before_the_frame_of_a_read_writes_nothing(cx, area, true).await;
}

#[gpui::test]
async fn a_click_on_unstage_hunk_before_the_frame_of_a_read_unstages_nothing(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Staged;
    a_press_before_the_frame_of_a_read_writes_nothing(cx, area, false).await;
}

#[gpui::test]
async fn a_press_on_unstage_hunk_before_the_frame_of_a_read_unstages_nothing(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Staged;
    a_press_before_the_frame_of_a_read_writes_nothing(cx, area, true).await;
}

/// As above with the change outside the app also growing B by a second
/// replaced line: the click before the frame stages no part of a hunk.
/// B's two lines' places among the changed lines of the diff drawn are
/// its two added lines' in the diff read, and the click staged
/// "+fourteen" and "+fifteen" without the lines they replace.
#[gpui::test]
async fn a_click_on_stage_hunk_before_the_frame_of_a_read_stages_no_part_of_a_hunk(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let at = drawn_stage_hunk(cx, row).center();
    let grown = hunks_named("BC").replace("note 15\n", "fifteen\n");
    as_the_read_lands(
        &fixture,
        &host,
        cx,
        area,
        &grown,
        click_events(at, 1).into(),
    );
    assert_eq!(
        (
            host.read_with(cx, |host, _| host.patch_view.clone()),
            patch_row(&route.editor, cx, "+fifteen") > 0
        ),
        (Some(route.view.clone()), true),
        "the read landed in the view with B grown"
    );
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    assert_eq!(
        staged_patch(&fixture),
        "",
        "the click, on a frame of another diff, stages nothing"
    );
}

/// The checkbox of B's removed line stands under the pointer, a change
/// made outside the app reverts A, and its quiet read lands, C's
/// removed line taking that line's row and place among the changed
/// lines. Before the next frame the pointer clicks there, or where
/// `held` goes down there and comes up after that frame: a press on a
/// checkbox of a diff the view no longer shows, which selects nothing.
/// It selected C's removed line, for the bar's action to stage. A click
/// once the frame is drawn selects the line it presses.
async fn a_press_on_a_line_checkbox_before_the_frame_of_a_read_selects_nothing(
    cx: &mut TestAppContext,
    held: bool,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = patch_row(&route.editor, cx, "-note 14");
    let selector: &'static str = format!("partial-line-{row}").leak();
    let checkbox = cx.debug_bounds(selector).expect("the line's checkbox");
    let at = checkbox.center();
    let [down, up] = click_events(at, 1);
    let events = if held { vec![down] } else { vec![down, up] };
    as_the_read_lands(&fixture, &host, cx, area, &hunks_named("BC"), events);
    assert_eq!(
        (
            patch_row(&route.editor, cx, "-note 23"),
            cx.debug_bounds(selector)
        ),
        (row, Some(checkbox)),
        "C's removed line takes the pressed line's row and checkbox"
    );
    if held {
        assert_eq!(pointer_up(&host, cx, at).await, None, "no write");
    }
    assert_eq!(
        (
            route.view.read_with(cx, |view, _| view.selected_lines()),
            cx.debug_bounds("apply-partial-selection")
        ),
        (0, None),
        "a press on a frame of another diff selects no line"
    );
    cx.simulate_click(at, Modifiers::default());
    draw(cx);
    assert_eq!(
        route.view.read_with(cx, |view, _| view.selected_lines()),
        1,
        "a click on the frame drawn after the read selects the line it presses"
    );
}

#[gpui::test]
async fn a_click_on_a_line_checkbox_before_the_frame_of_a_read_selects_nothing(
    cx: &mut TestAppContext,
) {
    a_press_on_a_line_checkbox_before_the_frame_of_a_read_selects_nothing(cx, false).await;
}

#[gpui::test]
async fn a_press_held_on_a_line_checkbox_before_the_frame_of_a_read_selects_nothing(
    cx: &mut TestAppContext,
) {
    a_press_on_a_line_checkbox_before_the_frame_of_a_read_selects_nothing(cx, true).await;
}

/// The pointer's left button goes down at `at` and comes up there, each
/// counted `count` by the platform ([`click_events`]), the window
/// drawing between them, with the operations executor held across the
/// release ([`pointer_up`]): returns the label of the write it started,
/// if it started one, once that has run and its reads have landed.
async fn counted_click(
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    count: usize,
) -> Option<&'static str> {
    let [down, up] = click_events(at, count);
    cx.update(|window, cx| {
        window.dispatch_event(down, cx);
    });
    draw(cx);
    let held = host.read_with(cx, |host, _| host.operations.hold());
    cx.update(|window, cx| {
        window.dispatch_event(up, cx);
    });
    cx.run_until_parked();
    let started = host.read_with(cx, |host, _| host.operation_busy);
    land_write(host, cx, held).await;
    started
}

/// A double-click on B's Stage hunk (Unstage hunk in `area`), of hunks
/// A, B, C and D, after a click wrote A, whose result the window says
/// in a row above the text that stays through the next write. The first
/// press writes B, and that write and the reads after it land before
/// the second: C's hunk then heads the pressed row, its button under
/// the still pointer, as the second press arrives, counted 2 by the
/// platform. Another diff took the place of the one the double-click
/// began on, so that press writes nothing, nor does a third: it wrote
/// C, which nobody aimed at (PTR-B's security re-check, F2). Focus
/// stays in the text, where B's landing left it. A click counted 1, as
/// one made after the double-click time is, writes C, the hunk its
/// button names.
async fn a_double_click_writes_its_hunk_once(
    cx: &mut TestAppContext,
    area: gitturtle_core::ChangeArea,
) {
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABCD")).await;
    // What the index holds staged once `written` have been pressed.
    let staged = area == gitturtle_core::ChangeArea::Staged;
    let after = |written: &str| -> String {
        "ABCD"
            .chars()
            .filter(|hunk| written.contains(*hunk) != staged)
            .collect()
    };
    let row = hunk_rows(&host, cx)[0];
    let first = drawn_stage_hunk(cx, row).center();
    assert!(
        counted_click(&host, cx, first, 1).await.is_some(),
        "{area:?}: a click on A starts its write"
    );
    let stage = drawn_stage_hunk(cx, row);
    let at = stage.center();
    assert_eq!(staged_hunks(&fixture), after("A"), "{area:?}: A is written");
    assert!(
        counted_click(&host, cx, at, 1).await.is_some(),
        "{area:?}: the double-click's first press starts B's write"
    );
    assert_eq!(
        (
            host.read_with(cx, |host, _| host.patch_view.clone()),
            staged_hunks(&fixture),
            hunk_rows(&host, cx).len(),
            drawn_stage_hunk(cx, row)
        ),
        (Some(route.view.clone()), after("AB"), 2, stage),
        "{area:?}: B's write landed in the view, C's button under the still pointer"
    );
    assert_text_focused(&route, cx, "B's hunk landed away");
    for count in [2, 3] {
        assert_eq!(
            (
                counted_click(&host, cx, at, count).await,
                staged_hunks(&fixture)
            ),
            (None, after("AB")),
            "{area:?}: press {count} of the double-click writes nothing"
        );
        assert_text_focused(&route, cx, "a press that does nothing");
    }
    assert!(
        counted_click(&host, cx, at, 1).await.is_some(),
        "{area:?}: a click of its own starts its write"
    );
    assert_eq!(
        staged_hunks(&fixture),
        after("ABC"),
        "{area:?}: of C, which its button names"
    );
}

#[gpui::test]
async fn a_double_click_on_stage_hunk_stages_its_hunk_once(cx: &mut TestAppContext) {
    a_double_click_writes_its_hunk_once(cx, gitturtle_core::ChangeArea::Unstaged).await;
}

#[gpui::test]
async fn a_double_click_on_unstage_hunk_unstages_its_hunk_once(cx: &mut TestAppContext) {
    a_double_click_writes_its_hunk_once(cx, gitturtle_core::ChangeArea::Staged).await;
}

/// A double-click on B's Stage hunk whose first press starts a write
/// that fails, the index locked as it was for the click before it,
/// whose failure the window already says in a row above the text: the
/// failure reads the same diff back, B's button under the still pointer
/// names B still, and the second press, counted 2, stages it, as it did
/// before the rule. Only another diff in the first press's place ends a
/// double-click.
#[gpui::test]
async fn a_double_click_whose_first_write_failed_stages_its_hunk_on_the_second_press(
    cx: &mut TestAppContext,
) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let lock = fixture
        .path()
        .join("narrow")
        .join(".git")
        .join("index.lock");
    std::fs::write(&lock, "").unwrap();
    let first = drawn_stage_hunk(cx, row).center();
    assert!(
        counted_click(&host, cx, first, 1).await.is_some(),
        "a click on B starts a write"
    );
    let stage = drawn_stage_hunk(cx, row);
    let at = stage.center();
    assert!(
        counted_click(&host, cx, at, 1).await.is_some(),
        "the double-click's first press starts a write"
    );
    std::fs::remove_file(&lock).unwrap();
    assert_eq!(
        (
            host.read_with(cx, |host, _| host.operation_error.is_some()),
            host.read_with(cx, |host, _| host.patch_view.clone()),
            staged_hunks(&fixture),
            hunk_rows(&host, cx).len(),
            drawn_stage_hunk(cx, row)
        ),
        (true, Some(route.view.clone()), String::new(), 3, stage),
        "that write failed too: the same diff, B's button under the still pointer"
    );
    assert!(
        counted_click(&host, cx, at, 2).await.is_some(),
        "the second press starts a write"
    );
    assert_eq!(
        staged_hunks(&fixture),
        "B",
        "of B, which both presses named"
    );
}

/// A double-click on B's Stage hunk whose first press arrives before
/// the frame of a read that reverted A
/// ([`a_press_before_the_frame_of_a_read_writes_nothing`]): that press
/// went down on B's button, of a diff the view no longer shows, and the
/// second, counted 2, on C's, which the frame after drew there. Neither
/// stages anything: the diff shown changed since the double-click's
/// first press, which the frame it went down on dates, not the view.
#[gpui::test]
async fn a_double_click_begun_before_the_frame_of_a_read_stages_nothing(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, _route) = hunks_shown(cx, area, &hunks_named("ABC")).await;
    let row = hunk_rows(&host, cx)[1];
    let stage = drawn_stage_hunk(cx, row);
    let at = stage.center();
    let first = click_events(at, 1).into();
    as_the_read_lands(&fixture, &host, cx, area, &hunks_named("BC"), first);
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    settle_frames(cx);
    assert_eq!(
        (staged_hunks(&fixture), drawn_stage_hunk(cx, row)),
        (String::new(), stage),
        "the first press stages nothing, and the frame after draws C's button there"
    );
    assert_eq!(
        (
            counted_click(&host, cx, at, 2).await,
            staged_hunks(&fixture)
        ),
        (None, String::new()),
        "the second press stages nothing"
    );
    assert!(
        counted_click(&host, cx, at, 1).await.is_some(),
        "a click of its own starts its write"
    );
    assert_eq!(staged_hunks(&fixture), "C", "of C, which its button names");
}

/// A double-click on the Stage hunk of the last unstaged hunk, B, after
/// a click staged A: the first press stages B, the file leaves Unstaged
/// and the selection follows it to Staged, whose diff a view built for
/// it shows, A's Unstage hunk where B's Stage hunk stood, under the
/// still pointer. The second press, counted 2, unstages nothing: that
/// view saw no first press of this double-click, which began on another
/// diff. It unstaged A, which nobody aimed at. A click of its own
/// unstages A.
#[gpui::test]
async fn a_double_click_on_the_last_hunks_stage_hunk_unstages_nothing(cx: &mut TestAppContext) {
    let area = gitturtle_core::ChangeArea::Unstaged;
    let (fixture, host, cx, route) = hunks_shown(cx, area, &hunks_named("AB")).await;
    let row = hunk_rows(&host, cx)[0];
    let first = drawn_stage_hunk(cx, row).center();
    assert!(
        counted_click(&host, cx, first, 1).await.is_some(),
        "a click on A starts its write"
    );
    let stage = drawn_stage_hunk(cx, row);
    let at = stage.center();
    assert!(
        counted_click(&host, cx, at, 1).await.is_some(),
        "the double-click's first press starts B's write"
    );
    assert_eq!(
        (
            host.read_with(cx, |host, _| host.patch_view.clone()) == Some(route.view.clone()),
            host.read_with(cx, |host, _| partial_held(host)
                .map(|partial| partial.diff.area)),
            staged_hunks(&fixture),
            drawn_stage_hunk(cx, row)
        ),
        (
            false,
            Some(gitturtle_core::ChangeArea::Staged),
            "AB".to_owned(),
            stage
        ),
        "B's write landed: another view shows the staged diff, A's Unstage hunk under the still pointer"
    );
    assert_eq!(
        (
            counted_click(&host, cx, at, 2).await,
            staged_hunks(&fixture)
        ),
        (None, "AB".to_owned()),
        "the second press of the double-click unstages nothing"
    );
    assert!(
        counted_click(&host, cx, at, 1).await.is_some(),
        "a click of its own starts its write"
    );
    assert_eq!(staged_hunks(&fixture), "B", "unstaging A, which it presses");
}

/// The Stage hunk a failed write left focused stays built as its row
/// scrolls out of view, for the focus it holds there, and goes once
/// focus leaves it, here for the file list. Built on, that one control
/// out of view lasted until the next landing that changed the text.
#[gpui::test]
async fn a_pressed_stage_hunk_out_of_view_goes_as_focus_leaves_it(cx: &mut TestAppContext) {
    let (fixture, host, cx, route, row, held) =
        press_a_hunk(cx, gitturtle_core::ChangeArea::Unstaged, true).await;
    fail_held_write(&fixture, &host, cx, held).await;
    route.editor.update(cx, |state, cx| {
        let height = state.line_height().expect("the text is laid out");
        state.set_scroll_offset(point(px(0.), -height * (row + 20) as f32), cx);
    });
    draw(cx);
    let selector: &'static str = format!("partial-hunk-{row}").leak();
    assert!(
        cx.debug_bounds(selector).is_some(),
        "built out of view while it holds focus"
    );
    let list = host.read_with(cx, |host, _| host.other_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    assert_eq!(cx.debug_bounds(selector), None, "gone once focus leaves it");
}

/// A pointer resting on Stage hunk reads what it does, then, as a text
/// review of the diff is prepared, which dims it at once, why it is
/// unavailable, and once the review is released what it does again,
/// without moving: its tooltip reads the view each time it renders. The
/// kit kept the text from the pointer's entry, so it read what the
/// button did beside its dimmed look, and through a write the reason
/// after the write had ended.
#[gpui::test]
async fn a_pointer_resting_on_stage_hunk_reads_its_tooltip_change(cx: &mut TestAppContext) {
    let (_fixture, host, cx, _) = landing_diff_at_its_top(cx).await;
    let row = hunk_rows(&host, cx)[0];
    let selector: &'static str = format!("partial-hunk-{row}").leak();
    let stage = cx.debug_bounds(selector).expect("Stage hunk is drawn");
    cx.simulate_mouse_move(stage.center(), None, Modifiers::default());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(600));
    draw(cx);
    let shows = |cx: &mut VisualTestContext, text: &str| {
        cx.debug_bounds(format!("partial-hunk-{row}/tooltip/{text}").leak())
            .is_some()
    };
    let purpose = "Stage all 4 changed lines in this hunk";
    assert!(shows(cx, purpose), "at rest, what it does");
    prepare_a_review(&host, cx);
    assert_eq!(
        cx.debug_bounds(selector),
        Some(stage),
        "Stage hunk stays under the pointer"
    );
    assert!(
        shows(cx, "Wait until the text review is ready"),
        "while the review is prepared, why it is unavailable"
    );
    cx.update(|_, cx| host.update(cx, |host, cx| host.release_review(cx)));
    draw(cx);
    assert!(shows(cx, purpose), "released, what it does again");
}

/// While a text review of the diff is prepared, which suspends the
/// partial actions and dims them at once, Stage hunk and a line's
/// checkbox say why in their tooltips, "Wait until the text review is
/// ready", rather than the Git operation's reason, which would name
/// work that is not running: they once said only what they did. Once
/// the review is released they say what they do again.
#[gpui::test]
async fn partial_controls_dimmed_for_a_text_review_say_why(cx: &mut TestAppContext) {
    let (_fixture, host, cx, editor) = landing_diff_at_its_top(cx).await;
    let hunk = hunk_rows(&host, cx)[0];
    let twelve = patch_row(&editor, cx, "+twelve");
    let keys = [
        format!("partial-hunk-{hunk}"),
        format!("partial-line-{twelve}"),
    ];
    let tooltips = |cx: &mut VisualTestContext| {
        draw(cx);
        keys.iter()
            .map(|key| {
                CONTROL_TOOLTIPS
                    .with(|tooltips| tooltips.borrow().get(key.as_str()).cloned())
                    .unwrap_or_else(|| panic!("{key} is drawn"))
            })
            .collect::<Vec<_>>()
    };
    let purposes = [
        "Stage all 4 changed lines in this hunk".to_owned(),
        format!("Select this changed line. {SHIFT_CLICK} selects a range."),
    ];
    assert_eq!(tooltips(cx), purposes, "at rest, what each does");
    prepare_a_review(&host, cx);
    assert_eq!(
        tooltips(cx),
        ["Wait until the text review is ready"; 2].map(str::to_owned),
        "while the review is prepared, why each is unavailable"
    );
    cx.update(|_, cx| host.update(cx, |host, cx| host.release_review(cx)));
    assert_eq!(tooltips(cx), purposes, "released, what each does again");
}

/// How a key held on a partial control repeats: marked held, as macOS
/// and Wayland send a held key's repeats; as fresh presses with no
/// key-up between, as GPUI's X11 client delivers them; or as a release
/// and a fresh press together, before the application next runs a
/// task, as an X11 repeat whose release GPUI did not drop, or an input
/// method's, arrives; or as a release that ends one batch of X11 events
/// and a press that begins the next, with an idle pass between them and
/// no frame.
#[derive(Clone, Copy, Debug)]
enum Repeats {
    Held,
    X11,
    Paired,
    Split,
}

/// Sends `times` repeats of the held `key`, as `repeats` says.
fn repeat_key(cx: &mut VisualTestContext, key: &str, repeats: Repeats, times: usize) {
    let keystroke = parse_key(key);
    let down = KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: matches!(repeats, Repeats::Held),
        prefer_character_input: false,
    };
    for _ in 0..times {
        if let Repeats::Paired | Repeats::Split = repeats {
            let up = KeyUpEvent {
                keystroke: keystroke.clone(),
            };
            cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::KeyUp(up), cx);
            });
            if let Repeats::Split = repeats {
                cx.run_until_parked();
            }
            cx.update(|window, cx| {
                window.dispatch_event(PlatformInput::KeyDown(down.clone()), cx);
            });
            cx.run_until_parked();
        } else {
            cx.simulate_event(down.clone());
        }
    }
    draw(cx);
}

/// Releases the held `key`, then draws, as the window does before a
/// person presses a key again.
fn release_key(cx: &mut VisualTestContext, key: &str) {
    let keystroke = parse_key(key);
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

/// Route's Stage in Unstaged held and made to fail (a held index lock),
/// Tab to the bar's action, then `key` down on it while the write runs
/// and held, repeating as `repeats` says, until the write has failed,
/// which keeps the view, its selection and focus on the action: the
/// fixture, its window and route, with the key still down.
async fn hold_on_the_action_through_a_failure<'a>(
    cx: &'a mut TestAppContext,
    key: &str,
    repeats: Repeats,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &'a mut VisualTestContext,
    Route,
) {
    hold_on_the_action_through_a_failure_with(cx, key, repeats, None).await
}

/// [`hold_on_the_action_through_a_failure`], with `other`, where given,
/// the other of Return and Space pressed and released on the action
/// while the write runs, after which `key` repeats no more, as
/// autorepeat follows the key pressed last.
async fn hold_on_the_action_through_a_failure_with<'a>(
    cx: &'a mut TestAppContext,
    key: &str,
    repeats: Repeats,
    other: Option<&str>,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &'a mut VisualTestContext,
    Route,
) {
    let (fixture, host, cx, route, held) =
        Route::press(cx, gitturtle_core::ChangeArea::Unstaged, &landing_notes()).await;
    cx.update(|window, _| window.activate_window());
    draw(cx);
    assert!(
        cx.update(|window, _| window.is_window_active()),
        "the window has the keyboard"
    );
    let action = route
        .view
        .read_with(cx, |view, _| view.apply_focus_handle());
    press(cx, "tab");
    let lock = fixture
        .path()
        .join("narrow")
        .join(".git")
        .join("index.lock");
    std::fs::write(&lock, "").unwrap();
    cx.simulate_keystrokes(key);
    repeat_key(cx, key, repeats, 2);
    if let Some(other) = other {
        press(cx, other);
    }
    drop(held);
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    settle_frames(cx);
    std::fs::remove_file(&lock).unwrap();
    if other.is_none() {
        repeat_key(cx, key, repeats, 2);
    }
    assert!(
        host.read_with(cx, |host, _| host.operation_error.is_some()),
        "the write failed"
    );
    assert!(
        cx.update(|window, _| action.is_focused(window)),
        "focus stays on the action"
    );
    assert_eq!(route.view.read_with(cx, |view, _| view.selected_lines()), 2);
    (fixture, host, cx, route)
}

/// What the index stages once any write a key started has ended.
async fn staged_once_settled(
    fixture: &tempfile::TempDir,
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
) -> String {
    host.read_with(cx, |host, _| host.operations.drain());
    settle(host, cx).await;
    settle_frames(cx);
    staged_patch(fixture)
}

/// The next press of the action after a refused one: it stages the two
/// selected lines, once.
async fn the_next_press_stages(
    fixture: &tempfile::TempDir,
    host: &Entity<TestReviewHost>,
    cx: &mut VisualTestContext,
    key: &str,
    at: &str,
) {
    assert_eq!(staged_patch(fixture), "", "{at}: nothing staged before");
    press(cx, key);
    let staged = staged_once_settled(fixture, host, cx).await;
    assert!(
        staged.contains("+added one\n+added two\n") && !staged.contains("twelve"),
        "{at}: the next {key} stages the two lines: {staged}"
    );
}

/// How a partial write a key is held through ends.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Ending {
    /// The write fails (a held index lock): the view, its selection and
    /// focus on the control the key went down on stay.
    Failed,
    /// The write lands: its lines leave the area with their selection,
    /// and focus goes to the text.
    Landed,
}

/// Route's write held, a Stage in Unstaged that fails, or an Unstage
/// in Staged that lands, Tab (twice for Clear, `on_clear`) to the bar's
/// refused control, then `key` down on it and held, repeating as
/// `repeats` says before and after the window looks busy and after the
/// write ends as `ending` says, then released: the key-up starts no
/// write, changes the index no more and changes no selection, as a
/// refused press stays refused for its whole press. A key held on the
/// action through a failed write and released after it started a second
/// write of the lines (FU45-A3's security re-check: the failure keeps
/// focus on the action, where GPUI clicks as the key comes up), and
/// Space so held under X11, its repeats fresh presses, went on toggling
/// the line the landed caret is on, in the text the landing gave focus
/// to. After a failure, the next press acts.
async fn hold_a_key_through_a_partial_write(
    cx: &mut TestAppContext,
    key: &str,
    repeats: Repeats,
    ending: Ending,
    on_clear: bool,
) {
    let area = match ending {
        Ending::Failed => gitturtle_core::ChangeArea::Unstaged,
        Ending::Landed => gitturtle_core::ChangeArea::Staged,
    };
    let (fixture, host, cx, route, held) = Route::press(cx, area, &landing_notes()).await;
    let staged_before = staged_patch(&fixture);
    let at = format!(
        "{key} held ({repeats:?}) on the {} through a {ending:?} write",
        if on_clear { "Clear" } else { "action" }
    );
    let control = route.view.read_with(cx, |view, _| {
        if on_clear {
            view.clear_focus_handle()
        } else {
            view.apply_focus_handle()
        }
    });
    press(cx, if on_clear { "tab tab" } else { "tab" });
    assert!(
        cx.update(|window, _| control.is_focused(window)),
        "{at}: Tab reaches the refused control"
    );
    let lock = fixture
        .path()
        .join("narrow")
        .join(".git")
        .join("index.lock");
    if ending == Ending::Failed {
        std::fs::write(&lock, "").unwrap();
    }
    cx.simulate_keystrokes(key);
    draw(cx);
    repeat_key(cx, key, repeats, 2);
    cx.executor().advance_clock(BUSY_LOOK_DELAY);
    native_frames(cx);
    repeat_key(cx, key, repeats, 2);
    drop(held);
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    settle_frames(cx);
    if ending == Ending::Failed {
        std::fs::remove_file(&lock).unwrap();
    }
    let staged = staged_patch(&fixture);
    let (failed, same) = host.read_with(cx, |host, _| {
        (
            host.operation_error.is_some(),
            host.patch_view.as_ref() == Some(&route.view),
        )
    });
    assert_eq!(
        failed,
        ending == Ending::Failed,
        "{at}: the write's outcome"
    );
    assert!(same, "{at}: the Diff view stays");
    let (focus, selected) = (
        cx.update(|window, _| control.is_focused(window)),
        route.view.read_with(cx, |view, _| view.selected_lines()),
    );
    match ending {
        Ending::Failed => {
            assert!(staged.is_empty(), "{at}: the failed write staged nothing");
            assert!(focus, "{at}: focus stays on the control the key is held on");
            assert_eq!(selected, 2, "{at}: the failure keeps the selection");
        }
        Ending::Landed => {
            assert!(
                staged_before.contains("+added one\n+added two\n")
                    && !staged.contains("added one")
                    && !staged.contains("added two")
                    && staged.contains("+twelve"),
                "{at}: the write unstaged its two lines alone: {staged}"
            );
            assert!(
                patch_row(&route.editor, cx, "-note 12") == text_place(&route.editor, cx).0,
                "{at}: the caret lands on the next changed line, where Space selects"
            );
            assert!(
                cx.update(|window, cx| route.view.read(cx).focus_handle(cx).is_focused(window)),
                "{at}: the landing gives focus to the text"
            );
            assert_eq!(selected, 0, "{at}: the lines left with their selection");
        }
    }
    // The key still held after the write ended, then released.
    repeat_key(cx, key, repeats, 3);
    release_key(cx, key);
    assert_eq!(
        host.read_with(cx, |host, _| host.operation_busy),
        None,
        "{at}: the key-up starts no write"
    );
    host.read_with(cx, |host, _| host.operations.drain());
    settle(&host, cx).await;
    settle_frames(cx);
    assert_eq!(staged_patch(&fixture), staged, "{at}: nothing more staged");
    assert_eq!(
        route.view.read_with(cx, |view, _| view.selected_lines()),
        selected,
        "{at}: the selection as the write left it"
    );
    if ending == Ending::Failed && !on_clear {
        // The refusal was the press's: the next press of the action acts.
        press(cx, key);
        host.read_with(cx, |host, _| host.operations.drain());
        settle(&host, cx).await;
        let staged = staged_patch(&fixture);
        assert!(
            staged.contains("+added one\n+added two\n") && !staged.contains("twelve"),
            "{at}: the next {key} stages the two lines: {staged}"
        );
    }
}

#[gpui::test]
async fn a_return_held_on_the_action_through_a_failed_write_starts_none(cx: &mut TestAppContext) {
    hold_a_key_through_a_partial_write(cx, "enter", Repeats::Held, Ending::Failed, false).await;
}

#[gpui::test]
async fn a_return_repeated_on_the_action_through_a_failed_write_starts_none(
    cx: &mut TestAppContext,
) {
    hold_a_key_through_a_partial_write(cx, "enter", Repeats::X11, Ending::Failed, false).await;
}

#[gpui::test]
async fn a_space_held_on_the_action_through_a_failed_write_starts_none(cx: &mut TestAppContext) {
    hold_a_key_through_a_partial_write(cx, "space", Repeats::Held, Ending::Failed, false).await;
}

#[gpui::test]
async fn a_space_repeated_on_the_action_through_a_failed_write_starts_none(
    cx: &mut TestAppContext,
) {
    hold_a_key_through_a_partial_write(cx, "space", Repeats::X11, Ending::Failed, false).await;
}

#[gpui::test]
async fn a_return_repeated_in_pairs_on_the_action_through_a_failed_write_starts_none(
    cx: &mut TestAppContext,
) {
    hold_a_key_through_a_partial_write(cx, "enter", Repeats::Paired, Ending::Failed, false).await;
}

#[gpui::test]
async fn a_space_repeated_on_clear_through_a_failed_write_keeps_the_selection(
    cx: &mut TestAppContext,
) {
    hold_a_key_through_a_partial_write(cx, "space", Repeats::X11, Ending::Failed, true).await;
}

#[gpui::test]
async fn a_return_held_on_the_action_through_a_landing_does_nothing_more(cx: &mut TestAppContext) {
    hold_a_key_through_a_partial_write(cx, "enter", Repeats::Held, Ending::Landed, false).await;
}

#[gpui::test]
async fn a_return_repeated_on_the_action_through_a_landing_does_nothing_more(
    cx: &mut TestAppContext,
) {
    hold_a_key_through_a_partial_write(cx, "enter", Repeats::X11, Ending::Landed, false).await;
}

#[gpui::test]
async fn a_space_held_on_the_action_through_a_landing_does_nothing_more(cx: &mut TestAppContext) {
    hold_a_key_through_a_partial_write(cx, "space", Repeats::Held, Ending::Landed, false).await;
}

#[gpui::test]
async fn a_space_repeated_on_the_action_through_a_landing_selects_nothing(cx: &mut TestAppContext) {
    hold_a_key_through_a_partial_write(cx, "space", Repeats::X11, Ending::Landed, false).await;
}

/// An X11 repeat whose release ends one batch of events and whose press
/// begins the next, the idle pass between them, continues the refused
/// press: ended at that idle pass, the rest of the hold was a fresh
/// press, which its key-up let write.
#[gpui::test]
async fn a_return_repeated_in_split_pairs_on_the_action_through_a_failed_write_starts_none(
    cx: &mut TestAppContext,
) {
    hold_a_key_through_a_partial_write(cx, "enter", Repeats::Split, Ending::Failed, false).await;
}

/// Return held on the refused action through a failed write, then
/// Space pressed with it after the failure, then each released, in
/// either order: neither key-up starts a write, as GPUI clicks on
/// either key's release after either's press, and the Space pressed
/// while the refused Return was down acts no more than it. Space,
/// pressed last, repeats until it comes up, and Return then repeats no
/// more, as autorepeat follows the key pressed last on every platform.
/// The next press stages the lines once.
async fn return_and_space_together_on_the_refused_action(
    cx: &mut TestAppContext,
    repeats: Repeats,
    space_first: bool,
) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", repeats).await;
    let at = format!("Return then Space ({repeats:?}), Space up first: {space_first}");
    cx.simulate_keystrokes("space");
    repeat_key(cx, "space", repeats, 2);
    let (first, second) = if space_first {
        ("space", "enter")
    } else {
        ("enter", "space")
    };
    release_key(cx, first);
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "{at}: {first} up writes nothing"
    );
    if second == "space" {
        repeat_key(cx, second, repeats, 2);
    }
    release_key(cx, second);
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "{at}: {second} up writes nothing"
    );
    the_next_press_stages(&fixture, &host, cx, "enter", &at).await;
}

#[gpui::test]
async fn return_up_before_a_space_pressed_with_it_on_the_refused_action_starts_no_write(
    cx: &mut TestAppContext,
) {
    return_and_space_together_on_the_refused_action(cx, Repeats::X11, false).await;
}

#[gpui::test]
async fn space_up_before_a_return_it_was_pressed_with_on_the_refused_action_starts_no_write(
    cx: &mut TestAppContext,
) {
    return_and_space_together_on_the_refused_action(cx, Repeats::Held, true).await;
}

/// A Space coming up on the refused action whose press the window never
/// saw, while Return is held there through a failed write, starts no
/// write: GPUI clicks on it after the Return's key-down.
#[gpui::test]
async fn a_space_up_without_its_press_on_the_refused_action_starts_no_write(
    cx: &mut TestAppContext,
) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::X11).await;
    release_key(cx, "space");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "Space up writes nothing"
    );
    repeat_key(cx, "enter", Repeats::X11, 2);
    release_key(cx, "enter");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "Return up writes nothing"
    );
    the_next_press_stages(&fixture, &host, cx, "enter", "after a lone Space up").await;
}

/// `first` held on the refused action through a failed write, the
/// other of Return and Space pressed and released there while it is
/// down, as the write runs (`during`) or after it failed, then pressed
/// and released again, then `first` released: none of them starts a
/// write, as every Return or Space pressed while a refused one is down
/// is refused, and the refused press outlasts the other's. Ended with
/// the other's press, it left the third press to begin afresh, which
/// started a second write of the lines as it came up (FU45-A5's
/// security re-check). The next press stages the lines once.
async fn a_key_pressed_again_while_a_refused_one_is_down(
    cx: &mut TestAppContext,
    first: &str,
    repeats: Repeats,
    during: bool,
) {
    let other = if first == "enter" { "space" } else { "enter" };
    let at = format!("{first} held ({repeats:?}), {other} pressed during the write: {during}");
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure_with(cx, first, repeats, during.then_some(other))
            .await;
    if !during {
        press(cx, other);
        assert_eq!(
            staged_once_settled(&fixture, &host, cx).await,
            "",
            "{at}: the second press writes nothing"
        );
    }
    press(cx, other);
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "{at}: the third press writes nothing"
    );
    release_key(cx, first);
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "{at}: {first} up writes nothing"
    );
    the_next_press_stages(&fixture, &host, cx, first, &at).await;
}

#[gpui::test]
async fn space_pressed_twice_while_a_repeated_return_is_refused_starts_no_write(
    cx: &mut TestAppContext,
) {
    a_key_pressed_again_while_a_refused_one_is_down(cx, "enter", Repeats::X11, false).await;
}

#[gpui::test]
async fn space_pressed_twice_while_a_held_return_is_refused_starts_no_write(
    cx: &mut TestAppContext,
) {
    a_key_pressed_again_while_a_refused_one_is_down(cx, "enter", Repeats::Held, false).await;
}

#[gpui::test]
async fn return_pressed_twice_while_a_held_space_is_refused_starts_no_write(
    cx: &mut TestAppContext,
) {
    a_key_pressed_again_while_a_refused_one_is_down(cx, "space", Repeats::Held, false).await;
}

#[gpui::test]
async fn return_pressed_twice_while_a_repeated_space_is_refused_starts_no_write(
    cx: &mut TestAppContext,
) {
    a_key_pressed_again_while_a_refused_one_is_down(cx, "space", Repeats::X11, false).await;
}

#[gpui::test]
async fn space_pressed_during_the_write_and_after_while_a_held_return_is_refused_starts_no_write(
    cx: &mut TestAppContext,
) {
    a_key_pressed_again_while_a_refused_one_is_down(cx, "enter", Repeats::Held, true).await;
}

#[gpui::test]
async fn return_pressed_during_the_write_and_after_while_a_repeated_space_is_refused_starts_no_write(
    cx: &mut TestAppContext,
) {
    a_key_pressed_again_while_a_refused_one_is_down(cx, "space", Repeats::X11, true).await;
}

/// A Return repeat marked held on the action at rest, its press gone
/// down where the view never saw it, then its key-up: the action stages
/// the lines, once, as nothing refuses it. A held repeat with no press
/// under way begins one, refused only while the partial controls refuse
/// a press, so a key held into the view acts as it comes up.
#[gpui::test]
async fn a_held_return_whose_press_came_elsewhere_stages_once_on_the_action(
    cx: &mut TestAppContext,
) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::X11).await;
    release_key(cx, "enter");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "the refused Return writes nothing"
    );
    repeat_key(cx, "enter", Repeats::Held, 3);
    release_key(cx, "enter");
    let staged = staged_once_settled(&fixture, &host, cx).await;
    assert!(
        staged.contains("+added one\n+added two\n") && !staged.contains("twelve"),
        "the held Return's key-up stages the two lines: {staged}"
    );
}

/// Return held on the refused action through a failed write, X11's
/// repeats arriving as key-downs alone, while the window turns inactive
/// and active again, as another client's keyboard grab makes it under
/// X11: the repeats after it, and the key-up, start no write. Forgotten
/// as the window turned inactive, the next repeat began a fresh press.
#[gpui::test]
async fn a_return_held_while_the_window_turns_inactive_stays_refused(cx: &mut TestAppContext) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::X11).await;
    cx.deactivate_window();
    draw(cx);
    assert!(
        !cx.update(|window, _| window.is_window_active()),
        "inactive"
    );
    cx.update(|window, _| window.activate_window());
    draw(cx);
    assert!(
        cx.update(|window, _| window.is_window_active()),
        "active again"
    );
    repeat_key(cx, "enter", Repeats::X11, 2);
    release_key(cx, "enter");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "the key-up writes nothing"
    );
    the_next_press_stages(&fixture, &host, cx, "enter", "after the window's return").await;
}

/// Return held on the refused action through a failed write, its
/// repeats marked held, its key-up lost outside the window, which turns
/// inactive and active again: the next Return, unmarked, is a fresh
/// press and stages the lines, rather than repeat the refused press.
#[gpui::test]
async fn a_press_after_a_held_return_came_up_outside_the_window_acts(cx: &mut TestAppContext) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::Held).await;
    cx.deactivate_window();
    draw(cx);
    cx.update(|window, _| window.activate_window());
    draw(cx);
    the_next_press_stages(&fixture, &host, cx, "enter", "after a key-up lost").await;
}

/// Return held on the refused action through a failed write, X11's
/// repeats arriving as key-downs alone, its key-up lost outside the
/// window, which turns inactive and active again: the next press, of
/// `next`, is swallowed, taken for that Return's repeat or as pressed
/// while it is down, and writes nothing; the one after stages the
/// lines, so a key-up lost costs one press at most. A Space would
/// otherwise inherit the lost Return's refusal at each press, as a
/// Space pressed while a refused Return is down does.
async fn a_return_lost_outside_the_window_costs_one_press(cx: &mut TestAppContext, next: &str) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::X11).await;
    cx.deactivate_window();
    draw(cx);
    cx.update(|window, _| window.activate_window());
    draw(cx);
    press(cx, next);
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "the first {next} after the lost key-up writes nothing"
    );
    the_next_press_stages(&fixture, &host, cx, next, "after a key-up lost").await;
}

#[gpui::test]
async fn a_return_after_a_repeated_return_came_up_outside_the_window_is_swallowed_once(
    cx: &mut TestAppContext,
) {
    a_return_lost_outside_the_window_costs_one_press(cx, "enter").await;
}

#[gpui::test]
async fn a_space_after_a_repeated_return_came_up_outside_the_window_is_swallowed_once(
    cx: &mut TestAppContext,
) {
    a_return_lost_outside_the_window_costs_one_press(cx, "space").await;
}

/// Return held on the refused action through a failed write and Space
/// pressed with it, X11's repeats arriving as key-downs alone, while the
/// window turns inactive and active again, as a keyboard grab makes it;
/// then a Space repeat, Space released and pressed once more while
/// Return is still down: that press writes nothing, nor does Return's
/// key-up, and the next press stages the lines once. The Space repeat
/// once ended Return's press, marked as the window turned inactive, and
/// that press, begun afresh, wrote a second time.
#[gpui::test]
async fn a_space_pressed_again_after_the_window_returns_while_a_refused_return_is_held_starts_no_write(
    cx: &mut TestAppContext,
) {
    let (fixture, host, cx, _route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::X11).await;
    cx.simulate_keystrokes("space");
    repeat_key(cx, "space", Repeats::X11, 2);
    cx.deactivate_window();
    draw(cx);
    cx.update(|window, _| window.activate_window());
    draw(cx);
    repeat_key(cx, "space", Repeats::X11, 1);
    release_key(cx, "space");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "Space up writes nothing"
    );
    press(cx, "space");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "Space pressed again while Return is down writes nothing"
    );
    release_key(cx, "enter");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "Return up writes nothing"
    );
    the_next_press_stages(&fixture, &host, cx, "enter", "after both keys came up").await;
}

/// Return held on the refused action through a failed write, X11's
/// repeats arriving as key-downs alone, then focus moved to the file
/// list, where its key-up comes, and back to the action: the next
/// Return there is a fresh press and stages the lines. Never ended, the
/// press took it for a repeat and refused it.
#[gpui::test]
async fn a_press_after_a_refused_return_came_up_on_another_control_acts(cx: &mut TestAppContext) {
    let (fixture, host, cx, route) =
        hold_on_the_action_through_a_failure(cx, "enter", Repeats::X11).await;
    let (list, action) = (
        host.read_with(cx, |host, _| host.other_focus.clone()),
        route
            .view
            .read_with(cx, |view, _| view.apply_focus_handle()),
    );
    cx.update(|window, cx| window.focus(&list, cx));
    draw(cx);
    release_key(cx, "enter");
    assert_eq!(
        staged_once_settled(&fixture, &host, cx).await,
        "",
        "the key-up on the list writes nothing"
    );
    cx.update(|window, cx| window.focus(&action, cx));
    draw(cx);
    assert_eq!(
        route.view.read_with(cx, |view, _| view.selected_lines()),
        2,
        "the selection and its bar stay"
    );
    the_next_press_stages(&fixture, &host, cx, "enter", "back on the action").await;
}

/// `tail` lines appended.
fn notes_with(lines: usize, inserted: &[(usize, &str)], tail: usize) -> String {
    let mut text = String::new();
    for line in 1..=lines {
        text.push_str(&format!("note {line}\n"));
        for (_, added) in inserted.iter().filter(|(after, _)| *after == line) {
            text.push_str(added);
            text.push('\n');
        }
    }
    for line in 0..tail {
        text.push_str(&format!("tail {line}\n"));
    }
    text
}

/// Clicks the shown patch's line `line` in its text, which moves the
/// caret there.
fn click_line(
    editor: &Entity<gpui_kit::component::input::EditorState>,
    cx: &mut VisualTestContext,
    line: &str,
) {
    let row = patch_row(editor, cx, line);
    let (origin, height) = editor.read_with(cx, |state, _| {
        (
            state.text_bounds().expect("the text is painted").origin,
            state.line_height().expect("the text is laid out"),
        )
    });
    cx.simulate_click(
        point(origin.x + px(40.), origin.y + height * (row as f32 + 0.5)),
        Modifiers::default(),
    );
    draw(cx);
    assert_eq!(text_place(editor, cx).0, row, "the click's line {line:?}");
}

/// Tab to the selection bar's action, then, with the operations
/// executor held, Enter, which starts the write and leaves it held.
fn press_action(
    host: &Entity<TestReviewHost>,
    view: &Entity<DiffView>,
    cx: &mut VisualTestContext,
) -> Held {
    let apply = view.read_with(cx, |view, _| view.apply_focus_handle());
    press(cx, "tab");
    assert!(
        cx.update(|window, _| apply.is_focused(window)),
        "Tab reaches the action"
    );
    let held = host.read_with(cx, |host, _| host.operations.hold());
    written::forget();
    let enter = Keystroke::parse("enter").unwrap();
    cx.simulate_keystrokes("enter");
    cx.simulate_event(KeyUpEvent { keystroke: enter });
    held
}

/// Lets the held write run and its reads land.
async fn land_write(host: &Entity<TestReviewHost>, cx: &mut VisualTestContext, held: Held) {
    drop(held);
    host.read_with(cx, |host, _| host.operations.drain());
    settle(host, cx).await;
    settle_frames(cx);
}

/// A partial write pressed in `area` of `path`, notes.txt's `lines`
/// notes edited as `edits` say (staged first for Staged), in QA's
/// 1480 × 973 window at 13 pt: the text scrolled so `top` is its first
/// row, or with `bottom` its last whole row, a click on each of
/// `select`'s lines and Space, a click on `caret`, the text scrolled so
/// `then` is its first row where given, Tab and, with the operations
/// executor held, Enter.
#[expect(clippy::too_many_arguments)]
async fn press_lines<'a>(
    cx: &'a mut TestAppContext,
    lines: usize,
    edits: &[(&str, &str)],
    area: gitturtle_core::ChangeArea,
    path: &str,
    (top, bottom): (&str, bool),
    select: &[&str],
    caret: &str,
    then: Option<&str>,
) -> (
    tempfile::TempDir,
    Entity<TestReviewHost>,
    &'a mut VisualTestContext,
    Route,
    Held,
) {
    let (fixture, host, cx) = working_diff_edited(cx, &history_script(1, lines), edits).await;
    if area == gitturtle_core::ChangeArea::Staged {
        let root = fixture.path().join("narrow");
        let data = std::fs::read(root.join(path)).unwrap();
        populate_working_tree(&root, &[(path, &data)], &[]).unwrap();
    }
    cx.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.select_working(Path::new(path), area, window, cx)
        })
    });
    draw(cx);
    cx.simulate_resize(size(px(1480.), px(973.)));
    sweep::interface_size(cx, 13);
    let (editor, view) = shown_diff(&host, cx);
    let row = patch_row(&editor, cx, top);
    editor.update(cx, |state, cx| {
        let height = state.line_height().expect("the text is laid out");
        let first = if bottom {
            let shown = (state.input_bounds().size.height / height).floor() as usize;
            (row + 1).saturating_sub(shown)
        } else {
            row
        };
        state.set_scroll_offset(point(px(0.), -height * first as f32), cx);
    });
    draw(cx);
    for line in select {
        click_line(&editor, cx, line);
        press(cx, "space");
    }
    assert_eq!(
        view.read_with(cx, |view, _| view.selected_lines()),
        select.len()
    );
    click_line(&editor, cx, caret);
    if let Some(line) = then {
        let row = patch_row(&editor, cx, line);
        editor.update(cx, |state, cx| {
            let height = state.line_height().expect("the text is laid out");
            state.set_scroll_offset(point(px(0.), -height * row as f32), cx);
        });
        draw(cx);
    }
    let (caret, scroll) = text_place(&editor, cx);
    let held = press_action(&host, &view, cx);
    (
        fixture,
        host,
        cx,
        Route {
            editor,
            view,
            caret,
            scroll,
        },
        held,
    )
}

/// A staged hunk's added lines each keep their own place through an
/// Unstage: with the caret on the fourth of five, a1 to a5, and the
/// text scrolled to the second, unstaging a line of another hunk keeps
/// both, and unstaging the fourth alone puts the caret on the fifth,
/// the first visible line still the second. Numbered on neither side
/// HEAD keeps, each landed on the run's first, a1.
#[gpui::test]
async fn an_unstage_keeps_each_staged_added_line_in_its_place(cx: &mut TestAppContext) {
    let notes = notes_with(
        40,
        &[
            (10, "a1"),
            (10, "a2"),
            (10, "a3"),
            (10, "a4"),
            (10, "a5"),
            (30, "b1"),
        ],
        60,
    );
    let (fixture, host, cx, route, held) = press_lines(
        cx,
        40,
        &[("notes.txt", &notes)],
        gitturtle_core::ChangeArea::Staged,
        "notes.txt",
        ("+a2", false),
        &["+b1"],
        "+a4",
        None,
    )
    .await;
    land_write(&host, cx, held).await;
    let staged = staged_patch(&fixture);
    assert!(
        !staged.contains("+b1") && staged.contains("+a4\n+a5\n"),
        "b1 was unstaged: {staged}"
    );
    route.assert_landed(&host, cx, "+a4", "+a2", "Selected changes unstaged");

    press(cx, "space");
    let held = press_action(&host, &route.view, cx);
    land_write(&host, cx, held).await;
    let staged = staged_patch(&fixture);
    assert!(staged.contains("+a3\n+a5\n"), "a4 was unstaged: {staged}");
    route.assert_landed(&host, cx, "+a5", "+a2", "Selected changes unstaged");
}

/// A partial write in `area` of notes.txt edited to `notes` (staged
/// first for Staged), of the run's lines `select` with the caret on
/// `caret` and, once they are clicked, the text scrolled so `top` is
/// its first row: once landed, the index's patch shows `written`, the
/// caret is on `landed.0` and `landed.1` is the first visible line.
async fn land_in_a_run(
    cx: &mut TestAppContext,
    area: gitturtle_core::ChangeArea,
    notes: &str,
    (select, caret, top): (&[&str], &str, &str),
    written: &str,
    landed: (&str, &str),
) {
    let said = if area == gitturtle_core::ChangeArea::Staged {
        "Selected changes unstaged"
    } else {
        "Selected changes staged"
    };
    let (fixture, host, cx, route, held) = press_lines(
        cx,
        40,
        &[("notes.txt", notes)],
        area,
        "notes.txt",
        (select[0], false),
        select,
        caret,
        Some(top),
    )
    .await;
    land_write(&host, cx, held).await;
    let staged = staged_patch(&fixture);
    assert!(staged.contains(written), "{written:?} in {staged}");
    route.assert_landed(&host, cx, landed.0, landed.1, said);
}

/// notes.txt with five added lines, a1 to a5, after note 10 and b1
/// after note 30, all staged: a1 to a5 are a run of rows numbered on
/// neither side an Unstage leaves alone.
fn staged_run() -> String {
    notes_with(
        40,
        &[
            (10, "a1"),
            (10, "a2"),
            (10, "a3"),
            (10, "a4"),
            (10, "a5"),
            (30, "b1"),
        ],
        60,
    )
}

/// notes.txt with notes 11 to 15 deleted from the worktree and b1 added
/// after note 30: the Unstaged diff's removed lines, numbered on
/// neither side a Stage leaves alone, make a run.
fn removed_run() -> String {
    let notes = notes_with(40, &[(30, "b1")], 60);
    notes
        .lines()
        .filter(|line| !(11..=15).any(|note| *line == format!("note {note}")))
        .map(|line| format!("{line}\n"))
        .collect()
}

/// Unstaging a2 of a staged run a1 to a5, with the caret on a4 and a3
/// the first visible line, keeps both: counted with a2, which the write
/// took, the caret went to a5 and a4 became the first line.
#[gpui::test]
async fn an_unstage_above_the_caret_in_its_run_keeps_its_place(cx: &mut TestAppContext) {
    land_in_a_run(
        cx,
        gitturtle_core::ChangeArea::Staged,
        &staged_run(),
        (&["+a2"], "+a4", "+a3"),
        "+a1\n+a3\n+a4\n+a5\n",
        ("+a4", "+a3"),
    )
    .await;
}

/// Unstaging a1 and a2 of a staged run a1 to a5, with the caret and
/// the first visible line on a2, puts both on a3, the nearest changed
/// line after it: counted with a1, the caret skipped a3 for a4.
#[gpui::test]
async fn an_unstage_through_the_caret_in_its_run_lands_on_the_next_line(cx: &mut TestAppContext) {
    land_in_a_run(
        cx,
        gitturtle_core::ChangeArea::Staged,
        &staged_run(),
        (&["+a1", "+a2"], "+a2", "+a2"),
        " note 10\n+a3\n+a4\n+a5\n",
        ("+a3", "+a3"),
    )
    .await;
}

/// Unstaging a1 to a3 of a staged run a1 to a5, with the caret and the
/// first visible line on a3, puts both on a4: counted with a1 and a2,
/// the caret's place was past the run's last row, and it went to the
/// next hunk's b1.
#[gpui::test]
async fn an_unstage_of_a_runs_start_lands_on_the_line_it_leaves(cx: &mut TestAppContext) {
    land_in_a_run(
        cx,
        gitturtle_core::ChangeArea::Staged,
        &staged_run(),
        (&["+a1", "+a2", "+a3"], "+a3", "+a3"),
        " note 10\n+a4\n+a5\n",
        ("+a4", "+a4"),
    )
    .await;
}

/// The Unstage cases' Stage: staging note 12's deletion of an unstaged
/// run of deleted notes 11 to 15, with the caret on note 14 and note 13
/// first, keeps both.
#[gpui::test]
async fn a_stage_above_the_caret_in_its_run_keeps_its_place(cx: &mut TestAppContext) {
    land_in_a_run(
        cx,
        gitturtle_core::ChangeArea::Unstaged,
        &removed_run(),
        (&["-note 12"], "-note 14", "-note 13"),
        " note 11\n-note 12\n note 13\n",
        ("-note 14", "-note 13"),
    )
    .await;
}

/// Staging the deletions of notes 11 and 12, with the caret and the
/// first visible line on note 12, puts both on note 13.
#[gpui::test]
async fn a_stage_through_the_caret_in_its_run_lands_on_the_next_line(cx: &mut TestAppContext) {
    land_in_a_run(
        cx,
        gitturtle_core::ChangeArea::Unstaged,
        &removed_run(),
        (&["-note 11", "-note 12"], "-note 12", "-note 12"),
        " note 10\n-note 11\n-note 12\n note 13\n",
        ("-note 13", "-note 13"),
    )
    .await;
}

/// Staging the deletions of notes 11 to 13, with the caret and the
/// first visible line on note 13, puts both on note 14, never on the
/// next hunk's b1.
#[gpui::test]
async fn a_stage_of_a_runs_start_lands_on_the_line_it_leaves(cx: &mut TestAppContext) {
    land_in_a_run(
        cx,
        gitturtle_core::ChangeArea::Unstaged,
        &removed_run(),
        (
            &["-note 11", "-note 12", "-note 13"],
            "-note 13",
            "-note 13",
        ),
        " note 10\n-note 11\n-note 12\n-note 13\n note 14\n",
        ("-note 14", "-note 14"),
    )
    .await;
}

/// A staged new file, whose every line is added and so numbered on
/// neither side HEAD keeps, keeps its caret and first visible line
/// through an Unstage of a line below them: they landed at the file's
/// top.
#[gpui::test]
async fn an_unstage_in_a_staged_new_file_keeps_the_caret_and_scroll(cx: &mut TestAppContext) {
    let fresh: String = (1..=80).map(|line| format!("fresh {line}\n")).collect();
    let notes = notes_with(40, &[(5, "edited")], 0);
    let (fixture, host, cx, route, held) = press_lines(
        cx,
        40,
        &[("notes.txt", &notes), ("zz-fresh.txt", &fresh)],
        gitturtle_core::ChangeArea::Staged,
        "zz-fresh.txt",
        ("+fresh 20", false),
        &["+fresh 40"],
        "+fresh 30",
        None,
    )
    .await;
    land_write(&host, cx, held).await;
    let staged = staged_patch(&fixture);
    assert!(
        staged.contains("+fresh 39\n+fresh 41\n"),
        "fresh 40 was unstaged: {staged}"
    );
    route.assert_landed(
        &host,
        cx,
        "+fresh 30",
        "+fresh 20",
        "Selected changes unstaged",
    );
}

/// The caret that a landing moves to the nearest changed line is drawn
/// in view, revealed by the least scroll: unstaging the line at the
/// caret, the text's last whole row, moves it to the next hunk's line,
/// seven rows below, which the kept first visible line left out of
/// view, where the next Space would select a line the person cannot
/// see.
#[gpui::test]
async fn a_landed_caret_out_of_view_is_revealed(cx: &mut TestAppContext) {
    let mut inserted: Vec<(usize, String)> =
        (1..=60).map(|line| (10, format!("p{line}"))).collect();
    inserted.extend([
        (100, "keep".to_owned()),
        (101, "lone".to_owned()),
        (190, "far".to_owned()),
    ]);
    let inserted: Vec<(usize, &str)> = inserted
        .iter()
        .map(|(after, line)| (*after, line.as_str()))
        .collect();
    let notes = notes_with(200, &inserted, 0);
    let (fixture, host, cx, route, held) = press_lines(
        cx,
        200,
        &[("notes.txt", &notes)],
        gitturtle_core::ChangeArea::Staged,
        "notes.txt",
        ("+lone", true),
        &["+lone"],
        "+lone",
        None,
    )
    .await;
    let height = route
        .editor
        .read_with(cx, |state, _| state.line_height().expect("laid out"));
    let room = route
        .editor
        .read_with(cx, |state, _| state.input_bounds().size.height);
    let line = route.scroll.y + height * route.caret as f32;
    assert!(
        line + height <= room && line + height * 8. > room,
        "the caret's line is among the last whole rows before the write"
    );
    land_write(&host, cx, held).await;
    assert!(
        !staged_patch(&fixture).contains("+lone"),
        "lone was unstaged"
    );
    let (row, scroll) = text_place(&route.editor, cx);
    assert_eq!(
        row,
        patch_row(&route.editor, cx, "+far"),
        "the caret's line"
    );
    let text = route.editor.read_with(cx, |state, _| state.input_bounds());
    let line = scroll.y + height * row as f32;
    assert!(
        line >= px(0.) && line + height <= text.size.height,
        "the caret's line is whole in the text: {line:?} of {:?}",
        text.size.height
    );
    assert!(
        line + height * 2. > text.size.height,
        "revealed by the least scroll, its last whole row"
    );
    let mark = cx
        .debug_bounds("partial-line-caret")
        .expect("the caret's mark is drawn");
    assert!(
        mark.top() >= text.top() && mark.bottom() <= text.bottom(),
        "the caret's mark is in view: {mark:?} in {text:?}"
    );
}

#[test]
fn change_navigation_wraps_and_accumulates_before_layout() {
    assert_eq!(next_change(&[], None, 0, true), None);
    let rows = [4, 20, 80];
    assert_eq!(next_change(&rows, None, 10, true), Some(1));
    assert_eq!(next_change(&rows, None, 10, false), Some(0));
    assert_eq!(next_change(&rows, Some(1), 10, true), Some(2));
    assert_eq!(next_change(&rows, Some(2), 10, true), Some(0));
    assert_eq!(next_change(&rows, Some(0), 10, false), Some(2));
}
