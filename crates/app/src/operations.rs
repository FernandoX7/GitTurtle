//! Explicit operations survive UI selection changes. They are serialized and
//! never enter the replaceable history/preview queue.
use anyhow::{Result, anyhow};
use futures::channel::oneshot;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::{Arc, Condvar, LazyLock, Mutex, PoisonError, mpsc},
    time::{Duration, Instant},
};

type Operation = Box<dyn FnOnce(Admission) + Send>;

/// What a [`SerialExecutor`] did with a job.
#[derive(Clone, Copy)]
enum Admission {
    Accepted,
    /// The bounded queue had no room: the thread is alive and behind.
    Busy,
    /// The process-wide update shutdown gate is draining active writes.
    Draining,
    /// The thread has stopped, so no later attempt can be accepted either.
    Stopped,
}

const REFUSED: &str =
    "Background executor is busy or unavailable. Try again after the current operation finishes.";

pub(crate) const DRAINING_REFUSED: &str = "Finishing active work before restarting to update…";

/// Error returned by a write executor when [`UpdateShutdownGate`] is draining
/// active Git or GitHub writes before restarting or quitting for an update.
#[derive(Debug)]
pub(crate) struct Draining;

impl std::fmt::Display for Draining {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(DRAINING_REFUSED)
    }
}

impl std::error::Error for Draining {}

/// Outcome of waiting for active write operations to finish under [`UpdateShutdownGate`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DrainOutcome {
    /// All accepted writes completed while the gate remained latched.
    Drained,
    /// The gate was reopened (update aborted or cancelled) before draining finished.
    Aborted,
    /// The optional timeout expired while writes were still in progress.
    TimedOut,
}

struct GateInner {
    draining: bool,
    pending_writes: usize,
}

/// Process-wide write-draining gate shared by all repository write executors.
///
/// Latching [`Self::latch_draining`] atomically blocks new `submit` /
/// `submit_controlled` jobs on every registered write executor (including newly
/// opened windows) while keeping non-write executors such as
/// `shared_preferences_writer` open so drafts, sessions, activity, and window
/// geometry can flush cleanly. On Linux x86-64/AArch64 it also stops confined
/// helper spawns (`pdf_helper`, `image_helper`, `mesh_helper`).
pub(crate) struct UpdateShutdownGate {
    inner: Mutex<GateInner>,
    changed: Condvar,
    sync_linux_helpers: bool,
}

struct WriteGuard {
    gate: Arc<UpdateShutdownGate>,
}

impl Drop for WriteGuard {
    fn drop(&mut self) {
        let mut inner = self
            .gate
            .inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        inner.pending_writes = inner.pending_writes.saturating_sub(1);
        if inner.pending_writes == 0 {
            self.gate.changed.notify_all();
        }
    }
}

impl UpdateShutdownGate {
    fn new_with_helpers(sync_linux_helpers: bool) -> Arc<Self> {
        Arc::new(Self {
            inner: Mutex::new(GateInner {
                draining: false,
                pending_writes: 0,
            }),
            changed: Condvar::new(),
            sync_linux_helpers,
        })
    }

    #[cfg(test)]
    pub(crate) fn isolated_for_test() -> Arc<Self> {
        Self::new_with_helpers(false)
    }

    /// Unconditionally transition to draining mode. Idempotent.
    pub(crate) fn latch_draining(&self) {
        {
            let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
            inner.draining = true;
            self.changed.notify_all();
        }
        if self.sync_linux_helpers {
            sync_confined_helpers_draining(true);
        }
    }

    /// Reopen the gate after an aborted, cancelled, or failed update attempt so
    /// write executors are never permanently locked out.
    pub(crate) fn reopen(&self) {
        if self.sync_linux_helpers {
            sync_confined_helpers_draining(false);
        }
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        inner.draining = false;
        self.changed.notify_all();
    }

    pub(crate) fn is_draining(&self) -> bool {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .draining
    }

    pub(crate) fn syncs_linux_helpers(&self) -> bool {
        self.sync_linux_helpers
    }

    pub(crate) fn pending_writes(&self) -> usize {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .pending_writes
    }

    /// Wait off the UI thread until all accepted writes finish, the gate is
    /// reopened, or `timeout` (when `Some`) expires.
    pub(crate) fn wait_writes_drained(&self, timeout: Option<Duration>) -> DrainOutcome {
        let deadline = timeout.map(|limit| Instant::now() + limit);
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if !inner.draining {
                return DrainOutcome::Aborted;
            }
            if inner.pending_writes == 0 {
                return DrainOutcome::Drained;
            }
            match deadline {
                Some(limit) => {
                    let Some(remaining) = limit.checked_duration_since(Instant::now()) else {
                        return DrainOutcome::TimedOut;
                    };
                    if remaining.is_zero() {
                        return DrainOutcome::TimedOut;
                    }
                    let (guard, result) = self
                        .changed
                        .wait_timeout(inner, remaining)
                        .unwrap_or_else(PoisonError::into_inner);
                    inner = guard;
                    if result.timed_out() && inner.draining && inner.pending_writes > 0 {
                        return DrainOutcome::TimedOut;
                    }
                }
                None => {
                    inner = self
                        .changed
                        .wait(inner)
                        .unwrap_or_else(PoisonError::into_inner);
                }
            }
        }
    }

    fn try_admit_write(self: &Arc<Self>) -> Option<WriteGuard> {
        let mut inner = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if inner.draining {
            return None;
        }
        inner.pending_writes = inner.pending_writes.saturating_add(1);
        Some(WriteGuard {
            gate: Arc::clone(self),
        })
    }
}

pub(crate) fn global_shutdown_gate() -> &'static Arc<UpdateShutdownGate> {
    static GATE: LazyLock<Arc<UpdateShutdownGate>> =
        LazyLock::new(|| UpdateShutdownGate::new_with_helpers(true));
    &GATE
}

fn sync_confined_helpers_draining(draining: bool) {
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    crate::pdf_helper::set_helpers_draining(draining);
    #[cfg(not(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )))]
    let _ = draining;
}

struct ExecutorActivity {
    state: Mutex<(usize, bool)>,
    idle: Condvar,
}

