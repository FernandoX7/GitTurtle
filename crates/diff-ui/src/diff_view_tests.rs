//! Keyboard partial-staging and diff-view GPUI tests.

use crate::diff_view::*;
use core::prelude::v1::test;
use gitturtle_core::{
    ChangeArea, GitRepository, TextPreview, WriteCommand,
    test_fixture::{import_fast_import_repo, populate_working_tree},
};
use gitturtle_diff_model::{
    partial_view::{self, PartialRow},
    patch::PatchPresentation,
};
use gitturtle_ui::{
    a11y::written,
    appearance::palette,
    focus_ring::painted_outlines,
    operations::SerialExecutor,
    test_support::{draw, sweep},
};
use gpui_kit::{
    self as gpui,
    component::{Root, input::EditorState, input::Position},
    *,
};
use std::{cell::RefCell, collections::BTreeSet, path::PathBuf, rc::Rc, sync::Arc};

/// The windows and interface text sizes each test walks.
const SIZES: [(f32, f32, u8); 2] = [(1480., 973., 13), (461., 490., 18)];

/// No line selected.
const NONE: [usize; 0] = [];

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

struct TestDiffHost {
    repo: GitRepository,
    operations: SerialExecutor,
    operation_error: Option<String>,
    patch_editor: Option<Entity<EditorState>>,
    patch_view: Option<Entity<DiffView>>,
    rows: Option<Arc<[PartialRow]>>,
    other_focus: FocusHandle,
    _subscription: Option<Subscription>,
}

impl TestDiffHost {
    fn new(root: PathBuf, cx: &mut Context<Self>) -> Self {
        let repo = GitRepository::open(&root).expect("fixture repository opens");
        Self {
            repo,
            operations: SerialExecutor::new_write("diff-ui-test"),
            operation_error: None,
            patch_editor: None,
            patch_view: None,
            rows: None,
            other_focus: cx.focus_handle(),
            _subscription: None,
        }
    }

