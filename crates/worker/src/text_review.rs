//! Worker-side text-review preparation over a captured [`crate::worker::Content`].

use crate::worker::Content;
use anyhow::Result;
pub use gitturtle_diff_ui::text_review::*;
use std::sync::Arc;

/// Called on the read worker. No Git command, filesystem read, mutation, or
/// network access is needed to adjust a captured comparison's presentation.
pub fn prepare(
    content: &Arc<Content>,
    options: Options,
    checkpoint: impl Fn() -> Result<()>,
) -> Result<Arc<Content>> {
    checkpoint()?;
    if options == Options::default() {
        return Ok(Arc::clone(content));
    }
    let Content::Text {
        diagrams,
        markdown,
        table,
        structured,
        patch,
        old,
        new,
        presentation,
        lfs_missing,
        lfs_failed,
        ..
    } = content.as_ref()
    else {
        anyhow::bail!("Text review options are unavailable for this preview.");
    };
    let reviewed = gitturtle_diff_model::text_review::prepare_text_review(
        patch,
        old,
        new,
        presentation,
        options,
        checkpoint,
    )?;
    Ok(Arc::new(Content::Text {
        diagrams: diagrams.clone(),
        markdown: markdown.clone(),
        table: table.clone(),
        structured: structured.clone(),
        patch: reviewed.patch,
        old: old.clone(),
        new: new.clone(),
        presentation: reviewed.presentation,
        split: Some(reviewed.split),
        split_partial: None,
        partial: None,
        partial_unavailable: Some("Review options are active. Partial staging is unavailable: reset to the original diff to select exact Git lines or hunks. Whole-file actions include every change.".into()),
        lfs_missing: *lfs_missing,
        lfs_failed: *lfs_failed,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::ensure;
    use gitturtle_diff_model::{
        patch::PatchPresentation, split_diff::SplitPresentation, text_review::MAX_REVIEW_ROWS,
    };

    #[test]
    fn review_removes_actionable_partial_ids_and_reset_retains_the_exact_snapshot() {
        use gitturtle_core::{ChangeArea, GitRepository, TextPreview};
        use std::fs;
        // In this process's test root, named by its process-wide sequence.
        let fixture = tempfile::TempDir::new().unwrap();
        let script = b"commit refs/heads/main\ncommitter Review Fixture <review@example.invalid> 1700000000 +0000\ndata 8\nbaseline\nM 100644 inline file.txt\ndata 10\na = 1\nold\n\ndone\n";
        gitturtle_core::test_fixture::import_fast_import_repo(fixture.path(), script).unwrap();
        gitturtle_core::test_fixture::populate_working_tree(
            fixture.path(),
            &[],
            &[("file.txt", b"a=1\nnew\n")],
        )
        .unwrap();
        let repo = GitRepository::open(fixture.path()).unwrap();
        let status = repo.status().unwrap();
        let preview = repo
            .worktree_preview(&status.entries[0], ChangeArea::Unstaged)
            .unwrap();
        let TextPreview::Patch(patch) = preview.preview else {
            panic!()
        };
        let old = String::from_utf8(preview.old).unwrap();
        let new = String::from_utf8(preview.new).unwrap();
        let presentation = Arc::new(PatchPresentation::prepare(&patch));
        let split = Some(Arc::new(SplitPresentation::prepare(
            &old,
            &new,
            &presentation,
        )));
        let diff = Arc::new(preview.partial.unwrap());
        let partial = Arc::new(
            gitturtle_diff_model::partial_view::prepare(&patch, &presentation, Arc::clone(&diff))
                .unwrap(),
        );
        let original = Arc::new(Content::Text {
            diagrams: None,
            markdown: None,
            table: None,
            structured: None,
            patch,
            old,
            new,
            presentation,
            split,
            split_partial: None,
            partial: Some(partial),
            partial_unavailable: None,
            lfs_missing: [false; 2],
            lfs_failed: [None; 2],
        });
        let before_index = fs::read(fixture.path().join(".git/index")).unwrap();
        for options in [
            Options {
                hide_whitespace: true,
                context: 3,
            },
            Options {
                hide_whitespace: false,
                context: 12,
            },
        ] {
            let reviewed = prepare(&original, options, || Ok(())).unwrap();
            assert!(matches!(
                reviewed.as_ref(),
                Content::Text { partial: None, .. }
            ));
        }
        let reset = prepare(&original, Options::default(), || Ok(())).unwrap();
        let Content::Text {
            partial: Some(partial),
            ..
        } = reset.as_ref()
        else {
            panic!()
        };
        assert!(Arc::ptr_eq(&partial.diff, &diff));
        assert_eq!(
            fs::read(fixture.path().join(".git/index")).unwrap(),
            before_index
        );
        assert_eq!(
            fs::read_to_string(fixture.path().join("file.txt")).unwrap(),
            "a=1\nnew\n"
        );
    }
    fn content(old: &str, new: &str, patch: &str) -> Arc<Content> {
        let presentation = Arc::new(PatchPresentation::prepare(patch));
        let split = Some(Arc::new(SplitPresentation::prepare(
            old,
            new,
            &presentation,
        )));
        Arc::new(Content::Text {
            diagrams: None,
            markdown: None,
            table: None,
            structured: None,
            old: old.into(),
            new: new.into(),
            patch: patch.into(),
            presentation,
            split,
            split_partial: None,
            partial: None,
            partial_unavailable: None,
            lfs_missing: [false; 2],
            lfs_failed: [None; 2],
        })
    }
    fn patch(content: &Content) -> &str {
        let Content::Text { patch, .. } = content else {
            panic!("text expected")
        };
        patch
    }
    /// Review options redraw the comparison: what the reading found of its
    /// Git LFS objects still decides what is called missing and offered.
    #[test]
    fn review_options_keep_which_lfs_objects_are_missing() {
        let mut original = content("a\n", "b\n", "--- a/f\n+++ b/f\n@@ -1 +1 @@\n-a\n+b\n");
        let Content::Text { lfs_missing, .. } = Arc::get_mut(&mut original).unwrap() else {
            panic!("text expected")
        };
        *lfs_missing = [true, false];
        let filtered = prepare(
            &original,
            Options {
                hide_whitespace: true,
                context: 3,
            },
            || Ok(()),
        )
        .unwrap();
        let Content::Text { lfs_missing, .. } = filtered.as_ref() else {
            panic!("text expected")
        };
        assert_eq!(*lfs_missing, [true, false]);
    }

    #[test]
    fn whitespace_filter_preserves_original_snapshot_and_exact_sources() {
        let old = "a = 1\r\nold 🐢\n\nend";
        let new = "a=1\nnew 🐢\nend";
        let original = content(
            old,
            new,
            "--- a/f\n+++ b/f\n@@ -1,4 +1,3 @@\n-a = 1\r\n-old 🐢\n-\n+a=1\n+new 🐢\n end\n\\ No newline at end of file\n",
        );
        let filtered = prepare(
            &original,
            Options {
                hide_whitespace: true,
                context: 3,
            },
            || Ok(()),
        )
        .unwrap();
        let Content::Text {
            old: actual_old,
            new: actual_new,
            partial,
            partial_unavailable,
            ..
        } = filtered.as_ref()
        else {
            panic!()
        };
        assert_eq!(actual_old, old);
        assert_eq!(actual_new, new);
        assert!(partial.is_none());
        assert!(
            partial_unavailable
                .as_ref()
                .unwrap()
                .contains("Whole-file actions include every change")
        );
        assert!(!patch(&filtered).contains("-a = 1"));
        assert!(patch(&filtered).contains("-old 🐢\n+new 🐢\n"));
        assert!(patch(&original).contains("-a = 1"));
        let reset = prepare(&original, Options::default(), || Ok(())).unwrap();
        assert!(Arc::ptr_eq(&original, &reset));
    }
    #[test]
    fn blank_line_insertions_and_removals_can_be_hidden_without_false_numbers() {
        let original = content(
            "one\n\nold\n",
            "one\nnew\n \n",
            "@@ -1,3 +1,3 @@\n one\n-\n-old\n+new\n+ \n",
        );
        // Pairing is deliberately literal: a mixed replacement remains visible
        // unless its complete row is whitespace-equivalent.
        let filtered = prepare(
            &original,
            Options {
                hide_whitespace: true,
                context: 3,
            },
            || Ok(()),
        )
        .unwrap();
        assert!(patch(&filtered).contains("old"));
        let blank_only = content("one\n\n", "one\n", "@@ -1,2 +1 @@\n one\n-\n");
        let filtered = prepare(
            &blank_only,
            Options {
                hide_whitespace: true,
                context: 3,
            },
            || Ok(()),
        )
        .unwrap();
        assert!(patch(&filtered).is_empty());
    }
    #[test]
    fn expansion_exposes_bounded_surrounding_lines_and_merges_overlapping_hunks() {
        let old = (1..=600).map(|i| format!("line {i}\n")).collect::<String>();
        let new = old
            .replace("line 300\n", "changed 300\n")
            .replace("line 310\n", "changed 310\n");
        let original = content(
            &old,
            &new,
            "@@ -300 +300 @@\n-line 300\n+changed 300\n@@ -310 +310 @@\n-line 310\n+changed 310\n",
        );
        let expanded = prepare(
            &original,
            Options {
                context: 12,
                ..Options::default()
            },
            || Ok(()),
        )
        .unwrap();
        assert_eq!(patch(&expanded).matches("@@ -").count(), 1);
        assert!(patch(&expanded).contains(" line 288\n"));
        assert!(patch(&expanded).contains(" line 322\n"));
        assert!(!patch(&expanded).contains(" line 287\n"));
        assert!(!patch(&expanded).contains(" line 323\n"));
        assert!(patch(&expanded).starts_with("@@ -288,35 +288,35 @@\n"));
    }
    #[test]
    fn crlf_unicode_and_missing_newlines_survive_context_expansion() {
        let original = content(
            "héllo\r\n🐢",
            "你好\r\n🐢",
            "@@ -1,2 +1,2 @@\n-héllo\r\n+你好\r\n 🐢\n\\ No newline at end of file\n",
        );
        let expanded = prepare(
            &original,
            Options {
                context: 12,
                ..Options::default()
            },
            || Ok(()),
        )
        .unwrap();
        assert_eq!(
            patch(&expanded),
            "@@ -1,2 +1,2 @@\n-héllo\r\n+你好\r\n 🐢\n\\ No newline at end of file\n"
        );
    }
    #[test]
    fn empty_sides_keep_valid_zero_count_headers() {
        for (old, new, patch_text, expected) in [
            (
                "",
                "added",
                "@@ -0,0 +1 @@\n+added\n\\ No newline at end of file\n",
                "@@ -0,0 +1,1 @@\n+added\n\\ No newline at end of file\n",
            ),
            (
                "removed",
                "",
                "@@ -1 +0,0 @@\n-removed\n\\ No newline at end of file\n",
                "@@ -1,1 +0,0 @@\n-removed\n\\ No newline at end of file\n",
            ),
        ] {
            let original = content(old, new, patch_text);
            let expanded = prepare(
                &original,
                Options {
                    context: 12,
                    ..Options::default()
                },
                || Ok(()),
            )
            .unwrap();
            assert_eq!(patch(&expanded), expected);
        }
    }
    #[test]
    fn cancelled_and_out_of_budget_review_never_returns_partial_content() {
        let original = content("old\n", "new\n", "@@ -1 +1 @@\n-old\n+new\n");
        let visits = std::cell::Cell::new(0);
        let result = prepare(
            &original,
            Options {
                context: 12,
                ..Options::default()
            },
            || {
                visits.set(visits.get() + 1);
                ensure!(visits.get() < 3, "Cancelled");
                Ok(())
            },
        );
        assert!(result.err().unwrap().to_string().contains("Cancelled"));
        assert!(
            prepare(
                &original,
                Options {
                    context: usize::MAX,
                    ..Options::default()
                },
                || Ok(())
            )
            .is_err()
        );
        let large = content(&"\n".repeat(MAX_REVIEW_ROWS + 1), "", "");
        assert!(
            prepare(
                &large,
                Options {
                    context: 12,
                    ..Options::default()
                },
                || Ok(())
            )
            .err()
            .unwrap()
            .to_string()
            .contains("100,000")
        );
    }
}