impl ExecutorActivity {
    fn new(stopped: bool) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new((0, stopped)),
            idle: Condvar::new(),
        })
    }

    fn acquire(self: &Arc<Self>) -> ActivityGuard {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.0 = state.0.saturating_add(1);
        ActivityGuard {
            activity: Arc::clone(self),
        }
    }

    fn mark_stopped(&self) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        state.1 = true;
        self.idle.notify_all();
    }

    fn pending_count(&self) -> usize {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).0
    }

    fn wait_idle_within(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if state.0 == 0 || state.1 {
                return state.0 == 0;
            }
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                return false;
            };
            if remaining.is_zero() {
                return false;
            }
            let (guard, result) = self
                .idle
                .wait_timeout(state, remaining)
                .unwrap_or_else(PoisonError::into_inner);
            state = guard;
            if result.timed_out() && state.0 > 0 {
                return false;
            }
        }
    }
}

struct ActivityGuard {
    activity: Arc<ExecutorActivity>,
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        let mut state = self
            .activity
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        state.0 = state.0.saturating_sub(1);
        if state.0 == 0 {
            self.activity.idle.notify_all();
        }
    }
}

/// The error of a job refused because the bounded queue had no room. A save
/// the person did not ask for tells it apart with `error.is::<Busy>()` and
/// asks again ([`crate::workspace::REFUSED_SAVE_RETRY`]) rather than report
/// a writer that is merely behind.
#[derive(Debug)]
pub(crate) struct Busy;

impl std::fmt::Display for Busy {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(REFUSED)
    }
}

impl std::error::Error for Busy {}

/// Reads waiting in a [`SerialExecutor`]'s queue, at most one for each key,
/// which a newer request for the same key takes over while they still wait
/// ([`SerialExecutor::submit_read_once`]).
pub(crate) struct WaitingReads<K, T> {
    waiting: Vec<(K, Arc<Mutex<Reply<T>>>)>,
}

impl<K, T> Default for WaitingReads<K, T> {
    fn default() -> Self {
        Self {
            waiting: Vec::new(),
        }
    }
}

/// A read of [`WaitingReads`].
type Read<T> = Box<dyn FnOnce() -> Result<T> + Send>;

/// Where a read of [`WaitingReads`] answers, and what it runs: the latest
/// request's reply and read while it waits in the queue, and nothing more
/// once it has started.
enum Reply<T> {
    Waiting(oneshot::Sender<Result<T>>, Read<T>),
    Started,
}

fn lock<T>(reply: &Mutex<Reply<T>>) -> std::sync::MutexGuard<'_, Reply<T>> {
    reply.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The name of the one thread that drops what [`drop_aside`] is handed.
const DROPPER: &str = "gitturtle-dropper";

/// What [`drop_aside`] drops.
type Unwanted = Box<dyn Send>;

/// Drops `unwanted` on one process-wide thread that does nothing else, in
/// the order it is handed, each inside `catch_unwind` so that a panicking
/// `Drop` cannot end it; the caller hands it over and goes on, waiting for
/// nothing. A read a take-over replaced can hold the last clone of a
/// repository's handle, whose drop stops that handle's `cat-file` process,
/// waits for it and joins its threads ([`SerialExecutor::submit_read_once`]):
/// that must run neither on the UI thread nor under a slot's lock, nor wait
/// for the read it was replaced in, which a read that never ends ahead of
/// it may keep from ever running. Where no thread could be started for it,
/// `unwanted` drops here.
fn drop_aside(unwanted: Unwanted) {
    static DROPPER_QUEUE: std::sync::LazyLock<Option<mpsc::Sender<Unwanted>>> =
        std::sync::LazyLock::new(|| {
            let (sender, received) = mpsc::channel::<Unwanted>();
            std::thread::Builder::new()
                .name(DROPPER.into())
                .spawn(move || {
                    for unwanted in received {
                        let _ = catch_unwind(AssertUnwindSafe(move || drop(unwanted)));
                    }
                })
                .ok()
                .map(|_| sender)
        });
    if let Some(queue) = &*DROPPER_QUEUE {
        let _ = queue.send(unwanted);
    }
}

/// How long a test waits on a thread of the app's own, an executor answering
/// ([`SerialExecutor::drain`]) or the repository reader going idle
/// (`Worker::wait_idle`), before it fails rather than hangs: a job that never
/// answers, or one the test itself holds, once stopped the test for good.
/// [`TEST_WAIT_FLOOR`], or longer where `GITTURTLE_TEST_WAIT_SECS` asks for
/// more, as a slow or heavily loaded host may; never shorter.
#[cfg(test)]
pub(crate) fn test_wait() -> std::time::Duration {
    test_wait_from(std::env::var("GITTURTLE_TEST_WAIT_SECS").ok().as_deref())
}

/// The shortest [`test_wait`]: the variable can only raise it, so a run
/// cannot turn a slow answer into a failure.
#[cfg(test)]
const TEST_WAIT_FLOOR: std::time::Duration = std::time::Duration::from_secs(30);

/// [`test_wait`] for the variable's value, if set: whole seconds above the
/// floor raise it; anything else leaves the floor.
#[cfg(test)]
fn test_wait_from(seconds: Option<&str>) -> std::time::Duration {
    seconds
        .and_then(|seconds| seconds.trim().parse::<u64>().ok())
        .map(std::time::Duration::from_secs)
        .map_or(TEST_WAIT_FLOOR, |asked| asked.max(TEST_WAIT_FLOOR))
}

/// Keep outcome ownership tied to the last successfully resolved worktree,
/// rather than the requested path (which may be an alias or fail to open).
#[derive(Default)]
pub(super) struct RepositoryOutcomes {
    repository: Option<PathBuf>,
}

pub(super) struct OpeningOutcomes {
    repository: Option<PathBuf>,
    error: Option<crate::views::OperationFailure>,
    notice: Option<String>,
}

impl RepositoryOutcomes {
    pub(super) fn begin_open(
        &self,
        error: &Option<crate::views::OperationFailure>,
        notice: &Option<String>,
    ) -> OpeningOutcomes {
        OpeningOutcomes {
            repository: self.repository.clone(),
            error: error.clone(),
            notice: notice.clone(),
        }
    }

    /// Apply only with a successful, generation-accepted repository snapshot.
    /// Create/Clone can publish their new notice after dispatching Open, so an
    /// outcome that replaced the captured one must survive this completion.
    pub(super) fn opened(
        &mut self,
        repository: &Path,
        opening: OpeningOutcomes,
        error: &mut Option<crate::views::OperationFailure>,
        notice: &mut Option<String>,
    ) {
        if opening.repository.as_deref() != Some(repository) {
            if *error == opening.error {
                *error = None;
            }
            if *notice == opening.notice {
                *notice = None;
            }
        }
        self.repository = Some(repository.to_owned());
    }
}

