//! Split diff view re-exported from `gitturtle_diff_ui`, plus the
//! repository-backed partial-staging GPUI test.

pub use gitturtle_diff_ui::split_diff::*;

#[cfg(test)]
mod app_tests {
    use super::*;
    use crate::focus_ring::FocusRing;
    use crate::*;
    use core::prelude::v1::test;

    fn prepare(old: &str, new: &str, patch: &str) -> SplitPresentation {
        SplitPresentation::prepare(old, new, &crate::text::PatchPresentation::prepare(patch))
    }

    #[gpui::test]
    async fn split_partial_staging_and_discard_emit_expected_events(cx: &mut gpui::TestAppContext) {
        use crate::appearance::{ThemeChoice, ThemeChoiceExt as _};
        use crate::diff_view::DiffViewEvent;
        use crate::tags::tests::{draw, git, tagged_repository};
        use gitturtle_core::{ChangeArea, TextPreview};
        use std::cell::RefCell;
        use std::rc::Rc;

        let fixture = tempfile::tempdir().unwrap();
        let repo = tagged_repository(fixture.path());
        std::fs::write(repo.path().join("notes.txt"), "one\nold\nthree\n").unwrap();
        git(repo.path(), &["add", "notes.txt"]);
        git(repo.path(), &["commit", "--quiet", "-m", "Add notes"]);
        std::fs::write(repo.path().join("notes.txt"), "one\nnew\nthree\n").unwrap();

        let status = repo.status().unwrap();
        let entry = status
            .entries
            .iter()
            .find(|entry| entry.path == std::path::Path::new("notes.txt"))
            .expect("modified notes.txt")
            .clone();
        let preview = repo.worktree_preview(&entry, ChangeArea::Unstaged).unwrap();
        let old = String::from_utf8(preview.old).unwrap();
        let new = String::from_utf8(preview.new).unwrap();
        let patch = match preview.preview {
            TextPreview::Patch(patch) => patch,
            other => panic!("expected patch preview, got {other:?}"),
        };
        let partial_diff = Arc::new(preview.partial.expect("unstaged partial diff"));
        assert!(partial_diff.can_discard());
        let split_presentation = Arc::new(prepare(&old, &new, &patch));
        let split_partial = Arc::new(
            gitturtle_diff_model::split_diff::prepare_split_partial(
                &split_presentation,
                partial_diff,
            )
            .expect("split partial mapping"),
        );

        struct Root(Entity<SplitView>);
        impl Render for Root {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().w(px(1200.)).h(px(600.)).child(self.0.clone())
            }
        }

        let events: Rc<RefCell<Vec<&'static str>>> = Rc::new(RefCell::new(Vec::new()));
        let recorded = Rc::clone(&events);
        cx.update(gpui::init);
        let (root, cx) = cx.add_window_view(|window, cx| {
            ThemeChoice::Midnight.apply(Some(&mut *window), cx);
            let split = new_with_partial(
                Arc::clone(&split_presentation),
                Some(Arc::clone(&split_partial)),
                "text",
                FocusRing::default(),
                window,
                cx,
            );
            cx.subscribe(&split, move |_, _, event: &DiffViewEvent, _| match event {
                DiffViewEvent::ApplyPartial { selection, .. } => {
                    assert!(matches!(
                        selection,
                        gitturtle_core::PartialSelection::Lines(ids) if !ids.is_empty()
                    ));
                    recorded.borrow_mut().push("apply");
                }
                DiffViewEvent::DiscardPartial { selection, .. } => {
                    assert!(matches!(
                        selection,
                        gitturtle_core::PartialSelection::Lines(ids) if !ids.is_empty()
                    ));
                    recorded.borrow_mut().push("discard");
                }
            })
            .detach();
            Root(split)
        });
        let split = cx.read(|cx| root.read(cx).0.clone());
        draw(cx);
        draw(cx);

        let block_row = split_partial.blocks[0].start_row;
        let stage_selector: &'static str = format!("split-partial-hunk-{block_row}").leak();
        let discard_selector: &'static str =
            format!("split-partial-discard-hunk-{block_row}").leak();
        let stage_bounds = cx
            .debug_bounds(stage_selector)
            .expect("split stage hunk overlay is drawn");
        let discard_bounds = cx
            .debug_bounds(discard_selector)
            .expect("split discard hunk overlay is drawn");

        cx.simulate_click(stage_bounds.center(), gpui::Modifiers::none());
        draw(cx);
        assert_eq!(*events.borrow(), vec!["apply"]);

        cx.update(|_, cx| split.update(cx, |split, cx| split.restore_after_cancel(cx)));
        draw(cx);
        cx.simulate_click(discard_bounds.center(), gpui::Modifiers::none());
        draw(cx);
        assert_eq!(*events.borrow(), vec!["apply", "discard"]);

        cx.update(|_, cx| {
            split.update(cx, |split, cx| {
                split.restore_after_cancel(cx);
                let first_id = split_partial.blocks[0].ids[0];
                split.shared_selection.borrow_mut().ids.insert(first_id);
                cx.notify();
            });
        });
        draw(cx);
        assert!(
            cx.debug_bounds("split-apply-partial-selection").is_some(),
            "shared apply selection button"
        );
        assert!(
            cx.debug_bounds("split-discard-partial-selection").is_some(),
            "shared discard selection button"
        );
        let clear = cx
            .debug_bounds("split-clear-partial-selection")
            .expect("shared clear selection button");
        cx.simulate_click(clear.center(), gpui::Modifiers::none());
        draw(cx);
        assert!(
            cx.debug_bounds("split-apply-partial-selection").is_none(),
            "clear dismisses the shared selection bar"
        );
    }
}