    fn select_working(
        &mut self,
        index: usize,
        area: ChangeArea,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let status = self.repo.status().expect("status succeeds");
        let entry = status
            .entries
            .into_iter()
            .filter(|entry| match area {
                ChangeArea::Staged => entry.staged.is_some(),
                ChangeArea::Unstaged => entry.unstaged.is_some(),
            })
            .nth(index)
            .expect("status entry at index");
        let preview = self
            .repo
            .worktree_preview(&entry, area)
            .expect("worktree preview succeeds");
        let TextPreview::Patch(patch) = preview.preview else {
            panic!("expected text patch preview");
        };
        let partial_diff = preview.partial.expect("expected partial diff");
        let presentation = PatchPresentation::prepare(&patch);
        let partial = Arc::new(
            partial_view::prepare(&patch, &presentation, Arc::new(partial_diff))
                .expect("partial actions"),
        );
        let (editor, _) =
            crate::text::editor_with_decorations(&patch, "diff", Some(&presentation), window, cx);
        let view = new_partial(
            editor.clone(),
            &presentation,
            Arc::clone(&partial),
            window,
            cx,
        );
        let subscription = cx.subscribe_in(
            &view,
            window,
            move |this, view, event: &DiffViewEvent, window, cx| {
                let (command, diff_path, area) = match event {
                    DiffViewEvent::ApplyPartial { diff, selection } => (
                        WriteCommand::ApplyPartial {
                            diff: Arc::clone(diff),
                            selection: selection.clone(),
                        },
                        diff.path.clone(),
                        diff.area,
                    ),
                    DiffViewEvent::DiscardPartial { diff, selection } => (
                        WriteCommand::DiscardPartial {
                            diff: Arc::clone(diff),
                            selection: selection.clone(),
                        },
                        diff.path.clone(),
                        diff.area,
                    ),
                };
                let repo = this.repo.clone();
                let rx = this.operations.submit(move || repo.execute(&command));
                let view = view.clone();
                let window_handle = window.window_handle();
                cx.spawn(async move |this, cx| {
                    let result = rx.await;
                    let _ = window_handle.update(cx, |_, window, cx| {
                        let _ = this.update(cx, |this, cx| {
                            match result {
                                Ok(Ok(_)) => {
                                    this.operation_error = None;
                                    if let Ok(status) = this.repo.status()
                                        && let Some(entry) = status
                                            .entries
                                            .iter()
                                            .filter(|entry| match area {
                                                ChangeArea::Staged => entry.staged.is_some(),
                                                ChangeArea::Unstaged => entry.unstaged.is_some(),
                                            })
                                            .find(|item| item.path == diff_path)
                                        && let Ok(preview) = this.repo.worktree_preview(entry, area)
                                        && let TextPreview::Patch(patch) = preview.preview
                                    {
                                        let presentation = PatchPresentation::prepare(&patch);
                                        let partial = preview.partial.and_then(|diff| {
                                            partial_view::prepare(
                                                &patch,
                                                &presentation,
                                                Arc::new(diff),
                                            )
                                            .ok()
                                            .map(Arc::new)
                                        });
                                        this.rows = partial
                                            .as_ref()
                                            .map(|partial| Arc::clone(&partial.rows));
                                        view.update(cx, |view, cx| {
                                            view.land(
                                                &patch,
                                                None,
                                                &presentation,
                                                partial,
                                                window,
                                                cx,
                                            );
                                        });
                                    }
                                }
                                Ok(Err(err)) => {
                                    this.operation_error = Some(err.to_string());
                                    view.update(cx, |view, cx| view.restore_after_cancel(cx));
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
        self.rows = Some(Arc::clone(&partial.rows));
        self.patch_editor = Some(editor);
        self.patch_view = Some(view);
        self._subscription = Some(subscription);
        cx.notify();
    }
}

impl Render for TestDiffHost {
    fn render(&mut self, window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let viewport = window.viewport_size();
        let width = f32::from(viewport.width);
        let wide = width >= 900.;
        let other = div().track_focus(&self.other_focus);
        if wide {
            let content = div()
                .flex_1()
                .min_w(px(0.))
                .min_h(px(0.))
                .children(self.patch_view.clone());
            div()
                .size_full()
                .flex()
                .flex_row()
                .child(other.w(px(320.)).h_full())
                .child(content.h_full())
        } else {
            let diff_width = if width >= 680. {
                px(420.)
            } else if width >= 650. {
                px(330.)
            } else {
                px(245.)
            };
            let content = div()
                .w(diff_width)
                .flex_1()
                .min_h(px(0.))
                .children(self.patch_view.clone());
            div()
                .size_full()
                .flex()
                .flex_col()
                .child(other.w_full().h(px(230.)))
                .child(content)
        }
    }
}

fn draw_frame(cx: &mut VisualTestContext) {
    written::forget();
    draw(cx);
}

async fn settle(host: &Entity<TestDiffHost>, cx: &mut VisualTestContext) {
    host.read_with(cx, |host, _| host.operations.drain());
    cx.executor().run_until_parked();
    draw_frame(cx);
}

fn view_node(
    cx: &mut VisualTestContext,
    build: impl Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static,
) -> gpui::accesskit::Node {
    struct Probe<F> {
        build: F,
        node: Option<gpui::accesskit::Node>,
    }
    impl<F: Fn(&mut Window, &mut App) -> gpui::accesskit::Node + 'static> Render for Probe<F> {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            self.node = Some((self.build)(window, cx));
            div()
        }
    }
    let probe = cx.update(|_, cx| cx.new(|_| Probe { build, node: None }));
    let viewport = cx.update(|window, _| window.viewport_size());
    let view = probe.clone();
    cx.draw(point(px(0.), px(0.)), viewport, move |_, _| {
        view.into_any_element()
    });
    probe
        .update(cx, |probe, _| probe.node.take())
        .expect("the node is built")
}

/// Working Changes showing notes.txt's unstaged diff, its notes 4 and
/// 5 replaced by "four" and "five": two removed and two added lines
/// between context lines, in Midnight with reduced motion.
async fn working(
    cx: &mut gpui::TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<TestDiffHost>,
    &mut VisualTestContext,
) {
    cx.executor().allow_parking();
    cx.update(gpui_kit::init);
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path().join("narrow");
    import_fast_import_repo(&root, history_script(1, 12).as_bytes()).unwrap();
    populate_working_tree(&root, &[], &[]).unwrap();
    let edited: String = (1..=12)
        .map(|line| match line {
            4 => "four\n".to_owned(),
            5 => "five\n".to_owned(),
            _ => format!("note {line}\n"),
        })
        .collect();
    std::fs::write(root.join("notes.txt"), edited).unwrap();

    let captured: Rc<RefCell<Option<Entity<TestDiffHost>>>> = Default::default();
    let observed = Rc::clone(&captured);
    let (_, cx) = cx.add_window_view(move |window, cx| {
        let host = cx.new(|cx| TestDiffHost::new(root, cx));
        *captured.borrow_mut() = Some(host.clone());
        Root::new(host, window, cx)
    });
    let host = observed.borrow_mut().take().unwrap();
    sweep::prepare_window(cx);
    cx.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.select_working(0, ChangeArea::Unstaged, window, cx);
        });
    });
    draw_frame(cx);
    (fixture, host, cx)
}

/// The shown diff at one of [`SIZES`].
struct Shown {
    editor: Entity<EditorState>,
    view: Entity<DiffView>,
    rows: Arc<[PartialRow]>,
    at: String,
}

impl Shown {
    /// The diff drawn in a `width` × `height` window at `interface`
    /// pt, with no line selected or announced, its text focused.
    fn at(
        host: &Entity<TestDiffHost>,
        cx: &mut VisualTestContext,
        (width, height, interface): (f32, f32, u8),
    ) -> Self {
        cx.simulate_resize(size(px(width), px(height)));
        sweep::interface_size(cx, interface);
        let (editor, view, rows) = host.read_with(cx, |host, _| {
            (
                host.patch_editor.clone().expect("the patch's editor"),
                host.patch_view.clone().expect("the Diff view"),
                host.rows
                    .clone()
                    .expect("the diff offers its partial actions"),
            )
        });
        view.update(cx, |view, cx| {
            view.selection = LineSelection::default();
            view.announcement = None;
            cx.notify();
        });
        let shown = Self {
            editor,
            view,
            rows,
            at: format!("{width} × {height} at {interface} pt"),
        };
        shown.caret_to(cx, shown.first());
        shown
    }

    /// The first changed line's row, removed note 4.
    fn first(&self) -> usize {
        self.rows
            .iter()
            .position(|row| matches!(row, PartialRow::Change { .. }))
            .expect("a changed line")
    }

    /// The context line before it, note 3.
    fn context(&self) -> usize {
        let row = self.first() - 1;
        assert_eq!(self.rows[row], PartialRow::None, "{}", self.at);
        row
    }

    /// The selection ID of `row`'s changed line.
    fn id(&self, row: usize) -> usize {
        let PartialRow::Change { id, .. } = self.rows[row] else {
            panic!("row {row} is no changed line");
        };
        id
    }

    /// Moves the caret to the start of `row`, focusing the text.
    fn caret_to(&self, cx: &mut VisualTestContext, row: usize) {
        cx.update(|window, cx| {
            self.editor.update(cx, |state, cx| {
                state.set_cursor_position(Position::new(row as u32, 0), window, cx)
            })
        });
        draw_frame(cx);
    }

    /// Presses and releases each of `keys` in turn, as a keyboard
    /// does, a key's text reaching the focused field where nothing
    /// took the key: GPUI clicks a focused Button as Space or Enter
    /// is released.
    fn press(&self, cx: &mut VisualTestContext, keys: &'static str) {
        for key in keys.split(' ') {
            cx.simulate_keystrokes(key);
            let keystroke = gpui::Keystroke::parse(key).unwrap();
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
        draw_frame(cx);
    }

    fn selected(&self, cx: &mut VisualTestContext) -> Vec<usize> {
        self.view
            .read_with(cx, |view, _| view.selection.ids.iter().copied().collect())
    }

    fn caret(&self, cx: &mut VisualTestContext) -> usize {
        self.view.read_with(cx, |view, cx| view.caret_row(cx))
    }

    fn text_focused(&self, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| self.view.read(cx).focus_handle(cx).is_focused(window))
    }

    /// Scrolls the text so `row` is its last whole row, and
    /// `sideways` to the right, as far as the text scrolls: where
    /// the whole diff fits, it stays put.
    fn to_foot(&self, cx: &mut VisualTestContext, row: usize, sideways: Pixels) {
        self.editor.update(cx, |state, cx| {
            let height = state.line_height().expect("the text is laid out");
            let text = state.input_bounds().size.height;
            let y = (text - height * (row + 1) as f32).min(px(0.));
            state.set_scroll_offset(point(-sideways, y), cx);
        });
        draw_frame(cx);
    }

    /// The text's line height and the region it shows, which ends
    /// where the selection bar, if any, begins.
    fn text(&self, cx: &mut VisualTestContext) -> (Pixels, Bounds<Pixels>) {
        let (height, text) = self.editor.read_with(cx, |state, _| {
            let height = state.line_height().expect("the text is laid out");
            (height, state.input_bounds())
        });
        if let Some(bar) = cx.debug_bounds("partial-selection-bar") {
            assert!(
                text.bottom() <= bar.top() + px(0.01),
                "{}: the text {text:?} ends above the bar {bar:?}",
                self.at
            );
        }
        (height, text)
    }

    /// The top of the caret's line where the latest frame painted
    /// the text.
    fn caret_line(&self, cx: &mut VisualTestContext) -> Pixels {
        let row = self.caret(cx);
        let (height, _) = self.text(cx);
        let top = self.editor.read_with(cx, |state, _| {
            state.text_bounds().expect("the text is painted").origin.y
        });
        top + height * row as f32
    }

    /// Does `act` and asserts that every frame painted after it
    /// draws the caret's line whole in the text it shows, `when`.
    /// Returns the top of that line in the first frame whose text
    /// ends where it now does, above the selection bar where it
    /// shows: a frame the text asked for before `act` can come
    /// first.
    fn caret_line_after(
        &self,
        cx: &mut VisualTestContext,
        when: &str,
        act: impl FnOnce(&mut VisualTestContext),
    ) -> Pixels {
        painted_rows::watch();
        act(cx);
        let frames = painted_rows::take_frames();
        painted_rows::stop();
        let (height, now) = self.text(cx);
        let row = self.caret(cx);
        let mut first = None;
        for frame in frames
            .iter()
            .filter(|frame| frame.editor == self.editor.entity_id())
        {
            let top = frame.top.expect("the text is painted");
            let line = top + height * row as f32;
            let text = frame.text;
            assert!(
                line >= text.top() - px(0.01) && line + height <= text.bottom() + px(0.01),
                "{}: {when}: a frame draws the caret's line {line:?} to {:?} \
                 outside its text {text:?}",
                self.at,
                line + height
            );
            if first.is_none() && text == now {
                first = Some(line);
            }
        }
        first.unwrap_or_else(|| panic!("{}: {when}: a frame draws the text {now:?}", self.at))
    }

    /// Asserts that the caret's line, its top at `line`, lies whole
    /// in the text, above the selection bar where it shows.
    fn assert_whole(&self, cx: &mut VisualTestContext, line: Pixels, when: &str) {
        let (height, text) = self.text(cx);
        assert!(
            line >= text.top() - px(0.01) && line + height <= text.bottom() + px(0.01),
            "{}: {when}: the caret's line {line:?} to {:?} lies whole in the text {text:?}",
            self.at,
            line + height
        );
    }
}

/// The view's live regions the last frame drew, by element ID with
/// what each says: a polite status whose name is its value.
fn said() -> Vec<(String, String)> {
    written::announced_from("partial-line-announcement")
        .into_iter()
        .map(|(id, announced)| {
            assert_eq!(announced.live, gpui::accesskit::Live::Polite, "{id}");
            let node = written::get(&id).expect("the region's node").node;
            assert_eq!(node.role(), gpui::accesskit::Role::Status, "{id}");
            assert_eq!(
                node.label(),
                node.value(),
                "{id}: AT-SPI reads the name, macOS the value"
            );
            let text = node.label().expect("a name").to_owned();
            (id, text)
        })
        .collect()
}

/// Space held in the text under X11, whose client sends each repeat
/// as a key-down alone, toggles the caret's line once, as a held
/// Space marked held does, and so does a repeat whose release and
/// press arrive together: each repeat toggled it again, selecting
/// and clearing it, and the live region said each.
#[gpui::test]
async fn a_space_repeated_under_x11_in_the_text_toggles_once(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    let shown = Shown::at(&host, cx, SIZES[0]);
    let first = shown.first();
    shown.caret_to(cx, first);
    let space = gpui::Keystroke::parse("space").unwrap();
    let down = gpui::KeyDownEvent {
        keystroke: space.clone(),
        is_held: false,
        prefer_character_input: false,
    };
    for repeat in ["alone", "paired"] {
        let toggles = shown.view.read_with(cx, |view, _| view.announcements);
        cx.simulate_event(down.clone());
        for _ in 0..3 {
            if repeat == "paired" {
                cx.update(|window, cx| {
                    let up = gpui::KeyUpEvent {
                        keystroke: space.clone(),
                    };
                    window.dispatch_event(gpui::PlatformInput::KeyUp(up), cx);
                });
            }
            cx.simulate_event(down.clone());
        }
        cx.simulate_event(gpui::KeyUpEvent {
            keystroke: space.clone(),
        });
        draw_frame(cx);
        assert_eq!(
            shown.selected(cx),
            [shown.id(first)],
            "{repeat}: the line selected once"
        );
        assert_eq!(
            shown.view.read_with(cx, |view, _| view.announcements),
            toggles + 1,
            "{repeat}: one toggle said"
        );
        shown.press(cx, "space");
        assert_eq!(
            shown.selected(cx),
            NONE,
            "{repeat}: the next press clears it"
        );
    }
}

/// Shift+Down twice from a changed line extends the text selection
/// over three changed lines, and Space selects all three, then
/// clears all three; where some of the lines a selection covers are
/// selected and some not, Space selects them all.
#[gpui::test]
async fn shift_down_twice_then_space_selects_three_lines(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let first = shown.first();
        let three: Vec<_> = (first..first + 3).map(|row| shown.id(row)).collect();
        shown.press(cx, "shift-down shift-down shift-right");
        assert_eq!(shown.caret(cx), first + 2, "{at}");
        shown.press(cx, "space");
        assert_eq!(shown.selected(cx), three, "{at}");
        let [(_, text)] = &said()[..] else {
            panic!("{at}: one announcement: {:?}", said());
        };
        assert_eq!(text, "3 lines selected to stage", "{at}");
        shown.press(cx, "space");
        assert_eq!(shown.selected(cx), NONE, "{at}: all three cleared");
        let [(_, text)] = &said()[..] else {
            panic!("{at}: one announcement: {:?}", said());
        };
        assert_eq!(text, "3 lines no longer selected to stage", "{at}");
        // The middle line alone, then all three: any unselected
        // selects them all.
        shown.caret_to(cx, first + 1);
        shown.press(cx, "space");
        assert_eq!(shown.selected(cx), [three[1]], "{at}");
        shown.caret_to(cx, first);
        shown.press(cx, "shift-down shift-down shift-right space");
        assert_eq!(shown.selected(cx), three, "{at}");
    }
}

/// The selection bar never covers the caret's line: with the caret
/// on the text's last whole row, the frame that draws the bar Space
/// brings scrolls the text by the least that keeps that line whole
/// above it, as the text reveals a moved caret, and the frame that
/// takes the bar away leaves the line where it is, whole. A click on
/// the checkbox of the text's last whole row, the text scrolled
/// sideways, brings the bar with the line whole above it and its
/// start shown, where the caret goes. In the half tile the bar once
/// covered the text's last rows, the caret's among them, until the
/// caret moved.
#[gpui::test]
async fn the_selection_bar_never_covers_the_caret_line(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        // The last changed line, added "five".
        let row = shown.first() + 3;
        shown.caret_to(cx, row);
        shown.to_foot(cx, row, px(0.));
        let before = shown.caret_line(cx);
        shown.assert_whole(cx, before, "before Space");
        let (height, text) = shown.text(cx);
        let line = shown.caret_line_after(cx, "the bar comes", |cx| shown.press(cx, "space"));
        assert_eq!(shown.selected(cx), [shown.id(row)], "{at}");
        shown.assert_whole(cx, line, "in the frame that draws the bar");
        let (_, shorter) = shown.text(cx);
        assert!(
            shorter.bottom() < text.bottom(),
            "{at}: the bar takes the text's foot"
        );
        // The least scroll: the line moves up only as far as the
        // bar would cover it.
        let least = (before + height - shorter.bottom()).max(px(0.));
        assert!(
            (f32::from(before - least - line)).abs() < 0.01,
            "{at}: the caret's line moved from {before:?} to {line:?}, not by the least, {least:?}"
        );
        let after = shown.caret_line_after(cx, "the bar goes", |cx| shown.press(cx, "space"));
        assert_eq!(shown.selected(cx), NONE, "{at}");
        assert_eq!(cx.debug_bounds("partial-selection-bar"), None, "{at}");
        shown.assert_whole(cx, after, "in the frame that takes the bar away");
        assert!(
            (f32::from(after - line)).abs() < 0.01,
            "{at}: the caret's line stays where it was, at {line:?}, not {after:?}"
        );
        // A click on the foot row's checkbox, the caret elsewhere.
        shown.caret_to(cx, shown.context());
        shown.to_foot(cx, row, px(40.));
        let sideways = shown
            .editor
            .read_with(cx, |state, _| state.scroll_offset().x);
        let cell = cx
            .debug_bounds(format!("partial-line-{row}").leak())
            .expect("the row's checkbox");
        cx.simulate_mouse_down(cell.center(), gpui::MouseButton::Left, Modifiers::default());
        let line = shown.caret_line_after(cx, "a click's bar comes", |cx| {
            cx.simulate_mouse_up(cell.center(), gpui::MouseButton::Left, Modifiers::default());
            draw_frame(cx);
        });
        assert_eq!(shown.selected(cx), [shown.id(row)], "{at}");
        assert_eq!(shown.caret(cx), row, "{at}: the caret moved to the click");
        shown.assert_whole(cx, line, "in the frame a click's bar comes");
        assert_eq!(
            shown
                .editor
                .read_with(cx, |state, _| state.scroll_offset().x),
            sideways,
            "{at}: the click keeps the text's sideways scroll"
        );
    }
}

/// With lines selected, Tab from the text moves to the action, Stage 1
/// line, its ring whole, then to Clear; Clear's press from the
/// keyboard clears the selection and gives focus back to the text.
/// The per-line checkboxes and the hunk's Stage hunk are no Tab
/// stops.
#[gpui::test]
async fn the_selected_lines_action_is_the_next_tab_stop_with_its_ring_whole(
    cx: &mut gpui::TestAppContext,
) {
    let (_fixture, host, cx) = working(cx).await;
    let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        shown.press(cx, "space");
        let (apply, clear) = shown.view.read_with(cx, |view, _| {
            (view.apply_focus.clone(), view.clear_focus.clone())
        });
        for (focus, selector) in [
            (&apply, "apply-partial-selection"),
            (&clear, "clear-partial-selection"),
        ] {
            shown.press(cx, "tab");
            assert!(
                cx.update(|window, _| focus.is_focused(window)),
                "{at}: Tab reaches {selector}, focus on {:?}",
                cx.update(|window, cx| window.focused(cx))
            );
            let button = cx.debug_bounds(selector).expect("the button is drawn");
            let rings: Vec<_> = painted_outlines(cx, accent)
                .into_iter()
                .filter(|ring| {
                    ring.bounds.left() < button.left()
                        && ring.bounds.top() < button.top()
                        && ring.bounds.right() > button.right()
                        && ring.bounds.bottom() > button.bottom()
                })
                .collect();
            let [ring] = &rings[..] else {
                panic!("{at}: one ring around {selector} {button:?}: {rings:?}");
            };
            assert!(ring.whole, "{at}: {selector}'s ring is cut: {ring:?}");
        }
        shown.press(cx, "space");
        assert_eq!(
            shown.selected(cx),
            NONE,
            "{at}: Clear cleared the selection"
        );
        assert!(shown.text_focused(cx), "{at}: focus is back in the text");
    }
}

/// A pressed Stage hunk draws its focus ring whole inside the gutter
/// that clips the partial controls, after a pointer press and after
/// a key, at 13 and 18 pt and at scale 1 and 2, in QA's full window:
/// the press focuses it, and a Button rings on any focus, a
/// pointer's included (DESIGN.md), while its write failing, the
/// index locked, keeps focus there. Inset 2 px, its sides lost a
/// pixel of the ring to that clip.
#[gpui::test]
async fn a_pressed_stage_hunk_draws_its_ring_whole(cx: &mut gpui::TestAppContext) {
    let (fixture, host, cx) = working(cx).await;
    let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
    let lock = fixture
        .path()
        .join("narrow")
        .join(".git")
        .join("index.lock");
    std::fs::write(&lock, "").unwrap();
    for interface in [13, 18] {
        for scale in [1., 2.] {
            let shown = Shown::at(&host, cx, (1480., 973., interface));
            // A resize takes the test display's scale, 2.
            cx.update(|window, _| window.set_scale_factor(scale));
            let drawn = cx.update(|window, _| window.scale_factor());
            assert_eq!(
                drawn, scale,
                "asked for scale {scale}, the window is at {drawn}"
            );
            let at = format!("{} at scale {scale}", shown.at);
            let row = shown
                .rows
                .iter()
                .position(|row| matches!(row, PartialRow::Hunk(_)))
                .expect("the hunk");
            let selector: &'static str = format!("partial-hunk-{row}").leak();
            let hunk = shown.view.read_with(cx, |view, _| view.hunk_focus.clone());
            for after in ["a pointer press", "a key"] {
                // Each press's own failure is read, not the last.
                host.update(cx, |host, cx| {
                    host.operation_error = None;
                    cx.notify();
                });
                draw_frame(cx);
                if after == "a key" {
                    shown.press(cx, "enter");
                } else {
                    let stage = cx.debug_bounds(selector).expect("Stage hunk is drawn");
                    cx.simulate_click(stage.center(), Modifiers::default());
                }
                settle(&host, cx).await;
                assert!(
                    host.read_with(cx, |host, _| host.operation_error.is_some()),
                    "{at}: {after} wrote, and the write failed"
                );
                assert!(
                    cx.update(|window, _| hunk.is_focused(window)),
                    "{at}: focus stays on Stage hunk after {after}, not {:?}",
                    cx.update(|window, cx| window.focused(cx))
                );
                let button = cx.debug_bounds(selector).expect("Stage hunk is drawn");
                let rings: Vec<_> = painted_outlines(cx, accent)
                    .into_iter()
                    .filter(|ring| {
                        ring.bounds.left() < button.left()
                            && ring.bounds.top() < button.top()
                            && ring.bounds.right() > button.right()
                            && ring.bounds.bottom() > button.bottom()
                    })
                    .collect();
                let [ring] = &rings[..] else {
                    panic!("{at}: one ring around Stage hunk {button:?} after {after}: {rings:?}");
                };
                assert!(
                    ring.whole,
                    "{at}: after {after}, Stage hunk's ring is cut: {ring:?}"
                );
            }
        }
    }
    std::fs::remove_file(&lock).unwrap();
}

/// The checkbox on the caret's line draws a 2 px accent mark at its
/// leading side while the text holds focus, which follows the caret
/// from line to line and leaves a context line, and a blurred text,
/// unmarked. A click on a checkbox selects its line and moves the
/// caret, and with it the mark, there. The selection bar that Space
/// or the click brings leaves the line, and its mark, whole above it.
#[gpui::test]
async fn the_caret_lines_checkbox_mark_follows_the_caret(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    let accent =
        cx.read(|cx| gpui_kit::Background::from(gpui::Hsla::from(rgb(palette(cx).accent))));
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let first = shown.first();
        let marked = |cx: &mut VisualTestContext, row: usize| {
            let mark = cx
                .debug_bounds("partial-line-caret")
                .unwrap_or_else(|| panic!("{at}: row {row}'s checkbox is marked"));
            let cell = cx
                .debug_bounds(format!("partial-line-{row}").leak())
                .expect("the row's checkbox");
            assert!(
                mark.top() >= cell.top() && mark.bottom() <= cell.bottom(),
                "{at}: the mark {mark:?} lies on row {row}'s checkbox {cell:?}"
            );
            assert_eq!(mark.size.width, px(2.), "{at}");
            assert!(
                mark.left() >= cell.left(),
                "{at}: inside the gutter's column"
            );
            let painted = cx.update(|window, _| {
                let scale = window.scale_factor();
                window.painted_quads().into_iter().any(|quad| {
                    quad.background == accent
                        && (quad.bounds.origin.x.as_f32() / scale - f32::from(mark.left())).abs()
                            < 0.5
                        && (quad.bounds.origin.y.as_f32() / scale - f32::from(mark.top())).abs()
                            < 0.5
                })
            });
            assert!(painted, "{at}: the mark is painted in the ring's accent");
            let (_, text) = shown.text(cx);
            assert!(
                mark.top() >= text.top() && mark.bottom() <= text.bottom(),
                "{at}: the mark {mark:?} shows whole in the text {text:?}"
            );
        };
        marked(cx, first);
        // Space where the caret starts, the half tile's last whole
        // row, brings the bar.
        shown.press(cx, "space");
        assert_eq!(shown.selected(cx), [shown.id(first)], "{at}");
        marked(cx, first);
        shown.press(cx, "space");
        assert_eq!(shown.selected(cx), NONE, "{at}");
        shown.press(cx, "down");
        marked(cx, first + 1);
        shown.caret_to(cx, shown.context());
        assert_eq!(
            cx.debug_bounds("partial-line-caret"),
            None,
            "{at}: no mark on a context line"
        );
        // A click on a checkbox moves the caret, and the mark, there:
        // the second changed line, at the half tile's foot.
        let cell = cx
            .debug_bounds(format!("partial-line-{}", first + 1).leak())
            .expect("the row's checkbox");
        cx.simulate_click(cell.center(), Modifiers::default());
        draw_frame(cx);
        assert_eq!(shown.selected(cx), [shown.id(first + 1)], "{at}");
        assert_eq!(
            shown.caret(cx),
            first + 1,
            "{at}: the caret moved to the click"
        );
        assert!(shown.text_focused(cx), "{at}");
        marked(cx, first + 1);
        cx.update(|window, cx| window.blur(cx));
        draw_frame(cx);
        assert_eq!(
            cx.debug_bounds("partial-line-caret"),
            None,
            "{at}: no mark unfocused"
        );
    }
}