#[derive(Clone)]
pub struct SerialExecutor {
    sender: mpsc::SyncSender<Operation>,
    /// Production active + queued job counter without consuming a channel slot.
    activity: Arc<ExecutorActivity>,
    /// Set on repository write executors so [`UpdateShutdownGate::Draining`]
    /// atomically rejects new writes and tracks in-flight ones across windows.
    write_gate: Option<Arc<UpdateShutdownGate>>,
    /// The thread's name, which a test's failed wait reports.
    #[cfg(test)]
    name: String,
    /// Test-only wakeup notified whenever a queued job is dequeued or the
    /// worker stops, replacing 1 ms polling in [`Self::queue_within`].
    #[cfg(test)]
    space: Arc<(Mutex<(u64, bool)>, std::sync::Condvar)>,
}

/// Keeps a [`SerialExecutor`] held until it drops ([`SerialExecutor::hold`]).
#[cfg(test)]
#[must_use = "the executor is released as soon as the guard drops"]
pub struct Held {
    _release: mpsc::Sender<()>,
}

impl SerialExecutor {
    pub fn new(name: &str) -> Self {
        Self::new_with_gate(name, None)
    }

    /// Create a serialized repository write executor participating in the
    /// process-wide [`UpdateShutdownGate`]. Preference writers use [`Self::new`]
    /// so drafts and sessions keep flushing while updates drain.
    pub(crate) fn new_write(name: &str) -> Self {
        Self::new_with_gate(name, Some(Arc::clone(global_shutdown_gate())))
    }

    #[cfg(test)]
    pub(crate) fn new_write_with_gate(name: &str, gate: Arc<UpdateShutdownGate>) -> Self {
        Self::new_with_gate(name, Some(gate))
    }

