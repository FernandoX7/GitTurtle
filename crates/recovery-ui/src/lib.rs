//! Stash browser, recovery confirmation forms, reflog browser, tag dialogs,
//! and rewritten-series review UI.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod branch_actions;
pub mod commit_message;
pub mod host;
pub mod interactive_rebase;
pub mod recovery;
pub mod reflog;
pub mod rewrite_review;
pub mod tags;
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

pub use host::{
    DialogRefusing, FailureCallback, LfsDownloadHostStatus, PublicationCheckStarted, RecoveryHost,
    ReopenCallback, ReviewContent, ReviewWorker, ReviewingCallback, dialog_refusal,
    dialog_refusing, display_remote_url,
};

#[cfg(test)]
pub(crate) mod test_a11y {
    use gpui_kit::accesskit::{Live, Rect, Role, TreeUpdate};

    #[derive(Debug)]
    #[expect(
        dead_code,
        reason = "Shared AccessKit inspection struct used across recovery-ui test suites"
    )]
    pub(crate) struct Reachable {
        pub role: Role,
        pub label: Option<String>,
        pub name: Option<String>,
        pub bounds: Option<Rect>,
        pub clip: Option<Rect>,
        pub live: Live,
    }

    pub(crate) fn reachable(update: TreeUpdate) -> Vec<Reachable> {
        use accesskit_consumer::{Node, Tree, common_filter};
        fn walk(node: Node<'_>, clip: Option<Rect>, found: &mut Vec<Reachable>) {
            found.push(Reachable {
                role: node.role(),
                label: node.label(),
                name: if node.label_comes_from_value() {
                    node.value()
                } else {
                    node.label()
                },
                bounds: node.bounding_box(),
                clip,
                live: node.live(),
            });
            let clip = if node.clips_children() {
                node.bounding_box()
            } else {
                clip
            };
            for child in node.filtered_children(common_filter) {
                walk(child, clip, found);
            }
        }
        let tree = Tree::new(update, true);
        let mut found = Vec::new();
        walk(tree.state().root(), None, &mut found);
        found
    }
}

#[cfg(test)]
mod commit_message_tests;
#[cfg(test)]
mod interactive_rebase_tests;
#[cfg(test)]
mod recovery_tests;
#[cfg(test)]
mod reflog_tests;
#[cfg(test)]
mod rewrite_review_tests;
#[cfg(test)]
mod tags_tests;
