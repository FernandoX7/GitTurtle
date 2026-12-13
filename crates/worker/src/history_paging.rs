//! Bounded ordinary-history windows over one captured, incremental traversal.
use crate::{graph, worker};
use gitturtle_core::Commit;

pub const PAGE_SIZE: usize = 500;
const MAX_WINDOW_ROWS: usize = 5_000;
const MAX_WINDOW_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone, Default)]
pub struct State {
    pub scope: Option<gitturtle_core::HistoryScope>,
    pub offset: usize,
    pub next_offset: Option<usize>,
    /// The scope of the page read under way where it is not `scope`, as a
    /// restore's saved scope is: the window takes it with that page's rows
    /// as they land (`receive_history_page`), so a page refused or failed
    /// leaves paging as it was. Pinned as the page was asked for, a scope
    /// whose page never came stayed under the snapshot's rows, and Older
    /// then continued it there. Each page read sets it after
    /// `GitTurtle::request`, which ends any earlier read's, and only that
    /// read's landing page takes it, so a page compares only its own read's
    /// scope. A read that replaces it, fails or is dropped (`request`), and
    /// a search or another tab that takes paging over meanwhile
    /// ([`Self::take_settled`]), clear it; a read ended otherwise, by
    /// `invalidate_read` or a bare generation bump, leaves it set until the
    /// next page read sets it again, harmless, as no page of that read
    /// lands.
    pub reading: Option<gitturtle_core::HistoryScope>,
}

impl State {
    pub fn from_snapshot(snapshot: &worker::Snapshot) -> Self {
        Self {
            scope: Some(snapshot.history_scope.clone()),
            offset: snapshot.history_offset,
            next_offset: snapshot.history_next_offset,
            reading: None,
        }
    }

    /// Ends the page read under way's claim on the window, as that read
    /// ends without its rows.
    pub fn end_read(&mut self) {
        self.reading = None;
    }

    /// Paging as a search or a tab left takes it over, without the page read
    /// under way, whose reply then never lands.
    pub fn take_settled(&mut self) -> Self {
        let mut taken = std::mem::take(self);
        taken.end_read();
        taken
    }

    pub fn is_deep(&self, rows: usize) -> bool {
        self.offset > 0 || rows > PAGE_SIZE
    }
}

/// One retained inspector commit is outside the ordinary virtualized window;
/// it is not a hidden row in that window's continuous ancestry. Search results
/// remain discontinuous even when all of their returned matches are visible.
pub fn graph_is_filtered(
    commit_count: usize,
    visible_count: usize,
    retained_commit: Option<usize>,
    search_active: bool,
) -> bool {
    let retained = usize::from(retained_commit.is_some_and(|index| index < commit_count));
    search_active || visible_count != commit_count - retained
}

pub fn fits_window(
    current_rows: usize,
    current_bytes: usize,
    page_rows: usize,
    page_bytes: usize,
) -> bool {
    current_rows.saturating_add(page_rows) <= MAX_WINDOW_ROWS
        && current_bytes.saturating_add(page_bytes) <= MAX_WINDOW_BYTES
}

pub fn retained_bytes(commits: &[Commit], graph: &[graph::GraphRow]) -> usize {
    commits.iter().map(Commit::history_bytes).sum::<usize>()
        + graph
            .iter()
            .map(|row| {
                std::mem::size_of::<graph::GraphRow>()
                    + row.edges.len() * std::mem::size_of::<graph::Edge>()
            })
            .sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[::core::prelude::v1::test]
    fn deep_window_retains_ancestry_edges_with_selection_outside_visible_rows() {
        let commits = (0..6001)
            .map(|index| Commit {
                oid: format!("commit-{index}"),
                parents: if index < 6000 {
                    vec![format!("commit-{}", index + 1)]
                } else {
                    vec![]
                },
                author: String::new(),
                timestamp: 0,
                subject: String::new(),
                body: String::new(),
            })
            .collect::<Vec<_>>();
        let selected = commits[0].clone();
        let mut cursor = graph::GraphCursor::default();
        let mut visible_commits = Vec::new();
        let mut rows = Vec::new();
        let mut offset = 0;
        for (page, chunk) in commits[..6000].chunks(PAGE_SIZE).enumerate() {
            let (prepared, hidden) = cursor
                .append(chunk, 128, 1_000_000, || Ok::<_, ()>(()))
                .unwrap();
            assert!(!hidden);
            if !fits_window(
                visible_commits.len(),
                retained_bytes(&visible_commits, &rows),
                chunk.len(),
                retained_bytes(chunk, &prepared),
            ) {
                visible_commits.clear();
                rows.clear();
                offset = page * PAGE_SIZE;
            }
            visible_commits.extend_from_slice(chunk);
            rows.extend(prepared);
        }
        assert_eq!(offset, 5000);
        assert_eq!(visible_commits.len(), 1000);
        assert!(rows.iter().all(|row| row.incoming && !row.edges.is_empty()));
        let visible_count = visible_commits.len();
        let retained_commit = Some(visible_count);
        visible_commits.push(selected);
        rows.push(graph::GraphRow::default());
        assert!(!graph_is_filtered(
            visible_commits.len(),
            visible_count,
            retained_commit,
            false
        ));
        assert!(graph_is_filtered(
            visible_commits.len(),
            visible_count - 1,
            retained_commit,
            false
        ));
        assert_eq!(
            rows[..visible_count]
                .iter()
                .map(|row| row.edges.len())
                .sum::<usize>(),
            1000
        );
    }

    #[::core::prelude::v1::test]
    fn search_and_other_missing_rows_remain_discontinuous() {
        assert!(graph_is_filtered(500, 500, None, true));
        assert!(graph_is_filtered(501, 500, Some(500), true));
        assert!(graph_is_filtered(501, 499, Some(500), false));
        assert!(graph_is_filtered(501, 500, Some(999), false));
        assert!(!graph_is_filtered(500, 500, None, false));
        assert!(!graph_is_filtered(0, 0, Some(0), false));
    }

    #[::core::prelude::v1::test]
    fn window_can_continue_at_arbitrary_depth_and_bounds_rows_and_bytes_independently() {
        assert!(fits_window(4500, 1024, 500, 1024));
        assert!(!fits_window(5000, 1024, 1, 1024));
        assert!(!fits_window(1, MAX_WINDOW_BYTES - 1, 1, 2));
        let deep = State {
            offset: 100_000,
            next_offset: Some(100_500),
            ..State::default()
        };
        assert!(deep.is_deep(500));
        assert_eq!(deep.next_offset, Some(100_500));
    }
}