    fn new_with_gate(name: &str, write_gate: Option<Arc<UpdateShutdownGate>>) -> Self {
        let (sender, receiver) = mpsc::sync_channel::<Operation>(8);
        let activity = ExecutorActivity::new(false);
        let worker_activity = Arc::clone(&activity);
        #[cfg(test)]
        let test_settings = crate::preferences::test_settings_directory();
        #[cfg(test)]
        let space = Arc::new((Mutex::new((0u64, false)), std::sync::Condvar::new()));
        #[cfg(test)]
        let worker_space = Arc::clone(&space);
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                // The worker retains this test's storage until accepted jobs
                // drain, even if the owner test thread has already exited.
                #[cfg(test)]
                crate::preferences::inherit_test_settings_directory(test_settings);
                for operation in receiver {
                    #[cfg(test)]
                    {
                        let mut guard = worker_space
                            .0
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner);
                        guard.0 = guard.0.wrapping_add(1);
                        worker_space.1.notify_all();
                    }
                    operation(Admission::Accepted);
                }
                worker_activity.mark_stopped();
                #[cfg(test)]
                {
                    let mut guard = worker_space
                        .0
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner);
                    guard.1 = true;
                    worker_space.1.notify_all();
                }
            });
        if spawned.is_err() {
            activity.mark_stopped();
        }
        Self {
            sender,
            activity,
            write_gate,
            #[cfg(test)]
            name: name.into(),
            #[cfg(test)]
            space,
        }
    }

    /// Number of accepted jobs currently queued or executing on this executor.
    pub(crate) fn pending_count(&self) -> usize {
        self.activity.pending_count()
    }

    /// Block off the UI thread until all accepted jobs on this executor finish
    /// or `timeout` expires, without consuming a bounded channel slot.
    pub(crate) fn wait_idle_within(&self, timeout: Duration) -> bool {
        self.activity.wait_idle_within(timeout)
    }

    /// An executor whose thread has stopped, which refuses every job.
    #[cfg(test)]
    pub fn stopped(name: &str) -> Self {
        let (sender, _receiver) = mpsc::sync_channel::<Operation>(8);
        Self {
            sender,
            activity: ExecutorActivity::new(true),
            write_gate: None,
            name: name.into(),
            space: Arc::new((Mutex::new((0, true)), std::sync::Condvar::new())),
        }
    }

    pub fn submit<T: Send + 'static>(
        &self,
        operation: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> oneshot::Receiver<Result<T>> {
        self.submit_impl(operation, false)
    }

    /// Attach explicit cancellation and in-memory askpass to one accepted write.
    pub fn submit_controlled<T: Send + 'static>(
        &self,
        control: gitturtle_core::OperationControl,
        operation: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> oneshot::Receiver<Result<T>> {
        self.submit(move || gitturtle_core::run_controlled(control, operation))
    }

    /// Superseded passive status reads may be skipped before they start. Explicit
    /// writes always use submit() and survive a dropped UI reply.
    pub fn submit_read<T: Send + 'static>(
        &self,
        operation: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> oneshot::Receiver<Result<T>> {
        self.submit_impl(operation, true)
    }

    /// Block until every job submitted before this call has answered. The
    /// queue is FIFO, so a marker queued now runs after all of them.
    /// `run_until_parked` cannot wait for this thread, so a GPUI test drains
    /// first and then settles to handle the replies on its own thread. A job
    /// that has not answered within [`test_wait`], such as one the test
    /// itself holds, fails the test at the caller's line.
    #[cfg(test)]
    #[track_caller]
    pub fn drain(&self) {
        self.drain_within(test_wait());
    }

    /// [`drain`](Self::drain), failing after `limit` rather than
    /// [`test_wait`]. The queue is bounded, so a queue that a held job keeps
    /// full takes no marker either: the wait for room counts too.
    #[cfg(test)]
    #[track_caller]
    pub fn drain_within(&self, limit: std::time::Duration) {
        let deadline = std::time::Instant::now() + limit;
        let (done, drained) = mpsc::channel();
        self.queue_within(
            Box::new(move |_| {
                let _ = done.send(());
            }),
            limit,
            deadline,
            "drain",
        );
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        match drained.recv_timeout(left) {
            Ok(()) => {}
            Err(mpsc::RecvTimeoutError::Timeout) => panic!(
                "the {} executor did not reach the drain within {limit:?}: a job ahead of it never answered or is still held",
                self.name
            ),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                panic!("the {} executor stopped before the drain", self.name)
            }
        }
    }

    /// Holds this executor's thread until the returned guard drops, as a
    /// slow job would: whatever is submitted meanwhile waits behind it. A
    /// GPUI test holds a dialog's read this way to act on its loading row
    /// before the reply lands. Where the queue has no room for the hold
    /// within [`test_wait`], as behind a job the test itself still holds,
    /// it fails the test at the caller's line.
    #[cfg(test)]
    #[track_caller]
    pub fn hold(&self) -> Held {
        self.hold_within(test_wait())
    }

    /// [`hold`](Self::hold), failing after `limit` rather than
    /// [`test_wait`].
    #[cfg(test)]
    #[track_caller]
    pub fn hold_within(&self, limit: std::time::Duration) -> Held {
        let (release, released) = mpsc::channel::<()>();
        self.queue_within(
            Box::new(move |_| {
                // Dropping the guard closes the channel, which ends the wait.
                let _ = released.recv();
            }),
            limit,
            std::time::Instant::now() + limit,
            "hold",
        );
        Held { _release: release }
    }

    /// [`hold`](Self::hold), returning only once the thread has reached the
    /// hold, so that exactly the queue's bound of jobs fits behind it.
    #[cfg(test)]
    #[track_caller]
    pub fn hold_reached(&self) -> Held {
        let limit = test_wait();
        let (release, released) = mpsc::channel::<()>();
        let (reached, at_hold) = mpsc::channel::<()>();
        self.queue_within(
            Box::new(move |_| {
                let _ = reached.send(());
                let _ = released.recv();
            }),
            limit,
            std::time::Instant::now() + limit,
            "hold",
        );
        if at_hold.recv_timeout(limit).is_err() {
            panic!(
                "the {} executor did not reach the hold within {limit:?}: a job ahead of it never answered or is still held",
                self.name
            );
        }
        Held { _release: release }
    }

    /// Queues a test's `job`, named `what`, waiting for room in the bounded
    /// queue until `deadline`. A blocking send waited for good behind a job
    /// the waiting thread itself held, an earlier hold's guard among them.
    #[cfg(test)]
    #[track_caller]
    fn queue_within(
        &self,
        mut job: Operation,
        limit: std::time::Duration,
        deadline: std::time::Instant,
        what: &str,
    ) {
        loop {
            let seen = self
                .space
                .0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .0;
            match self.sender.try_send(job) {
                Ok(()) => return,
                Err(mpsc::TrySendError::Full(refused)) => {
                    let now = std::time::Instant::now();
                    assert!(
                        now < deadline,
                        "the {} executor's queue stayed full for {limit:?}: a job ahead of the {what} never answered or is still held",
                        self.name
                    );
                    job = refused;
                    let guard = self.space.0.lock().unwrap_or_else(PoisonError::into_inner);
                    if guard.0 == seen && !guard.1 {
                        let _ = self
                            .space
                            .1
                            .wait_timeout(guard, deadline.saturating_duration_since(now))
                            .unwrap_or_else(PoisonError::into_inner);
                    }
                }
                Err(mpsc::TrySendError::Disconnected(_)) => {
                    panic!("the {} executor stopped before the {what}", self.name)
                }
            }
        }
    }

    /// [`Self::submit_read`] for a read of `key` that reads what is there
    /// as it runs, so a request made while one for the same key still
    /// waits in the queue takes over that read's slot instead of queuing
    /// behind it: the read that runs there is the request's own
    /// `operation`, and the earlier request's reply is dropped, as replacing
    /// its task drops it. The earlier operation kept what it was built with,
    /// the shown status read the handle of a repository replaced since,
    /// whose label the newer request's reply then carried. It comes out of
    /// the slot under its lock and, the lock let go, goes unrun to
    /// [`drop_aside`]. Holding the last clone of a repository's handle, its
    /// drop stops that handle's `cat-file` process, waits for it and joins
    /// its threads: dropped in place, on the UI thread under the lock, it
    /// held the executor reaching the read too, and kept beside the read
    /// until that ran, which a read that never ends ahead of it may never
    /// let happen, each take-over kept one more such process alive. A job
    /// of its own on the executor to drop each would take the slots the
    /// take-over keeps free, and wait behind that read too. However often
    /// it is asked for meanwhile, `key` keeps at most one slot of the
    /// bounded queue. A read that has started, which may have read before
    /// the request, is not taken over: the request queues a read of its
    /// own. Changes' status read is one
    /// (`GitTurtle::refresh_worktree`): each Refresh behind a read that
    /// never ends once queued another, each keeping its slot though the next
    /// dropped its reply, until one was refused as busy and Changes lost its
    /// rows.
    pub fn submit_read_once<K: PartialEq, T: Send + 'static>(
        &self,
        waiting: &mut WaitingReads<K, T>,
        key: K,
        operation: impl FnOnce() -> Result<T> + Send + 'static,
    ) -> oneshot::Receiver<Result<T>> {
        let (mut reply, response) = oneshot::channel();
        let mut operation: Read<T> = Box::new(operation);
        waiting
            .waiting
            .retain(|(_, read)| matches!(*lock(read), Reply::Waiting(..)));
        if let Some((_, read)) = waiting.waiting.iter().find(|(read, _)| *read == key) {
            let mut slot = lock(read);
            if let Reply::Waiting(earlier, earlier_operation) = &mut *slot {
                // The newer request's reply and read take the slot, and the
                // earlier ones come out, to drop only once the lock is let go.
                std::mem::swap(earlier, &mut reply);
                std::mem::swap(earlier_operation, &mut operation);
                drop(slot);
                // The earlier request's reply ends at once, its read on the
                // dropper.
                drop(reply);
                drop_aside(Box::new(operation));
                return response;
            }
        }
        let read = Arc::new(Mutex::new(Reply::Waiting(reply, operation)));
        let answers = Arc::clone(&read);
        waiting.waiting.retain(|(read, _)| *read != key);
        waiting.waiting.push((key, read));
        self.send_impl(
            Box::new(move |admission| {
                // Its own statement, so the lock is let go before the read runs:
                // held through the read, a request for the key while it ran
                // waited for it on the UI thread.
                let reply = std::mem::replace(&mut *lock(&answers), Reply::Started);
                if let Reply::Waiting(reply, operation) = reply {
                    answer(reply, admission, true, operation);
                }
            }),
            false,
        );
        response
    }

    fn submit_impl<T: Send + 'static>(
        &self,
        operation: impl FnOnce() -> Result<T> + Send + 'static,
        skip_cancelled: bool,
    ) -> oneshot::Receiver<Result<T>> {
        let (reply, response) = oneshot::channel();
        self.send_impl(
            Box::new(move |admission| {
                answer(reply, admission, skip_cancelled, operation);
            }),
            !skip_cancelled,
        );
        response
    }

    /// Queues `job`, or runs it refused at once where the shutdown gate is
    /// draining writes, the bounded queue has no room, or the thread stopped.
    fn send_impl(&self, job: Operation, is_write: bool) {
        let write_guard = if is_write && let Some(gate) = &self.write_gate {
            let Some(guard) = gate.try_admit_write() else {
                job(Admission::Draining);
                return;
            };
            Some(guard)
        } else {
            None
        };
        let activity_guard = self.activity.acquire();
        let tracked: Operation = Box::new(move |admission| {
            // Drop the write gate guard before `_activity_guard` wakes
            // `wait_idle_within()` so an idle executor never leaves a stale
            // `pending_writes()` count on another thread.
            let _activity_guard = activity_guard;
            let _write_guard = write_guard;
            job(admission);
        });
        if let Err(error) = self.sender.try_send(tracked) {
            match error {
                mpsc::TrySendError::Full(tracked) => tracked(Admission::Busy),
                mpsc::TrySendError::Disconnected(tracked) => tracked(Admission::Stopped),
            }
        }
    }
}

