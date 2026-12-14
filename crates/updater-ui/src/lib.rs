//! In-app auto-updater platform bridges, consent/anti-rollback state
//! orchestration, periodic background check scheduling, write-draining
//! shutdown coordination, and GPUI banner/dialog UI (`docs/updater.md`).
//!
//! All `unsafe` code is isolated strictly inside [`macos`] (`objc2` runtime
//! bridge to embedded `Sparkle.framework` 2.10.1). [`ui`] and [`worker`] forbid
//! `unsafe` code.

#![deny(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

#[cfg(target_os = "macos")]
#[expect(unsafe_code, reason = "Sparkle runtime objc2 FFI bridge")]
#[cfg_attr(
    any(test, feature = "test-support"),
    expect(
        dead_code,
        reason = "Sparkle runtime bridge is only instantiated in non-test macOS bundle builds"
    )
)]
mod macos;
#[cfg(test)]
mod tests;
#[forbid(unsafe_code)]
pub mod ui;
#[cfg(test)]
#[forbid(unsafe_code)]
mod ui_tests;
#[cfg(unix)]
#[cfg_attr(
    all(target_os = "macos", not(any(test, feature = "test-support"))),
    expect(
        dead_code,
        reason = "Unix worker backend runs on non-macOS Unix and in macOS unit tests"
    )
)]
#[forbid(unsafe_code)]
mod worker;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use futures::StreamExt as _;
use futures::channel::{mpsc, oneshot};
use gitturtle_prefs::updater_state::{
    self, LoadOutcome, StartupRecord, StoreError, UpdateConsent, UpdaterState as StoredUpdaterState,
};
use gitturtle_ui::operations::{
    DrainOutcome, SerialExecutor, UpdateShutdownGate, global_shutdown_gate,
};
#[cfg(all(unix, not(target_os = "macos")))]
use gitturtle_updater::CurlTransport;
#[cfg(any(test, feature = "test-support"))]
use gitturtle_updater::HttpTransport;
#[cfg(any(test, feature = "test-support", all(unix, not(target_os = "macos"))))]
use gitturtle_updater::KeyRing;
#[cfg(unix)]
use gitturtle_updater::{AvailableUpdate, UpdaterError};
use gitturtle_updater::{
    DEFAULT_CHECK_INTERVAL_SECS, InstallOrigin, InstalledIdentity, UpdaterState as EngineState,
};
use gpui_kit::{App, AsyncApp, Global, Task};

pub use ui::{
    UpdateReviewBody, current_unix_secs, open_update_review_dialog_body,
    prepare_update_review_dialog, render_updater_banner_from_snapshot, safe_release_notes_url,
};

const MAX_DRAIN_FLUSH_PASSES: usize = 4;
const PREFS_WRITER_IDLE_TIMEOUT: Duration = Duration::from_secs(10);
const CONFINED_HELPERS_STOP_TIMEOUT: Duration = Duration::from_secs(5);
#[cfg(unix)]
const HELPER_STOP_TIMEOUT_ERROR: &str =
    "Preview helper processes did not stop in time before restarting to update.";
/// Bounded retry schedule (~2 s total) when startup backup pruning contends on
/// the exclusive `.gitturtle-update.lock` held briefly by an exiting pre-relaunch
/// instance while it finishes `cleanup_staging()`.
#[cfg(unix)]
const BACKUP_PRUNE_RETRY_DELAYS: &[Duration] = &[
    Duration::from_millis(20),
    Duration::from_millis(40),
    Duration::from_millis(80),
    Duration::from_millis(160),
    Duration::from_millis(300),
    Duration::from_millis(400),
    Duration::from_millis(500),
    Duration::from_millis(500),
];

const KIB: u64 = 1024;
const MIB: u64 = 1024 * KIB;
const GIB: u64 = 1024 * MIB;

/// Decision returned by the host's `applicationShouldTerminate:` callback on macOS.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminateDecision {
    Now,
    Later,
}

/// Callback invoked by the host's `applicationShouldTerminate:` delegate hook on macOS.
#[cfg(target_os = "macos")]
pub type ShouldTerminateCallback = Box<dyn Fn() -> TerminateDecision + Send + Sync>;

/// Host application callbacks required by `gitturtle-updater-ui` to remain
/// decoupled from `crates/app`.
#[derive(Clone, Copy)]
pub struct UpdaterHost {
    pub installed_identity: fn() -> InstalledIdentity,
    pub app_version: &'static str,
    pub notify_all_windows: fn(&mut App),
    pub flush_all_drafts_non_destructive: fn(&mut App) -> bool,
    pub stop_confined_helpers_within: fn(Duration) -> bool,
    pub set_single_instance_rejecting: fn(bool),
    pub shutdown_single_instance_listener: fn(),
    pub restore_single_instance_listener: fn(&mut App),
    pub preferences_writer: fn(&mut App) -> SerialExecutor,
    #[cfg(target_os = "macos")]
    pub set_should_terminate_handler: fn(Option<ShouldTerminateCallback>),
    #[cfg(target_os = "macos")]
    pub reply_to_application_should_terminate: fn(bool),
}

static HOST: OnceLock<UpdaterHost> = OnceLock::new();

/// Registers the host application's callbacks for the process lifetime.
pub fn register_host(host: UpdaterHost) {
    let _ = HOST.set(host);
}

#[derive(Default)]
struct FallbackPreferencesWriter {
    executor: Option<SerialExecutor>,
    #[cfg(any(test, feature = "test-support"))]
    settings_dir_ptr: usize,
}
impl Global for FallbackPreferencesWriter {}

fn fallback_preferences_writer(cx: &mut App) -> SerialExecutor {
    #[cfg(any(test, feature = "test-support"))]
    let current_ptr =
        Arc::as_ptr(&gitturtle_prefs::preferences::test_settings_directory()) as usize;
    if let Some(existing) = cx.try_global::<FallbackPreferencesWriter>()
        && let Some(executor) = &existing.executor
    {
        #[cfg(any(test, feature = "test-support"))]
        if existing.settings_dir_ptr == current_ptr {
            return executor.clone();
        }
        #[cfg(not(any(test, feature = "test-support")))]
        return executor.clone();
    }
    let writer = SerialExecutor::new("gitturtle-preferences-fallback");
    cx.set_global(FallbackPreferencesWriter {
        executor: Some(writer.clone()),
        #[cfg(any(test, feature = "test-support"))]
        settings_dir_ptr: current_ptr,
    });
    writer
}

fn default_installed_identity() -> InstalledIdentity {
    InstalledIdentity {
        version: env!("CARGO_PKG_VERSION").to_owned(),
        build: 1,
        source_revision: "0".repeat(40),
        target: std::env::consts::ARCH.to_owned(),
        build_unix_seconds: None,
    }
}

fn noop_notify(_cx: &mut App) {}
fn noop_flush(_cx: &mut App) -> bool {
    false
}
fn noop_stop_helpers(_timeout: Duration) -> bool {
    true
}
fn noop_reject(_reject: bool) {}
fn noop_shutdown_listener() {}
fn noop_restore_listener(_cx: &mut App) {}
#[cfg(target_os = "macos")]
fn noop_set_terminate_handler(_handler: Option<ShouldTerminateCallback>) {}
#[cfg(target_os = "macos")]
fn noop_reply_terminate(_should_terminate: bool) {}

fn default_host() -> &'static UpdaterHost {
    static DEFAULT: UpdaterHost = UpdaterHost {
        installed_identity: default_installed_identity,
        app_version: env!("CARGO_PKG_VERSION"),
        notify_all_windows: noop_notify,
        flush_all_drafts_non_destructive: noop_flush,
        stop_confined_helpers_within: noop_stop_helpers,
        set_single_instance_rejecting: noop_reject,
        shutdown_single_instance_listener: noop_shutdown_listener,
        restore_single_instance_listener: noop_restore_listener,
        preferences_writer: fallback_preferences_writer,
        #[cfg(target_os = "macos")]
        set_should_terminate_handler: noop_set_terminate_handler,
        #[cfg(target_os = "macos")]
        reply_to_application_should_terminate: noop_reply_terminate,
    };
    &DEFAULT
}

pub(crate) fn host() -> &'static UpdaterHost {
    HOST.get().unwrap_or_else(|| default_host())
}

pub(crate) fn host_app_version() -> &'static str {
    host().app_version
}

fn notify_all_windows(cx: &mut App) {
    (host().notify_all_windows)(cx);
}

fn preferences_writer(cx: &mut App) -> SerialExecutor {
    (host().preferences_writer)(cx)
}

#[cfg(any(test, feature = "test-support"))]
struct TestTempDir {
    path: PathBuf,
}

#[cfg(any(test, feature = "test-support"))]
impl TestTempDir {
    fn new() -> Option<Self> {
        static COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "gitturtle-updater-ui-test-{}-{id}",
            std::process::id()
        ));
        std::fs::create_dir_all(&path).ok()?;
        Some(Self { path })
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Drop for TestTempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

/// Immutable UI snapshot of process-wide updater status and preferences.
///
/// Every mutation increments [`Self::revision_count`] monotonically so cached
/// views (such as `Settings::PageKey`) can detect updates with a single `u64`
/// comparison.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdaterSnapshot {
    pub origin: InstallOrigin,
    pub state: EngineState,
    pub consent: UpdateConsent,
    pub auto_check_updates: bool,
    pub auto_install_on_quit: bool,
    pub last_checked_unix: Option<i64>,
    pub skipped_build: Option<u64>,
    pub highest_seen_build: u64,
    pub store_corrupt: Option<String>,
    pub store_path: Option<PathBuf>,
    pub reset_error: Option<String>,
    pub reset_in_flight: bool,
    pub show_consent_prompt: bool,
    pub banner_dismissed_build: Option<u64>,
    pub ready_on_quit: Option<(String, u64)>,
    pub draining_for_restart: bool,
    pub can_check_manually: bool,
    pub uses_sparkle: bool,
    pub status_summary: String,
    pub revision_count: u64,
}

impl UpdaterSnapshot {
    fn default_uninitialized() -> Self {
        #[cfg(target_os = "macos")]
        let origin = InstallOrigin::MacosDevBuild;
        #[cfg(not(target_os = "macos"))]
        let origin = InstallOrigin::CustomOrDev {
            reason: "updater not initialized".to_owned(),
        };

        let mut snapshot = Self {
            origin,
            state: EngineState::Idle,
            consent: UpdateConsent::Unasked,
            auto_check_updates: false,
            auto_install_on_quit: false,
            last_checked_unix: None,
            skipped_build: None,
            highest_seen_build: (host().installed_identity)().build,
            store_corrupt: None,
            store_path: None,
            reset_error: None,
            reset_in_flight: false,
            show_consent_prompt: false,
            banner_dismissed_build: None,
            ready_on_quit: None,
            draining_for_restart: false,
            can_check_manually: false,
            uses_sparkle: false,
            status_summary: String::new(),
            revision_count: 0,
        };
        snapshot.recompute_derived(None);
        snapshot
    }

    fn background_check_enabled(&self) -> bool {
        self.consent == UpdateConsent::Allowed && self.auto_check_updates
    }

    fn background_install_on_quit_enabled(&self) -> bool {
        self.background_check_enabled()
            && self.auto_install_on_quit
            && self.origin.can_self_update()
    }

    fn current_available_build(&self) -> Option<u64> {
        match &self.state {
            EngineState::Available(update)
            | EngineState::ManagedByPackageManager { update, .. }
            | EngineState::ReadyToInstall { update } => Some(update.build),
            _ => self.ready_on_quit.as_ref().map(|(_, build)| *build),
        }
    }

    fn recompute_derived(&mut self, sparkle_can_check: Option<bool>) {
        self.can_check_manually = compute_can_check_manually(self, sparkle_can_check);
        self.status_summary = compute_status_summary(self);
    }
}

/// Formats an optional Unix timestamp (seconds) into a plain-English relative
/// or UTC status label (`"Never checked"`, `"Checked just now"`,
/// `"Checked 5 minutes ago"`, `"Checked 2 hours ago"`, or
/// `"Checked YYYY-MM-DD HH:MM UTC"`).
#[must_use]
pub fn format_last_checked(unix: Option<i64>, now_unix: i64) -> String {
    let Some(timestamp) = unix else {
        return "Never checked".to_owned();
    };
    let elapsed = now_unix.saturating_sub(timestamp);
    if (0..60).contains(&elapsed) {
        return "Checked just now".to_owned();
    }
    if (60..3_600).contains(&elapsed) {
        let minutes = elapsed / 60;
        return if minutes == 1 {
            "Checked 1 minute ago".to_owned()
        } else {
            format!("Checked {minutes} minutes ago")
        };
    }
    if (3_600..86_400).contains(&elapsed) {
        let hours = elapsed / 3_600;
        return if hours == 1 {
            "Checked 1 hour ago".to_owned()
        } else {
            format!("Checked {hours} hours ago")
        };
    }
    jiff::Timestamp::from_second(timestamp)
        .ok()
        .map(|ts| {
            ts.to_zoned_datetime(jiff::tz::TimeZone::UTC)
                .strftime("Checked %Y-%m-%d %H:%M UTC")
                .to_string()
        })
        .unwrap_or_else(|| "Checked previously".to_owned())
}

/// Strips C0/DEL/C1 control characters and Unicode bidirectional override,
/// isolate, and directional-mark controls from dynamic updater strings before
/// rendering them in the UI.
#[must_use]
pub fn sanitize_ui_text(input: &str) -> String {
    input
        .chars()
        .filter(|&ch| {
            !matches!(
                ch,
                '\x00'..='\x1F'
                    | '\x7F'
                    | '\u{0080}'..='\u{009F}'
                    | '\u{061C}'
                    | '\u{200E}'
                    | '\u{200F}'
                    | '\u{202A}'..='\u{202E}'
                    | '\u{2066}'..='\u{2069}'
            )
        })
        .collect()
}

