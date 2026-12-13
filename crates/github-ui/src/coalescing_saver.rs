//! Coalesce typing into one accepted preference job. The job owns pending
//! snapshots, so navigation or a dropped UI reply cannot discard a draft save.

use anyhow::Result;
use futures::channel::oneshot;
use gitturtle_ui::operations::SerialExecutor;
use std::{
    collections::HashMap,
    hash::Hash,
    sync::{Arc, Mutex},
};

struct Pending<K, V> {
    drafts: HashMap<K, V>,
    scheduled: bool,
}

pub(crate) struct CoalescingSaver<K, V> {
    pending: Arc<Mutex<Pending<K, V>>>,
}

impl<K, V> Default for CoalescingSaver<K, V> {
    fn default() -> Self {
        Self {
            pending: Arc::new(Mutex::new(Pending {
                drafts: HashMap::new(),
                scheduled: false,
            })),
        }
    }
}

impl<K: Clone + Eq + Hash + Send + 'static, V: Clone + Send + 'static> CoalescingSaver<K, V> {
    pub(crate) fn is_pending(&self) -> bool {
        let pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
        pending.scheduled || !pending.drafts.is_empty()
    }

    /// Re-queues already buffered entries when no worker job is currently
    /// running (such as after a bounded-queue `Busy` refusal waiting on
    /// `REFUSED_SAVE_RETRY`), without inserting a new snapshot.
    pub(crate) fn flush_pending_with(
        &self,
        executor: &SerialExecutor,
        save: impl FnMut(&HashMap<K, V>) -> Result<()> + Send + 'static,
    ) -> Option<oneshot::Receiver<Result<()>>> {
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            if pending.scheduled || pending.drafts.is_empty() {
                return None;
            }
            pending.scheduled = true;
        }
        let scheduled = Scheduled {
            pending: Arc::clone(&self.pending),
            active: true,
        };
        Some(executor.submit(move || scheduled.save(save)))
    }

    pub(crate) fn queue_with(
        &self,
        executor: &SerialExecutor,
        worktree: K,
        draft: V,
        save: impl FnMut(&HashMap<K, V>) -> Result<()> + Send + 'static,
    ) -> Option<oneshot::Receiver<Result<()>>> {
        {
            let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
            pending.drafts.insert(worktree, draft);
            if pending.scheduled {
                return None;
            }
            pending.scheduled = true;
        }
        let scheduled = Scheduled {
            pending: Arc::clone(&self.pending),
            active: true,
        };
        // Calling a method captures the complete guard. Disjoint field capture
        // would otherwise leave its Drop on the submitting thread.
        Some(executor.submit(move || scheduled.save(save)))
    }
}

/// Also runs if the bounded executor rejects the job before executing it.
/// Retain unsaved snapshots and allow the next explicit retry/edit to save.
struct Scheduled<K, V> {
    pending: Arc<Mutex<Pending<K, V>>>,
    active: bool,
}

impl<K: Eq + Hash, V> Scheduled<K, V> {
    fn save(mut self, mut save: impl FnMut(&HashMap<K, V>) -> Result<()>) -> Result<()> {
        loop {
            let batch = {
                let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                if pending.drafts.is_empty() {
                    // Reset under the same lock that observed an empty queue.
                    // A concurrent edit will start another job.
                    pending.scheduled = false;
                    self.active = false;
                    return Ok(());
                }
                std::mem::take(&mut pending.drafts)
            };
            if let Err(error) = save(&batch) {
                let mut pending = self.pending.lock().unwrap_or_else(|e| e.into_inner());
                for (path, draft) in batch {
                    // An edit made during the failed save takes priority.
                    pending.drafts.entry(path).or_insert(draft);
                }
                pending.scheduled = false;
                self.active = false;
                return Err(error);
            }
        }
    }
}

impl<K, V> Drop for Scheduled<K, V> {
    fn drop(&mut self) {
        if self.active {
            self.pending
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .scheduled = false;
        }
    }
}