/// Runs `operation` for `reply` once the executor reaches it, or answers
/// that the executor refused it; a read (`skip_cancelled`) whose reply has
/// been dropped is skipped.
fn answer<T>(
    reply: oneshot::Sender<Result<T>>,
    admission: Admission,
    skip_cancelled: bool,
    operation: impl FnOnce() -> Result<T>,
) {
    if skip_cancelled && reply.is_canceled() {
        // What it captured is the caller's, and drops here unrun: a `Drop`
        // that panics is caught as a panicking operation is, so that it
        // cannot end the executor's thread.
        let _ = catch_unwind(AssertUnwindSafe(move || drop(operation)));
        return;
    }
    let result = match admission {
        Admission::Accepted => catch_unwind(AssertUnwindSafe(operation)).unwrap_or_else(|_| {
            Err(anyhow!("Operation interrupted unexpectedly. Refresh the repository before retrying; it may have changed."))
        }),
        Admission::Busy => Err(anyhow::Error::new(Busy)),
        Admission::Draining => Err(anyhow::Error::new(Draining)),
        Admission::Stopped => Err(anyhow!(REFUSED)),
    };
    let _ = reply.send(result);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    #[test]
    fn test_settings_are_inherited_by_workers_and_isolated_between_owners() {
        use crate::github::{NewPull, Repository, drafts};

        let (saved, ready) = mpsc::channel();
        let paths = std::thread::scope(|scope| {
            let mut releases = Vec::new();
            let owners: Vec<_> = ["first owner's draft", "second owner's draft"]
                .into_iter()
                .map(|body| {
                    let saved = saved.clone();
                    let (release, gate) = mpsc::channel();
                    releases.push(release);
                    scope.spawn(move || {
                        let settings = crate::preferences::settings_path().unwrap();
                        let writer = SerialExecutor::new("test-settings-writer");
                        let reader = SerialExecutor::new("test-settings-reader");
                        let expected = settings.clone();
                        let result = futures::executor::block_on(writer.submit(move || {
                            assert_eq!(crate::preferences::settings_path()?, expected);
                            drafts::save(drafts::Draft::Pull(NewPull {
                                repository: Repository::parse("fixture/shared-key")?,
                                title: "Same draft identity".into(),
                                body: body.into(),
                                head: "feature".into(),
                                base: "main".into(),
                                draft: true,
                                expected_head: None,
                                expected_base: None,
                            }))
                        }));
                        // Both stores have finished replacing their contents.
                        // A shared default directory loses one owner's text.
                        saved.send(()).unwrap();
                        gate.recv_timeout(std::time::Duration::from_secs(5))
                            .unwrap();
                        result.unwrap().unwrap();
                        let loaded = futures::executor::block_on(reader.submit(drafts::load))
                            .unwrap()
                            .unwrap();
                        assert_eq!(loaded.len(), 1);
                        assert_eq!(loaded[0].text(), body);
                        settings
                    })
                })
                .collect();
            for _ in &owners {
                ready
                    .recv_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
            }
            for release in releases {
                release.send(()).unwrap();
            }
            owners
                .into_iter()
                .map(|owner| owner.join().unwrap())
                .collect::<Vec<_>>()
        });
        assert_ne!(paths[0], paths[1]);
    }

    #[test]
    fn test_settings_outlive_owner_until_accepted_jobs_drain() {
        let (settings, directory, release, held, queued) = std::thread::spawn(|| {
            let settings = crate::preferences::settings_path().unwrap();
            let directory = Arc::downgrade(&crate::preferences::test_settings_directory());
            let executor = SerialExecutor::new("test-settings-owner-exit");
            let (release, gate) = mpsc::channel();
            let (started, running) = mpsc::channel();
            let held = executor.submit(move || {
                started.send(())?;
                gate.recv_timeout(std::time::Duration::from_secs(5))?;
                Ok(())
            });
            running
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            let expected = settings.clone();
            let queued = executor.submit(move || {
                let settings = crate::preferences::settings_path()?;
                assert_eq!(settings, expected);
                crate::preferences::atomic_write(&settings, b"queued after owner exit")?;
                Ok(std::fs::read(settings)?)
            });
            (settings, directory, release, held, queued)
        })
        .join()
        .unwrap();
        // Both the owner's thread-local context and its executor are dropped;
        // the blocked worker must still retain storage for the accepted write.
        assert!(directory.upgrade().is_some());
        assert!(settings.parent().unwrap().is_dir());
        release.send(()).unwrap();
        futures::executor::block_on(held).unwrap().unwrap();
        assert_eq!(
            futures::executor::block_on(queued).unwrap().unwrap(),
            b"queued after owner exit"
        );
    }

    #[test]
    fn successful_repository_switch_clears_previous_outcomes_without_resurrecting_them() {
        let first = Path::new("fixture/main-worktree");
        let second = Path::new("fixture/linked-worktree");
        let mut ownership = RepositoryOutcomes::default();
        let (mut error, mut notice) = (None, None);
        let opening = ownership.begin_open(&error, &notice);
        ownership.opened(first, opening, &mut error, &mut notice);
        error = Some("Stash restoration produced conflicts. The stash remains saved.".into());
        notice = Some("Earlier operation in the first worktree".into());

        let opening = ownership.begin_open(&error, &notice);
        ownership.opened(second, opening, &mut error, &mut notice);
        assert_eq!((error.as_deref(), notice.as_deref()), (None, None));

        let opening = ownership.begin_open(&error, &notice);
        ownership.opened(first, opening, &mut error, &mut notice);
        assert_eq!((error, notice), (None, None));
    }

    #[test]
    fn failed_open_and_same_resolved_worktree_retain_existing_outcomes() {
        let repository = Path::new("fixture/canonical-worktree");
        let mut ownership = RepositoryOutcomes::default();
        let (mut error, mut notice) = (None, None);
        let opening = ownership.begin_open(&error, &notice);
        ownership.opened(repository, opening, &mut error, &mut notice);
        error = Some("Hook refused the commit".into());
        notice = Some("Resolution draft retained".into());

        // A failed or cancelled read never applies its pending outcome reset.
        drop(ownership.begin_open(&error, &notice));
        let reopening = ownership.begin_open(&error, &notice);
        // Discovery can resolve a nested or aliased requested path to this same root.
        ownership.opened(repository, reopening, &mut error, &mut notice);
        assert_eq!(error.as_deref(), Some("Hook refused the commit"));
        assert_eq!(notice.as_deref(), Some("Resolution draft retained"));
    }

    #[test]
    fn opening_preserves_new_completion_notice_and_errors_then_scopes_them() {
        let mut ownership = RepositoryOutcomes::default();
        let mut error = Some("Previous project failed".into());
        let mut notice = None;
        let opening = ownership.begin_open(&error, &notice);
        notice = Some("Repository cloned · new-project".into());
        error = Some("Could not save settings: disk unavailable".into());
        ownership.opened(
            Path::new("fixture/new-project"),
            opening,
            &mut error,
            &mut notice,
        );
        assert_eq!(notice.as_deref(), Some("Repository cloned · new-project"));
        assert_eq!(
            error.as_deref(),
            Some("Could not save settings: disk unavailable")
        );

        let opening = ownership.begin_open(&error, &notice);
        ownership.opened(
            Path::new("fixture/another-project"),
            opening,
            &mut error,
            &mut notice,
        );
        assert_eq!((error, notice), (None, None));
    }

    #[test]
    fn accepted_operations_keep_order_after_a_reply_is_dropped() {
        let executor = SerialExecutor::new("operation-test");
        let values = Arc::new(Mutex::new(Vec::new()));
        let (release, gate) = mpsc::channel();
        let first_values = Arc::clone(&values);
        let first = executor.submit(move || {
            gate.recv()?;
            first_values.lock().unwrap().push(1);
            Ok(())
        });
        drop(first);
        let last_values = Arc::clone(&values);
        let last = executor.submit(move || {
            last_values.lock().unwrap().push(2);
            Ok(())
        });
        release.send(()).unwrap();
        futures::executor::block_on(last).unwrap().unwrap();
        assert_eq!(*values.lock().unwrap(), [1, 2]);
    }

    #[test]
    fn obsolete_status_reads_are_skipped_without_discarding_a_queued_write() {
        let executor = SerialExecutor::new("operation-status-test");
        let (release, gate) = mpsc::channel();
        let first = executor.submit(move || {
            gate.recv()?;
            Ok(())
        });
        let ran = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let obsolete_ran = Arc::clone(&ran);
        let obsolete = executor.submit_read(move || {
            obsolete_ran.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        });
        drop(obsolete);
        let write = executor.submit(|| Ok("write executed"));
        release.send(()).unwrap();
        futures::executor::block_on(first).unwrap().unwrap();
        assert_eq!(
            futures::executor::block_on(write).unwrap().unwrap(),
            "write executed"
        );
        assert!(!ran.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// Requests for one key behind a read that never ends keep one slot of
    /// the bounded queue, answered by the read that waits, the latest
    /// request's reply only; another key queues its own, and a read that has
    /// started is not taken over. Each request once queued a read of its
    /// own, so the ninth behind a held job was refused as busy.
    #[test]
    fn reads_of_one_key_waiting_in_the_queue_keep_one_slot() {
        let executor = SerialExecutor::new("operation-once-test");
        let mut waiting = WaitingReads::default();
        let runs = Arc::new(Mutex::new(Vec::new()));
        let read = |key: &'static str, runs: &Arc<Mutex<Vec<&'static str>>>| {
            let runs = Arc::clone(runs);
            move || {
                runs.lock().unwrap().push(key);
                Ok(key)
            }
        };
        let held = executor.hold();
        let mut replies: Vec<_> = (0..12)
            .map(|_| executor.submit_read_once(&mut waiting, "shown", read("shown", &runs)))
            .collect();
        let other = executor.submit_read_once(&mut waiting, "other", read("other", &runs));
        let latest = replies.pop().unwrap();
        drop(held);
        assert_eq!(
            futures::executor::block_on(latest).unwrap().unwrap(),
            "shown"
        );
        assert_eq!(
            futures::executor::block_on(other).unwrap().unwrap(),
            "other"
        );
        for earlier in replies {
            assert!(
                futures::executor::block_on(earlier).is_err(),
                "an earlier request's reply is dropped"
            );
        }
        assert_eq!(*runs.lock().unwrap(), ["shown", "other"]);

        // A read that has started may have read before the request, which
        // then queues its own.
        let (started, running) = mpsc::channel();
        let (release, gate) = mpsc::channel::<()>();
        let first = executor.submit_read_once(&mut waiting, "shown", move || {
            started.send(()).unwrap();
            gate.recv()?;
            Ok("first")
        });
        running.recv().unwrap();
        let second = executor.submit_read_once(&mut waiting, "shown", read("shown", &runs));
        release.send(()).unwrap();
        assert_eq!(
            futures::executor::block_on(first).unwrap().unwrap(),
            "first"
        );
        assert_eq!(
            futures::executor::block_on(second).unwrap().unwrap(),
            "shown"
        );
    }

    /// A request that takes over a waiting read runs its own operation
    /// there, never the earlier request's: Changes' status read built with
    /// the handle of a repository replaced since once answered the newer
    /// request, which labelled that status with the replaced repository.
    #[test]
    fn a_read_taken_over_runs_the_newer_request_s_operation() {
        let executor = SerialExecutor::new("operation-take-over-test");
        let mut waiting = WaitingReads::default();
        let held = executor.hold();
        let earlier = executor.submit_read_once(&mut waiting, "shown", || Ok("replaced"));
        let newer = executor.submit_read_once(&mut waiting, "shown", || Ok("found"));
        drop(held);
        assert_eq!(
            futures::executor::block_on(newer).unwrap().unwrap(),
            "found"
        );
        assert!(
            futures::executor::block_on(earlier).is_err(),
            "the earlier request's reply is dropped"
        );
    }

    /// Owned by a request's operation, it records as that operation drops
    /// which request it was, the dropping thread's name and whether the
    /// lock of the read's slot, once named, was held then (`None` where the
    /// slot was gone).
    struct DropProbe {
        request: usize,
        slot: Arc<std::sync::OnceLock<std::sync::Weak<Mutex<Reply<&'static str>>>>>,
        dropped: mpsc::Sender<(usize, Option<String>, Option<bool>)>,
    }

    impl Drop for DropProbe {
        fn drop(&mut self) {
            let locked = (self.slot.get())
                .and_then(std::sync::Weak::upgrade)
                .map(|slot| slot.try_lock().is_err());
            let thread = std::thread::current().name().map(str::to_owned);
            let _ = self.dropped.send((self.request, thread, locked));
        }
    }

    /// Each request that takes over a read waiting behind a held executor
    /// hands the earlier request's operation, unrun, to the dropper thread,
    /// which drops it while that read still waits, off the thread that
    /// asked and the executor's, with the slot's lock let go: the operation
    /// can hold the last clone of a repository's handle, whose drop stops
    /// its `cat-file` process, waits for it and joins its threads. Kept
    /// beside the read until the executor reached it, which a read that
    /// never ends ahead of it may never let happen, each History Refresh
    /// meanwhile kept one more of those processes alive.
    #[test]
    fn a_take_over_hands_the_earlier_operation_to_the_dropper_while_the_read_waits() {
        let executor = SerialExecutor::new("operation-take-over-drop-test");
        let mut waiting = WaitingReads::default();
        let held = executor.hold();
        let slot = Arc::new(std::sync::OnceLock::new());
        let (dropped, drops) = mpsc::channel();
        let request = |request: usize| {
            let probe = DropProbe {
                request,
                slot: Arc::clone(&slot),
                dropped: dropped.clone(),
            };
            move || {
                let _probe = &probe;
                Ok("read")
            }
        };
        let mut replies = vec![executor.submit_read_once(&mut waiting, "shown", request(0))];
        assert!(
            slot.set(Arc::downgrade(&waiting.waiting[0].1)).is_ok(),
            "the read's slot named once"
        );
        for newer in 1..=3 {
            replies.push(executor.submit_read_once(&mut waiting, "shown", request(newer)));
            let record = drops
                .recv_timeout(test_wait())
                .expect("the earlier request's operation is dropped while the read waits");
            assert_eq!(
                record,
                (newer - 1, Some(DROPPER.into()), Some(false)),
                "dropped on the dropper, neither the thread that asked nor the executor, with the slot's lock let go"
            );
        }
        let mut latest = replies.pop().unwrap();
        assert!(
            matches!(latest.try_recv(), Ok(None)),
            "the read still waits behind the held executor"
        );
        drop(held);
        assert_eq!(
            futures::executor::block_on(latest).unwrap().unwrap(),
            "read"
        );
        for earlier in replies {
            assert!(
                futures::executor::block_on(earlier).is_err(),
                "an earlier request's reply is dropped"
            );
        }
        assert_eq!(
            drops.recv_timeout(test_wait()).unwrap(),
            (3, Some("operation-take-over-drop-test".into()), Some(false)),
            "the latest request's operation runs, and ends, on the executor"
        );
    }

    /// Owned by what is dropped, it panics as it drops.
    struct PanicsOnDrop;

    impl Drop for PanicsOnDrop {
        fn drop(&mut self) {
            panic!("fixture drop failure");
        }
    }

    /// Owned by what is dropped, it records as it drops the dropping
    /// thread's name and whether that thread was unwinding then.
    struct ThreadProbe(mpsc::Sender<(Option<String>, bool)>);

    impl Drop for ThreadProbe {
        fn drop(&mut self) {
            let thread = std::thread::current().name().map(str::to_owned);
            let _ = self.0.send((thread, std::thread::panicking()));
        }
    }

    /// A `Drop` that panics on the dropper is caught, and the dropper goes
    /// on dropping what it is handed later, on its own thread: uncaught,
    /// the panic ended it, and what came after dropped as it unwound, or
    /// on the thread that handed it over.
    #[test]
    fn a_drop_that_panics_leaves_the_dropper_dropping() {
        let (dropped, drops) = mpsc::channel();
        drop_aside(Box::new(PanicsOnDrop));
        drop_aside(Box::new(ThreadProbe(dropped)));
        assert_eq!(
            drops.recv_timeout(test_wait()).unwrap(),
            (Some(DROPPER.into()), false),
            "dropped on the dropper, which is not unwinding"
        );
    }

    /// A read skipped because its reply was dropped is dropped unrun on
    /// the executor, with what the caller gave it: a `Drop` there that
    /// panics is caught, as a panicking read is, and the executor goes on
    /// answering. Uncaught, it ended the executor's thread, and the jobs
    /// behind it went unanswered.
    #[test]
    fn a_skipped_read_whose_drop_panics_leaves_the_executor_answering() {
        let executor = SerialExecutor::new("operation-skip-drop-panic-test");
        let held = executor.hold();
        let panics = PanicsOnDrop;
        drop(executor.submit_read(move || {
            let _panics = &panics;
            Ok(())
        }));
        let later = executor.submit(|| Ok(42));
        drop(held);
        assert_eq!(
            futures::executor::block_on(later).unwrap().unwrap(),
            42,
            "the job behind the skipped read is answered"
        );
    }

    #[test]
    fn a_panicking_operation_reports_uncertainty_and_executor_recovers() {
        let executor = SerialExecutor::new("operation-panic-test");
        let failed = executor.submit(|| -> Result<()> { panic!("fixture failure") });
        assert!(
            futures::executor::block_on(failed)
                .unwrap()
                .unwrap_err()
                .to_string()
                .contains("may have changed")
        );
        assert_eq!(
            futures::executor::block_on(executor.submit(|| Ok(42)))
                .unwrap()
                .unwrap(),
            42
        );
    }

    /// A drain behind a job that never answers fails, naming the executor,
    /// rather than waiting for good: a theme editor test once drained the
    /// preference writer while a job of its own still held it.
    #[test]
    #[should_panic(expected = "the drain-held-test executor did not reach the drain")]
    fn a_drain_behind_a_held_job_fails_rather_than_hangs() {
        let executor = SerialExecutor::new("drain-held-test");
        let _held = executor.hold();
        executor.drain_within(std::time::Duration::from_millis(50));
    }

    /// The queue is bounded, so a drain behind a held job and a full queue
    /// finds no room for its marker; that wait fails too, as it did when the
    /// theme editor's full-executor import stayed pending.
    #[test]
    #[should_panic(expected = "the drain-full-test executor's queue stayed full")]
    fn a_drain_behind_a_full_held_queue_fails_rather_than_hangs() {
        let executor = SerialExecutor::new("drain-full-test");
        // The held job is running, off the queue, before its eight slots
        // are taken.
        let (started, running) = mpsc::channel();
        let (_release, held) = mpsc::channel::<()>();
        let _running = executor.submit(move || {
            started.send(()).unwrap();
            let _ = held.recv();
            Ok(())
        });
        running.recv().unwrap();
        let _queued: Vec<_> = (0..8).map(|_| executor.submit(|| Ok(()))).collect();
        executor.drain_within(std::time::Duration::from_millis(50));
    }

    /// A hold behind a held job and a full queue finds no room either, and
    /// fails, naming the executor: its blocking send waited for good, as it
    /// would behind an earlier hold whose guard the same test still keeps.
    #[test]
    #[should_panic(expected = "the hold-full-test executor's queue stayed full")]
    fn a_hold_behind_a_full_held_queue_fails_rather_than_hangs() {
        let executor = SerialExecutor::new("hold-full-test");
        // The held job is running, off the queue, before its eight slots
        // are taken.
        let (started, running) = mpsc::channel();
        let (_release, held) = mpsc::channel::<()>();
        let _running = executor.submit(move || {
            started.send(()).unwrap();
            let _ = held.recv();
            Ok(())
        });
        running.recv().unwrap();
        let _queued: Vec<_> = (0..8).map(|_| executor.submit(|| Ok(()))).collect();
        let _hold = executor.hold_within(std::time::Duration::from_millis(50));
    }

    /// `GITTURTLE_TEST_WAIT_SECS` raises the waits' bound on a slow host
    /// and never lowers it; a value that is not whole seconds leaves it.
    #[test]
    fn the_test_wait_variable_only_raises_the_bound() {
        let floor = std::time::Duration::from_secs(30);
        assert_eq!(test_wait_from(None), floor);
        assert_eq!(
            test_wait_from(Some("120")),
            std::time::Duration::from_secs(120)
        );
        assert_eq!(
            test_wait_from(Some(" 45 ")),
            std::time::Duration::from_secs(45)
        );
        assert_eq!(test_wait_from(Some("5")), floor, "never lower");
        assert_eq!(test_wait_from(Some("0")), floor);
        assert_eq!(test_wait_from(Some("1.5")), floor);
        assert_eq!(test_wait_from(Some("-1")), floor);
        assert_eq!(test_wait_from(Some("")), floor);
    }

    #[test]
    fn shutdown_gate_blocks_new_writes_drains_active_keeps_prefs_open_and_reopens() {
        let gate = UpdateShutdownGate::isolated_for_test();
        let write_exec = SerialExecutor::new_write_with_gate("test-writes", Arc::clone(&gate));
        let prefs_exec = SerialExecutor::new("test-prefs");

        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let in_flight = write_exec.submit(move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
            Ok(42usize)
        });
        started_rx.recv_timeout(test_wait()).unwrap();
        assert_eq!(gate.pending_writes(), 1);

        gate.latch_draining();
        assert!(gate.is_draining());

        // New write on any executor bound to the gate is refused immediately.
        let refused = futures::executor::block_on(write_exec.submit(|| Ok(()))).unwrap();
        let err = refused.unwrap_err();
        assert!(err.is::<Draining>(), "expected Draining error, got {err}");
        assert_eq!(err.to_string(), DRAINING_REFUSED);

        // New write executor created while draining also refuses writes.
        let second_window = SerialExecutor::new_write_with_gate("test-writes-2", Arc::clone(&gate));
        let refused_2 = futures::executor::block_on(second_window.submit(|| Ok(()))).unwrap();
        assert!(refused_2.unwrap_err().is::<Draining>());

        // Non-write preference executor stays open during drain.
        let saved = futures::executor::block_on(prefs_exec.submit(|| Ok("flushed")))
            .unwrap()
            .unwrap();
        assert_eq!(saved, "flushed");
        assert!(prefs_exec.wait_idle_within(test_wait()));

        // Waiter times out while held, then drains promptly once released.
        assert_eq!(
            gate.wait_writes_drained(Some(Duration::from_millis(20))),
            DrainOutcome::TimedOut
        );
        let waiter_gate = Arc::clone(&gate);
        let waiter = std::thread::spawn(move || waiter_gate.wait_writes_drained(Some(test_wait())));
        release_tx.send(()).unwrap();
        assert_eq!(waiter.join().unwrap(), DrainOutcome::Drained);
        assert_eq!(gate.pending_writes(), 0);
        assert_eq!(futures::executor::block_on(in_flight).unwrap().unwrap(), 42);

        // Reopening after an aborted update restores write admission.
        gate.reopen();
        assert!(!gate.is_draining());
        let resumed = futures::executor::block_on(write_exec.submit(|| Ok(7usize)))
            .unwrap()
            .unwrap();
        assert_eq!(resumed, 7);
    }

    #[test]
    fn shutdown_gate_waiter_returns_aborted_on_reopen_and_survives_full_queue() {
        let gate = UpdateShutdownGate::isolated_for_test();
        let write_exec = SerialExecutor::new_write_with_gate("test-full", Arc::clone(&gate));
        let (started_tx, started_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel();
        let _active = write_exec.submit(move || {
            let _ = started_tx.send(());
            let _ = release_rx.recv();
            Ok(())
        });
        started_rx.recv_timeout(test_wait()).unwrap();
        let _queued: Vec<_> = (0..8).map(|_| write_exec.submit(|| Ok(()))).collect();
        // 10th write overflows sync_channel(8): must decrement counter immediately.
        let busy = futures::executor::block_on(write_exec.submit(|| Ok(()))).unwrap();
        assert!(busy.unwrap_err().is::<Busy>());
        assert_eq!(gate.pending_writes(), 9);
        assert_eq!(write_exec.pending_count(), 9);

        gate.latch_draining();
        let waiter_gate = Arc::clone(&gate);
        let waiter = std::thread::spawn(move || waiter_gate.wait_writes_drained(Some(test_wait())));
        std::thread::sleep(Duration::from_millis(15));
        gate.reopen();
        assert_eq!(waiter.join().unwrap(), DrainOutcome::Aborted);

        release_tx.send(()).unwrap();
        assert!(write_exec.wait_idle_within(test_wait()));
        assert_eq!(gate.pending_writes(), 0);
    }

    #[test]
    fn write_gate_guard_drops_before_executor_becomes_idle() {
        let gate = UpdateShutdownGate::isolated_for_test();
        let write_exec = SerialExecutor::new_write_with_gate("test-drop-order", Arc::clone(&gate));
        for _ in 0..200 {
            let _rx = write_exec.submit(|| Ok(()));
            assert!(write_exec.wait_idle_within(test_wait()));
            assert_eq!(gate.pending_writes(), 0);
        }
    }
}
