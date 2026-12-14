//! Host paging actions for [`gitturtle_worker::history_paging`].

use crate::*;
pub use gitturtle_worker::history_paging::*;

impl GitTurtle {
    /// Reads the ordinary-history page at `offset` in the window's scope.
    /// Returns whether it asked for it: refused while a read, a search or a
    /// write runs, or with no repository or captured scope.
    pub(super) fn request_history_page(
        &mut self,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.read_history_page(None, offset, window, cx)
    }

    /// Reads the page at `offset` in `scope`, a restore's saved scope, which
    /// the window takes only with the page's rows: refused as
    /// [`Self::request_history_page`] is, or failed, the page leaves paging
    /// on the scope the window shows, and a cold tab's restore then ends
    /// (`finish_tab_snapshot`).
    pub(super) fn request_history_page_in(
        &mut self,
        scope: gitturtle_core::HistoryScope,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        self.read_history_page(Some(scope), offset, window, cx)
    }

    fn read_history_page(
        &mut self,
        reading: Option<gitturtle_core::HistoryScope>,
        offset: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.loading.is_some() || self.history_search_active() || self.operation_busy.is_some() {
            return false;
        }
        let Some(repo) = self.repository.clone() else {
            return false;
        };
        let Some(scope) = reading
            .clone()
            .or_else(|| self.history_paging.scope.clone())
        else {
            return false;
        };
        self.interaction_started = Some(Instant::now());
        self.request(
            Job::HistoryPage {
                repo,
                scope,
                offset,
                limit: PAGE_SIZE,
            },
            "Reading older history…",
            window,
            cx,
        );
        // After `request`, which ends any earlier read's.
        self.history_paging.reading = reading;
        true
    }

    pub(super) fn receive_history_page(
        &mut self,
        result: worker::HistoryPageResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let reading = self.history_paging.reading.take();
        if self.history_search_active() {
            // A search the person started meanwhile ends a cold tab's restore
            // waiting for this page, as a read that replaces it does, and
            // History's search asked for before it goes with it
            // (`end_replaced_restore`). Defensive: `history_query_changed`
            // ends the restore before it sets the search's progress, and
            // replies are generation-checked, so no read reaches this.
            if self.repository_tabs.restoring.take().is_some() {
                self.repository_tabs.drop_pending_search();
            }
            return;
        }
        let worker::HistoryPageResult {
            page,
            graph,
            graph_notice,
            elapsed,
        } = result;
        if page.commits.is_empty() {
            let end = page.offset;
            if reading.is_none() && Some(end) == self.history_paging.next_offset {
                self.history_paging.next_offset = None;
                self.status = "Reached the end of this captured history".into();
                self.end_restore_in_history(window, cx);
                return;
            }
            // The page asked for lies past its history's end, `end`, as a
            // restored tab's saved page does where a fetch at a shallower
            // depth cut that history since: the last page's worth of rows up
            // to the end shows in its place, in the same scope, and a
            // restore goes on from it to its saved selection. Shown as it
            // came, the empty page emptied History's window.
            if end > 0 && self.read_history_page(reading, end.saturating_sub(PAGE_SIZE), window, cx)
            {
                return;
            }
            // A scope with no commits, or that page refused: paging stays as
            // it was, and a restore ends in History. Left set, a restore
            // waited for a page that never came, and held History's search
            // asked for meanwhile.
            self.end_restore_in_history(window, cx);
            return;
        }
        // A page in another scope, as a restore's saved one, replaces the
        // window whatever its offset: appended where its offset continued the
        // snapshot's rows, it joined two histories, skipping or repeating
        // commits at the seam, and Older went on in the saved scope.
        let same_scope = reading
            .as_ref()
            .is_none_or(|scope| self.history_paging.scope.as_ref() == Some(scope));
        if let Some(scope) = reading {
            self.history_paging.scope = Some(scope);
        }
        let selected = self
            .selected_commit
            .and_then(|index| self.commits.get(index))
            .cloned();
        if let Some(index) = self.automatic.retained_commit.take()
            && index < self.commits.len()
        {
            self.commits.remove(index);
            if index < self.graph.len() {
                self.graph.remove(index);
            }
        }
        let append = same_scope
            && page.offset
                == self
                    .history_paging
                    .offset
                    .saturating_add(self.commits.len())
            && fits_window(
                self.commits.len(),
                retained_bytes(&self.commits, &self.graph),
                page.commits.len(),
                retained_bytes(&page.commits, &graph),
            );
        if append {
            self.commits.extend(page.commits);
            self.graph.extend(graph);
        } else {
            self.commits = page.commits;
            self.graph = graph;
            self.history_paging.offset = page.offset;
        }
        self.history_paging.next_offset = page.next_offset;
        self.graph_notice = graph_notice;
        if self.graph_notice.is_some() {
            for row in &mut self.graph {
                *row = graph::GraphRow {
                    width: 1,
                    ..Default::default()
                };
            }
        }
        self.graph_lanes = self.graph.iter().map(|row| row.width).max().unwrap_or(1);
        self.selected_commit = selected.as_ref().and_then(|selected| {
            self.commits
                .iter()
                .position(|commit| commit.oid == selected.oid)
        });
        self.trace_frame("history_page_frame_ms", window, cx);
        if self.repository_tabs.restoring.is_some() {
            self.restore_tab_selection(window, cx);
            return;
        }
        if self.selected_commit.is_none()
            && let Some(selected) = selected
        {
            // Inspector/Compare identity survives window eviction. One selected
            // commit remains outside the virtualized list, as on quiet refresh.
            self.selected_commit = Some(self.commits.len());
            self.automatic.retained_commit = self.selected_commit;
            self.commits.push(selected);
            self.graph.push(graph::GraphRow::default());
        }
        self.filter_history_retaining_scroll(cx);
        if !append {
            self.history_scroll.scroll_to_item(0, ScrollStrategy::Top);
        }
        self.status = format!(
            "History rows {}–{} · {:.1} ms · captured snapshot{}",
            self.history_paging.offset + usize::from(!self.visible.is_empty()),
            self.history_paging.offset + self.visible.len(),
            elapsed.as_secs_f64() * 1000.,
            if self.automatic.retained_commit.is_some() {
                " · selected comparison retained"
            } else {
                ""
            }
        );
        if self.selected_commit.is_none()
            && let Some(index) = self.visible.first().copied()
        {
            self.select_commit(index, window, cx);
        }
    }
}