/// The selection bar's action is named by the words it shows, "Stage
/// 3 lines", so speech input that says them finds it, and described
/// by the selection it acts on; Clear's icon is named "Clear line
/// selection", and Clear's label is its name. The action was named
/// "Stage 3 selected lines", which its words are not part of.
#[gpui::test]
async fn the_action_is_named_by_its_words_and_clear_by_its_purpose(cx: &mut gpui::TestAppContext) {
    use gpui::Element as _;
    let (_fixture, _host, cx) = working(cx).await;
    for (action, count, label, description) in [
        ("Stage", 3, "Stage 3 lines", "Stages the 3 selected lines"),
        ("Stage", 1, "Stage 1 line", "Stages the selected line"),
        (
            "Unstage",
            12,
            "Unstage 12 lines",
            "Unstages the 12 selected lines",
        ),
    ] {
        let node = view_node(cx, move |window, cx| {
            let button = described_action(partial_action(label), action, count, window, cx);
            let element = gpui::RenderOnce::render(button, window, cx).into_element();
            let mut node = gpui::accesskit::Node::new(element.a11y_role().expect("a role"));
            element.write_a11y_info(&mut node);
            node
        });
        assert_eq!(
            (node.label(), node.description()),
            (Some(label), Some(description)),
            "{label}"
        );
    }
    for (icon, name) in [(true, CLEAR_NAME), (false, "Clear")] {
        let node = view_node(cx, move |window, cx| {
            let button = clear_control(icon).base(window, cx);
            let element = gpui::RenderOnce::render(button, window, cx).into_element();
            let mut node = gpui::accesskit::Node::new(element.a11y_role().expect("a role"));
            element.write_a11y_info(&mut node);
            node
        });
        assert_eq!(node.label(), Some(name), "icon {icon}");
    }
}

