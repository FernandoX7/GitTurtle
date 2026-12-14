//! Pure-Rust Unix updater worker backend.
//!
//! Compiled on all `#[cfg(unix)]` targets (including macOS) so deterministic
//! offline unit and view tests can exercise the complete Linux manifest check,
//! package-manager deference, skip/remind-later, cancellation, and staging
//! lifecycle using a mock [`HttpTransport`].

use std::ffi::OsStr;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use futures::channel::mpsc;
use gitturtle_updater::{
    AvailableUpdate, CheckOutcome, HttpTransport, InstallOrigin, InstallPaths, InstalledIdentity,
    KeyNum, KeyRing, LinuxManifest, StagedUpdate, StateMachine, TargetAsset, UpdaterError,
    UpdaterState as EngineState, check_for_linux_update, resolve_xdg_data_home, spawn_relaunch,
    stage_linux_update,
};

/// Minimum downloaded-byte delta between emitted progress events (128 KiB) so
/// streaming downloads do not flood the GPUI main thread with redraw wakeups.
const PROGRESS_EMIT_STEP_BYTES: u64 = 128 * 1024;

/// Verified update held in a private `0700` staging directory under `~/.local/bin`
/// along with its exclusive `flock`.
pub(super) struct StagedEntry {
    pub(super) update: AvailableUpdate,
    pub(super) staged: StagedUpdate,
    pub(super) install_on_quit: bool,
}