/// Formats a byte count using binary IEC units (`"512 B"`, `"512 KiB"`,
/// `"24.1 MiB"`, `"1.5 GiB"`).
#[must_use]
pub fn format_bytes(bytes: u64) -> String {
    if bytes >= GIB {
        format!("{:.1} GiB", (bytes as f64) / (GIB as f64))
    } else if bytes >= MIB {
        format!("{:.1} MiB", (bytes as f64) / (MIB as f64))
    } else if bytes >= KIB {
        format!("{} KiB", bytes / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn compute_can_check_manually(snapshot: &UpdaterSnapshot, sparkle_can_check: Option<bool>) -> bool {
    if matches!(snapshot.origin, InstallOrigin::MacosDevBuild)
        || snapshot.store_corrupt.is_some()
        || snapshot.draining_for_restart
        || snapshot.state.is_busy()
    {
        return false;
    }
    if snapshot.uses_sparkle && sparkle_can_check == Some(false) {
        return false;
    }
    true
}

fn compute_status_summary(snapshot: &UpdaterSnapshot) -> String {
    if snapshot.store_corrupt.is_some() {
        if let Some(reset_err) = &snapshot.reset_error {
            return format!("Could not reset updater state: {reset_err}");
        }
        if snapshot.reset_in_flight {
            return "Resetting updater state file…".to_owned();
        }
        return "Updater state file is unreadable; automatic checks are paused.".to_owned();
    }
    if snapshot.draining_for_restart {
        return "Finishing active work before restarting to update…".to_owned();
    }
    let version = host_app_version();
    match &snapshot.state {
        EngineState::Checking => "Checking for updates…".to_owned(),
        EngineState::Downloading {
            update,
            downloaded_bytes,
            total_bytes,
        } => match *total_bytes {
            Some(total) if total > 0 => format!(
                "Downloading GitTurtle {} ({} of {})…",
                update.version,
                format_bytes(*downloaded_bytes),
                format_bytes(total),
            ),
            _ => format!(
                "Downloading GitTurtle {} ({})…",
                update.version,
                format_bytes(*downloaded_bytes),
            ),
        },
        EngineState::Verifying { update } => {
            format!("Verifying GitTurtle {}…", update.version)
        }
        EngineState::WaitingForGitWrites { update } => {
            format!(
                "Waiting for active Git work before installing GitTurtle {}…",
                update.version
            )
        }
        EngineState::Installing { update } => {
            format!("Installing GitTurtle {}…", update.version)
        }
        EngineState::ReadyToInstall { update } => {
            if snapshot.ready_on_quit.is_some() {
                format!("GitTurtle {} is ready to install on quit.", update.version)
            } else {
                format!("GitTurtle {} is ready to install.", update.version)
            }
        }
        EngineState::Available(update) => {
            format!("GitTurtle {} is available.", update.version)
        }
        EngineState::ManagedByPackageManager { origin, update } => {
            format!(
                "GitTurtle {} is available ({}).",
                update.version,
                origin.label()
            )
        }
        EngineState::UpToDate { .. } => {
            format!("GitTurtle {version} is up to date.")
        }
        EngineState::Error { message } => message.clone(),
        EngineState::Idle => {
            if let Some((version, _)) = &snapshot.ready_on_quit {
                format!("GitTurtle {version} is ready to install on quit.")
            } else if matches!(snapshot.origin, InstallOrigin::MacosDevBuild) {
                "In-app updates are unavailable in unbundled development builds.".to_owned()
            } else if !snapshot.origin.can_self_update() {
                format!("Updates are notify-only ({}).", snapshot.origin.label())
            } else if snapshot.auto_check_updates {
                "Automatic update checks are enabled.".to_owned()
            } else {
                "Automatic update checks are off.".to_owned()
            }
        }
    }
}

fn format_corrupt_summary(reason: &str) -> String {
    sanitize_ui_text(reason)
}

/// Re-evaluates `snapshot.can_check_manually` after re-querying Sparkle's live
/// `canCheckForUpdates` flag (for example right after Sparkle's first-run
/// permission dialog closes). Returns `(can_proceed, snapshot_changed)`.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(
        dead_code,
        reason = "invoked on macOS Sparkle manual-check path and cross-platform unit tests"
    )
)]
fn refresh_sparkle_before_manual_check(
    snapshot: &mut UpdaterSnapshot,
    query_sparkle_can_check: impl FnOnce(&mut UpdaterSnapshot) -> bool,
) -> (bool, bool) {
    if snapshot.can_check_manually {
        return (true, false);
    }
    let prev_can_check = snapshot.can_check_manually;
    let prev_consent = snapshot.consent;
    let prev_auto_check = snapshot.auto_check_updates;
    let prev_auto_install = snapshot.auto_install_on_quit;
    let prev_last_checked = snapshot.last_checked_unix;
    let sparkle_can_check = query_sparkle_can_check(snapshot);
    snapshot.recompute_derived(Some(sparkle_can_check));
    let changed = snapshot.can_check_manually != prev_can_check
        || snapshot.consent != prev_consent
        || snapshot.auto_check_updates != prev_auto_check
        || snapshot.auto_install_on_quit != prev_auto_install
        || snapshot.last_checked_unix != prev_last_checked;
    (snapshot.can_check_manually, changed)
}

#[cfg(unix)]
fn is_check_overdue(last_checked_unix: Option<i64>, now_unix: i64) -> bool {
    let Some(last) = last_checked_unix else {
        return true;
    };
    let elapsed = now_unix.saturating_sub(last);
    elapsed >= 0 && (elapsed as u64) >= DEFAULT_CHECK_INTERVAL_SECS
}

#[cfg(unix)]
fn remaining_check_delay(last_checked_unix: Option<i64>, now_unix: i64) -> Duration {
    let Some(last) = last_checked_unix else {
        return Duration::ZERO;
    };
    let elapsed = now_unix.saturating_sub(last);
    if elapsed < 0 {
        return Duration::from_secs(DEFAULT_CHECK_INTERVAL_SECS);
    }
    let elapsed_u64 = elapsed as u64;
    if elapsed_u64 >= DEFAULT_CHECK_INTERVAL_SECS {
        Duration::ZERO
    } else {
        Duration::from_secs(DEFAULT_CHECK_INTERVAL_SECS - elapsed_u64)
    }
}

#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
fn placeholder_sparkle_update(version: String, build: u64) -> AvailableUpdate {
    AvailableUpdate {
        version: if version.is_empty() {
            "latest".to_owned()
        } else {
            version
        },
        build,
        published_at: String::new(),
        summary: String::new(),
        release_notes_url: String::new(),
        archive_size: None,
        stale_feed_note: None,
    }
}

enum Backend {
    Inactive,
    #[cfg(target_os = "macos")]
    #[cfg_attr(
        any(test, feature = "test-support"),
        expect(
            dead_code,
            reason = "Sparkle backend is only constructed in non-test macOS bundle builds"
        )
    )]
    Sparkle(macos::SparkleBridge),
    #[cfg(unix)]
    #[cfg_attr(
        all(target_os = "macos", not(any(test, feature = "test-support"))),
        expect(
            dead_code,
            reason = "Unix worker backend is constructed on non-macOS Unix and in macOS unit tests"
        )
    )]
    Worker(Box<worker::WorkerBackend>),
}

/// Process-wide GPUI global managing the active updater backend, cached
/// [`UpdaterSnapshot`], consent state, anti-rollback floor, periodic scheduler,
/// and write-draining restart/quit transitions.
pub struct AppUpdater {
    backend: Backend,
    gate: Arc<UpdateShutdownGate>,
    installed: InstalledIdentity,
    snapshot: UpdaterSnapshot,
    highest_seen_build: Arc<AtomicU64>,
    store_corrupt: Arc<AtomicBool>,
    startup_recorded: bool,
    #[cfg(any(test, target_os = "linux"))]
    origin_resolved: bool,
    #[cfg(any(test, target_os = "linux"))]
    startup_record_applied: bool,
    #[cfg(any(test, target_os = "linux"))]
    stored_auto_install_on_quit: bool,
    consent_prompt_dismissed_session: bool,
    open_review_dialog: bool,
    reset_in_flight: bool,
    quit_in_flight: bool,
    drain_generation: u64,
    _event_task: Option<Task<()>>,
    periodic_task: Option<Task<()>>,
    drain_task: Option<Task<()>>,
    #[cfg(any(test, feature = "test-support"))]
    store_path_override: Option<PathBuf>,
    #[cfg(any(test, feature = "test-support"))]
    _test_temp_dir: Option<TestTempDir>,
    #[cfg(any(test, feature = "test-support"))]
    prune_home_override: Option<PathBuf>,
    #[cfg(any(test, feature = "test-support"))]
    skip_backup_prune_in_test: bool,
    #[cfg(any(test, feature = "test-support"))]
    helper_stop_override: Option<bool>,
    #[cfg(any(test, feature = "test-support"))]
    quit_dispatched: bool,
}

impl Global for AppUpdater {}

fn try_global_mut(cx: &mut App) -> Option<&mut AppUpdater> {
    cx.has_global::<AppUpdater>()
        .then(|| cx.global_mut::<AppUpdater>())
}

impl AppUpdater {
    /// Registers `host` and initializes [`AppUpdater`] during startup without
    /// issuing any network requests or disk writes.
    pub fn init_with_host(initial_store: LoadOutcome, host: UpdaterHost, cx: &mut App) {
        register_host(host);
        Self::init(initial_store, cx);
    }