/// Shift+Up twice from a changed line's start selects the text from
/// two lines up to that line's start, which the text draws over the
/// two lines above it alone: Space selects those two, never the line
/// the selection ends at the start of. Space once toggled that line
/// too, a line the drawn selection left out.
#[gpui::test]
async fn space_toggles_only_the_lines_the_text_selection_draws(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let first = shown.first();
        shown.caret_to(cx, first + 2);
        shown.press(cx, "shift-up shift-up");
        assert_eq!(shown.caret(cx), first, "{at}");
        shown.press(cx, "space");
        assert_eq!(
            shown.selected(cx),
            [shown.id(first), shown.id(first + 1)],
            "{at}: the two lines the selection draws"
        );
        let [(_, text)] = &said()[..] else {
            panic!("{at}: one announcement: {:?}", said());
        };
        assert_eq!(text, "2 lines selected to stage", "{at}");
    }
}

/// A selection ending at the start of a line draws nothing on that
/// line, with the caret on it as with the caret at the other end:
/// Space leaves it out. Shift+Down reaches one column into the next
/// line, which it draws selected, and Shift+Left takes that column
/// back, ending the selection at that line's start with the caret
/// there: Space selected that line too, one never drawn selected,
/// and the next press staged it.
#[gpui::test]
async fn space_leaves_out_a_line_the_selection_ends_at_the_start_of(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let first = shown.first();
        shown.press(cx, "shift-down");
        assert_eq!(
            shown.caret(cx),
            first + 1,
            "{at}: the caret is on the next line"
        );
        shown.press(cx, "space");
        assert_eq!(
            shown.selected(cx),
            [shown.id(first)],
            "{at}: the one line the selection draws"
        );
        let [(_, text)] = &said()[..] else {
            panic!("{at}: one announcement: {:?}", said());
        };
        assert_eq!(text, "Removed line 4 selected to stage", "{at}");
        // From the line's second column the selection ends there too.
        let shown = Shown::at(&host, cx, size);
        shown.press(cx, "right shift-down shift-left space");
        assert_eq!(
            shown.selected(cx),
            [shown.id(first)],
            "{at}: from its second column"
        );
    }
}

