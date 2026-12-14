//! Keyboard partial-staging and diff-view GPUI integration tests.

use super::*;
use crate::gpui;
use crate::native_accessibility::written;
use crate::views::tests::{fixture_git, history_window_from, settle};
use crate::*;
use core::prelude::v1::test;
use gitturtle_core::ChangeArea;
use gitturtle_diff_model::partial_view::PartialRow;
use gpui::VisualTestContext;
use gpui_kit::component::input::Position;

/// The windows and interface text sizes each test walks.
const SIZES: [(f32, f32, u8); 2] = [(1480., 973., 13), (461., 490., 18)];

/// No line selected.
const NONE: [usize; 0] = [];

/// Working Changes showing notes.txt's unstaged diff, its notes 4 and
/// 5 replaced by "four" and "five": two removed and two added lines
/// between context lines, in Midnight with reduced motion.
async fn working(
    cx: &mut gpui::TestAppContext,
) -> (
    tempfile::TempDir,
    Entity<crate::GitTurtle>,
    &mut VisualTestContext,
) {
    let (fixture, app, cx) =
        history_window_from(cx, &crate::views::tests::history_script(1, 12)).await;
    crate::focus_ring::sweep::prepare(&app, cx);
    let root = fixture.path().join("narrow");
    fixture_git(&root, &["reset", "--hard", "--quiet"]);
    let edited: String = (1..=12)
        .map(|line| match line {
            4 => "four\n".to_owned(),
            5 => "five\n".to_owned(),
            _ => format!("note {line}\n"),
        })
        .collect();
    std::fs::write(root.join("notes.txt"), edited).unwrap();
    cx.update(|window, cx| app.update(cx, |app, cx| app.show_working(window, cx)));
    settle(&app, cx).await;
    crate::path_filter::filters_land(&app, cx);
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.text_mode = crate::TextMode::Unified;
            app.select_working(0, ChangeArea::Unstaged, window, cx);
        })
    });
    settle(&app, cx).await;
    (fixture, app, cx)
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
        app: &Entity<crate::GitTurtle>,
        cx: &mut VisualTestContext,
        (width, height, interface): (f32, f32, u8),
    ) -> Self {
        cx.simulate_resize(size(px(width), px(height)));
        crate::focus_ring::sweep::interface_size(cx, interface);
        let (editor, view, rows) = app.read_with(cx, |app, _| {
            let Some(crate::Content::Text {
                partial: Some(partial),
                ..
            }) = app.content.as_deref()
            else {
                panic!("the diff offers its partial actions");
            };
            (
                app.patch_editor.clone().expect("the patch's editor"),
                app.patch_view.clone().expect("the Diff view"),
                Arc::clone(&partial.rows),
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
        crate::tags::tests::draw(cx);
    }

    /// Presses and releases each of `keys` in turn, as a keyboard
    /// does, a key's text reaching the focused field where nothing
    /// took the key: GPUI clicks a focused Button as Space or Enter
    /// is released.
    fn press(&self, cx: &mut VisualTestContext, keys: &str) {
        for key in keys.split(' ') {
            cx.simulate_keystrokes(key);
            let keystroke =
                gpui::Keystroke::parse_with_os(key, crate::shortcuts::host_os()).unwrap();
            cx.simulate_event(gpui::KeyUpEvent { keystroke });
        }
        crate::tags::tests::draw(cx);
    }

    fn selected(&self, cx: &mut VisualTestContext) -> Vec<usize> {
        self.view
            .read_with(cx, |view, _| view.selection.ids.iter().copied().collect())
    }

    fn text_focused(&self, cx: &mut VisualTestContext) -> bool {
        cx.update(|window, cx| self.view.read(cx).focus_handle(cx).is_focused(window))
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

/// Space on a changed line selects it for staging, and Space again
/// clears it, each announced from the view's live region in a node
/// of its own, as a click on its checkbox selects it; Space on a
/// context line selects nothing, types nothing and says nothing,
/// and a held Space's repeats do nothing. The view takes the key,
/// which goes on as no text. The status bar names Space
/// while the text holds focus. In the staged area the lines are
/// selected to unstage, and the status bar and the live region say
/// so. Before this, Space in the read-only text did nothing and no
/// key reached the checkboxes.
#[gpui::test]
async fn space_selects_the_caret_line_and_space_again_clears_it(cx: &mut gpui::TestAppContext) {
    let (fixture, app, cx) = working(cx).await;
    for size in SIZES {
        let shown = Shown::at(&app, cx, size);
        let at = shown.at.clone();
        let first = shown.first();
        let text = shown.editor.read_with(cx, |state, _| state.value());
        shown.caret_to(cx, shown.context());
        shown.press(cx, "space");
        assert_eq!(
            shown.selected(cx),
            NONE,
            "{at}: a context line selects nothing"
        );
        assert_eq!(said(), [], "{at}: and says nothing");
        shown.caret_to(cx, first);
        shown.press(cx, "space");
        assert_eq!(shown.selected(cx), [shown.id(first)], "{at}");
        let [(selected, said_selected)] = &said()[..] else {
            panic!("{at}: one announcement: {:?}", said());
        };
        assert_eq!(said_selected, "Removed line 4 selected to stage", "{at}");
        assert!(
            cx.debug_bounds("apply-partial-selection").is_some(),
            "{at}: the selection bar shows"
        );
        // A held Space's repeats leave the line selected, unsaid.
        cx.simulate_event(gpui::KeyDownEvent {
            keystroke: gpui::Keystroke::parse("space").unwrap(),
            is_held: true,
            prefer_character_input: false,
        });
        crate::tags::tests::draw(cx);
        assert_eq!(shown.selected(cx), [shown.id(first)], "{at}: a repeat");
        assert_eq!(
            said()[..],
            [(selected.clone(), said_selected.clone())],
            "{at}"
        );
        let hints = cx
            .update(|window, cx| app.update(cx, |app, cx| app.key_hints(window, cx)))
            .expect("the page's hints");
        assert!(
            hints.keys.contains(&(
                crate::shortcuts::key_label("space"),
                "Select lines to stage"
            )),
            "{at}: the status bar names Space: {:?}",
            hints.keys
        );
        // The view takes the key, so the platform sends it on as no
        // text, nor to an input method.
        let space = gpui::Keystroke::parse("space").unwrap();
        let taken = cx.update(|window, cx| {
            let down = gpui::KeyDownEvent {
                keystroke: space.clone(),
                is_held: false,
                prefer_character_input: false,
            };
            !window
                .dispatch_event(gpui::PlatformInput::KeyDown(down), cx)
                .propagate
        });
        assert!(taken, "{at}: Space goes on from the view");
        cx.simulate_event(gpui::KeyUpEvent { keystroke: space });
        crate::tags::tests::draw(cx);
        assert_eq!(shown.selected(cx), NONE, "{at}: Space again clears it");
        let [(cleared, said_cleared)] = &said()[..] else {
            panic!("{at}: one announcement: {:?}", said());
        };
        assert_ne!(cleared, selected, "{at}: a node of its own");
        assert_eq!(
            said_cleared, "Removed line 4 no longer selected to stage",
            "{at}"
        );
        assert_eq!(
            shown.editor.read_with(cx, |state, _| state.value()),
            text,
            "{at}: Space types nothing"
        );
        // Focus elsewhere, Space and the hint are the page's again.
        let list = app.read_with(cx, |app, _| app.file_focus.clone());
        cx.update(|window, cx| window.focus(&list, cx));
        crate::tags::tests::draw(cx);
        let hints = cx
            .update(|window, cx| app.update(cx, |app, cx| app.key_hints(window, cx)))
            .expect("the page's hints");
        assert!(
            !hints
                .keys
                .iter()
                .any(|(_, action)| *action == "Select lines to stage"),
            "{at}: {:?}",
            hints.keys
        );
    }
    // The same notes staged: Space selects lines to unstage.
    fixture_git(&fixture.path().join("narrow"), &["add", "notes.txt"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_working(0, ChangeArea::Staged, window, cx)
        })
    });
    settle(&app, cx).await;
    let shown = Shown::at(&app, cx, SIZES[1]);
    shown.press(cx, "space");
    assert_eq!(shown.selected(cx), [shown.id(shown.first())], "staged");
    let [(_, text)] = &said()[..] else {
        panic!("staged: one announcement: {:?}", said());
    };
    assert_eq!(text, "Removed line 4 selected to unstage");
    let hints = cx
        .update(|window, cx| app.update(cx, |app, cx| app.key_hints(window, cx)))
        .expect("the page's hints");
    assert!(
        hints.keys.contains(&(
            crate::shortcuts::key_label("space"),
            "Select lines to unstage"
        )),
        "staged: the status bar names Space: {:?}",
        hints.keys
    );
}

/// While a partial write runs, Space selects nothing, so the status
/// bar no longer names it, though the text keeps focus.
#[gpui::test]
async fn the_status_bar_leaves_space_out_while_a_partial_write_runs(cx: &mut gpui::TestAppContext) {
    let (_fixture, app, cx) = working(cx).await;
    let shown = Shown::at(&app, cx, SIZES[0]);
    shown.view.update(cx, |view, cx| view.suspend_partial(cx));
    crate::tags::tests::draw(cx);
    assert!(shown.text_focused(cx));
    let hints = cx
        .update(|window, cx| app.update(cx, |app, cx| app.key_hints(window, cx)))
        .expect("the page's hints");
    assert!(
        !hints
            .keys
            .iter()
            .any(|(_, action)| action.starts_with("Select lines")),
        "{:?}",
        hints.keys
    );
}

/// While the per-line controls show, the diff text says what Space
/// does there, and what Tab does while lines are selected and the
/// bar it reaches is drawn, in its accessible description, as the
/// GitHub panel's patch lines say what their keys do; in the staged
/// area they unstage. While a partial write runs Space does nothing,
/// so the text says nothing of it, as the status bar leaves it out.
#[gpui::test]
async fn the_text_describes_space_and_tab_while_lines_can_be_selected(
    cx: &mut gpui::TestAppContext,
) {
    let (fixture, app, cx) = working(cx).await;
    let shown = Shown::at(&app, cx, SIZES[0]);
    let node = crate::views::tests::input_node(cx, &shown.editor);
    assert_eq!(
        node.description(),
        Some("Space selects the changed line at the caret, or the selected lines, to stage."),
        "no line selected: no bar for Tab to reach"
    );
    shown.press(cx, "space");
    let node = crate::views::tests::input_node(cx, &shown.editor);
    assert_eq!(
        node.description(),
        Some(
            "Space selects the changed line at the caret, or the selected lines, \
             to stage. Tab reaches Stage."
        ),
        "a line selected: Tab reaches the bar's action"
    );
    // A write that took the selection along: its lines stay
    // selected, and Space does nothing until it ends.
    shown.view.update(cx, |view, cx| {
        view.partial_busy = true;
        cx.notify();
    });
    crate::tags::tests::draw(cx);
    let node = crate::views::tests::input_node(cx, &shown.editor);
    assert_eq!(
        node.description(),
        None,
        "Space does nothing during a write"
    );
    shown.view.update(cx, |view, cx| {
        view.partial_busy = false;
        cx.notify();
    });
    fixture_git(&fixture.path().join("narrow"), &["add", "notes.txt"]);
    cx.update(|window, cx| app.update(cx, |app, cx| app.refresh_worktree(window, cx)));
    settle(&app, cx).await;
    cx.update(|window, cx| {
        app.update(cx, |app, cx| {
            app.select_working(0, ChangeArea::Staged, window, cx)
        })
    });
    settle(&app, cx).await;
    let shown = Shown::at(&app, cx, SIZES[0]);
    let node = crate::views::tests::input_node(cx, &shown.editor);
    assert_eq!(
        node.description(),
        Some(
            "Space selects the changed line at the caret, or the selected lines, \
             to unstage."
        )
    );
    shown.press(cx, "space");
    let node = crate::views::tests::input_node(cx, &shown.editor);
    assert_eq!(
        node.description(),
        Some(
            "Space selects the changed line at the caret, or the selected lines, \
             to unstage. Tab reaches Unstage."
        )
    );
}