    /// Initializes and registers the process-wide [`AppUpdater`] global during
    /// startup without issuing any network requests or disk writes.
    pub fn init(initial_store: LoadOutcome, cx: &mut App) {
        let installed = (host().installed_identity)();
        let (stored_state, store_corrupt_text, store_path) = unpack_load_outcome(initial_store);
        let is_corrupt = store_corrupt_text.is_some();
        #[cfg(any(test, target_os = "linux"))]
        let stored_auto_install_on_quit = stored_state.auto_install_on_quit;
        let highest_seen_build = Arc::new(AtomicU64::new(stored_state.highest_seen_build));
        let store_corrupt = Arc::new(AtomicBool::new(is_corrupt));

        #[cfg(target_os = "macos")]
        let (backend, origin, uses_sparkle, event_task, sparkle_settings) = {
            #[cfg(not(any(test, feature = "test-support")))]
            {
                let (sparkle_tx, sparkle_rx) = mpsc::unbounded();
                macos::install_should_terminate_handler(sparkle_tx.clone());
                let event_task = Some(spawn_sparkle_event_task(sparkle_rx, cx));

                if gitturtle_updater::detect_macos_origin() == InstallOrigin::MacosBundle {
                    match macos::SparkleBridge::try_load(
                        installed.clone(),
                        Arc::clone(&highest_seen_build),
                        Arc::clone(&store_corrupt),
                        sparkle_tx,
                    ) {
                        Ok(bridge) => {
                            let settings = bridge.read_settings();
                            (
                                Backend::Sparkle(bridge),
                                InstallOrigin::MacosBundle,
                                true,
                                event_task,
                                Some(settings),
                            )
                        }
                        Err(_) => (
                            Backend::Inactive,
                            InstallOrigin::MacosDevBuild,
                            false,
                            event_task,
                            None,
                        ),
                    }
                } else {
                    (
                        Backend::Inactive,
                        InstallOrigin::MacosDevBuild,
                        false,
                        event_task,
                        None,
                    )
                }
            }
            #[cfg(any(test, feature = "test-support"))]
            {
                (
                    Backend::Inactive,
                    InstallOrigin::MacosDevBuild,
                    false,
                    None,
                    None::<macos::SparkleSettings>,
                )
            }
        };

        #[cfg(all(unix, not(target_os = "macos")))]
        let (backend, origin, uses_sparkle, event_task, init_error, linux_origin_resolved) = {
            #[cfg(all(target_os = "linux", not(any(test, feature = "test-support"))))]
            let (detected, is_resolved) = (
                InstallOrigin::CustomOrDev {
                    reason: "Checking installation type…".to_owned(),
                },
                false,
            );
            #[cfg(all(target_os = "linux", any(test, feature = "test-support")))]
            let (detected, is_resolved) = (gitturtle_updater::detect_linux_origin(), true);
            #[cfg(not(target_os = "linux"))]
            let (detected, is_resolved) = (
                InstallOrigin::CustomOrDev {
                    reason: "unsupported Unix platform".to_owned(),
                },
                true,
            );
            match KeyRing::production() {
                Ok(keyring) => {
                    let (worker_tx, worker_rx) = mpsc::unbounded();
                    #[cfg(all(target_os = "linux", not(any(test, feature = "test-support"))))]
                    let origin_tx = worker_tx.clone();
                    let transport: Arc<dyn gitturtle_updater::HttpTransport> =
                        Arc::new(CurlTransport::new(
                            host_app_version().to_owned(),
                            detected == InstallOrigin::Flatpak,
                        ));
                    let worker = worker::WorkerBackend::new(
                        transport,
                        keyring,
                        installed.clone(),
                        detected.clone(),
                        worker_tx,
                    );
                    let task = spawn_worker_event_task(worker_rx, cx);
                    #[cfg(all(target_os = "linux", not(any(test, feature = "test-support"))))]
                    {
                        let spawn_err = std::thread::Builder::new()
                            .name("gitturtle-origin".to_owned())
                            .spawn({
                                let tx = origin_tx.clone();
                                move || {
                                    let resolved = gitturtle_updater::detect_linux_origin();
                                    let _ =
                                        tx.unbounded_send(worker::WorkerEvent::OriginResolved {
                                            origin: resolved,
                                        });
                                }
                            })
                            .is_err();
                        if spawn_err {
                            let _ = origin_tx.unbounded_send(worker::WorkerEvent::OriginResolved {
                                origin: InstallOrigin::CustomOrDev {
                                    reason: "unable to detect installation type".to_owned(),
                                },
                            });
                        }
                    }
                    (
                        Backend::Worker(Box::new(worker)),
                        detected,
                        false,
                        Some(task),
                        None,
                        is_resolved,
                    )
                }
                Err(err) => (
                    Backend::Inactive,
                    detected,
                    false,
                    None,
                    Some(err.to_string()),
                    true,
                ),
            }
        };
        #[cfg(all(
            unix,
            not(target_os = "macos"),
            not(any(test, feature = "test-support", target_os = "linux"))
        ))]
        let _ = linux_origin_resolved;

        #[cfg(not(unix))]
        let (backend, origin, uses_sparkle, event_task) = (
            Backend::Inactive,
            InstallOrigin::CustomOrDev {
                reason: "in-app updates are unsupported on this platform".to_owned(),
            },
            false,
            None,
        );

        let mut snapshot = UpdaterSnapshot {
            origin,
            state: EngineState::Idle,
            consent: stored_state.update_consent,
            auto_check_updates: stored_state.auto_check_updates,
            auto_install_on_quit: stored_state.auto_install_on_quit,
            last_checked_unix: stored_state.last_checked_unix,
            skipped_build: stored_state.skipped_build,
            highest_seen_build: stored_state.highest_seen_build,
            store_corrupt: store_corrupt_text,
            store_path,
            reset_error: None,
            reset_in_flight: false,
            show_consent_prompt: false,
            banner_dismissed_build: None,
            ready_on_quit: None,
            draining_for_restart: false,
            can_check_manually: false,
            uses_sparkle,
            status_summary: String::new(),
            revision_count: 1,
        };

        #[cfg(target_os = "macos")]
        let sparkle_can_check = if let Some(settings) = sparkle_settings {
            apply_sparkle_settings(&mut snapshot, settings);
            Some(settings.can_check_for_updates)
        } else {
            None
        };
        #[cfg(not(target_os = "macos"))]
        let sparkle_can_check = None;

        #[cfg(all(unix, not(target_os = "macos")))]
        if let Some(message) = init_error {
            snapshot.state = EngineState::Error { message };
        }

        if !snapshot.origin.can_self_update() && !snapshot.uses_sparkle {
            snapshot.auto_install_on_quit = false;
        }
        snapshot.recompute_derived(sparkle_can_check);

        cx.set_global(Self {
            backend,
            gate: Arc::clone(global_shutdown_gate()),
            installed,
            snapshot,
            highest_seen_build,
            store_corrupt,
            startup_recorded: false,
            #[cfg(any(test, target_os = "linux"))]
            origin_resolved: {
                #[cfg(all(unix, not(target_os = "macos")))]
                {
                    linux_origin_resolved
                }
                #[cfg(not(all(unix, not(target_os = "macos"))))]
                {
                    true
                }
            },
            #[cfg(any(test, target_os = "linux"))]
            startup_record_applied: false,
            #[cfg(any(test, target_os = "linux"))]
            stored_auto_install_on_quit,
            consent_prompt_dismissed_session: false,
            open_review_dialog: false,
            reset_in_flight: false,
            quit_in_flight: false,
            drain_generation: 0,
            _event_task: event_task,
            periodic_task: None,
            drain_task: None,
            #[cfg(any(test, feature = "test-support"))]
            store_path_override: None,
            #[cfg(any(test, feature = "test-support"))]
            _test_temp_dir: None,
            #[cfg(any(test, feature = "test-support"))]
            prune_home_override: None,
            #[cfg(any(test, feature = "test-support"))]
            skip_backup_prune_in_test: true,
            #[cfg(any(test, feature = "test-support"))]
            helper_stop_override: None,
            #[cfg(any(test, feature = "test-support"))]
            quit_dispatched: false,
        });
    }

    /// Records a clean startup after the first interactive window settles:
    /// advances `highest_seen_build = max(stored, installed.build)` via
    /// `preferences_writer`, shows the non-blocking Linux second-launch
    /// consent prompt when unasked, prunes stale `.gitturtle-prev-*` backups
    /// off the UI thread on eligible user-local Linux installs, and starts the
    /// 24-hour periodic scheduler strictly after explicit consent.
    ///
    /// Skipped under `#[cfg(any(test, feature = "test-support"))]` so unrelated
    /// tests never write to the developer's real `updater-state.json`; updater
    /// tests use [`Self::record_clean_startup_for_test`].
    pub fn record_clean_startup_after_settle(cx: &mut App) {
        #[cfg(any(test, feature = "test-support"))]
        {
            let _ = cx;
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            Self::record_clean_startup_inner(cx);
        }
    }

    fn record_clean_startup_inner(cx: &mut App) {
        let Some((installed_build, store_override)) = try_global_mut(cx).and_then(|u| {
            if u.startup_recorded || u.store_corrupt.load(Ordering::Acquire) {
                return None;
            }
            u.startup_recorded = true;
            Some((u.installed.build, u.store_path_for_write()))
        }) else {
            return;
        };

        let writer = preferences_writer(cx);
        let receiver = writer.submit(move || match store_override {
            Some(path) => Ok(updater_state::record_clean_startup_at(
                &path,
                installed_build,
            )),
            None => Ok(updater_state::record_clean_startup(installed_build)),
        });

        cx.spawn(async move |cx| {
            let Ok(Ok(result)) = receiver.await else {
                return;
            };
            cx.update(|cx| Self::apply_startup_record(result, cx));
        })
        .detach();
    }

    fn apply_startup_record(result: Result<StartupRecord, StoreError>, cx: &mut App) {
        match result {
            Ok(record) => {
                #[cfg(unix)]
                let mut should_prune_home: Option<PathBuf> = None;
                let mut should_schedule = false;

                if let Some(updater) = try_global_mut(cx) {
                    updater
                        .highest_seen_build
                        .store(record.state.highest_seen_build, Ordering::Release);
                    updater.snapshot.highest_seen_build = record.state.highest_seen_build;

                    if !updater.snapshot.uses_sparkle {
                        #[cfg(any(test, target_os = "linux"))]
                        {
                            updater.startup_record_applied = true;
                            updater.stored_auto_install_on_quit = record.state.auto_install_on_quit;
                        }
                        let origin_ready = updater.is_origin_resolved();
                        updater.snapshot.consent = record.state.update_consent;
                        updater.snapshot.auto_check_updates = record.state.auto_check_updates;
                        updater.snapshot.auto_install_on_quit =
                            if origin_ready && updater.snapshot.origin.can_self_update() {
                                record.state.auto_install_on_quit
                            } else {
                                false
                            };
                        updater.snapshot.last_checked_unix = record.state.last_checked_unix;
                        updater.snapshot.skipped_build = record.state.skipped_build;

                        if record.was_first_launch_recorded
                            && record.state.update_consent == UpdateConsent::Unasked
                            && updater.snapshot.store_corrupt.is_none()
                            && !updater.consent_prompt_dismissed_session
                        {
                            updater.snapshot.show_consent_prompt = true;
                        }

                        #[cfg(unix)]
                        if origin_ready && updater.snapshot.origin.can_self_update() {
                            should_prune_home = updater.backup_prune_home();
                        }

                        should_schedule = origin_ready
                            && updater.snapshot.background_check_enabled()
                            && updater.snapshot.store_corrupt.is_none();
                    }

                    updater.refresh_snapshot();
                }

                #[cfg(unix)]
                if let Some(home) = should_prune_home {
                    spawn_backup_prune(home);
                }

                if should_schedule {
                    Self::reschedule_periodic_check(true, cx);
                }
                notify_all_windows(cx);
            }
            Err(StoreError::Corrupt { path, reason }) => {
                Self::latch_corrupt_store(path, reason, cx);
            }
            Err(_) => {}
        }
    }

    /// Returns a cloned snapshot of current updater state, falling back safely
    /// to an inactive default if [`Self::init`] has not run.
    #[must_use]
    pub fn snapshot(cx: &App) -> UpdaterSnapshot {
        cx.try_global::<Self>()
            .map(|updater| updater.snapshot.clone())
            .unwrap_or_else(UpdaterSnapshot::default_uninitialized)
    }

    /// Re-reads macOS Sparkle settings (such as `canCheckForUpdates` after
    /// Sparkle's first-run permission dialog closes) and refreshes the UI
    /// snapshot if anything changed. No-op on non-Sparkle backends.
    pub fn refresh_sparkle_settings(cx: &mut App) {
        #[cfg(target_os = "macos")]
        {
            let mut changed = false;
            if let Some(updater) = try_global_mut(cx)
                && let Backend::Sparkle(bridge) = &updater.backend
            {
                let settings = bridge.read_settings();
                let prev_can_check = updater.snapshot.can_check_manually;
                let prev_consent = updater.snapshot.consent;
                let prev_auto_check = updater.snapshot.auto_check_updates;
                let prev_auto_install = updater.snapshot.auto_install_on_quit;
                let prev_last_checked = updater.snapshot.last_checked_unix;
                apply_sparkle_settings(&mut updater.snapshot, settings);
                updater
                    .snapshot
                    .recompute_derived(Some(settings.can_check_for_updates));
                if updater.snapshot.can_check_manually != prev_can_check
                    || updater.snapshot.consent != prev_consent
                    || updater.snapshot.auto_check_updates != prev_auto_check
                    || updater.snapshot.auto_install_on_quit != prev_auto_install
                    || updater.snapshot.last_checked_unix != prev_last_checked
                {
                    updater.snapshot.revision_count =
                        updater.snapshot.revision_count.wrapping_add(1);
                    changed = true;
                }
            }
            if changed {
                notify_all_windows(cx);
            }
        }
        #[cfg(not(target_os = "macos"))]
        let _ = cx;
    }

    /// Triggers an explicit user-initiated update check.
    ///
    /// On macOS bundled builds, delegates to `SPUStandardUpdaterController`'s
    /// `checkForUpdates:nil`. On Linux/Unix worker builds, checks immediately
    /// and bypasses any previously skipped build number.
    pub fn check_for_updates_manual(cx: &mut App) {
        let mut changed = false;
        if let Some(updater) = try_global_mut(cx) {
            #[cfg(target_os = "macos")]
            if !updater.snapshot.can_check_manually
                && let Backend::Sparkle(bridge) = &updater.backend
            {
                let (_can_proceed, refreshed) =
                    refresh_sparkle_before_manual_check(&mut updater.snapshot, |snapshot| {
                        let settings = bridge.read_settings();
                        apply_sparkle_settings(snapshot, settings);
                        settings.can_check_for_updates
                    });
                if refreshed {
                    updater.snapshot.revision_count =
                        updater.snapshot.revision_count.wrapping_add(1);
                    changed = true;
                }
            }
            if updater.snapshot.can_check_manually {
                let highest = updater.highest_seen_build.load(Ordering::Acquire);
                let skipped = updater.snapshot.skipped_build;
                match &mut updater.backend {
                    Backend::Inactive => {}
                    #[cfg(target_os = "macos")]
                    Backend::Sparkle(bridge) => {
                        if bridge.check_for_updates() {
                            updater.snapshot.state = EngineState::Checking;
                        }
                        let settings = bridge.read_settings();
                        apply_sparkle_settings(&mut updater.snapshot, settings);
                        updater.refresh_snapshot_with_sparkle(Some(settings.can_check_for_updates));
                        changed = true;
                    }
                    #[cfg(unix)]
                    Backend::Worker(worker) => {
                        updater.open_review_dialog = true;
                        updater.snapshot.banner_dismissed_build = None;
                        worker.check_now(true, highest, skipped, false);
                        updater.snapshot.state = EngineState::Checking;
                        updater.refresh_snapshot();
                        changed = true;
                    }
                }
            }
        }
        if changed {
            notify_all_windows(cx);
        }
    }

    /// Records the user's explicit consent decision for automatic background
    /// update checks.
    ///
    /// When `allowed` is `true` and the last check is absent or at least 24
    /// hours old, starts one background check after recording consent.
    pub fn set_consent(allowed: bool, cx: &mut App) {
        let consent = if allowed {
            UpdateConsent::Allowed
        } else {
            UpdateConsent::Declined
        };
        let mut persist_target: Option<Option<PathBuf>> = None;
        let mut trigger_overdue_check = false;
        let mut changed = false;

        if let Some(updater) = try_global_mut(cx) {
            if updater.store_corrupt.load(Ordering::Acquire) {
                return;
            }
            updater.snapshot.show_consent_prompt = false;
            updater.consent_prompt_dismissed_session = true;

            match &mut updater.backend {
                #[cfg(target_os = "macos")]
                Backend::Sparkle(bridge) => {
                    let was_enabled = updater.snapshot.auto_check_updates;
                    bridge.set_automatically_checks(allowed);
                    if !allowed || !was_enabled {
                        bridge.set_automatically_downloads(false);
                    }
                    let settings = bridge.read_settings();
                    apply_sparkle_settings(&mut updater.snapshot, settings);
                    updater.refresh_snapshot_with_sparkle(Some(settings.can_check_for_updates));
                    changed = true;
                }
                #[cfg(unix)]
                Backend::Worker(worker) => {
                    updater.snapshot.consent = consent;
                    updater.snapshot.auto_check_updates = allowed;
                    if !allowed {
                        updater.snapshot.auto_install_on_quit = false;
                        #[cfg(any(test, target_os = "linux"))]
                        {
                            updater.stored_auto_install_on_quit = false;
                        }
                        updater.periodic_task = None;
                        let cancelled_bg = worker.cancel_background_job();
                        worker.discard_staged_for_quit();
                        let downgrade_to_available = matches!(
                            &updater.snapshot.state,
                            EngineState::ReadyToInstall { update }
                                if worker.has_last_available(update.build)
                        );
                        if let Some(next) = clear_quit_staged_state(
                            &mut updater.snapshot,
                            cancelled_bg,
                            downgrade_to_available,
                        ) {
                            let _ = worker.apply_state(worker.generation(), next);
                        }
                    } else {
                        trigger_overdue_check = is_check_overdue(
                            updater.snapshot.last_checked_unix,
                            worker::current_unix_secs(),
                        );
                    }
                    persist_target = Some(updater.store_path_for_write());
                    updater.refresh_snapshot();
                    changed = true;
                }
                Backend::Inactive => {
                    updater.snapshot.consent = consent;
                    updater.snapshot.auto_check_updates = allowed;
                    if !allowed {
                        updater.snapshot.auto_install_on_quit = false;
                        #[cfg(any(test, target_os = "linux"))]
                        {
                            updater.stored_auto_install_on_quit = false;
                        }
                        let _ = clear_quit_staged_state(&mut updater.snapshot, false, false);
                    }
                    persist_target = Some(updater.store_path_for_write());
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
        }

        if let Some(store_override) = persist_target {
            Self::submit_store_mutation(
                store_override,
                move |path| match path {
                    Some(path) => updater_state::set_consent_at(&path, consent, allowed),
                    None => updater_state::set_consent(consent, allowed),
                },
                cx,
            );
        }

        if allowed {
            if trigger_overdue_check {
                Self::trigger_background_check_if_allowed(cx);
                Self::reschedule_periodic_check(false, cx);
            } else {
                Self::reschedule_periodic_check(true, cx);
            }
        }

        if changed {
            notify_all_windows(cx);
        }
    }

    /// Dismisses the non-blocking second-launch consent prompt for this session
    /// without persisting `Allowed` (leaves consent `Unasked` so zero
    /// background network requests occur).
    pub fn dismiss_consent_prompt(cx: &mut App) {
        let mut changed = false;
        if let Some(updater) = try_global_mut(cx) {
            updater.consent_prompt_dismissed_session = true;
            if updater.snapshot.show_consent_prompt {
                updater.snapshot.show_consent_prompt = false;
                updater.refresh_snapshot();
                changed = true;
            }
        }
        if changed {
            notify_all_windows(cx);
        }
    }

    /// Toggles automatic 24-hour background update checks.
    pub fn set_auto_check(enabled: bool, cx: &mut App) {
        let mut persist_target: Option<Option<PathBuf>> = None;
        let mut is_worker = false;
        let mut changed = false;

        if let Some(updater) = try_global_mut(cx) {
            if updater.store_corrupt.load(Ordering::Acquire) {
                return;
            }
            updater.snapshot.show_consent_prompt = false;
            updater.consent_prompt_dismissed_session = true;

            match &mut updater.backend {
                #[cfg(target_os = "macos")]
                Backend::Sparkle(bridge) => {
                    let was_enabled = updater.snapshot.auto_check_updates;
                    bridge.set_automatically_checks(enabled);
                    if !enabled || !was_enabled {
                        bridge.set_automatically_downloads(false);
                    }
                    let settings = bridge.read_settings();
                    apply_sparkle_settings(&mut updater.snapshot, settings);
                    updater.refresh_snapshot_with_sparkle(Some(settings.can_check_for_updates));
                    changed = true;
                }
                #[cfg(unix)]
                Backend::Worker(worker) => {
                    is_worker = true;
                    if enabled {
                        updater.snapshot.consent = UpdateConsent::Allowed;
                        updater.snapshot.auto_check_updates = true;
                    } else {
                        if updater.snapshot.consent != UpdateConsent::Allowed {
                            updater.snapshot.consent = UpdateConsent::Declined;
                        }
                        updater.snapshot.auto_check_updates = false;
                        updater.periodic_task = None;
                        let cancelled_bg = worker.cancel_background_job();
                        worker.discard_staged_for_quit();
                        let downgrade_to_available = matches!(
                            &updater.snapshot.state,
                            EngineState::ReadyToInstall { update }
                                if worker.has_last_available(update.build)
                        );
                        if let Some(next) = clear_quit_staged_state(
                            &mut updater.snapshot,
                            cancelled_bg,
                            downgrade_to_available,
                        ) {
                            let _ = worker.apply_state(worker.generation(), next);
                        }
                    }
                    persist_target = Some(updater.store_path_for_write());
                    updater.refresh_snapshot();
                    changed = true;
                }
                Backend::Inactive => {
                    if enabled {
                        updater.snapshot.consent = UpdateConsent::Allowed;
                        updater.snapshot.auto_check_updates = true;
                    } else {
                        if updater.snapshot.consent != UpdateConsent::Allowed {
                            updater.snapshot.consent = UpdateConsent::Declined;
                        }
                        updater.snapshot.auto_check_updates = false;
                        let _ = clear_quit_staged_state(&mut updater.snapshot, false, false);
                    }
                    persist_target = Some(updater.store_path_for_write());
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
        }

        if let Some(store_override) = persist_target {
            Self::submit_store_mutation(
                store_override,
                move |path| match path {
                    Some(path) => updater_state::set_auto_check_at(&path, enabled),
                    None => updater_state::set_auto_check(enabled),
                },
                cx,
            );
        }

        if is_worker && enabled {
            Self::reschedule_periodic_check(false, cx);
        }

        if changed {
            notify_all_windows(cx);
        }
    }

    /// Toggles optional default-OFF silent background download and install on
    /// quit (ignored on non-self-updatable Linux installs).
    pub fn set_auto_install_on_quit(enabled: bool, cx: &mut App) {
        let mut persist_target: Option<Option<PathBuf>> = None;
        let mut changed = false;

        if let Some(updater) = try_global_mut(cx) {
            if updater.store_corrupt.load(Ordering::Acquire) {
                return;
            }
            match &mut updater.backend {
                #[cfg(target_os = "macos")]
                Backend::Sparkle(bridge) => {
                    if enabled && !updater.snapshot.auto_check_updates {
                        return;
                    }
                    bridge.set_automatically_downloads(enabled);
                    let settings = bridge.read_settings();
                    apply_sparkle_settings(&mut updater.snapshot, settings);
                    updater.refresh_snapshot_with_sparkle(Some(settings.can_check_for_updates));
                    changed = true;
                }
                #[cfg(unix)]
                Backend::Worker(worker) => {
                    if !updater.snapshot.origin.can_self_update() {
                        return;
                    }
                    updater.snapshot.auto_install_on_quit = enabled;
                    #[cfg(any(test, target_os = "linux"))]
                    {
                        updater.stored_auto_install_on_quit = enabled;
                    }
                    if !enabled {
                        let cancelled_bg_dl = worker.cancel_background_download();
                        worker.discard_staged_for_quit();
                        let downgrade_to_available = matches!(
                            &updater.snapshot.state,
                            EngineState::ReadyToInstall { update }
                                if worker.has_last_available(update.build)
                        );
                        if let Some(next) = clear_quit_staged_state(
                            &mut updater.snapshot,
                            cancelled_bg_dl,
                            downgrade_to_available,
                        ) {
                            let _ = worker.apply_state(worker.generation(), next);
                        }
                    }
                    persist_target = Some(updater.store_path_for_write());
                    updater.refresh_snapshot();
                    changed = true;
                }
                Backend::Inactive => {
                    if !updater.snapshot.origin.can_self_update() {
                        return;
                    }
                    updater.snapshot.auto_install_on_quit = enabled;
                    #[cfg(any(test, target_os = "linux"))]
                    {
                        updater.stored_auto_install_on_quit = enabled;
                    }
                    if !enabled {
                        let _ = clear_quit_staged_state(&mut updater.snapshot, false, false);
                    }
                    persist_target = Some(updater.store_path_for_write());
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
        }

        if let Some(store_override) = persist_target {
            Self::submit_store_mutation(
                store_override,
                move |path| match path {
                    Some(path) => updater_state::set_auto_install_on_quit_at(&path, enabled),
                    None => updater_state::set_auto_install_on_quit(enabled),
                },
                cx,
            );
        }

        if changed {
            notify_all_windows(cx);
        }
    }

    /// Downloads, verifies, stages, drains active Git writes and drafts, swaps
    /// atomically, shuts down the single-instance socket listener, relaunches
    /// with zero CLI arguments, cleans up staging, and exits `0` (Linux
    /// user-local installs only).
    pub fn download_and_install_now(cx: &mut App) {
        #[cfg(unix)]
        let mut ready_update: Option<AvailableUpdate> = None;
        let mut changed = false;

        if let Some(updater) = try_global_mut(cx) {
            if updater.quit_in_flight
                || updater.store_corrupt.load(Ordering::Acquire)
                || updater.snapshot.draining_for_restart
                || updater.snapshot.uses_sparkle
                || !updater.snapshot.origin.can_self_update()
            {
                return;
            }
            let highest = updater.highest_seen_build.load(Ordering::Acquire);
            #[cfg(unix)]
            if let Backend::Worker(worker) = &mut updater.backend {
                match worker.start_download_and_stage(highest, false) {
                    Ok(Some(already_staged)) => {
                        ready_update = Some(already_staged);
                    }
                    Ok(None) => {
                        if let EngineState::Available(update) = &updater.snapshot.state {
                            let update = update.clone();
                            let total = update.archive_size;
                            updater.snapshot.state = EngineState::Downloading {
                                update,
                                downloaded_bytes: 0,
                                total_bytes: total,
                            };
                        }
                        updater.refresh_snapshot();
                        changed = true;
                    }
                    Err(message) => {
                        updater.snapshot.state = EngineState::Error { message };
                        updater.refresh_snapshot();
                        changed = true;
                    }
                }
            }
            #[cfg(not(unix))]
            let _ = highest;
        }

        #[cfg(unix)]
        if let Some(update) = ready_update {
            Self::begin_linux_restart_install(update, cx);
            return;
        }

        if changed {
            notify_all_windows(cx);
        }
    }

    /// Persists `skipped_build = Some(build)`, cleans up any staged update off
    /// the UI thread, and returns the updater state to `Idle`.
    pub fn skip_available_version(build: u64, cx: &mut App) {
        if build == 0 {
            return;
        }
        let mut persist_target: Option<Option<PathBuf>> = None;
        let mut changed = false;

        if let Some(updater) = try_global_mut(cx) {
            if updater.store_corrupt.load(Ordering::Acquire) {
                return;
            }
            #[cfg(unix)]
            if let Backend::Worker(worker) = &mut updater.backend {
                worker.reset_idle();
                worker.discard_staged();
            }
            updater.open_review_dialog = false;
            updater.snapshot.ready_on_quit = None;
            updater.snapshot.banner_dismissed_build = None;
            updater.snapshot.skipped_build = Some(build);
            updater.snapshot.state = EngineState::Idle;
            if !updater.snapshot.uses_sparkle {
                persist_target = Some(updater.store_path_for_write());
            }
            updater.refresh_snapshot();
            changed = true;
        }

        if let Some(store_override) = persist_target {
            Self::submit_store_mutation(
                store_override,
                move |path| match path {
                    Some(path) => updater_state::set_skipped_build_at(&path, Some(build)),
                    None => updater_state::set_skipped_build(Some(build)),
                },
                cx,
            );
        }

        if changed {
            notify_all_windows(cx);
        }
    }

    /// Dismisses the review dialog and update banner for this session without
    /// permanently skipping the available build.
    pub fn remind_later(cx: &mut App) {
        let mut changed = false;
        if let Some(updater) = try_global_mut(cx) {
            updater.open_review_dialog = false;
            if let Some(build) = updater.snapshot.current_available_build() {
                updater.snapshot.banner_dismissed_build = Some(build);
            }
            updater.refresh_snapshot();
            changed = true;
        }
        if changed {
            notify_all_windows(cx);
        }
    }

    /// Hides the subtle update cue banner for the currently available build
    /// while keeping Settings accurate.
    pub fn dismiss_banner(cx: &mut App) {
        let mut changed = false;
        if let Some(updater) = try_global_mut(cx)
            && let Some(build) = updater.snapshot.current_available_build()
        {
            updater.snapshot.banner_dismissed_build = Some(build);
            updater.refresh_snapshot();
            changed = true;
        }
        if changed {
            notify_all_windows(cx);
        }
    }

    /// Cancels any active check, download, or postponed restart drain, drops
    /// any pending Sparkle `installHandler` block, and reopens
    /// [`UpdateShutdownGate`].
    pub fn cancel_active_operation(cx: &mut App) {
        let mut changed = false;
        let mut gate_to_sync: Option<Arc<UpdateShutdownGate>> = None;
        if let Some(updater) = try_global_mut(cx) {
            if matches!(updater.snapshot.state, EngineState::Installing { .. }) {
                return;
            }
            #[cfg(target_os = "macos")]
            if matches!(&updater.backend, Backend::Sparkle(bridge) if bridge.is_relaunching()) {
                return;
            }
            updater.drain_generation = updater.drain_generation.wrapping_add(1);
            updater.drain_task = None;
            updater.open_review_dialog = false;
            updater.quit_in_flight = false;

            if updater.snapshot.draining_for_restart {
                updater.snapshot.draining_for_restart = false;
                updater.gate.reopen();
            }
            gate_to_sync = Some(Arc::clone(&updater.gate));

            match &mut updater.backend {
                #[cfg(target_os = "macos")]
                Backend::Sparkle(bridge) => {
                    bridge.cancel_postponed_restart();
                    updater.snapshot.state = EngineState::Idle;
                    let settings = bridge.read_settings();
                    apply_sparkle_settings(&mut updater.snapshot, settings);
                    updater.refresh_snapshot_with_sparkle(Some(settings.can_check_for_updates));
                    changed = true;
                }
                #[cfg(unix)]
                Backend::Worker(worker) => {
                    worker.cancel();
                    worker.discard_non_quit_staged();
                    updater.snapshot.state = EngineState::Idle;
                    updater.refresh_snapshot();
                    changed = true;
                }
                Backend::Inactive => {
                    if updater.snapshot.state.is_busy() {
                        updater.snapshot.state = EngineState::Idle;
                    }
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
        }
        if let Some(gate) = gate_to_sync {
            sync_single_instance_rejecting(&gate, cx);
        }
        if changed {
            notify_all_windows(cx);
        }
    }

    /// Explicit user recovery action in Settings that replaces a malformed
    /// `updater-state.json` with a fresh v1 store seeded at `installed.build`
    /// (never `0`).
    pub fn reset_corrupt_store(cx: &mut App) {
        let Some((installed_build, store_override)) = try_global_mut(cx).and_then(|u| {
            if u.reset_in_flight {
                return None;
            }
            u.reset_in_flight = true;
            u.snapshot.reset_in_flight = true;
            u.snapshot.reset_error = None;
            u.refresh_snapshot();
            Some((u.installed.build, u.store_path_for_write()))
        }) else {
            return;
        };
        notify_all_windows(cx);

        let writer = preferences_writer(cx);
        let receiver = writer.submit(move || match store_override {
            Some(path) => Ok(updater_state::reset_corrupt_at(&path, installed_build)),
            None => Ok(updater_state::reset_corrupt(installed_build)),
        });

        cx.spawn(async move |cx| {
            let reply = receiver.await;
            cx.update(|cx| {
                let mut changed = false;
                if let Some(updater) = try_global_mut(cx) {
                    updater.reset_in_flight = false;
                    updater.snapshot.reset_in_flight = false;
                    match reply {
                        Ok(Ok(Ok(fresh))) => {
                            updater.store_corrupt.store(false, Ordering::Release);
                            updater
                                .highest_seen_build
                                .store(fresh.highest_seen_build, Ordering::Release);
                            updater.snapshot.store_corrupt = None;
                            updater.snapshot.reset_error = None;
                            updater.snapshot.highest_seen_build = fresh.highest_seen_build;
                            #[cfg(any(test, target_os = "linux"))]
                            {
                                updater.stored_auto_install_on_quit = fresh.auto_install_on_quit;
                            }
                            updater.snapshot.show_consent_prompt = false;
                            updater.snapshot.state = EngineState::Idle;

                            #[cfg(target_os = "macos")]
                            if let Backend::Sparkle(bridge) = &mut updater.backend {
                                bridge.start_if_needed();
                                let settings = bridge.read_settings();
                                apply_sparkle_settings(&mut updater.snapshot, settings);
                                updater.refresh_snapshot_with_sparkle(Some(
                                    settings.can_check_for_updates,
                                ));
                                changed = true;
                            } else {
                                apply_stored_state(&mut updater.snapshot, &fresh);
                                updater.refresh_snapshot();
                                changed = true;
                            }

                            #[cfg(not(target_os = "macos"))]
                            {
                                apply_stored_state(&mut updater.snapshot, &fresh);
                                updater.refresh_snapshot();
                                changed = true;
                            }
                        }
                        Ok(Ok(Err(err))) => {
                            updater.snapshot.reset_error = Some(sanitize_ui_text(&err.to_string()));
                            updater.refresh_snapshot();
                            changed = true;
                        }
                        Ok(Err(err)) => {
                            updater.snapshot.reset_error = Some(sanitize_ui_text(&err.to_string()));
                            updater.refresh_snapshot();
                            changed = true;
                        }
                        Err(_) => {
                            updater.snapshot.reset_error =
                                Some("Unable to reset updater state file.".to_owned());
                            updater.refresh_snapshot();
                            changed = true;
                        }
                    }
                }
                if changed {
                    notify_all_windows(cx);
                }
            });
        })
        .detach();
    }

    /// Returns `true` while graceful quit, restart drain, or update
    /// installation is in flight.
    #[must_use]
    pub fn is_shutting_down(cx: &App) -> bool {
        cx.try_global::<Self>().is_some_and(|updater| {
            updater.quit_in_flight
                || updater.snapshot.draining_for_restart
                || matches!(updater.snapshot.state, EngineState::Installing { .. })
        })
    }

    /// Returns `true` once [`Self::begin_graceful_quit`] has latched shutdown.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn is_quitting(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|updater| updater.quit_in_flight)
    }

    /// Coordinates graceful application exit across `Quit` actions and Linux
    /// last-window close: latches [`UpdateShutdownGate`], drains active Git
    /// writes, pending drafts, and confined helpers off the UI thread, applies
    /// any verified Linux install-on-quit update without relaunching, and calls
    /// `cx.quit()`.
    pub fn begin_graceful_quit(cx: &mut App) {
        let writer = preferences_writer(cx);
        let gate = shutdown_gate_for(cx);
        let stop_helpers = stop_helpers_for(cx);

        let drain_generation = if let Some(updater) = try_global_mut(cx) {
            if updater.quit_in_flight
                || matches!(updater.snapshot.state, EngineState::Installing { .. })
            {
                return;
            }
            gate.latch_draining();
            #[cfg(unix)]
            if let Backend::Worker(worker) = &mut updater.backend {
                worker.cancel();
                worker.discard_non_quit_staged();
            }
            updater.quit_in_flight = true;
            updater.snapshot.draining_for_restart = true;
            updater.drain_generation = updater.drain_generation.wrapping_add(1);
            let generation = updater.drain_generation;
            updater.refresh_snapshot();
            Some(generation)
        } else {
            gate.latch_draining();
            None
        };
        sync_single_instance_rejecting(&gate, cx);
        notify_all_windows(cx);

        let task = cx.spawn(async move |cx| {
            let outcome =
                drain_writes_and_drafts_with_stopper(Arc::clone(&gate), writer, stop_helpers, cx)
                    .await;
            if outcome == HelperDrainOutcome::Aborted {
                cx.update(|cx| {
                    let mut still_current = drain_generation.is_none();
                    if let Some(updater) = try_global_mut(cx)
                        && drain_generation == Some(updater.drain_generation)
                    {
                        still_current = true;
                        updater.quit_in_flight = false;
                        updater.snapshot.draining_for_restart = false;
                        updater.refresh_snapshot();
                    }
                    if still_current && !cx.windows().is_empty() {
                        gate.reopen();
                    }
                    sync_single_instance_rejecting(&gate, cx);
                    notify_all_windows(cx);
                    #[cfg(not(target_os = "macos"))]
                    if still_current {
                        quit_if_windowless(cx);
                    }
                    #[cfg(target_os = "macos")]
                    let _ = still_current;
                });
                return;
            }
            let helpers_stopped = outcome == HelperDrainOutcome::Drained;

            cx.update(|cx| {
                let still_valid = gate.is_draining()
                    && gate.pending_writes() == 0
                    && cx
                        .try_global::<Self>()
                        .is_none_or(|updater| drain_generation == Some(updater.drain_generation));
                if !still_valid {
                    let mut still_current = drain_generation.is_none();
                    if let Some(updater) = try_global_mut(cx)
                        && drain_generation == Some(updater.drain_generation)
                    {
                        still_current = true;
                        updater.quit_in_flight = false;
                        updater.snapshot.draining_for_restart = false;
                        updater.refresh_snapshot();
                        notify_all_windows(cx);
                    }
                    if still_current && !cx.windows().is_empty() {
                        gate.reopen();
                    }
                    sync_single_instance_rejecting(&gate, cx);
                    #[cfg(not(target_os = "macos"))]
                    if still_current {
                        quit_if_windowless(cx);
                    }
                    #[cfg(target_os = "macos")]
                    let _ = still_current;
                    return;
                }

                #[cfg(unix)]
                let quit_stage_action = if let Some(updater) = try_global_mut(cx) {
                    let allow_quit_swap = helpers_stopped
                        && updater.snapshot.background_install_on_quit_enabled()
                        && !updater.store_corrupt.load(Ordering::Acquire);
                    if let Backend::Worker(worker) = &mut updater.backend {
                        if allow_quit_swap {
                            if let Some(entry) = worker.take_staged_for_quit() {
                                updater.snapshot.state = EngineState::Installing {
                                    update: entry.update.clone(),
                                };
                                updater.snapshot.ready_on_quit = None;
                                updater.refresh_snapshot();
                                Some((entry, true))
                            } else {
                                worker.take_staged().map(|entry| (entry, false))
                            }
                        } else {
                            let had_ready = updater.snapshot.ready_on_quit.take().is_some();
                            let skipped = worker.take_staged();
                            if !helpers_stopped
                                && (had_ready
                                    || skipped.as_ref().is_some_and(|entry| entry.install_on_quit))
                            {
                                eprintln!(
                                    "GitTurtle update on quit skipped: preview helper processes did not stop in time."
                                );
                            }
                            if had_ready || skipped.is_some() {
                                updater.refresh_snapshot();
                            }
                            skipped.map(|entry| (entry, false))
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };
                #[cfg(not(unix))]
                let _ = helpers_stopped;

                #[cfg(unix)]
                if let Some((entry, should_apply)) = quit_stage_action {
                    // Detach the post-take_staged_for_quit swap/cleanup + quit task so
                    // nothing can cancel it mid-swap or drop staging cleanup before exit.
                    cx.spawn(async move |cx| {
                        if should_apply {
                            let result =
                                run_on_dedicated_thread("gitturtle-updater-quit", move || {
                                    worker::execute_linux_swap_on_quit(entry.staged)
                                })
                                .await;
                            if let Some(Err(message)) = result {
                                eprintln!("GitTurtle update on quit failed: {message}");
                            }
                        } else {
                            let _ = run_on_dedicated_thread("gitturtle-updater-clean", move || {
                                entry.staged.cleanup();
                            })
                            .await;
                        }
                        cx.update(|cx| {
                            #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
                            macos::approve_immediate_terminate();
                            #[cfg(any(test, feature = "test-support"))]
                            if let Some(updater) = try_global_mut(cx) {
                                updater.quit_dispatched = true;
                            }
                            cx.quit();
                        });
                    })
                    .detach();
                    if let Some(updater) = try_global_mut(cx) {
                        updater.drain_task = None;
                    }
                    notify_all_windows(cx);
                    return;
                }

                #[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
                macos::approve_immediate_terminate();
                if let Some(updater) = try_global_mut(cx) {
                    updater.drain_task = None;
                    #[cfg(any(test, feature = "test-support"))]
                    {
                        updater.quit_dispatched = true;
                    }
                }
                cx.quit();
            });
        });

        if let Some(updater) = try_global_mut(cx) {
            updater.drain_task = Some(task);
        } else {
            task.detach();
        }
    }

    /// Returns `true` when the non-Sparkle update review dialog should be shown
    /// (for example after an explicit manual check on Linux).
    #[must_use]
    pub fn should_open_review_dialog(cx: &App) -> bool {
        cx.try_global::<Self>().is_some_and(|updater| {
            updater.open_review_dialog
                && !updater.snapshot.uses_sparkle
                && !matches!(updater.snapshot.state, EngineState::Idle)
        })
    }

    #[cfg(unix)]
    fn begin_linux_restart_install(update: AvailableUpdate, cx: &mut App) {
        let writer = preferences_writer(cx);
        let gate = shutdown_gate_for(cx);
        let stop_helpers = stop_helpers_for(cx);

        let Some(generation) = try_global_mut(cx).and_then(|updater| {
            if updater.quit_in_flight
                || updater.store_corrupt.load(Ordering::Acquire)
                || matches!(updater.snapshot.state, EngineState::Installing { .. })
            {
                return None;
            }
            gate.latch_draining();
            updater.snapshot.draining_for_restart = true;
            updater.snapshot.state = EngineState::WaitingForGitWrites {
                update: update.clone(),
            };
            updater.drain_generation = updater.drain_generation.wrapping_add(1);
            let generation = updater.drain_generation;
            updater.refresh_snapshot();
            Some(generation)
        }) else {
            return;
        };
        sync_single_instance_rejecting(&gate, cx);
        notify_all_windows(cx);

        let task = cx.spawn(async move |cx| {
            let outcome =
                drain_writes_and_drafts_with_stopper(Arc::clone(&gate), writer, stop_helpers, cx)
                    .await;
            if outcome != HelperDrainOutcome::Drained {
                cx.update(|cx| {
                    let mut still_current = false;
                    if let Some(updater) = try_global_mut(cx)
                        && updater.drain_generation == generation
                    {
                        still_current = true;
                        if let Backend::Worker(worker) = &mut updater.backend {
                            worker.discard_non_quit_staged();
                        }
                        updater.drain_task = None;
                        gate.reopen();
                        updater.snapshot.draining_for_restart = false;
                        updater.snapshot.state = if outcome == HelperDrainOutcome::HelpersTimedOut {
                            EngineState::Error {
                                message: HELPER_STOP_TIMEOUT_ERROR.to_owned(),
                            }
                        } else {
                            EngineState::Idle
                        };
                        updater.refresh_snapshot();
                    }
                    sync_single_instance_rejecting(&gate, cx);
                    notify_all_windows(cx);
                    #[cfg(not(target_os = "macos"))]
                    if still_current {
                        quit_if_windowless(cx);
                    }
                    #[cfg(target_os = "macos")]
                    let _ = still_current;
                });
                return;
            }

            cx.update(|cx| {
                let staged_entry = {
                    let Some(updater) = try_global_mut(cx) else {
                        return;
                    };
                    if updater.drain_generation != generation {
                        return;
                    }
                    if !gate.is_draining() || gate.pending_writes() > 0 {
                        gate.reopen();
                        updater.snapshot.draining_for_restart = false;
                        updater.snapshot.state = EngineState::Idle;
                        updater.refresh_snapshot();
                        sync_single_instance_rejecting(&gate, cx);
                        notify_all_windows(cx);
                        #[cfg(not(target_os = "macos"))]
                        quit_if_windowless(cx);
                        return;
                    }
                    if updater.store_corrupt.load(Ordering::Acquire) {
                        if let Backend::Worker(worker) = &mut updater.backend {
                            worker.discard_staged();
                        }
                        gate.reopen();
                        updater.snapshot.draining_for_restart = false;
                        updater.snapshot.ready_on_quit = None;
                        updater.snapshot.state = EngineState::Idle;
                        updater.refresh_snapshot();
                        sync_single_instance_rejecting(&gate, cx);
                        notify_all_windows(cx);
                        #[cfg(not(target_os = "macos"))]
                        quit_if_windowless(cx);
                        return;
                    }
                    let Backend::Worker(worker) = &mut updater.backend else {
                        gate.reopen();
                        updater.snapshot.draining_for_restart = false;
                        updater.snapshot.state = EngineState::Idle;
                        updater.refresh_snapshot();
                        sync_single_instance_rejecting(&gate, cx);
                        notify_all_windows(cx);
                        #[cfg(not(target_os = "macos"))]
                        quit_if_windowless(cx);
                        return;
                    };
                    match worker.take_staged() {
                        Some(entry) => {
                            updater.snapshot.state = EngineState::Installing {
                                update: entry.update.clone(),
                            };
                            updater.snapshot.ready_on_quit = None;
                            updater.refresh_snapshot();
                            entry
                        }
                        None => {
                            gate.reopen();
                            updater.snapshot.draining_for_restart = false;
                            updater.snapshot.state = EngineState::Error {
                                message: "Staged update is no longer available.".to_owned(),
                            };
                            updater.refresh_snapshot();
                            sync_single_instance_rejecting(&gate, cx);
                            notify_all_windows(cx);
                            #[cfg(not(target_os = "macos"))]
                            quit_if_windowless(cx);
                            return;
                        }
                    }
                };

                // Detach the post-take_staged swap + exit task so nothing can
                // drop or cancel it once `EngineState::Installing` is latched.
                let gate_for_swap = Arc::clone(&gate);
                cx.spawn(async move |cx| {
                    let swap_result =
                        run_on_dedicated_thread("gitturtle-updater-swap", move || {
                            worker::execute_linux_swap_and_relaunch(staged_entry.staged)
                        })
                        .await
                        .unwrap_or_else(|| {
                            Err("Unable to start update swap worker thread.".to_owned())
                        });

                    match swap_result {
                        Ok(()) => {
                            #[cfg(not(any(test, feature = "test-support")))]
                            {
                                std::process::exit(0);
                            }
                            #[cfg(any(test, feature = "test-support"))]
                            {
                                gate_for_swap.reopen();
                                cx.update(|cx| {
                                    if let Some(updater) = try_global_mut(cx) {
                                        updater.snapshot.draining_for_restart = false;
                                        updater.snapshot.ready_on_quit = None;
                                        updater.snapshot.state = EngineState::Idle;
                                        updater.refresh_snapshot();
                                    }
                                    notify_all_windows(cx);
                                });
                            }
                        }
                        Err(message) => {
                            gate_for_swap.reopen();
                            cx.update(|cx| {
                                let windowless = cx.windows().is_empty();
                                #[cfg(target_os = "linux")]
                                if !windowless {
                                    (host().restore_single_instance_listener)(cx);
                                }
                                if let Some(updater) = try_global_mut(cx) {
                                    updater.snapshot.draining_for_restart = false;
                                    updater.snapshot.ready_on_quit = None;
                                    updater.snapshot.state = EngineState::Error { message };
                                    updater.refresh_snapshot();
                                }
                                sync_single_instance_rejecting(&gate_for_swap, cx);
                                notify_all_windows(cx);
                                #[cfg(not(target_os = "macos"))]
                                if windowless {
                                    quit_if_windowless(cx);
                                }
                                #[cfg(target_os = "macos")]
                                let _ = windowless;
                            });
                        }
                    }
                })
                .detach();
                if let Some(updater) = try_global_mut(cx) {
                    updater.drain_task = None;
                }
                notify_all_windows(cx);
            });
        });

        if let Some(updater) = try_global_mut(cx) {
            updater.drain_task = Some(task);
        } else {
            task.detach();
        }
    }

    fn trigger_background_check_if_allowed(cx: &mut App) {
        #[cfg(unix)]
        {
            let mut changed = false;
            if let Some(updater) = try_global_mut(cx) {
                if !updater.is_origin_resolved()
                    || updater.store_corrupt.load(Ordering::Acquire)
                    || updater.snapshot.draining_for_restart
                    || updater.snapshot.state.is_busy()
                    || !updater.snapshot.background_check_enabled()
                {
                    return;
                }
                let now = worker::current_unix_secs();
                if !is_check_overdue(updater.snapshot.last_checked_unix, now) {
                    return;
                }
                let highest = updater.highest_seen_build.load(Ordering::Acquire);
                let skipped = updater.snapshot.skipped_build;
                let auto_download = updater.snapshot.background_install_on_quit_enabled();
                if let Backend::Worker(worker) = &mut updater.backend {
                    worker.check_now(false, highest, skipped, auto_download);
                    updater.snapshot.state = EngineState::Checking;
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            if changed {
                notify_all_windows(cx);
            }
        }
        #[cfg(not(unix))]
        let _ = cx;
    }

    fn reschedule_periodic_check(check_immediately_if_overdue: bool, cx: &mut App) {
        #[cfg(unix)]
        {
            let initial_delay = {
                let Some(updater) = try_global_mut(cx) else {
                    return;
                };
                if !updater.is_origin_resolved()
                    || updater.snapshot.uses_sparkle
                    || updater.store_corrupt.load(Ordering::Acquire)
                    || !updater.snapshot.background_check_enabled()
                    || !matches!(updater.backend, Backend::Worker(_))
                {
                    updater.periodic_task = None;
                    return;
                }
                if check_immediately_if_overdue {
                    remaining_check_delay(
                        updater.snapshot.last_checked_unix,
                        worker::current_unix_secs(),
                    )
                } else {
                    Duration::from_secs(DEFAULT_CHECK_INTERVAL_SECS)
                }
            };

            let task = cx.spawn(async move |cx| {
                let mut wait = initial_delay;
                loop {
                    if !wait.is_zero() {
                        cx.background_executor().timer(wait).await;
                    }
                    let keep_running = cx.update(|cx| {
                        let enabled = cx.try_global::<Self>().is_some_and(|updater| {
                            !updater.snapshot.uses_sparkle
                                && updater.snapshot.store_corrupt.is_none()
                                && updater.snapshot.background_check_enabled()
                                && matches!(updater.backend, Backend::Worker(_))
                        });
                        if !enabled {
                            return false;
                        }
                        Self::trigger_background_check_if_allowed(cx);
                        true
                    });
                    if !keep_running {
                        break;
                    }
                    wait = Duration::from_secs(DEFAULT_CHECK_INTERVAL_SECS);
                }
            });

            if let Some(updater) = try_global_mut(cx) {
                updater.periodic_task = Some(task);
            }
        }
        #[cfg(not(unix))]
        let _ = (check_immediately_if_overdue, cx);
    }

    fn submit_store_mutation(
        store_override: Option<PathBuf>,
        mutate: impl FnOnce(Option<PathBuf>) -> Result<StoredUpdaterState, StoreError> + Send + 'static,
        cx: &mut App,
    ) {
        let writer = preferences_writer(cx);
        let receiver = writer.submit(move || Ok(mutate(store_override)));
        cx.spawn(async move |cx| {
            let Ok(Ok(result)) = receiver.await else {
                return;
            };
            if let Err(StoreError::Corrupt { path, reason }) = result {
                cx.update(|cx| Self::latch_corrupt_store(path, reason, cx));
            }
        })
        .detach();
    }

    fn latch_corrupt_store(path: PathBuf, reason: String, cx: &mut App) {
        let mut changed = false;
        if let Some(updater) = try_global_mut(cx) {
            updater.store_corrupt.store(true, Ordering::Release);
            updater.periodic_task = None;
            updater.snapshot.show_consent_prompt = false;
            updater.snapshot.store_corrupt = Some(format_corrupt_summary(&reason));
            updater.snapshot.reset_error = None;
            if !updater.reset_in_flight {
                updater.snapshot.reset_in_flight = false;
            }
            if !path.as_os_str().is_empty() {
                updater.snapshot.store_path = Some(path);
            }
            #[cfg(unix)]
            if let Backend::Worker(worker) = &mut updater.backend {
                let cancelled_bg = worker.cancel_background_job();
                worker.discard_staged_for_quit();
                if let Some(next) =
                    clear_quit_staged_state(&mut updater.snapshot, cancelled_bg, false)
                {
                    let _ = worker.apply_state(worker.generation(), next);
                }
            } else {
                let _ = clear_quit_staged_state(&mut updater.snapshot, false, false);
            }
            #[cfg(not(unix))]
            {
                let _ = clear_quit_staged_state(&mut updater.snapshot, false, false);
            }
            updater.refresh_snapshot();
            changed = true;
        }
        if changed {
            notify_all_windows(cx);
        }
    }

    fn is_origin_resolved(&self) -> bool {
        #[cfg(any(test, target_os = "linux"))]
        {
            self.origin_resolved
        }
        #[cfg(not(any(test, target_os = "linux")))]
        {
            true
        }
    }

    #[cfg(unix)]
    fn backup_prune_home(&self) -> Option<PathBuf> {
        #[cfg(any(test, feature = "test-support"))]
        {
            if !self.skip_backup_prune_in_test {
                self.prune_home_override.clone()
            } else {
                None
            }
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            worker::resolve_home_dir()
        }
    }

    fn store_path_for_write(&self) -> Option<PathBuf> {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.store_path_override.clone()
        }
        #[cfg(not(any(test, feature = "test-support")))]
        {
            None
        }
    }

    fn refresh_snapshot(&mut self) {
        #[cfg(target_os = "macos")]
        let sparkle_can_check = if let Backend::Sparkle(bridge) = &self.backend {
            Some(bridge.read_settings().can_check_for_updates)
        } else {
            None
        };
        #[cfg(not(target_os = "macos"))]
        let sparkle_can_check = None;

        self.refresh_snapshot_with_sparkle(sparkle_can_check);
    }

    fn refresh_snapshot_with_sparkle(&mut self, sparkle_can_check: Option<bool>) {
        self.snapshot.recompute_derived(sparkle_can_check);
        self.snapshot.revision_count = self.snapshot.revision_count.wrapping_add(1);
    }

    /// Initializes `AppUpdater` with an injected [`HttpTransport`], [`KeyRing`],
    /// and isolated temporary `updater-state.json` directory for deterministic
    /// offline tests (never reads/writes the developer's real app data dir).
    #[cfg(any(test, feature = "test-support"))]
    pub fn init_for_test(
        origin: InstallOrigin,
        store: LoadOutcome,
        transport: Arc<dyn HttpTransport>,
        keyring: KeyRing,
        installed: InstalledIdentity,
        cx: &mut App,
    ) {
        let temp_dir = TestTempDir::new();
        let store_path_override = match &store {
            LoadOutcome::Corrupt { path, .. } if !path.as_os_str().is_empty() => Some(path.clone()),
            _ => temp_dir
                .as_ref()
                .map(|dir| dir.path.join("updater-state.json")),
        };
        if let LoadOutcome::Loaded(ref state) = store
            && let Some(ref path) = store_path_override
        {
            let seed = state.clone();
            let _ = updater_state::update_at(path, |target| *target = seed);
        }
        Self::init_for_test_inner(
            origin,
            store,
            store_path_override,
            temp_dir,
            transport,
            keyring,
            installed,
            cx,
        );
    }

    /// Like [`Self::init_for_test`], but binds persistence directly to the
    /// caller-owned `store_path` so tests can inspect `updater-state.json` on disk.
    #[cfg(any(test, feature = "test-support"))]
    pub fn init_for_test_at(
        origin: InstallOrigin,
        store_path: PathBuf,
        store: LoadOutcome,
        transport: Arc<dyn HttpTransport>,
        keyring: KeyRing,
        installed: InstalledIdentity,
        cx: &mut App,
    ) {
        Self::init_for_test_inner(
            origin,
            store,
            Some(store_path),
            None,
            transport,
            keyring,
            installed,
            cx,
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    #[expect(
        clippy::too_many_arguments,
        reason = "test-only constructor assembling isolated store, transport, keyring, and identity"
    )]
    fn init_for_test_inner(
        origin: InstallOrigin,
        store: LoadOutcome,
        store_path_override: Option<PathBuf>,
        temp_dir: Option<TestTempDir>,
        transport: Arc<dyn HttpTransport>,
        keyring: KeyRing,
        installed: InstalledIdentity,
        cx: &mut App,
    ) {
        let (stored_state, store_corrupt_text, parsed_store_path) = unpack_load_outcome(store);
        let is_corrupt = store_corrupt_text.is_some();
        let highest_seen_build = Arc::new(AtomicU64::new(stored_state.highest_seen_build));
        let store_corrupt = Arc::new(AtomicBool::new(is_corrupt));

        let (worker_tx, worker_rx) = mpsc::unbounded();
        let worker = worker::WorkerBackend::new(
            transport,
            keyring,
            installed.clone(),
            origin.clone(),
            worker_tx,
        );
        let event_task = spawn_worker_event_task(worker_rx, cx);

        let mut snapshot = UpdaterSnapshot {
            origin: origin.clone(),
            state: EngineState::Idle,
            consent: stored_state.update_consent,
            auto_check_updates: stored_state.auto_check_updates,
            auto_install_on_quit: if origin.can_self_update() {
                stored_state.auto_install_on_quit
            } else {
                false
            },
            last_checked_unix: stored_state.last_checked_unix,
            skipped_build: stored_state.skipped_build,
            highest_seen_build: stored_state.highest_seen_build,
            store_corrupt: store_corrupt_text,
            store_path: store_path_override.clone().or(parsed_store_path),
            reset_error: None,
            reset_in_flight: false,
            show_consent_prompt: false,
            banner_dismissed_build: None,
            ready_on_quit: None,
            draining_for_restart: false,
            can_check_manually: false,
            uses_sparkle: false,
            status_summary: String::new(),
            revision_count: 1,
        };
        snapshot.recompute_derived(None);

        cx.set_global(Self {
            backend: Backend::Worker(Box::new(worker)),
            gate: UpdateShutdownGate::isolated_for_test(),
            installed,
            snapshot,
            highest_seen_build,
            store_corrupt,
            startup_recorded: false,
            #[cfg(any(test, target_os = "linux"))]
            origin_resolved: true,
            #[cfg(any(test, target_os = "linux"))]
            startup_record_applied: false,
            #[cfg(any(test, target_os = "linux"))]
            stored_auto_install_on_quit: stored_state.auto_install_on_quit,
            consent_prompt_dismissed_session: false,
            open_review_dialog: false,
            reset_in_flight: false,
            quit_in_flight: false,
            drain_generation: 0,
            _event_task: Some(event_task),
            periodic_task: None,
            drain_task: None,
            store_path_override,
            _test_temp_dir: temp_dir,
            prune_home_override: None,
            skip_backup_prune_in_test: true,
            helper_stop_override: None,
            quit_dispatched: false,
        });
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_helper_stop_override_for_test(value: Option<bool>, cx: &mut App) {
        if let Some(updater) = try_global_mut(cx) {
            updater.helper_stop_override = value;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn quit_dispatched_for_test(cx: &App) -> bool {
        cx.try_global::<Self>()
            .is_some_and(|updater| updater.quit_dispatched)
    }

    #[cfg(all(any(test, feature = "test-support"), unix))]
    pub fn begin_linux_restart_install_for_test(update: AvailableUpdate, cx: &mut App) {
        Self::begin_linux_restart_install(update, cx);
    }

    /// Returns this `AppUpdater`'s isolated test shutdown gate (falling back to
    /// the global gate only when no `AppUpdater` global is installed).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn shutdown_gate_for_test(cx: &App) -> Arc<UpdateShutdownGate> {
        shutdown_gate_for(cx)
    }

    #[cfg(test)]
    fn set_origin_unresolved_for_test(cx: &mut App) {
        if let Some(updater) = try_global_mut(cx) {
            updater.origin_resolved = false;
        }
    }

    #[cfg(test)]
    fn worker_sender_for_test(cx: &App) -> Option<mpsc::UnboundedSender<worker::WorkerEvent>> {
        let updater = cx.try_global::<Self>()?;
        let Backend::Worker(worker) = &updater.backend else {
            return None;
        };
        Some(worker.events_sender_for_test())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn worker_generation_for_test(cx: &App) -> Option<u64> {
        let updater = cx.try_global::<Self>()?;
        let Backend::Worker(worker) = &updater.backend else {
            return None;
        };
        Some(worker.generation())
    }

    /// Runs the clean-startup settle path against the isolated test store.
    #[cfg(any(test, feature = "test-support"))]
    pub fn record_clean_startup_for_test(cx: &mut App) {
        Self::record_clean_startup_inner(cx);
    }

    /// Replaces the cached [`UpdaterSnapshot`] directly for narrow-layout,
    /// typography, theme, and accessibility view tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_snapshot_for_test(mut snapshot: UpdaterSnapshot, cx: &mut App) {
        if let Some(updater) = try_global_mut(cx) {
            let next_rev = updater.snapshot.revision_count.wrapping_add(1);
            snapshot.revision_count = next_rev;
            updater.snapshot = snapshot;
        } else {
            #[cfg(any(test, target_os = "linux"))]
            let stored_auto_install_on_quit = snapshot.auto_install_on_quit;
            snapshot.revision_count = snapshot.revision_count.max(1);
            cx.set_global(Self {
                backend: Backend::Inactive,
                gate: UpdateShutdownGate::isolated_for_test(),
                installed: (host().installed_identity)(),
                highest_seen_build: Arc::new(AtomicU64::new(snapshot.highest_seen_build)),
                store_corrupt: Arc::new(AtomicBool::new(snapshot.store_corrupt.is_some())),
                snapshot,
                startup_recorded: false,
                #[cfg(any(test, target_os = "linux"))]
                origin_resolved: true,
                #[cfg(any(test, target_os = "linux"))]
                startup_record_applied: false,
                #[cfg(any(test, target_os = "linux"))]
                stored_auto_install_on_quit,
                consent_prompt_dismissed_session: false,
                open_review_dialog: false,
                reset_in_flight: false,
                quit_in_flight: false,
                drain_generation: 0,
                _event_task: None,
                periodic_task: None,
                drain_task: None,
                store_path_override: None,
                _test_temp_dir: None,
                prune_home_override: None,
                skip_backup_prune_in_test: true,
                helper_stop_override: None,
                quit_dispatched: false,
            });
        }
        notify_all_windows(cx);
    }
}

fn stop_helpers_for(cx: &App) -> Option<fn(Duration) -> bool> {
    #[cfg(any(test, feature = "test-support"))]
    if let Some(override_val) = cx
        .try_global::<AppUpdater>()
        .and_then(|updater| updater.helper_stop_override)
    {
        return Some(if override_val { |_| true } else { |_| false });
    }
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = cx;
    None
}

fn shutdown_gate_for(cx: &App) -> Arc<UpdateShutdownGate> {
    cx.try_global::<AppUpdater>()
        .map(|updater| Arc::clone(&updater.gate))
        .unwrap_or_else(|| Arc::clone(global_shutdown_gate()))
}

fn clear_quit_staged_state(
    snapshot: &mut UpdaterSnapshot,
    cancelled_background_job: bool,
    downgrade_to_available: bool,
) -> Option<EngineState> {
    let had_ready_on_quit = snapshot.ready_on_quit.take().is_some();
    if cancelled_background_job
        && snapshot.state.is_busy()
        && !matches!(
            snapshot.state,
            EngineState::Installing { .. } | EngineState::WaitingForGitWrites { .. }
        )
    {
        snapshot.state = EngineState::Idle;
        return None;
    }
    if had_ready_on_quit && let EngineState::ReadyToInstall { update } = &snapshot.state {
        let next = if downgrade_to_available {
            EngineState::Available(update.clone())
        } else {
            EngineState::Idle
        };
        snapshot.state = next.clone();
        return Some(next);
    }
    None
}

#[cfg(unix)]
fn spawn_backup_prune(home: PathBuf) {
    let _ = std::thread::Builder::new()
        .name("gitturtle-prune-bak".to_owned())
        .spawn(move || {
            let _ = prune_previous_backups_with_retry(BACKUP_PRUNE_RETRY_DELAYS, || {
                gitturtle_updater::prune_previous_backups(&home)
            });
        });
}

#[cfg(unix)]
fn prune_previous_backups_with_retry<F>(
    retry_delays: &[Duration],
    mut prune_fn: F,
) -> Result<usize, UpdaterError>
where
    F: FnMut() -> Result<usize, UpdaterError>,
{
    let mut result = prune_fn();
    for &delay in retry_delays {
        if !matches!(result, Err(UpdaterError::AlreadyLocked)) {
            return result;
        }
        std::thread::sleep(delay);
        result = prune_fn();
    }
    result
}

fn unpack_load_outcome(
    outcome: LoadOutcome,
) -> (StoredUpdaterState, Option<String>, Option<PathBuf>) {
    match outcome {
        LoadOutcome::Missing(state) | LoadOutcome::Loaded(state) => {
            (state, None, updater_state::store_path().ok())
        }
        LoadOutcome::Corrupt { path, reason } => {
            let summary = format_corrupt_summary(&reason);
            let stored_path = if path.as_os_str().is_empty() {
                updater_state::store_path().ok()
            } else {
                Some(path)
            };
            (StoredUpdaterState::default(), Some(summary), stored_path)
        }
    }
}

fn apply_stored_state(snapshot: &mut UpdaterSnapshot, stored: &StoredUpdaterState) {
    snapshot.consent = stored.update_consent;
    snapshot.auto_check_updates = stored.auto_check_updates;
    snapshot.auto_install_on_quit = if snapshot.origin.can_self_update() {
        stored.auto_install_on_quit
    } else {
        false
    };
    snapshot.last_checked_unix = stored.last_checked_unix;
    snapshot.skipped_build = stored.skipped_build;
    snapshot.highest_seen_build = stored.highest_seen_build;
}

#[cfg(target_os = "macos")]
fn apply_sparkle_settings(snapshot: &mut UpdaterSnapshot, settings: macos::SparkleSettings) {
    snapshot.consent = settings.consent;
    snapshot.auto_check_updates = settings.automatically_checks;
    snapshot.auto_install_on_quit =
        settings.automatically_checks && settings.automatically_downloads;
    snapshot.last_checked_unix = settings.last_checked_unix;
    if settings.session_in_progress && matches!(snapshot.state, EngineState::Idle) {
        snapshot.state = EngineState::Checking;
    }
}

#[cfg(unix)]
#[cfg_attr(
    all(target_os = "macos", not(any(test, feature = "test-support"))),
    expect(
        dead_code,
        reason = "Unix worker event loop runs on non-macOS Unix and in macOS unit tests"
    )
)]
fn spawn_worker_event_task(
    mut receiver: mpsc::UnboundedReceiver<worker::WorkerEvent>,
    cx: &mut App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| handle_worker_event(event, cx));
        }
    })
}

#[cfg(unix)]
#[cfg_attr(
    all(target_os = "macos", not(any(test, feature = "test-support"))),
    expect(
        dead_code,
        reason = "Unix worker event handler runs on non-macOS Unix and in macOS unit tests"
    )
)]
fn handle_worker_event(event: worker::WorkerEvent, cx: &mut App) {
    let mut record_timestamp: Option<(Option<PathBuf>, i64)> = None;
    let mut restart_install_update: Option<AvailableUpdate> = None;
    #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
    let mut should_prune_home: Option<PathBuf> = None;
    #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
    let mut should_schedule = false;
    let mut changed = false;

    if let Some(updater) = try_global_mut(cx) {
        let store_override = updater.store_path_for_write();
        let Backend::Worker(worker) = &mut updater.backend else {
            return;
        };

        match event {
            worker::WorkerEvent::CheckRecorded {
                generation,
                checked_at_unix,
            } => {
                if worker.generation() == generation {
                    updater.snapshot.last_checked_unix = Some(checked_at_unix);
                    record_timestamp = Some((store_override, checked_at_unix));
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::UpToDate {
                generation,
                manual,
                checked_at_unix,
                stale_feed_note,
            } => {
                let next = EngineState::UpToDate {
                    checked_at_unix: Some(checked_at_unix),
                    stale_feed_note,
                };
                if worker.apply_state(generation, next.clone()) {
                    updater.snapshot.last_checked_unix = Some(checked_at_unix);
                    updater.snapshot.state = next;
                    if manual {
                        updater.open_review_dialog = true;
                    }
                    record_timestamp = Some((store_override, checked_at_unix));
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::Skipped {
                generation,
                checked_at_unix,
                ..
            } => {
                if worker.apply_state(generation, EngineState::Idle) {
                    updater.snapshot.last_checked_unix = Some(checked_at_unix);
                    updater.snapshot.state = EngineState::Idle;
                    record_timestamp = Some((store_override, checked_at_unix));
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
            worker::WorkerEvent::OriginResolved { origin } => {
                #[cfg(all(target_os = "linux", not(any(test, feature = "test-support"))))]
                let transport: Option<Arc<dyn gitturtle_updater::HttpTransport>> =
                    Some(Arc::new(CurlTransport::new(
                        host_app_version().to_owned(),
                        matches!(origin, InstallOrigin::Flatpak),
                    )));
                #[cfg(not(all(target_os = "linux", not(any(test, feature = "test-support")))))]
                let transport = None;

                worker.set_origin_and_transport(origin.clone(), transport);
                updater.origin_resolved = true;
                updater.snapshot.origin = origin.clone();
                updater.snapshot.auto_install_on_quit =
                    origin.can_self_update() && updater.stored_auto_install_on_quit;
                if updater.startup_record_applied
                    && !updater.snapshot.uses_sparkle
                    && origin.can_self_update()
                {
                    should_prune_home = updater.backup_prune_home();
                }
                if !updater.snapshot.uses_sparkle
                    && updater.snapshot.background_check_enabled()
                    && updater.snapshot.store_corrupt.is_none()
                    && (updater.startup_record_applied || updater.consent_prompt_dismissed_session)
                {
                    should_schedule = true;
                }
                updater.refresh_snapshot();
                changed = true;
            }
            worker::WorkerEvent::Available {
                generation,
                manual,
                checked_at_unix,
                manifest,
                keynum,
                asset,
                update,
            } => {
                if worker.record_available(generation, manifest, keynum, asset, update.clone()) {
                    updater.snapshot.last_checked_unix = Some(checked_at_unix);
                    updater.snapshot.state = EngineState::Available(update);
                    if manual {
                        updater.snapshot.banner_dismissed_build = None;
                        updater.open_review_dialog = true;
                    }
                    record_timestamp = Some((store_override, checked_at_unix));
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::ManagedByPackageManager {
                generation,
                manual,
                checked_at_unix,
                origin,
                update,
            } => {
                let next = EngineState::ManagedByPackageManager { origin, update };
                if worker.apply_state(generation, next.clone()) {
                    updater.snapshot.last_checked_unix = Some(checked_at_unix);
                    updater.snapshot.state = next;
                    if manual {
                        updater.snapshot.banner_dismissed_build = None;
                        updater.open_review_dialog = true;
                    }
                    record_timestamp = Some((store_override, checked_at_unix));
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::Downloading {
                generation,
                update,
                downloaded_bytes,
                total_bytes,
            } => {
                let next = EngineState::Downloading {
                    update,
                    downloaded_bytes,
                    total_bytes,
                };
                if worker.apply_state(generation, next.clone()) {
                    updater.snapshot.state = next;
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::Verifying { generation, update } => {
                let next = EngineState::Verifying { update };
                if worker.apply_state(generation, next.clone()) {
                    updater.snapshot.state = next;
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::ReadyToInstall {
                generation,
                update,
                install_on_quit,
            } => {
                let is_corrupt = updater.store_corrupt.load(Ordering::Acquire);
                if updater.quit_in_flight {
                    if !install_on_quit {
                        worker.discard_non_quit_staged();
                    }
                } else if install_on_quit
                    && (!updater.snapshot.background_install_on_quit_enabled() || is_corrupt)
                {
                    worker.discard_staged_for_quit();
                    if worker.apply_state(generation, EngineState::Idle) {
                        updater.snapshot.ready_on_quit = None;
                        updater.snapshot.state = EngineState::Idle;
                        updater.refresh_snapshot();
                        changed = true;
                    }
                } else if !install_on_quit && is_corrupt {
                    worker.discard_non_quit_staged();
                    if worker.apply_state(generation, EngineState::Idle) {
                        updater.snapshot.state = EngineState::Idle;
                        updater.refresh_snapshot();
                        changed = true;
                    }
                } else {
                    let next = EngineState::ReadyToInstall {
                        update: update.clone(),
                    };
                    if worker.apply_state(generation, next.clone()) {
                        updater.snapshot.state = next;
                        if install_on_quit {
                            updater.snapshot.ready_on_quit =
                                Some((update.version.clone(), update.build));
                        } else {
                            restart_install_update = Some(update);
                        }
                        updater.refresh_snapshot();
                        changed = true;
                    }
                }
            }
            worker::WorkerEvent::Cancelled { generation } => {
                if worker.apply_state(generation, EngineState::Idle) {
                    updater.snapshot.state = EngineState::Idle;
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
            worker::WorkerEvent::Error {
                generation,
                manual,
                message,
            } => {
                let next = EngineState::Error { message };
                if worker.apply_state(generation, next.clone()) {
                    updater.snapshot.state = next;
                    if manual {
                        updater.open_review_dialog = true;
                    }
                    updater.refresh_snapshot();
                    changed = true;
                }
            }
        }
    }

    #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
    if let Some(home) = should_prune_home {
        spawn_backup_prune(home);
    }

    #[cfg(any(test, all(target_os = "linux", not(feature = "test-support"))))]
    if should_schedule {
        AppUpdater::reschedule_periodic_check(true, cx);
    }

    if let Some((store_override, checked_at_unix)) = record_timestamp {
        AppUpdater::submit_store_mutation(
            store_override,
            move |path| match path {
                Some(path) => updater_state::record_check_time_at(&path, checked_at_unix),
                None => updater_state::record_check_time(checked_at_unix),
            },
            cx,
        );
    }

    if let Some(update) = restart_install_update {
        AppUpdater::begin_linux_restart_install(update, cx);
        return;
    }

    if changed {
        notify_all_windows(cx);
    }
}

#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
fn spawn_sparkle_event_task(
    mut receiver: mpsc::UnboundedReceiver<macos::SparkleEvent>,
    cx: &mut App,
) -> Task<()> {
    cx.spawn(async move |cx| {
        while let Some(event) = receiver.next().await {
            cx.update(|cx| handle_sparkle_event(event, cx));
        }
    })
}

#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
fn handle_sparkle_event(event: macos::SparkleEvent, cx: &mut App) {
    match event {
        macos::SparkleEvent::FoundValidUpdate { version, build } => {
            if let Some(updater) = try_global_mut(cx) {
                updater.snapshot.state =
                    EngineState::Available(placeholder_sparkle_update(version, build));
                sync_sparkle_snapshot(updater);
            }
            notify_all_windows(cx);
        }
        macos::SparkleEvent::DidNotFindUpdate => {
            if let Some(updater) = try_global_mut(cx) {
                sync_sparkle_fields_only(updater);
                updater.snapshot.state = EngineState::UpToDate {
                    checked_at_unix: updater.snapshot.last_checked_unix,
                    stale_feed_note: None,
                };
                updater.refresh_snapshot();
            }
            notify_all_windows(cx);
        }
        macos::SparkleEvent::PostponeDrainRequested { version, build } => {
            let writer = preferences_writer(cx);
            let gate = shutdown_gate_for(cx);
            let stop_helpers = stop_helpers_for(cx);
            gate.latch_draining();

            let update = placeholder_sparkle_update(version, build);
            let Some(generation) = try_global_mut(cx).map(|updater| {
                updater.snapshot.draining_for_restart = true;
                updater.snapshot.state = EngineState::WaitingForGitWrites {
                    update: update.clone(),
                };
                updater.drain_generation = updater.drain_generation.wrapping_add(1);
                let generation = updater.drain_generation;
                updater.refresh_snapshot();
                generation
            }) else {
                gate.reopen();
                return;
            };
            notify_all_windows(cx);

            let task = cx.spawn(async move |cx| {
                let outcome = drain_writes_and_drafts_with_stopper(
                    Arc::clone(&gate),
                    writer,
                    stop_helpers,
                    cx,
                )
                .await;
                let install_block = cx.update(|cx| {
                    let Some(updater) = try_global_mut(cx) else {
                        gate.reopen();
                        return None;
                    };
                    if updater.drain_generation != generation {
                        return None;
                    }
                    if outcome != HelperDrainOutcome::Drained
                        || !gate.is_draining()
                        || gate.pending_writes() > 0
                        || updater.store_corrupt.load(Ordering::Acquire)
                    {
                        updater.snapshot.draining_for_restart = false;
                        updater.snapshot.state = if outcome == HelperDrainOutcome::HelpersTimedOut {
                            EngineState::Error {
                                message: HELPER_STOP_TIMEOUT_ERROR.to_owned(),
                            }
                        } else {
                            EngineState::Idle
                        };
                        gate.reopen();
                        sync_sparkle_snapshot(updater);
                        notify_all_windows(cx);
                        return None;
                    }

                    let block = if let Backend::Sparkle(bridge) = &updater.backend
                        && !bridge.is_postponed_cancelled()
                    {
                        bridge.take_pending_install_handler()
                    } else {
                        None
                    };
                    if block.is_some() {
                        updater.snapshot.state = EngineState::Installing {
                            update: update.clone(),
                        };
                        updater.refresh_snapshot();
                        updater.drain_task = None;
                    } else {
                        updater.snapshot.draining_for_restart = false;
                        updater.snapshot.state = EngineState::Idle;
                        gate.reopen();
                        sync_sparkle_snapshot(updater);
                    }
                    notify_all_windows(cx);
                    block
                });
                // Invoke Sparkle's postponed installHandler strictly outside
                // GPUI's `App` and `AppUpdater` mutable borrows.
                if let Some(block) = install_block {
                    block.call(());
                }
            });
            if let Some(updater) = try_global_mut(cx) {
                updater.drain_task = Some(task);
            } else {
                task.detach();
            }
        }
        macos::SparkleEvent::WillRelaunch => {
            if let Some(updater) = try_global_mut(cx) {
                updater.snapshot.draining_for_restart = true;
                if !matches!(updater.snapshot.state, EngineState::Installing { .. }) {
                    let update = match &updater.snapshot.state {
                        EngineState::WaitingForGitWrites { update }
                        | EngineState::ReadyToInstall { update }
                        | EngineState::Available(update) => update.clone(),
                        _ => placeholder_sparkle_update(String::new(), 0),
                    };
                    updater.snapshot.state = EngineState::Installing { update };
                }
                updater.refresh_snapshot();
            }
            notify_all_windows(cx);
        }
        macos::SparkleEvent::WillInstallOnQuit { version, build } => {
            if let Some(updater) = try_global_mut(cx) {
                let display = if version.is_empty() {
                    "latest".to_owned()
                } else {
                    version
                };
                updater.snapshot.ready_on_quit = Some((display.clone(), build));
                updater.snapshot.state = EngineState::ReadyToInstall {
                    update: placeholder_sparkle_update(display, build),
                };
                sync_sparkle_snapshot(updater);
            }
            notify_all_windows(cx);
        }
        macos::SparkleEvent::CycleEnded {
            error_code,
            domain,
            aborted,
        } => {
            if let Some(updater) = try_global_mut(cx) {
                sync_sparkle_fields_only(updater);
                if !updater.gate.is_draining() {
                    updater.snapshot.draining_for_restart = false;
                }
                if let Some(message) = macos::format_cycle_error(domain.as_deref(), error_code) {
                    updater.snapshot.state = EngineState::Error { message };
                } else if domain.as_deref() == Some("SUSparkleErrorDomain")
                    && error_code == Some(macos::SPARKLE_ERR_NO_UPDATE)
                {
                    updater.snapshot.state = EngineState::UpToDate {
                        checked_at_unix: updater.snapshot.last_checked_unix,
                        stale_feed_note: None,
                    };
                } else if aborted || updater.snapshot.state.is_busy() {
                    updater.snapshot.state = EngineState::Idle;
                }
                updater.refresh_snapshot();
            }
            notify_all_windows(cx);
        }
        macos::SparkleEvent::AppTerminateDrainRequested => {
            let writer = preferences_writer(cx);
            let gate = shutdown_gate_for(cx);
            let stop_helpers = stop_helpers_for(cx);
            gate.latch_draining();

            let generation = try_global_mut(cx).map(|updater| {
                updater.snapshot.draining_for_restart = true;
                updater.drain_generation = updater.drain_generation.wrapping_add(1);
                let generation = updater.drain_generation;
                updater.refresh_snapshot();
                generation
            });
            notify_all_windows(cx);

            // Detach so cancelling `drain_task` cannot drop the required 1:1
            // `replyToApplicationShouldTerminate:` call after returning
            // `NSTerminateLater` (reopening `gate` still aborts promptly and
            // replies `false`).
            cx.spawn(async move |cx| {
                let outcome = drain_writes_and_drafts_with_stopper(
                    Arc::clone(&gate),
                    writer,
                    stop_helpers,
                    cx,
                )
                .await;
                cx.update(|cx| {
                    let generation_matches = cx
                        .try_global::<AppUpdater>()
                        .is_none_or(|u| generation == Some(u.drain_generation));
                    let should_terminate = matches!(
                        outcome,
                        HelperDrainOutcome::Drained | HelperDrainOutcome::HelpersTimedOut
                    ) && gate.is_draining()
                        && gate.pending_writes() == 0
                        && generation_matches;
                    if !should_terminate {
                        if generation_matches {
                            gate.reopen();
                            if let Some(updater) = try_global_mut(cx) {
                                updater.snapshot.draining_for_restart = false;
                                updater.refresh_snapshot();
                            }
                        }
                        notify_all_windows(cx);
                    }
                    macos::complete_deferred_terminate(should_terminate);
                });
            })
            .detach();
        }
    }
}

#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
fn sync_sparkle_fields_only(updater: &mut AppUpdater) {
    if let Backend::Sparkle(bridge) = &updater.backend {
        let settings = bridge.read_settings();
        apply_sparkle_settings(&mut updater.snapshot, settings);
    }
}

#[cfg(all(target_os = "macos", not(any(test, feature = "test-support"))))]
fn sync_sparkle_snapshot(updater: &mut AppUpdater) {
    let can_check = if let Backend::Sparkle(bridge) = &updater.backend {
        let settings = bridge.read_settings();
        apply_sparkle_settings(&mut updater.snapshot, settings);
        Some(settings.can_check_for_updates)
    } else {
        None
    };
    updater.refresh_snapshot_with_sparkle(can_check);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HelperDrainOutcome {
    Drained,
    Aborted,
    HelpersTimedOut,
}

/// Non-reentrantly flushes all open window drafts and drains accepted
/// background Git writes and preference saves off the UI thread (up to 4 flush
/// passes so retry-queued savers can retry after `sync_channel(8)` clears),
/// then stops confined Linux helper processes.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "convenience wrapper exercised by updater drain unit tests"
    )
)]
async fn drain_writes_and_drafts_with_gate(
    gate: Arc<UpdateShutdownGate>,
    writer: SerialExecutor,
    cx: &mut AsyncApp,
) -> DrainOutcome {
    match drain_writes_and_drafts_with_stopper(gate, writer, None, cx).await {
        HelperDrainOutcome::Drained => DrainOutcome::Drained,
        HelperDrainOutcome::Aborted | HelperDrainOutcome::HelpersTimedOut => DrainOutcome::Aborted,
    }
}

async fn drain_writes_and_drafts_with_stopper(
    gate: Arc<UpdateShutdownGate>,
    writer: SerialExecutor,
    stop_helpers_override: Option<fn(Duration) -> bool>,
    cx: &mut AsyncApp,
) -> HelperDrainOutcome {
    for _pass in 0..MAX_DRAIN_FLUSH_PASSES {
        if !gate.is_draining() {
            return HelperDrainOutcome::Aborted;
        }
        let any_pending = cx.update(host().flush_all_drafts_non_destructive);
        let had_writes = gate.pending_writes() > 0;
        let gate_for_thread = Arc::clone(&gate);
        let writer_for_thread = writer.clone();
        let Some(outcome) = run_on_dedicated_thread("gitturtle-drain", move || {
            let write_outcome = gate_for_thread.wait_writes_drained(None);
            if write_outcome != DrainOutcome::Drained {
                return write_outcome;
            }
            let _ = writer_for_thread.wait_idle_within(PREFS_WRITER_IDLE_TIMEOUT);
            if gate_for_thread.is_draining() {
                DrainOutcome::Drained
            } else {
                DrainOutcome::Aborted
            }
        })
        .await
        else {
            return HelperDrainOutcome::Aborted;
        };
        if outcome != DrainOutcome::Drained {
            return HelperDrainOutcome::Aborted;
        }
        // When an active write finished during this pass, run another main-thread
        // draft flush pass so trailing `activity.finish()` -> `save_activity()`
        // writes queued on reply delivery are flushed before stopping helpers.
        if !any_pending && !had_writes && writer.pending_count() == 0 && gate.pending_writes() == 0
        {
            break;
        }
    }

    if !gate.is_draining() {
        return HelperDrainOutcome::Aborted;
    }

    let gate_for_helpers = Arc::clone(&gate);
    let helper_outcome = run_on_dedicated_thread("gitturtle-drain-helpers", move || {
        let helpers_stopped = match stop_helpers_override {
            Some(stop_fn) => stop_fn(CONFINED_HELPERS_STOP_TIMEOUT),
            None if gate_for_helpers.syncs_linux_helpers() => {
                (host().stop_confined_helpers_within)(CONFINED_HELPERS_STOP_TIMEOUT)
            }
            // Isolated test gates do not latch process-wide `pdf_helper::HELPERS`.
            None => true,
        };
        if !gate_for_helpers.is_draining() {
            HelperDrainOutcome::Aborted
        } else if helpers_stopped {
            HelperDrainOutcome::Drained
        } else {
            HelperDrainOutcome::HelpersTimedOut
        }
    })
    .await
    .unwrap_or(HelperDrainOutcome::Aborted);
    if !gate.is_draining() {
        return HelperDrainOutcome::Aborted;
    }
    helper_outcome
}

fn sync_single_instance_rejecting(gate: &UpdateShutdownGate, cx: &App) {
    #[cfg(target_os = "linux")]
    (host().set_single_instance_rejecting)(
        gate.is_draining() || AppUpdater::is_shutting_down(cx) || cx.windows().is_empty(),
    );
    #[cfg(not(target_os = "linux"))]
    let _ = (gate, cx);
}

#[cfg(not(target_os = "macos"))]
fn quit_if_windowless(cx: &mut App) {
    if cx.windows().is_empty() {
        #[cfg(any(test, feature = "test-support"))]
        if let Some(updater) = try_global_mut(cx) {
            updater.quit_dispatched = true;
        }
        cx.quit();
    }
}

async fn run_on_dedicated_thread<T: Send + 'static>(
    name: &str,
    work: impl FnOnce() -> T + Send + 'static,
) -> Option<T> {
    let (tx, rx) = oneshot::channel();
    let spawned = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(move || {
            if let Ok(value) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(work)) {
                let _ = tx.send(value);
            }
        });
    if spawned.is_err() {
        return None;
    }
    rx.await.ok()
}
