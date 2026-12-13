use super::commit_message::*;
use ::core::prelude::v1::test;
use gitturtle_core::Commit;
use gitturtle_ui::appearance::{ThemeChoice, custom::contrast};
use gpui_kit::*;
use std::collections::HashSet;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Clone)]
struct StubSelection;

impl SelectionParticipant for StubSelection {
    fn new_selection(
        _pieces: Arc<Vec<Piece>>,
        _message_len: usize,
        _focus: FocusHandle,
        _cx: &mut App,
    ) -> Self {
        Self
    }

    fn detach(&self, _cx: &mut App) {}

    fn copy(&self, _cx: &mut App) -> bool {
        false
    }

    fn retained_bytes(&self) -> usize {
        0
    }

    fn piece_element(&self, piece: &Piece) -> AnyElement {
        div().child(piece.text.clone()).into_any_element()
    }
}

fn commit(oid: &str, subject: &str, body: &str) -> Commit {
    Commit {
        oid: oid.repeat(40),
        parents: vec!["f".repeat(40)],
        author: "Author 東京".into(),
        timestamp: 0,
        subject: subject.into(),
        body: body.into(),
    }
}

#[test]
fn copy_uses_complete_loaded_message_without_empty_body_separator() {
    for (subject, body, expected) in [
        ("Title 🐢", "", "Title 🐢"),
        (
            "Title 🐢",
            "Paragraph one.\n\n  Keep indentation.\nSigned-off-by: A",
            "Title 🐢\n\nParagraph one.\n\n  Keep indentation.\nSigned-off-by: A",
        ),
        ("", "", ""),
    ] {
        assert_eq!(full_message(&commit("a", subject, body)), expected);
    }
}

#[test]
fn giant_titles_paragraphs_and_graphemes_have_bounded_pieces() {
    for source in [
        "x".repeat(1_600_000),
        "東京👩🏽‍💻e\u{301}".repeat(50_000),
        format!("x{}", "\u{301}".repeat(800_000)),
    ] {
        let mut pieces = Vec::new();
        append_pieces(&mut pieces, &source, true, 0);
        assert!(pieces.len() > 1);
        assert!(pieces.iter().all(|piece| piece.text.len() <= PIECE_BYTES));
        assert_eq!(
            pieces
                .iter()
                .map(|piece| piece.text.as_ref())
                .collect::<String>(),
            source
        );
    }
    let source = "東京👩🏽‍💻e\u{301}".repeat(500);
    let boundaries = source
        .grapheme_indices(true)
        .map(|(index, _)| index)
        .collect::<HashSet<_>>();
    let mut pieces = Vec::new();
    append_pieces(&mut pieces, &source, false, 0);
    let mut offset = 0;
    for piece in pieces {
        assert!(boundaries.contains(&offset));
        assert_eq!(piece.start, offset);
        offset += piece.text.len();
    }
}

#[test]
fn many_source_lines_keep_paragraph_spacing_with_bounded_shaping() {
    let source = (0..500)
        .map(|i| format!("Paragraph {i}: 東京.\n\n"))
        .collect::<String>();
    let mut pieces = Vec::new();
    append_pieces(&mut pieces, &source, false, 0);
    assert!(pieces.iter().all(|piece| piece.text.len() <= PIECE_BYTES));
    assert!(
        pieces
            .iter()
            .all(|piece| piece.text.bytes().filter(|byte| *byte == b'\n').count() <= PIECE_LINES)
    );
    assert_eq!(
        pieces
            .iter()
            .map(|piece| piece.text.as_ref())
            .collect::<Vec<_>>()
            .join("\n"),
        source
    );
}

#[gpui_kit::test]
fn rendered_message_labels_expose_text_to_native_accessibility(cx: &mut TestAppContext) {
    cx.update(|cx| {
        gpui_kit::init(cx);
        for (index, text) in ["Title 東京 🐢", "First paragraph.\n\n  Keep indentation."]
            .into_iter()
            .enumerate()
        {
            let piece = Piece {
                start: 0,
                text: text.to_owned().into(),
                title: index == 0,
                body_start: index == 1,
            };
            let focus = cx.focus_handle();
            let selection = StubSelection::new_selection(Arc::new(Vec::new()), 0, focus, cx);
            let element = render_piece(&piece, index, &selection, cx).into_element();
            let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
            element.write_a11y_info(&mut node);
            assert_eq!(node.role(), Role::Label);
            // AccessKit's native adapters read a Label's text from value.
            // A label-only property renders visibly but has no spoken name.
            assert_eq!(node.value(), Some(text));
        }
    });
}

/// The selection is the applied theme's fitted text selection; message
/// text, and the muted metadata drawn on it, read on it in every built-in.
#[test]
fn selection_highlight_keeps_message_and_metadata_text_readable() {
    for choice in ThemeChoice::ALL {
        let palette = choice.palette();
        let selection = palette.editor_highlights().selection;
        let (text, muted) = (
            contrast(palette.text, selection),
            contrast(palette.muted, selection),
        );
        assert!(text >= 4.5, "{choice:?}: text {text:.2}:1");
        assert!(muted >= 4.5, "{choice:?}: metadata {muted:.2}:1");
    }
}