/// In the frame that draws the selection bar Space brings with the
/// caret on the text's last whole row, each drawn checkbox, and the
/// caret's mark, lies on its row of that frame's text: the reveal
/// the bar asks for is decided as the view renders, before the
/// checkboxes are placed. They were placed from the last frame's
/// offset and lagged a frame behind the reveal, by up to the bar's
/// height.
#[gpui::test]
async fn the_checkboxes_lie_on_their_rows_in_the_frame_the_bar_comes(
    cx: &mut gpui::TestAppContext,
) {
    let (_fixture, host, cx) = working(cx).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let row = shown.first() + 3;
        shown.caret_to(cx, row);
        shown.to_foot(cx, row, px(0.));
        painted_rows::watch();
        shown.press(cx, "space");
        let frames = painted_rows::take_frames();
        painted_rows::stop();
        assert_eq!(shown.selected(cx), [shown.id(row)], "{at}");
        let (height, now) = shown.text(cx);
        let frame = frames
            .iter()
            .find(|frame| frame.editor == shown.editor.entity_id() && frame.text == now)
            .unwrap_or_else(|| panic!("{at}: a frame draws the bar"));
        let top = frame.top.expect("the text is painted");
        assert!(!frame.cells.is_empty(), "{at}: the frame draws checkboxes");
        for (drawn, cell) in &frame.cells {
            let line = top + height * *drawn as f32;
            let centre = cell.center().y;
            assert!(
                centre > line && centre < line + height,
                "{at}: row {drawn}'s checkbox {cell:?} lies on its row, {line:?} to {:?}",
                line + height
            );
        }
        let mark = frame.mark.expect("the caret's mark is drawn");
        let line = top + height * row as f32;
        assert!(
            mark.top() >= line - px(0.01) && mark.bottom() <= line + height + px(0.01),
            "{at}: the mark {mark:?} lies on the caret's row, {line:?}"
        );
    }
}

