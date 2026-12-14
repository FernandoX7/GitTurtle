//! Text comparison and editor decoration helpers re-exported from
//! `gitturtle_diff_ui`, plus worker-level test fixture helpers.

pub use gitturtle_diff_ui::text::*;

/// A prepared text comparison whose unified patch has additions, removals and context, as
/// the worker hands it to Compare, recovery and rewrite review.
#[cfg(any(test, feature = "test-support"))]
pub fn decorated_patch_content() -> crate::worker::Content {
    use std::sync::Arc;

    let patch = "diff --git a/notes.txt b/notes.txt\n--- a/notes.txt\n+++ b/notes.txt\n\
                 @@ -1,3 +1,3 @@\n context\n-old line\n+new line\n tail\n"
        .to_owned();
    let old = "context\nold line\ntail\n".to_owned();
    let new = "context\nnew line\ntail\n".to_owned();
    let presentation = Arc::new(PatchPresentation::prepare(&patch));
    let split = Some(Arc::new(
        gitturtle_diff_model::split_diff::SplitPresentation::prepare(&old, &new, &presentation),
    ));
    crate::worker::Content::Text {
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
        partial: None,
        partial_unavailable: None,
        lfs_missing: [false; 2],
        lfs_failed: [None; 2],
    }
}