/// Asynchronous status events posted by background updater worker threads to
/// the app-lifetime GPUI drain task.
#[expect(
    clippy::large_enum_variant,
    reason = "Available carries the validated LinuxManifest once per check on an unbounded mpsc channel"
)]
pub(super) enum WorkerEvent {
    CheckRecorded {
        generation: u64,
        checked_at_unix: i64,
    },
    UpToDate {
        generation: u64,
        manual: bool,
        checked_at_unix: i64,
        stale_feed_note: Option<String>,
    },
    Skipped {
        generation: u64,
        checked_at_unix: i64,
        #[cfg(test)]
        build: u64,
    },
    #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
    OriginResolved {
        origin: InstallOrigin,
    },
    Available {
        generation: u64,
        manual: bool,
        checked_at_unix: i64,
        manifest: LinuxManifest,
        keynum: KeyNum,
        asset: TargetAsset,
        update: AvailableUpdate,
    },
    ManagedByPackageManager {
        generation: u64,
        manual: bool,
        checked_at_unix: i64,
        origin: InstallOrigin,
        update: AvailableUpdate,
    },
    Downloading {
        generation: u64,
        update: AvailableUpdate,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Verifying {
        generation: u64,
        update: AvailableUpdate,
    },
    ReadyToInstall {
        generation: u64,
        update: AvailableUpdate,
        install_on_quit: bool,
    },
    Cancelled {
        generation: u64,
    },
    Error {
        generation: u64,
        manual: bool,
        message: String,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BackgroundJob {
    Check { auto_download_on_quit: bool },
    Download,
}

/// Safe pure-Rust background worker coordinating Linux/Unix update checks and
/// verified staging off the UI thread.
pub(super) struct WorkerBackend {
    transport: Arc<dyn HttpTransport>,
    keyring: KeyRing,
    installed: InstalledIdentity,
    origin: InstallOrigin,
    state_machine: StateMachine,
    background_job: Option<BackgroundJob>,
    current_generation: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    staged: Arc<Mutex<Option<StagedEntry>>>,
    last_available: Option<(LinuxManifest, KeyNum, TargetAsset, AvailableUpdate)>,
    events_tx: mpsc::UnboundedSender<WorkerEvent>,
}

impl WorkerBackend {
    pub(super) fn new(
        transport: Arc<dyn HttpTransport>,
        keyring: KeyRing,
        installed: InstalledIdentity,
        origin: InstallOrigin,
        events_tx: mpsc::UnboundedSender<WorkerEvent>,
    ) -> Self {
        Self {
            transport,
            keyring,
            installed,
            origin,
            state_machine: StateMachine::new(),
            background_job: None,
            current_generation: Arc::new(AtomicU64::new(0)),
            cancel: Arc::new(AtomicBool::new(false)),
            staged: Arc::new(Mutex::new(None)),
            last_available: None,
            events_tx,
        }
    }

    #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
    pub(super) fn set_origin_and_transport(
        &mut self,
        origin: InstallOrigin,
        transport: Option<Arc<dyn HttpTransport>>,
    ) {
        self.origin = origin;
        if let Some(transport) = transport {
            self.transport = transport;
        }
    }

    #[cfg(test)]
    pub(super) fn events_sender_for_test(&self) -> mpsc::UnboundedSender<WorkerEvent> {
        self.events_tx.clone()
    }

    pub(super) fn generation(&self) -> u64 {
        self.state_machine.generation()
    }

    pub(super) fn has_last_available(&self, build: u64) -> bool {
        self.last_available
            .as_ref()
            .is_some_and(|(manifest, _, _, _)| manifest.build == build)
    }

    pub(super) fn apply_state(&mut self, generation: u64, next: EngineState) -> bool {
        let is_busy = next.is_busy();
        let is_downloading_stage = matches!(
            next,
            EngineState::Downloading { .. } | EngineState::Verifying { .. }
        );
        if !self.state_machine.apply(generation, next) {
            return false;
        }
        if !is_busy {
            self.background_job = None;
        } else if is_downloading_stage
            && matches!(self.background_job, Some(BackgroundJob::Check { .. }))
        {
            self.background_job = Some(BackgroundJob::Download);
        }
        true
    }

    pub(super) fn record_available(
        &mut self,
        generation: u64,
        manifest: LinuxManifest,
        keynum: KeyNum,
        asset: TargetAsset,
        update: AvailableUpdate,
    ) -> bool {
        if !self
            .state_machine
            .apply(generation, EngineState::Available(update.clone()))
        {
            return false;
        }
        self.background_job = None;
        self.last_available = Some((manifest, keynum, asset, update));
        true
    }

    /// Cancels any earlier in-flight check/download, advances the generation
    /// token, and spawns a background feed check on `"gitturtle-updater"`.
    pub(super) fn check_now(
        &mut self,
        manual: bool,
        highest_seen_build: u64,
        skipped_build: Option<u64>,
        auto_download_on_quit: bool,
    ) -> u64 {
        self.cancel.store(true, Ordering::Release);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);
        self.last_available = None;

        let generation = self.state_machine.begin_check();
        self.background_job = if manual {
            None
        } else {
            Some(BackgroundJob::Check {
                auto_download_on_quit,
            })
        };
        self.current_generation.store(generation, Ordering::Release);

        let transport = Arc::clone(&self.transport);
        let keyring = self.keyring.clone();
        let installed = self.installed.clone();
        let origin = self.origin.clone();
        let current_generation = Arc::clone(&self.current_generation);
        let staged_slot = Arc::clone(&self.staged);
        let events_tx = self.events_tx.clone();

        let spawn_result = std::thread::Builder::new()
            .name("gitturtle-updater".to_owned())
            .spawn(move || {
                let outcome = check_for_linux_update(
                    &*transport,
                    &keyring,
                    &installed,
                    highest_seen_build,
                    &cancel,
                );
                let checked_at_unix = current_unix_secs();

                match outcome {
                    Ok(CheckOutcome::UpToDate {
                        stale_feed_note, ..
                    }) => {
                        let _ = events_tx.unbounded_send(WorkerEvent::UpToDate {
                            generation,
                            manual,
                            checked_at_unix,
                            stale_feed_note,
                        });
                    }
                    Ok(CheckOutcome::UpdateAvailable {
                        manifest,
                        keynum,
                        asset,
                        stale_feed_note,
                    }) => {
                        let update =
                            available_update_from_manifest(&manifest, &asset, stale_feed_note);
                        if !manual && skipped_build == Some(manifest.build) {
                            let _ = events_tx.unbounded_send(WorkerEvent::Skipped {
                                generation,
                                checked_at_unix,
                                #[cfg(test)]
                                build: manifest.build,
                            });
                            return;
                        }
                        if !origin.can_self_update() {
                            let _ =
                                events_tx.unbounded_send(WorkerEvent::ManagedByPackageManager {
                                    generation,
                                    manual,
                                    checked_at_unix,
                                    origin,
                                    update,
                                });
                            return;
                        }
                        if !manual && auto_download_on_quit {
                            let _ = events_tx.unbounded_send(WorkerEvent::CheckRecorded {
                                generation,
                                checked_at_unix,
                            });
                            run_stage_job(StageJob {
                                generation,
                                manual: false,
                                install_on_quit: true,
                                transport,
                                keyring,
                                installed,
                                highest_seen_build,
                                manifest,
                                keynum,
                                asset,
                                update,
                                cancel,
                                current_generation,
                                staged_slot,
                                events_tx,
                            });
                            return;
                        }
                        let _ = events_tx.unbounded_send(WorkerEvent::Available {
                            generation,
                            manual,
                            checked_at_unix,
                            manifest,
                            keynum,
                            asset,
                            update,
                        });
                    }
                    Err(UpdaterError::Cancelled) => {
                        let _ = events_tx.unbounded_send(WorkerEvent::Cancelled { generation });
                    }
                    Err(err) => {
                        let _ = events_tx.unbounded_send(WorkerEvent::Error {
                            generation,
                            manual,
                            message: err.to_string(),
                        });
                    }
                }
            });

        if spawn_result.is_err() {
            let _ = self.events_tx.unbounded_send(WorkerEvent::Error {
                generation,
                manual,
                message: "Unable to start update check worker thread.".to_owned(),
            });
        }

        generation
    }

    /// Starts downloading, verifying, and staging the latest available update
    /// off the UI thread.
    ///
    /// Returns `Ok(Some(update))` when that exact verified build is already
    /// staged and ready to swap immediately, `Ok(None)` when a background
    /// download was started, or `Err(message)` when no eligible update can be
    /// staged.
    pub(super) fn start_download_and_stage(
        &mut self,
        highest_seen_build: u64,
        install_on_quit: bool,
    ) -> Result<Option<AvailableUpdate>, String> {
        if !self.origin.can_self_update() {
            return Err("This installation cannot self-update automatically.".to_owned());
        }

        let target = self.last_available.clone();
        if let Some(existing) =
            self.existing_staged_update(target.as_ref().map(|(manifest, _, _, _)| manifest.build))
        {
            return Ok(Some(existing));
        }

        let Some((manifest, keynum, asset, update)) = target else {
            return Err("No available update is ready to download.".to_owned());
        };

        self.cancel.store(true, Ordering::Release);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Arc::clone(&cancel);

        let generation = self.state_machine.cancel();
        self.background_job = install_on_quit.then_some(BackgroundJob::Download);
        self.current_generation.store(generation, Ordering::Release);
        let _ = self.state_machine.apply(
            generation,
            EngineState::Downloading {
                update: update.clone(),
                downloaded_bytes: 0,
                total_bytes: Some(asset.size),
            },
        );

        let transport = Arc::clone(&self.transport);
        let keyring = self.keyring.clone();
        let installed = self.installed.clone();
        let current_generation = Arc::clone(&self.current_generation);
        let staged_slot = Arc::clone(&self.staged);
        let events_tx = self.events_tx.clone();

        let spawn_result = std::thread::Builder::new()
            .name("gitturtle-updater-dl".to_owned())
            .spawn(move || {
                run_stage_job(StageJob {
                    generation,
                    manual: !install_on_quit,
                    install_on_quit,
                    transport,
                    keyring,
                    installed,
                    highest_seen_build,
                    manifest,
                    keynum,
                    asset,
                    update,
                    cancel,
                    current_generation,
                    staged_slot,
                    events_tx,
                });
            });

        if spawn_result.is_err() {
            let message = "Unable to start update download worker thread.".to_owned();
            self.background_job = None;
            let _ = self.state_machine.apply(
                generation,
                EngineState::Error {
                    message: message.clone(),
                },
            );
            return Err(message);
        }

        Ok(None)
    }

    fn existing_staged_update(&self, expected_build: Option<u64>) -> Option<AvailableUpdate> {
        let guard = self.staged.lock().unwrap_or_else(PoisonError::into_inner);
        let entry = guard.as_ref()?;
        match expected_build {
            Some(build) if entry.update.build == build => Some(entry.update.clone()),
            None => Some(entry.update.clone()),
            Some(_) => None,
        }
    }

    pub(super) fn cancel(&mut self) -> u64 {
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.background_job = None;
        let generation = self.state_machine.cancel();
        self.current_generation.store(generation, Ordering::Release);
        generation
    }

    /// Cancels an active background check or background download without
    /// interrupting an explicit manual check or download.
    pub(super) fn cancel_background_job(&mut self) -> bool {
        if self.background_job.is_some() {
            let _ = self.cancel();
            true
        } else {
            false
        }
    }

    /// Cancels an active background download (or a background check authorized
    /// to auto-download on quit) without interrupting manual checks/downloads
    /// or notify-only background checks.
    pub(super) fn cancel_background_download(&mut self) -> bool {
        if matches!(
            self.background_job,
            Some(
                BackgroundJob::Download
                    | BackgroundJob::Check {
                        auto_download_on_quit: true,
                    }
            )
        ) {
            let _ = self.cancel();
            true
        } else {
            false
        }
    }

    pub(super) fn reset_idle(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.background_job = None;
        self.last_available = None;
        self.state_machine.reset_idle();
        self.current_generation
            .store(self.state_machine.generation(), Ordering::Release);
    }

    pub(super) fn take_staged(&self) -> Option<StagedEntry> {
        self.staged
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    pub(super) fn take_staged_for_quit(&self) -> Option<StagedEntry> {
        let mut guard = self.staged.lock().unwrap_or_else(PoisonError::into_inner);
        if guard.as_ref().is_some_and(|entry| entry.install_on_quit) {
            guard.take()
        } else {
            None
        }
    }

    /// Removes any staged update off the UI thread so staging cleanup never
    /// blocks GPUI rendering.
    pub(super) fn discard_staged(&self) {
        let previous = self
            .staged
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(entry) = previous {
            spawn_staged_cleanup(entry.staged);
        }
    }

    /// Discards a staged update only if it was staged for an immediate manual
    /// restart rather than an opted-in install-on-quit.
    pub(super) fn discard_non_quit_staged(&self) {
        let previous = {
            let mut guard = self.staged.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.as_ref().is_some_and(|entry| !entry.install_on_quit) {
                guard.take()
            } else {
                None
            }
        };
        if let Some(entry) = previous {
            spawn_staged_cleanup(entry.staged);
        }
    }

    /// Discards a staged update only if it was staged for an opted-in
    /// install-on-quit rather than an explicit manual restart.
    pub(super) fn discard_staged_for_quit(&self) {
        let previous = {
            let mut guard = self.staged.lock().unwrap_or_else(PoisonError::into_inner);
            if guard.as_ref().is_some_and(|entry| entry.install_on_quit) {
                guard.take()
            } else {
                None
            }
        };
        if let Some(entry) = previous {
            spawn_staged_cleanup(entry.staged);
        }
    }
}

struct StageJob {
    generation: u64,
    manual: bool,
    install_on_quit: bool,
    transport: Arc<dyn HttpTransport>,
    keyring: KeyRing,
    installed: InstalledIdentity,
    highest_seen_build: u64,
    manifest: LinuxManifest,
    keynum: KeyNum,
    asset: TargetAsset,
    update: AvailableUpdate,
    cancel: Arc<AtomicBool>,
    current_generation: Arc<AtomicU64>,
    staged_slot: Arc<Mutex<Option<StagedEntry>>>,
    events_tx: mpsc::UnboundedSender<WorkerEvent>,
}

fn is_stage_job_stale(job: &StageJob) -> bool {
    job.cancel.load(Ordering::Acquire)
        || job.current_generation.load(Ordering::Acquire) != job.generation
}

fn run_stage_job(job: StageJob) {
    // Reuse an already-verified staged build if it matches verbatim; otherwise
    // release and clean up any older staged directory before acquiring `flock`.
    // Check cancellation/generation while holding `staged_slot` to close the
    // TOCTOU race against `cancel()` + `discard_*()`.
    let stale_previous = {
        let mut guard = job
            .staged_slot
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if is_stage_job_stale(&job) {
            drop(guard);
            let _ = job.events_tx.unbounded_send(WorkerEvent::Cancelled {
                generation: job.generation,
            });
            return;
        }
        if let Some(existing) = guard.as_mut()
            && existing.update.build == job.manifest.build
        {
            if job.install_on_quit {
                existing.install_on_quit = true;
            }
            let ready_update = existing.update.clone();
            drop(guard);
            let _ = job.events_tx.unbounded_send(WorkerEvent::ReadyToInstall {
                generation: job.generation,
                update: ready_update,
                install_on_quit: job.install_on_quit,
            });
            return;
        }
        guard.take()
    };
    if let Some(previous) = stale_previous {
        previous.staged.cleanup();
    }

    let paths = match resolve_install_paths() {
        Ok(paths) => paths,
        Err(err) => {
            let _ = job.events_tx.unbounded_send(WorkerEvent::Error {
                generation: job.generation,
                manual: job.manual,
                message: err.to_string(),
            });
            return;
        }
    };

    let _ = job.events_tx.unbounded_send(WorkerEvent::Downloading {
        generation: job.generation,
        update: job.update.clone(),
        downloaded_bytes: 0,
        total_bytes: Some(job.asset.size),
    });

    let mut last_emitted = 0u64;
    let mut emitted_verifying = false;
    let progress_tx = job.events_tx.clone();
    let progress_update = job.update.clone();
    let progress_generation = job.generation;
    let expected_size = job.asset.size;
    let mut on_progress = move |downloaded: u64, total: Option<u64>| {
        let target_total = total.or(Some(expected_size));
        let finished = target_total.is_some_and(|limit| downloaded >= limit);
        if finished || downloaded.saturating_sub(last_emitted) >= PROGRESS_EMIT_STEP_BYTES {
            last_emitted = downloaded;
            let _ = progress_tx.unbounded_send(WorkerEvent::Downloading {
                generation: progress_generation,
                update: progress_update.clone(),
                downloaded_bytes: downloaded,
                total_bytes: target_total,
            });
        }
        if finished && !emitted_verifying {
            emitted_verifying = true;
            let _ = progress_tx.unbounded_send(WorkerEvent::Verifying {
                generation: progress_generation,
                update: progress_update.clone(),
            });
        }
    };

    let stage_result = stage_linux_update(
        &*job.transport,
        &job.keyring,
        &job.installed,
        job.highest_seen_build,
        &job.manifest,
        job.keynum,
        &paths,
        None,
        &job.cancel,
        Some(&mut on_progress),
    );

    match stage_result {
        Ok(staged_update) => {
            let store_outcome = {
                let mut guard = job
                    .staged_slot
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner);
                if is_stage_job_stale(&job) {
                    Err(staged_update)
                } else {
                    Ok(guard.replace(StagedEntry {
                        update: job.update.clone(),
                        staged: staged_update,
                        install_on_quit: job.install_on_quit,
                    }))
                }
            };
            match store_outcome {
                Err(cancelled_staged) => {
                    cancelled_staged.cleanup();
                    let _ = job.events_tx.unbounded_send(WorkerEvent::Cancelled {
                        generation: job.generation,
                    });
                }
                Ok(replaced) => {
                    if let Some(previous) = replaced {
                        previous.staged.cleanup();
                    }
                    let _ = job.events_tx.unbounded_send(WorkerEvent::ReadyToInstall {
                        generation: job.generation,
                        update: job.update,
                        install_on_quit: job.install_on_quit,
                    });
                }
            }
        }
        Err(UpdaterError::Cancelled) => {
            let _ = job.events_tx.unbounded_send(WorkerEvent::Cancelled {
                generation: job.generation,
            });
        }
        Err(err) => {
            let _ = job.events_tx.unbounded_send(WorkerEvent::Error {
                generation: job.generation,
                manual: job.manual,
                message: err.to_string(),
            });
        }
    }
}

fn spawn_staged_cleanup(staged: StagedUpdate) {
    let spawned = std::thread::Builder::new()
        .name("gitturtle-updater-clean".to_owned())
        .spawn(move || staged.cleanup());
    if let Err(_err) = spawned {
        // `staged` was moved into the closure and dropped safely on spawn error.
    }
}

pub(super) fn resolve_home_dir() -> Option<PathBuf> {
    let home = std::env::var_os("HOME")?;
    if home.is_empty() {
        return None;
    }
    let path = PathBuf::from(home);
    path.is_absolute().then_some(path)
}

fn resolve_install_paths() -> Result<InstallPaths, UpdaterError> {
    let Some(home) = resolve_home_dir() else {
        return Err(UpdaterError::UnsafePath(
            "HOME environment variable is unavailable",
        ));
    };
    let xdg_env = std::env::var_os("XDG_DATA_HOME");
    let xdg_data_home = resolve_xdg_data_home(&home, xdg_env.as_deref().map(OsStr::new))?;
    Ok(InstallPaths::new(home, xdg_data_home))
}

pub(super) fn available_update_from_manifest(
    manifest: &LinuxManifest,
    asset: &TargetAsset,
    stale_feed_note: Option<String>,
) -> AvailableUpdate {
    AvailableUpdate {
        version: manifest.version.clone(),
        build: manifest.build,
        published_at: manifest.published_at.clone(),
        summary: manifest.summary.clone(),
        release_notes_url: manifest.release_notes_url.clone(),
        archive_size: Some(asset.size),
        stale_feed_note,
    }
}

pub(super) fn current_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| i64::try_from(duration.as_secs()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Applies a verified Linux update atomically, shuts down the single-instance
/// socket listener via [`crate::UpdaterHost`], spawns the relaunched binary with
/// zero CLI arguments, and explicitly removes all staging directories before the
/// caller exits.
///
/// `AppliedSwap` keeps its `O_CLOEXEC` exclusive `flock` held across
/// `spawn_relaunch()`, `rollback()`, and `cleanup_staging()` so no concurrent
/// updater or pruner can race a rollback or cleanup; the relaunched child's
/// startup pruner (`spawn_backup_prune`) retries with bounded backoff strictly
/// on `UpdaterError::AlreadyLocked`.
///
/// `shutdown_single_instance_listener()` runs strictly after `apply()` succeeds
/// and before `spawn_relaunch()` so the new process does not hand off to this
/// exiting instance; if `spawn_relaunch()` returns `Err`, `applied.rollback()`
/// restores the prior binary and metadata and the UI caller re-binds the
/// single-instance listener via `restore_single_instance_listener`.
///
/// Must run strictly off the UI thread after active Git writes, pending drafts,
/// and confined helper processes have drained.
pub(super) fn execute_linux_swap_and_relaunch(staged: StagedUpdate) -> Result<(), String> {
    let applied = staged.apply().map_err(|err| err.to_string())?;
    (crate::host().shutdown_single_instance_listener)();
    if let Err(err) = spawn_relaunch(applied.executable_path()) {
        let message = match applied.rollback() {
            Ok(()) => format!("{err} (previous version was restored)."),
            Err(rollback_err) => format!("{err}; {rollback_err}."),
        };
        return Err(message);
    }
    applied.cleanup_staging();
    Ok(())
}

/// Applies a verified Linux update atomically during graceful quit, shuts down
/// the single-instance socket listener, and removes all staging directories
/// without relaunching.
///
/// The single-instance listener already rejects concurrent CLI handoffs once
/// `begin_graceful_quit` latches; shutting it down strictly after `apply()`
/// unlinks the socket cleanly before `cx.quit()` returns.
///
/// Must run strictly off the UI thread after active Git writes, pending drafts,
/// and confined helper processes have drained.
pub(super) fn execute_linux_swap_on_quit(staged: StagedUpdate) -> Result<(), String> {
    let result = staged.apply();
    (crate::host().shutdown_single_instance_listener)();
    let applied = result.map_err(|err| err.to_string())?;
    applied.cleanup_staging();
    Ok(())
}