/// The latest toggle's announcement goes once the text loses
/// focus, so focus coming back, as to a retained view shown again,
/// announces nothing again.
#[gpui::test]
async fn an_announcement_is_not_made_again_when_focus_comes_back(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = working(cx).await;
    let shown = Shown::at(&host, cx, SIZES[0]);
    shown.press(cx, "space");
    assert_eq!(said().len(), 1, "Space is announced");
    let list = host.read_with(cx, |host, _| host.other_focus.clone());
    cx.update(|window, cx| window.focus(&list, cx));
    draw_frame(cx);
    cx.update(|window, cx| window.focus(&shown.view.read(cx).focus_handle(cx), cx));
    draw_frame(cx);
    assert!(shown.text_focused(cx));
    assert_eq!(said(), [], "nothing is announced again");
}

/// Working Changes showing notes.txt's unstaged diff with `added`
/// lines added after its last, all in one hunk, every changed line
/// selected, in Midnight with reduced motion.
async fn with_added(
    cx: &mut gpui::TestAppContext,
    added: usize,
) -> (
    tempfile::TempDir,
    Entity<TestDiffHost>,
    &mut VisualTestContext,
) {
    let (fixture, host, cx) = working(cx).await;
    let root = fixture.path().join("narrow");
    let edited: String = (1..=12)
        .map(|line| format!("note {line}\n"))
        .chain((0..added).map(|line| format!("added {line}\n")))
        .collect();
    std::fs::write(root.join("notes.txt"), edited).unwrap();
    cx.update(|window, cx| {
        host.update(cx, |host, cx| {
            host.select_working(0, ChangeArea::Unstaged, window, cx)
        })
    });
    draw_frame(cx);
    (fixture, host, cx)
}

/// Selects every changed line `shown` holds.
fn select_all(shown: &Shown, cx: &mut VisualTestContext) -> usize {
    let ids: BTreeSet<usize> = shown
        .rows
        .iter()
        .filter_map(|row| match row {
            PartialRow::Change { id, .. } => Some(*id),
            _ => None,
        })
        .collect();
    let count = ids.len();
    shown.view.update(cx, |view, cx| {
        view.selection.ids = ids;
        cx.notify();
    });
    draw(cx);
    count
}

/// Delivers frames as the platform does: only those something asked
/// for, each drawing only if that dirtied the window. A test's own
/// `window.draw` draws whatever nothing asked for, so it cannot see
/// a view left stale. A view that keeps asking fails here.
fn requested_frames(cx: &mut VisualTestContext) {
    for _ in 0..16 {
        let asked = cx.update(|window, cx| window.simulate_next_frame(cx));
        cx.executor().run_until_parked();
        if asked == 0 {
            return;
        }
    }
    panic!("the view keeps asking for frames");
}

/// A resize across one of the selection bar's thresholds settles the
/// bar with no further input: the frame that draws the new width
/// lays the bar out across the old one and asks for the next. A
/// redraw asked for while a frame draws is ignored, so the labelled
/// Clear stayed wrapped below until something else drew. At 18 pt,
/// from 700 px down the view's origin stays put, as under a drag of
/// the window's right edge, where the gutter asks for no frame of
/// its own; a tile from a wide window moves it.
#[gpui::test]
async fn a_resize_settles_the_selection_bar_with_no_further_input(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = with_added(cx, 12).await;
    let form = |cx: &mut VisualTestContext| {
        let bar = cx
            .debug_bounds("partial-selection-bar")
            .expect("the bar shows");
        let apply = cx
            .debug_bounds("apply-partial-selection")
            .expect("the action");
        let clear = cx.debug_bounds("clear-partial-selection").expect("Clear");
        (
            clear.size.width == clear.size.height,
            clear.top() >= apply.bottom(),
            bar.size.height,
        )
    };
    for (from, to) in [
        (700., 461.),
        (700., 660.),
        (660., 640.),
        (461., 700.),
        (1480., 461.),
    ] {
        let at = format!("18 pt, {from} to {to} px wide");
        let shown = Shown::at(&host, cx, (from, 490., 18));
        select_all(&shown, cx);
        let before = form(cx);
        cx.simulate_resize(size(px(to), px(490.)));
        cx.executor().run_until_parked();
        requested_frames(cx);
        let settled = form(cx);
        assert_ne!(before, settled, "{at}: the resize crosses a threshold");
        shown.view.update(cx, |_, cx| cx.notify());
        draw(cx);
        assert_eq!(form(cx), settled, "{at}: no later frame changes the bar");
    }
}

/// A jump of the text's scroll, as a scrollbar drag makes, builds
/// the checkboxes of the rows it shows and no others, in the frame
/// that draws it, each on its row: the range they are built over was
/// widened on both sides by the whole jump, so a jump of 20,000 rows
/// built up to 40,000 of them in that frame.
#[gpui::test]
async fn a_long_scroll_jump_builds_the_checkboxes_of_the_rows_it_shows(
    cx: &mut gpui::TestAppContext,
) {
    let (_fixture, host, cx) = with_added(cx, 600).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let (height, text) = shown.text(cx);
        let first = shown.first();
        for row in [first + 500, first] {
            painted_rows::watch();
            shown.editor.update(cx, |state, cx| {
                let sideways = state.scroll_offset().x;
                state.set_scroll_offset(point(sideways, -height * row as f32), cx);
            });
            draw(cx);
            let frames = painted_rows::take_frames();
            painted_rows::stop();
            let frame = frames
                .iter()
                .find(|frame| frame.editor == shown.editor.entity_id())
                .unwrap_or_else(|| panic!("{at}: a frame draws the jump"));
            let top = frame.top.expect("the text is painted");
            let bound = (text.size.height / height).ceil() as usize + 2;
            assert!(
                frame.cells.len() <= bound,
                "{at}: the jump to row {row} builds {} checkboxes for a text \
                 of at most {bound} rows",
                frame.cells.len()
            );
            let shows = ((frame.text.top() - top) / height).floor() as usize
                ..((frame.text.bottom() - top) / height).ceil() as usize;
            for row in
                shows.filter(|row| matches!(shown.rows.get(*row), Some(PartialRow::Change { .. })))
            {
                let (_, cell) = frame
                    .cells
                    .iter()
                    .find(|(drawn, _)| *drawn == row)
                    .unwrap_or_else(|| panic!("{at}: row {row}'s checkbox is built"));
                let line = top + height * row as f32;
                assert!(
                    cell.center().y > line && cell.center().y < line + height,
                    "{at}: row {row}'s checkbox {cell:?} lies on its row, at {line:?}"
                );
            }
        }
    }
}

/// Selects the changed lines `ids` as a click would dirty the view,
/// leaving the frames it brings to `requested_frames`.
fn select_ids(shown: &Shown, cx: &mut VisualTestContext, ids: &[usize]) {
    shown.view.update(cx, |view, cx| {
        view.selection.ids = ids.iter().copied().collect();
        cx.notify();
    });
    cx.executor().run_until_parked();
}

/// Each changed line's selection ID, in the diff's order.
fn change_ids(shown: &Shown) -> Vec<usize> {
    shown
        .rows
        .iter()
        .filter_map(|row| match row {
            PartialRow::Change { id, .. } => Some(*id),
            _ => None,
        })
        .collect()
}

/// With the caret on the file's last row, a selection bar wrapped to
/// two rows, which comes or grows from one row, leaves the caret's
/// line whole just above it, with no further input. The text's end
/// as it last laid out stopped the reveal short of a bar that tall,
/// and nothing asked again: at 18 pt in 461 × 490 the bar is about
/// 112 px and the text scrolls about 75 px past its end.
#[gpui::test]
async fn the_caret_line_at_the_files_end_stays_whole_above_a_wrapped_bar(
    cx: &mut gpui::TestAppContext,
) {
    let (_fixture, host, cx) = with_added(cx, 12).await;
    let whole = |shown: &Shown, cx: &mut VisualTestContext, when: &str| {
        let (height, text) = shown.text(cx);
        let line = shown.caret_line(cx);
        shown.assert_whole(cx, line, when);
        assert!(
            (f32::from(line + height - text.bottom())).abs() < 0.01,
            "{}: {when}: the caret's line ends at the text's foot {:?}, not at {:?}",
            shown.at,
            text.bottom(),
            line + height
        );
    };
    let wrapped = |cx: &mut VisualTestContext| {
        let apply = cx
            .debug_bounds("apply-partial-selection")
            .expect("the action");
        let clear = cx.debug_bounds("clear-partial-selection").expect("Clear");
        clear.top() >= apply.bottom()
    };
    let shown = Shown::at(&host, cx, SIZES[1]);
    let ids = change_ids(&shown);
    let last = shown
        .rows
        .iter()
        .rposition(|row| matches!(row, PartialRow::Change { .. }))
        .expect("a changed line");
    shown.caret_to(cx, last);
    shown.to_foot(cx, last, px(0.));
    select_ids(&shown, cx, &ids);
    requested_frames(cx);
    assert!(wrapped(cx), "{}: the bar wraps", shown.at);
    whole(&shown, cx, "the bar came wrapped");
    // From a bar on one row, the caret's line just above it.
    let shown = Shown::at(&host, cx, SIZES[1]);
    shown.caret_to(cx, last);
    shown.to_foot(cx, last, px(0.));
    select_ids(&shown, cx, &ids[..3]);
    requested_frames(cx);
    assert!(!wrapped(cx), "{}: three lines' bar is one row", shown.at);
    whole(&shown, cx, "the bar came on one row");
    select_ids(&shown, cx, &ids);
    requested_frames(cx);
    assert!(wrapped(cx), "{}: the bar wraps", shown.at);
    whole(&shown, cx, "the bar grew to two rows");
}

/// A click on the checkbox of a row the text half cuts, the bar
/// already drawn, so that its arrival reveals nothing, leaves that
/// row whole, scrolled by the least, at the text's top as at its
/// foot, as the text reveals a moved caret. The text's whole offset
/// was put back after the caret moved, to keep it from scrolling
/// sideways, and the row stayed cut.
#[gpui::test]
async fn a_click_on_a_half_cut_rows_checkbox_leaves_that_row_whole(cx: &mut gpui::TestAppContext) {
    let (_fixture, host, cx) = with_added(cx, 120).await;
    for size in SIZES {
        let shown = Shown::at(&host, cx, size);
        let at = shown.at.clone();
        let first = shown.first();
        shown.press(cx, "space");
        let (height, text) = shown.text(cx);
        for (row, foot) in [(first + 40, false), (first + 60, true)] {
            let y = if foot {
                text.size.height + height / 3. - height * (row + 1) as f32
            } else {
                -height * row as f32 - height / 3.
            };
            shown.editor.update(cx, |state, cx| {
                state.set_scroll_offset(point(px(0.), y), cx);
            });
            draw(cx);
            let cell = cx
                .debug_bounds(format!("partial-line-{row}").leak())
                .unwrap_or_else(|| panic!("{at}: row {row}'s checkbox"));
            assert!(
                if foot {
                    cell.bottom() > text.bottom()
                } else {
                    cell.top() < text.top()
                },
                "{at}: the text cuts row {row}: {cell:?} in {text:?}"
            );
            cx.simulate_click(cell.center(), Modifiers::default());
            draw(cx);
            assert_eq!(shown.caret(cx), row, "{at}: the caret moved to the click");
            let line = shown.caret_line(cx);
            shown.assert_whole(cx, line, "after the click");
            let edge = if foot {
                line + height - text.bottom()
            } else {
                line - text.top()
            };
            assert!(
                f32::from(edge).abs() < 0.01,
                "{at}: row {row} moved by the least, {edge:?} from the text's edge"
            );
        }
    }
}

/// The selection bar keeps its controls whole inside it,
/// with a one-, two- and three-digit count and Unstage 12 lines, at
/// 18 pt in a 461 × 490 window and at 13 pt in 1480 × 973, and Tab
/// draws each one's ring whole: where the action and Clear's label
/// do not fit beside each other, Clear is the shared 28 px icon
/// control beside the action, named and tooltipped "Clear line
/// selection", and only where even that does not fit is it wrapped
/// below, whole. With its label it once wrapped below the action
/// before it became an icon (DESIGN.md's one responsive order:
/// icons first).
#[gpui::test]
async fn the_selection_bar_keeps_its_controls_whole_on_one_row(cx: &mut gpui::TestAppContext) {
    let mut met = BTreeSet::new();
    for (added, staged) in [(3, false), (12, false), (120, false), (12, true)] {
        let (fixture, host, cx) = with_added(cx, added).await;
        let accent: gpui::Hsla = cx.read(|cx| rgb(palette(cx).accent).into());
        if staged {
            let notes = std::fs::read(fixture.path().join("narrow").join("notes.txt")).unwrap();
            populate_working_tree(
                &fixture.path().join("narrow"),
                &[("notes.txt", &notes)],
                &[],
            )
            .unwrap();
            cx.update(|window, cx| {
                host.update(cx, |host, cx| {
                    host.select_working(0, ChangeArea::Staged, window, cx)
                })
            });
            draw(cx);
        }
        for size in SIZES {
            let shown = Shown::at(&host, cx, size);
            let count = select_all(&shown, cx);
            let at = format!("{} lines, staged {staged}, {}", count, shown.at);
            let bar = cx
                .debug_bounds("partial-selection-bar")
                .unwrap_or_else(|| panic!("{at}: the bar shows"));
            let apply = cx
                .debug_bounds("apply-partial-selection")
                .expect("the action");
            let clear = cx.debug_bounds("clear-partial-selection").expect("Clear");
            let icon = clear.size.width == clear.size.height;
            let beside = (apply.top() - clear.top()).abs() < px(0.5);
            assert!(
                beside || (icon && clear.top() >= apply.bottom()),
                "{at}: Clear {clear:?} stands beside the action {apply:?}, or as its \
                 icon wholly below it where even that does not fit"
            );
            met.insert((icon, beside));
            for control in [apply, clear] {
                assert!(
                    control.left() >= bar.left()
                        && control.right() <= bar.right()
                        && control.top() >= bar.top()
                        && control.bottom() <= bar.bottom(),
                    "{at}: {control:?} lies whole in the bar {bar:?}"
                );
            }
            let (apply_focus, clear_focus) = shown.view.read_with(cx, |view, _| {
                (view.apply_focus.clone(), view.clear_focus.clone())
            });
            for (focus, selector) in [
                (&apply_focus, "apply-partial-selection"),
                (&clear_focus, "clear-partial-selection"),
            ] {
                cx.update(|window, cx| window.focus(focus, cx));
                draw(cx);
                let button = cx.debug_bounds(selector).expect("the button is drawn");
                let rings: Vec<_> = painted_outlines(cx, accent)
                    .into_iter()
                    .filter(|ring| {
                        ring.bounds.left() < button.left() && ring.bounds.right() > button.right()
                    })
                    .collect();
                let [ring] = &rings[..] else {
                    panic!("{at}: one ring around {selector} {button:?}: {rings:?}");
                };
                assert!(ring.whole, "{at}: {selector}'s ring is cut: {ring:?}");
            }
            cx.update(|window, cx| window.focus(&shown.view.read(cx).focus_handle(cx), cx));
        }
    }
    assert_eq!(
        met,
        BTreeSet::from([(false, true), (true, false), (true, true)]),
        "Clear labelled beside the action where both fit, its icon beside it, and its icon below"
    );
}
