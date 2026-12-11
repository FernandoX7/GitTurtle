use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError, mpsc as std_mpsc};
use std::time::{Duration, Instant};

use futures::channel::mpsc;
use gitturtle_prefs::updater_state::{
    self, LoadOutcome, UpdateConsent, UpdaterState as StoredState,
};
use gitturtle_updater::{
    AvailableUpdate, HttpTransport, InstallOrigin, InstalledIdentity, KeyRing,
    LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL, LINUX_TARGET_X86_64, MAX_ARCHIVE_BYTES,
    MAX_DELTA_BYTES, MacosCandidate, ProgressCallback, RequestKind, UpdaterError,
    UpdaterState as EngineState, validate_macos_update_candidate,
};
use gpui_kit::TestAppContext;

use super::worker::{WorkerBackend, WorkerEvent};
use super::{
    AppUpdater, BACKUP_PRUNE_RETRY_DELAYS, UpdaterSnapshot, drain_writes_and_drafts_with_gate,
    format_bytes, format_last_checked, is_check_overdue, prune_previous_backups_with_retry,
    refresh_sparkle_before_manual_check, remaining_check_delay, sanitize_ui_text,
};
use crate::gpui;
use crate::operations::{DrainOutcome, SerialExecutor, UpdateShutdownGate, test_wait};

/// Disposable ephemeral RFC 8032 Ed25519 minisign public key generated solely
/// for deterministic offline unit tests (never a production signing key).
const TEST_PUBLIC_KEY: &str = "RWQRIjNEVWZ3iM7qRGlMsyqQaXIFXMgOQkPBEJaGUisO+xUp8dd0oR9+";

const MANIFEST_V0_1_0: &str = concat!(
    r#"{"schema_version":1,"application":"com.gitturtle.GitTurtle","channel":"stable","published_at":"2026-12-15T18:00:00Z","version":"0.1.0","build":1,"source_revision":"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa","release_notes_url":"https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0","summary":"Initial stable release.","targets":{"x86_64-unknown-linux-gnu":{"url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.0/GitTurtle-0.1.0-aaaaaaaaaaaa-linux-x86_64-release.tar.gz","signature_url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.0/GitTurtle-0.1.0-aaaaaaaaaaaa-linux-x86_64-release.tar.gz.minisig","size":24117248,"sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},"aarch64-unknown-linux-gnu":{"url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.0/GitTurtle-0.1.0-aaaaaaaaaaaa-linux-aarch64-release.tar.gz","signature_url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.0/GitTurtle-0.1.0-aaaaaaaaaaaa-linux-aarch64-release.tar.gz.minisig","size":23592960,"sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}}}"#,
    "\n"
);

const SIG_V0_1_0: &str = concat!(
    "untrusted comment: ephemeral test fixture\n",
    "RUQRIjNEVWZ3iI9fuTSu521s6spLfPtJMyjrG4XpY9toZI4/ktZgOucH3eXMBdTkGz8hN3f55d/7DEhV8CuZX/F+l42VebGPmAk=\n",
    "trusted comment: app=com.gitturtle.GitTurtle kind=manifest channel=stable version=0.1.0 build=1 rev=aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\n",
    "SXj1GmmPQxz5/b/c8olARcg82gWz+7nrudqyCfkurdKn7cbr2WF1Cw5ehVc4gFTIidi1v11xioPxj1ddf2amBQ==\n"
);

const MANIFEST_V0_1_1: &str = concat!(
    r#"{"schema_version":1,"application":"com.gitturtle.GitTurtle","channel":"stable","published_at":"2026-12-15T18:00:00Z","version":"0.1.1","build":2,"source_revision":"bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb","release_notes_url":"https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1","summary":"Bug fixes and faster diff scrolling.","targets":{"x86_64-unknown-linux-gnu":{"url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-bbbbbbbbbbbb-linux-x86_64-release.tar.gz","signature_url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-bbbbbbbbbbbb-linux-x86_64-release.tar.gz.minisig","size":24117248,"sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"},"aarch64-unknown-linux-gnu":{"url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-bbbbbbbbbbbb-linux-aarch64-release.tar.gz","signature_url":"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-bbbbbbbbbbbb-linux-aarch64-release.tar.gz.minisig","size":23592960,"sha256":"cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc"}}}"#,
    "\n"
);

const SIG_V0_1_1: &str = concat!(
    "untrusted comment: ephemeral test fixture\n",
    "RUQRIjNEVWZ3iAXTVmzTISSht7tSWNHtnAOGF0L+NDxEYUV9BCbkNIOF94P/mrQMuKy+02t4jFajslJExIRvgKF2DDIqAPfTyAQ=\n",
    "trusted comment: app=com.gitturtle.GitTurtle kind=manifest channel=stable version=0.1.1 build=2 rev=bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb\n",
    "UPmeBzR7YkDRnNfgB6QS0A/WOQfXd7Fhp1IkPt5M2X/z+zIol/PZ1HLLyonwXgRev6UpmbPMWhXv9/pbsQdjAA==\n"
);

fn test_keyring() -> KeyRing {
    KeyRing::from_base64_keys(&[TEST_PUBLIC_KEY]).expect("ephemeral test key should parse")
}

fn test_installed_linux() -> InstalledIdentity {
    InstalledIdentity {
        version: "0.1.0".to_owned(),
        build: 1,
        source_revision: "a".repeat(40),
        target: LINUX_TARGET_X86_64.to_owned(),
        build_unix_seconds: Some(1_765_000_000),
    }
}

struct MockTransport {
    responses: Mutex<BTreeMap<String, Result<Vec<u8>, UpdaterError>>>,
    fetch_calls: AtomicUsize,
    download_calls: AtomicUsize,
    gate_started: Mutex<Option<std_mpsc::Sender<()>>>,
    gate_release: Mutex<Option<std_mpsc::Receiver<()>>>,
}

impl MockTransport {
    fn with_feed(manifest: &str, signature: &str) -> Arc<Self> {
        let mut responses = BTreeMap::new();
        responses.insert(
            LINUX_MANIFEST_URL.to_owned(),
            Ok(manifest.as_bytes().to_vec()),
        );
        responses.insert(
            LINUX_MANIFEST_SIG_URL.to_owned(),
            Ok(signature.as_bytes().to_vec()),
        );
        Arc::new(Self {
            responses: Mutex::new(responses),
            fetch_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
            gate_started: Mutex::new(None),
            gate_release: Mutex::new(None),
        })
    }

    fn failing(err: UpdaterError) -> Arc<Self> {
        let mut responses = BTreeMap::new();
        responses.insert(LINUX_MANIFEST_URL.to_owned(), Err(err));
        Arc::new(Self {
            responses: Mutex::new(responses),
            fetch_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
            gate_started: Mutex::new(None),
            gate_release: Mutex::new(None),
        })
    }

    fn install_fetch_gate(&self) -> (std_mpsc::Receiver<()>, std_mpsc::Sender<()>) {
        let (started_tx, started_rx) = std_mpsc::channel();
        let (release_tx, release_rx) = std_mpsc::channel();
        *self
            .gate_started
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(started_tx);
        *self
            .gate_release
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(release_rx);
        (started_rx, release_tx)
    }

    fn fetch_count(&self) -> usize {
        self.fetch_calls.load(Ordering::Acquire)
    }

    fn download_count(&self) -> usize {
        self.download_calls.load(Ordering::Acquire)
    }
}

impl HttpTransport for MockTransport {
    fn fetch_bytes(
        &self,
        url: &str,
        _kind: RequestKind,
        _max_bytes: usize,
        _timeout_secs: u64,
        _cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdaterError> {
        self.fetch_calls.fetch_add(1, Ordering::AcqRel);
        if let Some(started) = self
            .gate_started
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = started.send(());
        }
        if let Some(release) = self
            .gate_release
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
        {
            let _ = release.recv_timeout(test_wait());
        }
        self.responses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(url)
            .cloned()
            .unwrap_or(Err(UpdaterError::HttpStatus(404)))
    }

    fn download_to_file(
        &self,
        _url: &str,
        _kind: RequestKind,
        _dest: &mut std::fs::File,
        _expected_size: u64,
        _timeout_secs: u64,
        _cancel: &AtomicBool,
        _on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<u64, UpdaterError> {
        self.download_calls.fetch_add(1, Ordering::AcqRel);
        Err(UpdaterError::TransportFailed(
            "unexpected payload download in mock transport",
        ))
    }
}

fn recv_event(rx: &mut mpsc::UnboundedReceiver<WorkerEvent>) -> WorkerEvent {
    let deadline = Instant::now() + test_wait();
    loop {
        if let Ok(event) = rx.try_recv() {
            return event;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for WorkerEvent"
        );
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn wait_until(
    cx: &mut TestAppContext,
    label: &str,
    mut ready: impl FnMut(&mut TestAppContext) -> bool,
) {
    let deadline = Instant::now() + test_wait();
    loop {
        cx.run_until_parked();
        if ready(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out waiting for: {label}");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn flush_prefs_writer(cx: &mut TestAppContext) {
    let writer = cx.update(crate::shared_preferences_writer);
    assert!(
        writer.wait_idle_within(test_wait()),
        "shared preferences writer did not go idle in time"
    );
    cx.run_until_parked();
}

#[test]
fn format_last_checked_variants() {
    let now = 1_765_821_600; // 2025-12-15 18:00:00 UTC
    assert_eq!(format_last_checked(None, now), "Never checked");
    assert_eq!(format_last_checked(Some(now), now), "Checked just now");
    assert_eq!(format_last_checked(Some(now - 59), now), "Checked just now");
    assert_eq!(
        format_last_checked(Some(now - 60), now),
        "Checked 1 minute ago"
    );
    assert_eq!(
        format_last_checked(Some(now - 300), now),
        "Checked 5 minutes ago"
    );
    assert_eq!(
        format_last_checked(Some(now - 3_600), now),
        "Checked 1 hour ago"
    );
    assert_eq!(
        format_last_checked(Some(now - 7_200), now),
        "Checked 2 hours ago"
    );
    assert_eq!(
        format_last_checked(Some(1_765_821_600), 1_765_821_600 + 86_400),
        "Checked 2025-12-15 18:00 UTC"
    );
    assert_eq!(
        format_last_checked(Some(1_765_821_600), 1_765_821_600 - 300),
        "Checked 2025-12-15 18:00 UTC"
    );
    assert_eq!(
        format_last_checked(Some(i64::MAX), now),
        "Checked previously"
    );

    assert!(is_check_overdue(None, now));
    assert!(!is_check_overdue(Some(now - 86_399), now));
    assert!(is_check_overdue(Some(now - 86_400), now));
    assert!(!is_check_overdue(Some(now + 120), now));
    assert_eq!(remaining_check_delay(None, now), Duration::ZERO);
    assert_eq!(
        remaining_check_delay(Some(now - 3_600), now),
        Duration::from_secs(82_800)
    );
    assert_eq!(
        remaining_check_delay(Some(now + 60), now),
        Duration::from_secs(86_400)
    );
}

#[test]
fn format_bytes_variants() {
    assert_eq!(format_bytes(0), "0 B");
    assert_eq!(format_bytes(1), "1 B");
    assert_eq!(format_bytes(512), "512 B");
    assert_eq!(format_bytes(1_023), "1023 B");
    assert_eq!(format_bytes(1_024), "1 KiB");
    assert_eq!(format_bytes(512 * 1_024), "512 KiB");
    assert_eq!(format_bytes(1_024 * 1_024 - 1), "1023 KiB");
    assert_eq!(format_bytes(1_024 * 1_024), "1.0 MiB");
    assert_eq!(format_bytes(25_270_682), "24.1 MiB");
    assert_eq!(format_bytes(1_610_612_736), "1.5 GiB");
}

#[test]
fn worker_manual_check_up_to_date_available_and_error() {
    let origin = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
    };

    // Up to date
    let (tx, mut rx) = mpsc::unbounded();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_0, SIG_V0_1_0);
    let mut backend = WorkerBackend::new(
        transport.clone(),
        test_keyring(),
        test_installed_linux(),
        origin.clone(),
        tx,
    );
    let generation = backend.check_now(true, 1, None, false);
    match recv_event(&mut rx) {
        WorkerEvent::UpToDate {
            generation: got,
            manual,
            ..
        } => {
            assert_eq!(got, generation);
            assert!(manual);
        }
        other => panic!(
            "expected UpToDate, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    assert_eq!(transport.download_count(), 0);

    // Update available
    let (tx, mut rx) = mpsc::unbounded();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let mut backend = WorkerBackend::new(
        transport.clone(),
        test_keyring(),
        test_installed_linux(),
        origin.clone(),
        tx,
    );
    let generation = backend.check_now(true, 1, None, false);
    match recv_event(&mut rx) {
        WorkerEvent::Available {
            generation: got,
            manual,
            update,
            ..
        } => {
            assert_eq!(got, generation);
            assert!(manual);
            assert_eq!(update.version, "0.1.1");
            assert_eq!(update.build, 2);
            assert_eq!(update.archive_size, Some(24_117_248));
            assert_eq!(
                update.release_notes_url,
                "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1"
            );
        }
        other => panic!(
            "expected Available, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
    assert_eq!(transport.download_count(), 0);

    // Transport error
    let (tx, mut rx) = mpsc::unbounded();
    let transport = MockTransport::failing(UpdaterError::HttpStatus(503));
    let mut backend = WorkerBackend::new(
        transport,
        test_keyring(),
        test_installed_linux(),
        origin,
        tx,
    );
    let generation = backend.check_now(true, 1, None, false);
    match recv_event(&mut rx) {
        WorkerEvent::Error {
            generation: got,
            manual,
            message,
        } => {
            assert_eq!(got, generation);
            assert!(manual);
            assert!(
                message.contains("503"),
                "unexpected error message: {message}"
            );
        }
        other => panic!("expected Error, got {:?}", std::mem::discriminant(&other)),
    }
}

#[test]
fn worker_skipped_build_respected_in_background_and_bypassed_on_manual() {
    let origin = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
    };
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let (tx, mut rx) = mpsc::unbounded();
    let mut backend = WorkerBackend::new(
        transport.clone(),
        test_keyring(),
        test_installed_linux(),
        origin,
        tx,
    );

    // Background check skips build 2 quietly without downloading payload.
    let bg_gen = backend.check_now(false, 1, Some(2), true);
    match recv_event(&mut rx) {
        WorkerEvent::Skipped {
            generation, build, ..
        } => {
            assert_eq!(generation, bg_gen);
            assert_eq!(build, 2);
        }
        other => panic!("expected Skipped, got {:?}", std::mem::discriminant(&other)),
    }
    assert_eq!(transport.download_count(), 0);

    // Manual check bypasses skipped build 2 and offers the update.
    let manual_gen = backend.check_now(true, 1, Some(2), false);
    match recv_event(&mut rx) {
        WorkerEvent::Available {
            generation,
            manual,
            update,
            ..
        } => {
            assert_eq!(generation, manual_gen);
            assert!(manual);
            assert_eq!(update.build, 2);
        }
        other => panic!(
            "expected Available, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn worker_stale_generation_discarded_after_cancel() {
    let origin = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
    };
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let (started_rx, release_tx) = transport.install_fetch_gate();

    let (tx, mut rx) = mpsc::unbounded();
    let mut backend = WorkerBackend::new(
        transport,
        test_keyring(),
        test_installed_linux(),
        origin,
        tx,
    );
    let stale_gen = backend.check_now(true, 1, None, false);
    started_rx
        .recv_timeout(test_wait())
        .expect("worker thread should enter transport");

    let next_gen = backend.cancel();
    assert_ne!(next_gen, stale_gen);
    release_tx
        .send(())
        .expect("releasing blocked transport should succeed");

    let event = recv_event(&mut rx);
    match event {
        WorkerEvent::Available {
            generation,
            manifest,
            keynum,
            asset,
            update,
            ..
        } => {
            assert_eq!(generation, stale_gen);
            assert!(!backend.record_available(generation, manifest, keynum, asset, update));
        }
        WorkerEvent::Cancelled { generation } => {
            assert_eq!(generation, stale_gen);
            assert!(!backend.apply_state(generation, EngineState::Idle));
        }
        other => panic!(
            "expected stale Available or Cancelled, got {:?}",
            std::mem::discriminant(&other)
        ),
    }
}

#[test]
fn worker_managed_origins_emit_managed_and_never_download() {
    let origins = [
        InstallOrigin::Pacman {
            package: "gitturtle-bin".to_owned(),
        },
        InstallOrigin::Dpkg {
            package: "gitturtle".to_owned(),
            apt_repo_configured: false,
        },
        InstallOrigin::Dpkg {
            package: "gitturtle".to_owned(),
            apt_repo_configured: true,
        },
        InstallOrigin::Flatpak,
        InstallOrigin::Snap,
        InstallOrigin::Nix,
        InstallOrigin::SystemReadOnly {
            reason: "system directory".to_owned(),
        },
        InstallOrigin::CustomOrDev {
            reason: "outside ~/.local/bin".to_owned(),
        },
    ];

    for origin in origins {
        let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
        let (tx, mut rx) = mpsc::unbounded();
        let mut backend = WorkerBackend::new(
            transport.clone(),
            test_keyring(),
            test_installed_linux(),
            origin.clone(),
            tx,
        );
        let generation = backend.check_now(false, 1, None, true);
        match recv_event(&mut rx) {
            WorkerEvent::ManagedByPackageManager {
                generation: got,
                origin: reported_origin,
                update,
                ..
            } => {
                assert_eq!(got, generation);
                assert_eq!(reported_origin, origin);
                assert_eq!(update.version, "0.1.1");
                assert_eq!(update.build, 2);
            }
            other => panic!(
                "expected ManagedByPackageManager for {origin:?}, got {:?}",
                std::mem::discriminant(&other)
            ),
        }
        assert_eq!(
            transport.fetch_count(),
            2,
            "only manifest and manifest signature may be fetched for {origin:?}"
        );
        assert_eq!(
            transport.download_count(),
            0,
            "managed origin {origin:?} must never download payloads"
        );
    }
}

#[test]
fn macos_candidate_validation_accepts_valid_and_rejects_violations() {
    let installed = InstalledIdentity {
        version: "0.1.0".to_owned(),
        build: 1,
        source_revision: "a".repeat(40),
        target: "aarch64-apple-darwin".to_owned(),
        build_unix_seconds: Some(1_765_000_000),
    };
    let valid_zip = "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-aarch64-apple-darwin-bbbbbbbbbbbb-notarized.zip";
    let valid_delta = "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-from-0.1.0-aarch64-apple-darwin.delta";
    let valid_notes = "https://gitturtle.com/updates/macos/notes/0.1.1.html";
    let valid_info = "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1";
    let valid_deltas = [(valid_delta, 3_145_728u64)];

    let base = MacosCandidate {
        version_string: "2",
        display_version_string: "0.1.1",
        file_url: Some(valid_zip),
        content_length: 26_429_804,
        is_delta: false,
        deltas: &valid_deltas,
        release_notes_url: Some(valid_notes),
        info_url: Some(valid_info),
        full_release_notes_url: Some(valid_info),
        channel: None,
    };
    let (ver, build) =
        validate_macos_update_candidate(&installed, 1, &base).expect("valid candidate must pass");
    assert_eq!(ver.to_string(), "0.1.1");
    assert_eq!(build, 2);

    // Rollback against installed build and highest_seen_build
    let same_build = MacosCandidate {
        version_string: "1",
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &same_build),
        Err(UpdaterError::RollbackRejected(_))
    ));
    assert!(matches!(
        validate_macos_update_candidate(&installed, 2, &base),
        Err(UpdaterError::RollbackRejected(_))
    ));

    // Rollback on SemVer
    let same_semver = MacosCandidate {
        display_version_string: "0.1.0",
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &same_semver),
        Err(UpdaterError::RollbackRejected(_))
    ));

    // Non-stable channel rejected
    let beta = MacosCandidate {
        channel: Some("beta"),
        ..base
    };
    assert_eq!(
        validate_macos_update_candidate(&installed, 1, &beta),
        Err(UpdaterError::UnsupportedChannel)
    );

    // Invalid hosts / schemes rejected
    let bad_host = MacosCandidate {
        file_url: Some("https://evil.example/v0.1.1/GitTurtle.zip"),
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &bad_host),
        Err(UpdaterError::InvalidUrl(_))
    ));
    let bad_delta_slice = [("https://evil.example/v0.1.1/patch.delta", 1024u64)];
    let bad_delta = MacosCandidate {
        deltas: &bad_delta_slice,
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &bad_delta),
        Err(UpdaterError::InvalidUrl(_))
    ));
    let bad_notes = MacosCandidate {
        release_notes_url: Some("https://evil.example/notes/0.1.1.html"),
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &bad_notes),
        Err(UpdaterError::InvalidUrl(_))
    ));

    // Oversize enclosure and oversize delta rejected
    let huge_zip = MacosCandidate {
        content_length: MAX_ARCHIVE_BYTES + 1,
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &huge_zip),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
    let huge_delta_slice = [(valid_delta, MAX_DELTA_BYTES + 1)];
    let huge_delta = MacosCandidate {
        deltas: &huge_delta_slice,
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &huge_delta),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
    let direct_huge_delta = MacosCandidate {
        file_url: Some(valid_delta),
        content_length: MAX_DELTA_BYTES + 1,
        is_delta: true,
        deltas: &[],
        ..base
    };
    assert!(matches!(
        validate_macos_update_candidate(&installed, 1, &direct_huge_delta),
        Err(UpdaterError::SizeCapExceeded(_))
    ));
}

#[gpui::test]
fn drain_helper_waits_for_held_write_then_completes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let gate = UpdateShutdownGate::isolated_for_test();
    let write_exec = SerialExecutor::new_write_with_gate("updater-test-write", Arc::clone(&gate));
    let prefs_writer = cx.update(crate::shared_preferences_writer);

    let (started_tx, started_rx) = std_mpsc::channel();
    let (release_tx, release_rx) = std_mpsc::channel();
    let _write_reply = write_exec.submit(move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv_timeout(test_wait());
        Ok(())
    });
    started_rx
        .recv_timeout(test_wait())
        .expect("write job should start");

    gate.latch_draining();
    let outcome = Arc::new(Mutex::new(None::<DrainOutcome>));
    let outcome_slot = Arc::clone(&outcome);
    let gate_for_drain = Arc::clone(&gate);
    let task = cx.spawn(async move |mut cx| {
        let result = drain_writes_and_drafts_with_gate(gate_for_drain, prefs_writer, &mut cx).await;
        *outcome_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
    });

    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(20));
    cx.run_until_parked();
    assert_eq!(
        *outcome.lock().unwrap_or_else(PoisonError::into_inner),
        None,
        "drain must wait while an accepted write is still running"
    );

    release_tx.send(()).expect("release write job");
    wait_until(cx, "drain to complete", |_| {
        outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    });
    assert_eq!(
        *outcome.lock().unwrap_or_else(PoisonError::into_inner),
        Some(DrainOutcome::Drained)
    );
    drop(task);
}

#[gpui::test]
fn drain_helper_reopen_aborts_without_running_install_action(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let gate = UpdateShutdownGate::isolated_for_test();
    let write_exec = SerialExecutor::new_write_with_gate("updater-test-abort", Arc::clone(&gate));
    let prefs_writer = cx.update(crate::shared_preferences_writer);

    let (started_tx, started_rx) = std_mpsc::channel();
    let (release_tx, release_rx) = std_mpsc::channel();
    let _write_reply = write_exec.submit(move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv_timeout(test_wait());
        Ok(())
    });
    started_rx
        .recv_timeout(test_wait())
        .expect("write job should start");

    gate.latch_draining();
    let install_ran = Arc::new(AtomicBool::new(false));
    let install_flag = Arc::clone(&install_ran);
    let outcome = Arc::new(Mutex::new(None::<DrainOutcome>));
    let outcome_slot = Arc::clone(&outcome);
    let gate_for_drain = Arc::clone(&gate);
    let task = cx.spawn(async move |mut cx| {
        let result = drain_writes_and_drafts_with_gate(gate_for_drain, prefs_writer, &mut cx).await;
        if result == DrainOutcome::Drained {
            install_flag.store(true, Ordering::Release);
        }
        *outcome_slot.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
    });

    cx.run_until_parked();
    std::thread::sleep(Duration::from_millis(15));
    gate.reopen();

    wait_until(cx, "drain to abort on reopen", |_| {
        outcome
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    });
    assert_eq!(
        *outcome.lock().unwrap_or_else(PoisonError::into_inner),
        Some(DrainOutcome::Aborted)
    );
    assert!(
        !install_ran.load(Ordering::Acquire),
        "post-drain install action must not run when gate is reopened"
    );

    let _ = release_tx.send(());
    drop(task);
}

#[gpui::test]
fn gpui_consent_silence_and_second_launch_prompt(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().expect("tempdir");
    let store_path = dir.path().join("updater-state.json");
    let origin = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
    };

    // First launch: Missing store remains absent on init and issues zero requests.
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test_at(
            origin.clone(),
            store_path.clone(),
            LoadOutcome::Missing(StoredState::default()),
            transport.clone(),
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    cx.run_until_parked();
    assert!(!store_path.exists(), "init must remain read-only");
    assert_eq!(transport.fetch_count(), 0);

    // First launch settle writes first_launch_recorded=true, highest_seen_build=1, no prompt yet.
    cx.update(AppUpdater::record_clean_startup_for_test);
    flush_prefs_writer(cx);
    let snap1 = cx.read(AppUpdater::snapshot);
    assert_eq!(snap1.highest_seen_build, 1);
    assert!(!snap1.show_consent_prompt);
    assert_eq!(snap1.consent, UpdateConsent::Unasked);
    assert_eq!(transport.fetch_count(), 0);

    // Second launch: shows non-blocking consent prompt with zero network requests.
    let reloaded = updater_state::load_at(&store_path);
    cx.update(|cx| {
        AppUpdater::init_for_test_at(
            origin,
            store_path.clone(),
            reloaded,
            transport.clone(),
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::record_clean_startup_for_test(cx);
    });
    flush_prefs_writer(cx);
    let snap2 = cx.read(AppUpdater::snapshot);
    assert!(snap2.show_consent_prompt);
    assert_eq!(snap2.consent, UpdateConsent::Unasked);
    assert_eq!(transport.fetch_count(), 0);

    // Dismissing prompt leaves consent Unasked and keeps network silent.
    cx.update(AppUpdater::dismiss_consent_prompt);
    flush_prefs_writer(cx);
    let snap3 = cx.read(AppUpdater::snapshot);
    assert!(!snap3.show_consent_prompt);
    assert_eq!(snap3.consent, UpdateConsent::Unasked);
    assert_eq!(transport.fetch_count(), 0);

    // Declining consent persists Declined and keeps network silent.
    cx.update(|cx| AppUpdater::set_consent(false, cx));
    flush_prefs_writer(cx);
    let snap4 = cx.read(AppUpdater::snapshot);
    assert_eq!(snap4.consent, UpdateConsent::Declined);
    assert!(!snap4.auto_check_updates);
    assert_eq!(transport.fetch_count(), 0);
    assert_eq!(
        updater_state::load_at(&store_path)
            .state()
            .expect("valid store")
            .update_consent,
        UpdateConsent::Declined
    );

    // Allowing consent persists Allowed and runs the overdue first background check.
    cx.update(|cx| AppUpdater::set_consent(true, cx));
    wait_until(cx, "overdue background check after consent", |cx| {
        matches!(
            cx.read(AppUpdater::snapshot).state,
            EngineState::Available(_)
        )
    });
    flush_prefs_writer(cx);
    let snap5 = cx.read(AppUpdater::snapshot);
    assert_eq!(snap5.consent, UpdateConsent::Allowed);
    assert!(snap5.auto_check_updates);
    assert!(snap5.last_checked_unix.is_some());
    assert_eq!(transport.fetch_count(), 2);
    assert_eq!(transport.download_count(), 0);
}

#[gpui::test]
fn gpui_corrupt_store_is_fail_closed_and_reset_preserves_installed_floor(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = tempfile::tempdir().expect("tempdir");
    let store_path = dir.path().join("updater-state.json");
    let corrupt_bytes = b"{not valid json!!!";
    fs::write(&store_path, corrupt_bytes).expect("write corrupt store");

    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let loaded = updater_state::load_at(&store_path);
    assert!(loaded.is_corrupt());

    let mut installed = test_installed_linux();
    installed.build = 5;

    cx.update(|cx| {
        AppUpdater::init_for_test_at(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            store_path.clone(),
            loaded,
            transport.clone(),
            test_keyring(),
            installed,
            cx,
        );
        AppUpdater::record_clean_startup_for_test(cx);
        AppUpdater::check_for_updates_manual(cx);
    });
    flush_prefs_writer(cx);

    let blocked = cx.read(AppUpdater::snapshot);
    assert!(blocked.store_corrupt.is_some());
    assert!(!blocked.can_check_manually);
    assert_eq!(transport.fetch_count(), 0);
    assert_eq!(
        fs::read(&store_path).expect("read corrupt store"),
        corrupt_bytes,
        "corrupt store bytes must be preserved untouched"
    );

    // Explicit reset seeds highest_seen_build = installed.build (never 0) and restores manual check.
    cx.update(AppUpdater::reset_corrupt_store);
    flush_prefs_writer(cx);
    let recovered = cx.read(AppUpdater::snapshot);
    assert_eq!(recovered.store_corrupt, None);
    assert_eq!(recovered.highest_seen_build, 5);
    assert!(recovered.can_check_manually);
    assert_eq!(
        updater_state::load_at(&store_path)
            .highest_seen_build()
            .expect("valid reset store"),
        5
    );
}

#[gpui::test]
fn gpui_skip_remind_later_and_managed_install_on_quit_guard(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::check_for_updates_manual(cx);
    });
    wait_until(cx, "manual check finds update", |cx| {
        matches!(
            cx.read(AppUpdater::snapshot).state,
            EngineState::Available(_)
        )
    });
    assert!(cx.read(AppUpdater::should_open_review_dialog));

    cx.update(AppUpdater::remind_later);
    let after_remind = cx.read(AppUpdater::snapshot);
    assert!(!cx.read(AppUpdater::should_open_review_dialog));
    assert_eq!(after_remind.banner_dismissed_build, Some(2));
    assert_eq!(after_remind.skipped_build, None);

    cx.update(|cx| AppUpdater::skip_available_version(2, cx));
    flush_prefs_writer(cx);
    let after_skip = cx.read(AppUpdater::snapshot);
    assert_eq!(after_skip.skipped_build, Some(2));
    assert_eq!(after_skip.state, EngineState::Idle);

    cx.update(|cx| AppUpdater::set_auto_install_on_quit(true, cx));
    flush_prefs_writer(cx);
    assert!(cx.read(AppUpdater::snapshot).auto_install_on_quit);

    // Managed install refuses enabling auto_install_on_quit.
    let managed_transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::Pacman {
                package: "gitturtle-bin".to_owned(),
            },
            LoadOutcome::Missing(StoredState::default()),
            managed_transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_auto_install_on_quit(true, cx);
    });
    flush_prefs_writer(cx);
    assert!(!cx.read(AppUpdater::snapshot).auto_install_on_quit);

    // set_snapshot_for_test bumps revision_count monotonically.
    let mut custom = cx.read(AppUpdater::snapshot);
    let prior_rev = custom.revision_count;
    custom.ready_on_quit = Some(("0.1.1".to_owned(), 2));
    cx.update(|cx| AppUpdater::set_snapshot_for_test(custom, cx));
    let updated = cx.read(AppUpdater::snapshot);
    assert!(updated.revision_count > prior_rev);
    assert_eq!(updated.ready_on_quit, Some(("0.1.1".to_owned(), 2)));
}

#[cfg(target_os = "macos")]
#[test]
fn sparkle_bridge_returns_dev_build_under_cargo_test() {
    use std::sync::atomic::AtomicU64;

    let (tx, _rx) = mpsc::unbounded();
    let result = super::macos::SparkleBridge::try_load(
        crate::build_info::installed_identity(),
        Arc::new(AtomicU64::new(1)),
        Arc::new(AtomicBool::new(false)),
        tx,
    );
    assert!(matches!(
        result,
        Err(super::macos::UnavailableReason::DevBuild)
    ));
}

#[cfg(target_os = "macos")]
#[test]
fn macos_display_version_validation_requires_strict_semver_within_cap() {
    use super::macos::validated_display_version;

    assert_eq!(validated_display_version(Some("0.1.1".to_owned())), "0.1.1");
    assert_eq!(
        validated_display_version(Some("12.34.56".to_owned())),
        "12.34.56"
    );
    assert_eq!(validated_display_version(None), "");
    assert_eq!(validated_display_version(Some(String::new())), "");
    assert_eq!(
        validated_display_version(Some("0.1.1-beta.1".to_owned())),
        ""
    );
    assert_eq!(validated_display_version(Some("v0.1.1".to_owned())), "");
    assert_eq!(
        validated_display_version(Some("\u{202E}0.1.1".to_owned())),
        ""
    );
    assert_eq!(
        validated_display_version(Some(format!("1.2.{}", "3".repeat(62)))),
        ""
    );
}

#[test]
fn sanitize_ui_text_strips_controls_and_bidi() {
    let mut dirty = String::from("GitTurtle ");
    for code in 0x00u32..=0x1Fu32 {
        dirty.push(char::from_u32(code).expect("valid C0 scalar"));
    }
    dirty.push('\x7F');
    for code in 0x80u32..=0x9Fu32 {
        dirty.push(char::from_u32(code).expect("valid C1 scalar"));
    }
    dirty.push_str("0.1.1");
    for ch in [
        '\u{061C}', '\u{200E}', '\u{200F}', '\u{202A}', '\u{202B}', '\u{202C}', '\u{202D}',
        '\u{202E}', '\u{2066}', '\u{2067}', '\u{2068}', '\u{2069}',
    ] {
        dirty.push(ch);
    }
    dirty.push_str(" — café");
    assert_eq!(sanitize_ui_text(&dirty), "GitTurtle 0.1.1 — café");
}

fn sample_available_update() -> AvailableUpdate {
    AvailableUpdate {
        version: "0.1.1".to_owned(),
        build: 2,
        published_at: "2026-12-15T18:00:00Z".to_owned(),
        summary: "Bug fixes.".to_owned(),
        release_notes_url: "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1".to_owned(),
        archive_size: Some(24_117_248),
        stale_feed_note: None,
    }
}

#[gpui::test]
fn gpui_cancel_is_noop_during_installing(cx: &mut TestAppContext) {
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    let gate = cx.read(AppUpdater::shutdown_gate_for_test);
    gate.latch_draining();

    let mut snap = cx.read(AppUpdater::snapshot);
    snap.draining_for_restart = true;
    snap.state = EngineState::Installing {
        update: sample_available_update(),
    };
    cx.update(|cx| AppUpdater::set_snapshot_for_test(snap, cx));
    let before = cx.read(AppUpdater::snapshot);

    cx.update(AppUpdater::cancel_active_operation);
    let after = cx.read(AppUpdater::snapshot);
    assert_eq!(after.revision_count, before.revision_count);
    assert!(matches!(after.state, EngineState::Installing { .. }));
    assert!(after.draining_for_restart);
    assert!(
        gate.is_draining(),
        "cancel_active_operation must not reopen shutdown gate during Installing"
    );
}

#[gpui::test]
fn gpui_disabling_background_prefs_and_corrupt_store_clear_ready_on_quit(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let origin = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
    };
    let seeded = StoredState {
        first_launch_recorded: true,
        update_consent: UpdateConsent::Allowed,
        auto_check_updates: true,
        auto_install_on_quit: true,
        highest_seen_build: 1,
        last_checked_unix: Some(1_765_000_000),
        skipped_build: None,
    };

    // 1. Disabling auto_install_on_quit clears ready_on_quit, downgrades
    //    ReadyToInstall -> Idle, rejects late quit-ready events, and preserves
    //    an explicit manual check.
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            origin.clone(),
            LoadOutcome::Loaded(seeded.clone()),
            transport.clone(),
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    let tx = cx
        .read(AppUpdater::worker_sender_for_test)
        .expect("worker sender");
    let gen0 = cx
        .read(AppUpdater::worker_generation_for_test)
        .expect("worker gen");
    tx.unbounded_send(WorkerEvent::ReadyToInstall {
        generation: gen0,
        update: sample_available_update(),
        install_on_quit: true,
    })
    .expect("send ReadyToInstall");
    wait_until(cx, "ready_on_quit set", |cx| {
        cx.read(AppUpdater::snapshot).ready_on_quit.is_some()
    });

    cx.update(|cx| AppUpdater::set_auto_install_on_quit(false, cx));
    flush_prefs_writer(cx);
    let after_disable = cx.read(AppUpdater::snapshot);
    assert!(!after_disable.auto_install_on_quit);
    assert_eq!(after_disable.ready_on_quit, None);
    assert_eq!(after_disable.state, EngineState::Idle);

    // Late ReadyToInstall { install_on_quit: true } is discarded when disabled.
    let gen_after = cx
        .read(AppUpdater::worker_generation_for_test)
        .expect("worker gen");
    tx.unbounded_send(WorkerEvent::ReadyToInstall {
        generation: gen_after,
        update: sample_available_update(),
        install_on_quit: true,
    })
    .expect("send late ReadyToInstall");
    cx.run_until_parked();
    let after_late = cx.read(AppUpdater::snapshot);
    assert_eq!(after_late.ready_on_quit, None);
    assert_eq!(after_late.state, EngineState::Idle);

    // Explicit manual check is NOT cancelled by set_auto_install_on_quit(false).
    cx.update(|cx| AppUpdater::set_auto_install_on_quit(true, cx));
    flush_prefs_writer(cx);
    let (started_rx, release_tx) = transport.install_fetch_gate();
    cx.update(AppUpdater::check_for_updates_manual);
    started_rx
        .recv_timeout(test_wait())
        .expect("manual check entered transport");
    cx.update(|cx| AppUpdater::set_auto_install_on_quit(false, cx));
    assert_eq!(
        cx.read(AppUpdater::snapshot).state,
        EngineState::Checking,
        "set_auto_install_on_quit(false) must not cancel an explicit manual check"
    );
    let _ = release_tx.send(());
    wait_until(cx, "manual check completes", |cx| {
        matches!(
            cx.read(AppUpdater::snapshot).state,
            EngineState::Available(_)
        )
    });
    flush_prefs_writer(cx);

    // 2. Disabling auto_check_updates cancels ready_on_quit and in-flight background check.
    let bg_transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            origin.clone(),
            LoadOutcome::Loaded(seeded.clone()),
            bg_transport.clone(),
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    let tx2 = cx
        .read(AppUpdater::worker_sender_for_test)
        .expect("worker sender");
    let gen2 = cx
        .read(AppUpdater::worker_generation_for_test)
        .expect("worker gen");
    tx2.unbounded_send(WorkerEvent::ReadyToInstall {
        generation: gen2,
        update: sample_available_update(),
        install_on_quit: true,
    })
    .expect("send ReadyToInstall");
    wait_until(cx, "ready_on_quit before auto_check off", |cx| {
        cx.read(AppUpdater::snapshot).ready_on_quit.is_some()
    });
    cx.update(|cx| AppUpdater::set_auto_check(false, cx));
    flush_prefs_writer(cx);
    let snap_no_auto = cx.read(AppUpdater::snapshot);
    assert!(!snap_no_auto.auto_check_updates);
    assert_eq!(snap_no_auto.ready_on_quit, None);
    assert_eq!(snap_no_auto.state, EngineState::Idle);

    // 3. Revoking consent clears ready_on_quit and auto_install_on_quit.
    let consent_transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            origin.clone(),
            LoadOutcome::Loaded(seeded.clone()),
            consent_transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    let tx3 = cx
        .read(AppUpdater::worker_sender_for_test)
        .expect("worker sender");
    let gen3 = cx
        .read(AppUpdater::worker_generation_for_test)
        .expect("worker gen");
    tx3.unbounded_send(WorkerEvent::ReadyToInstall {
        generation: gen3,
        update: sample_available_update(),
        install_on_quit: true,
    })
    .expect("send ReadyToInstall");
    wait_until(cx, "ready_on_quit before consent revoke", |cx| {
        cx.read(AppUpdater::snapshot).ready_on_quit.is_some()
    });
    cx.update(|cx| AppUpdater::set_consent(false, cx));
    flush_prefs_writer(cx);
    let snap_declined = cx.read(AppUpdater::snapshot);
    assert_eq!(snap_declined.consent, UpdateConsent::Declined);
    assert!(!snap_declined.auto_check_updates);
    assert!(!snap_declined.auto_install_on_quit);
    assert_eq!(snap_declined.ready_on_quit, None);
    assert_eq!(snap_declined.state, EngineState::Idle);

    // 4. Latching a corrupt store cancels an active background check and clears ready_on_quit.
    let corrupt_transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            origin,
            LoadOutcome::Loaded(seeded),
            corrupt_transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    let tx4 = cx
        .read(AppUpdater::worker_sender_for_test)
        .expect("worker sender");
    let gen4 = cx
        .read(AppUpdater::worker_generation_for_test)
        .expect("worker gen");
    tx4.unbounded_send(WorkerEvent::ReadyToInstall {
        generation: gen4,
        update: sample_available_update(),
        install_on_quit: true,
    })
    .expect("send ReadyToInstall");
    wait_until(cx, "ready_on_quit before corrupt latch", |cx| {
        cx.read(AppUpdater::snapshot).ready_on_quit.is_some()
    });
    cx.update(|cx| {
        AppUpdater::latch_corrupt_store(
            PathBuf::from("/tmp/updater-state.json"),
            "invalid json".to_owned(),
            cx,
        );
    });
    let snap_corrupt = cx.read(AppUpdater::snapshot);
    assert!(snap_corrupt.store_corrupt.is_some());
    assert_eq!(snap_corrupt.ready_on_quit, None);
    assert_eq!(snap_corrupt.state, EngineState::Idle);
}

#[gpui::test]
fn gpui_origin_resolved_updates_origin_and_restores_auto_install_after_startup(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let placeholder = InstallOrigin::CustomOrDev {
        reason: "Checking installation type…".to_owned(),
    };
    let seeded = StoredState {
        first_launch_recorded: true,
        update_consent: UpdateConsent::Allowed,
        auto_check_updates: true,
        auto_install_on_quit: true,
        highest_seen_build: 1,
        last_checked_unix: Some(super::worker::current_unix_secs()),
        skipped_build: None,
    };
    let transport = MockTransport::with_feed(MANIFEST_V0_1_0, SIG_V0_1_0);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            placeholder,
            LoadOutcome::Loaded(seeded),
            transport.clone(),
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_origin_unresolved_for_test(cx);
        AppUpdater::record_clean_startup_for_test(cx);
    });
    flush_prefs_writer(cx);
    let before = cx.read(AppUpdater::snapshot);
    assert!(!before.origin.can_self_update());
    assert!(!before.auto_install_on_quit);
    assert_eq!(transport.fetch_count(), 0);

    let resolved = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
    };
    let tx = cx
        .read(AppUpdater::worker_sender_for_test)
        .expect("worker sender");
    tx.unbounded_send(WorkerEvent::OriginResolved {
        origin: resolved.clone(),
    })
    .expect("send OriginResolved");
    wait_until(cx, "origin resolved", |cx| {
        cx.read(AppUpdater::snapshot).origin == resolved
    });
    let after = cx.read(AppUpdater::snapshot);
    assert_eq!(after.origin, resolved);
    assert!(
        after.auto_install_on_quit,
        "persisted auto_install_on_quit should restore once UserLocal origin resolves"
    );
    assert!(after.revision_count > before.revision_count);
    cx.update(AppUpdater::cancel_active_operation);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_plist_updater_keys_and_sparkle_settings_fail_closed() {
    use super::{UpdaterSnapshot, apply_sparkle_settings, macos};
    use gitturtle_updater::{MACOS_FEED_URL, SPARKLE_PUBLIC_ED_KEY};

    assert!(macos::validate_bundle_plist_updater_keys(
        Some(MACOS_FEED_URL),
        Some(SPARKLE_PUBLIC_ED_KEY),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        Some("https://localhost:8443/appcast.xml"),
        Some(SPARKLE_PUBLIC_ED_KEY),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        Some("http://gitturtle.com/updates/macos/appcast.xml"),
        Some(SPARKLE_PUBLIC_ED_KEY),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        Some("https://gitturtle.com/updates/macos/appcast.xml?foo=1"),
        Some(SPARKLE_PUBLIC_ED_KEY),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        Some(MACOS_FEED_URL),
        Some("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        Some(MACOS_FEED_URL),
        Some("not-base64"),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        None,
        Some(SPARKLE_PUBLIC_ED_KEY),
    ));
    assert!(!macos::validate_bundle_plist_updater_keys(
        Some(MACOS_FEED_URL),
        None,
    ));

    let mut snap = UpdaterSnapshot::default_uninitialized();
    apply_sparkle_settings(
        &mut snap,
        macos::SparkleSettings {
            consent: UpdateConsent::Declined,
            automatically_checks: false,
            automatically_downloads: true,
            can_check_for_updates: true,
            session_in_progress: false,
            last_checked_unix: None,
        },
    );
    assert!(!snap.auto_check_updates);
    assert!(
        !snap.auto_install_on_quit,
        "stale SUAutomaticallyUpdate=true must not surface as enabled while auto-checks are off"
    );
    assert!(macos::should_scrub_stale_auto_downloads(false, true));
    assert!(!macos::should_scrub_stale_auto_downloads(false, false));
    assert!(!macos::should_scrub_stale_auto_downloads(true, true));
    assert!(!macos::should_scrub_stale_auto_downloads(true, false));

    apply_sparkle_settings(
        &mut snap,
        macos::SparkleSettings {
            consent: UpdateConsent::Allowed,
            automatically_checks: true,
            automatically_downloads: true,
            can_check_for_updates: true,
            session_in_progress: false,
            last_checked_unix: Some(1_765_000_000),
        },
    );
    assert!(snap.auto_check_updates);
    assert!(snap.auto_install_on_quit);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_delta_candidate_validates_direct_cap_and_unique_parent_appcast() {
    use super::macos::{OwnedMacosCandidate, validate_loaded_macos_candidate};

    let installed = InstalledIdentity {
        version: "0.1.0".to_owned(),
        build: 1,
        source_revision: "a".repeat(40),
        target: "aarch64-apple-darwin".to_owned(),
        build_unix_seconds: None,
    };
    let valid_zip = "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-aaaaaaaaaaaa-notarized.zip";
    let valid_delta = "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle-0.1.1-from-0.1.0-aarch64-apple-darwin.delta";
    let valid_notes = "https://gitturtle.com/updates/macos/notes/0.1.1.html";
    let parent = OwnedMacosCandidate {
        version_string: "2".to_owned(),
        display_version_string: "0.1.1".to_owned(),
        file_url: Some(valid_zip.to_owned()),
        content_length: 27_260_564,
        is_delta: false,
        deltas: vec![(valid_delta.to_owned(), 1_344_714)],
        release_notes_url: Some(valid_notes.to_owned()),
        info_url: None,
        full_release_notes_url: None,
        channel: None,
    };
    let older = OwnedMacosCandidate {
        version_string: "1".to_owned(),
        display_version_string: "0.1.0".to_owned(),
        file_url: Some("https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.0/GitTurtle-0.1.0-bbbbbbbbbbbb-notarized.zip".to_owned()),
        content_length: 27_233_245,
        is_delta: false,
        deltas: vec![],
        release_notes_url: Some("https://gitturtle.com/updates/macos/notes/0.1.0.html".to_owned()),
        info_url: None,
        full_release_notes_url: None,
        channel: None,
    };
    let delta_item = OwnedMacosCandidate {
        version_string: "2".to_owned(),
        display_version_string: "0.1.1".to_owned(),
        file_url: Some(valid_delta.to_owned()),
        content_length: 1_344_714,
        is_delta: true,
        deltas: vec![],
        release_notes_url: Some(valid_notes.to_owned()),
        info_url: None,
        full_release_notes_url: None,
        channel: None,
    };

    // Valid delta paired with its unique valid parent (alongside an older feed item) passes.
    let loaded_ok = Ok(vec![parent.clone(), older.clone()]);
    assert!(validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&loaded_ok)).is_ok());

    // Direct delta exceeding 64 MiB fails even when appcast snapshot exists.
    let huge_delta = OwnedMacosCandidate {
        content_length: MAX_DELTA_BYTES + 1,
        ..delta_item.clone()
    };
    let loaded_huge_delta = Ok(vec![OwnedMacosCandidate {
        deltas: vec![(valid_delta.to_owned(), MAX_DELTA_BYTES + 1)],
        ..parent.clone()
    }]);
    let err = validate_loaded_macos_candidate(&installed, 1, &huge_delta, Some(&loaded_huge_delta))
        .expect_err("oversized direct delta must be rejected");
    assert!(err.contains("64 MiB"), "unexpected error: {err}");

    // Valid delta cannot bypass an untrusted fallback parent `.zip` URL.
    let evil_parent = Ok(vec![OwnedMacosCandidate {
        file_url: Some(
            "https://evil.example.invalid/FernandoX7/GitTurtle/releases/download/v0.1.1/GitTurtle.zip"
                .to_owned(),
        ),
        ..parent.clone()
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&evil_parent)).is_err()
    );

    // Valid delta cannot bypass an oversized fallback parent `.zip` (> 128 MiB).
    let huge_parent = Ok(vec![OwnedMacosCandidate {
        content_length: MAX_ARCHIVE_BYTES + 1,
        ..parent.clone()
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&huge_parent)).is_err()
    );

    // Valid delta cannot bypass a malicious sibling delta entry on the parent item.
    let bad_sibling = Ok(vec![OwnedMacosCandidate {
        deltas: vec![
            (valid_delta.to_owned(), 1_344_714),
            ("http://evil.example.invalid/bad.delta".to_owned(), 1024),
        ],
        ..parent.clone()
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&bad_sibling)).is_err()
    );

    // Missing, errored, unmatched, ambiguous, or undeclared parent snapshots all fail closed.
    assert!(validate_loaded_macos_candidate(&installed, 1, &delta_item, None).is_err());
    let loaded_err: Result<Vec<OwnedMacosCandidate>, &'static str> =
        Err("Loaded appcast exceeds maximum item limit.");
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&loaded_err)).is_err()
    );
    let unmatched = Ok(vec![older]);
    assert!(validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&unmatched)).is_err());
    let duplicate = Ok(vec![parent.clone(), parent.clone()]);
    assert!(validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&duplicate)).is_err());
    let mismatched_len = Ok(vec![OwnedMacosCandidate {
        deltas: vec![(valid_delta.to_owned(), 999)],
        ..parent.clone()
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&mismatched_len)).is_err()
    );

    // Parent-confusion attack: malicious higher-version item A with evil fallback `.zip`
    // reuses decoy item B's delta `(url, length)` while overriding delta enclosure
    // `sparkle:version` / `sparkle:shortVersionString` to match decoy item B.
    let evil_higher_parent = OwnedMacosCandidate {
        version_string: "3".to_owned(),
        display_version_string: "0.1.2".to_owned(),
        file_url: Some(
            "https://evil.example.invalid/FernandoX7/GitTurtle/releases/download/v0.1.2/GitTurtle.zip"
                .to_owned(),
        ),
        content_length: MAX_ARCHIVE_BYTES + 1,
        is_delta: false,
        deltas: vec![(valid_delta.to_owned(), 1_344_714)],
        release_notes_url: Some(valid_notes.to_owned()),
        info_url: None,
        full_release_notes_url: None,
        channel: None,
    };
    let parent_confusion_with_decoy = Ok(vec![evil_higher_parent.clone(), parent.clone()]);
    assert!(
        validate_loaded_macos_candidate(
            &installed,
            1,
            &delta_item,
            Some(&parent_confusion_with_decoy)
        )
        .is_err()
    );
    let version_override_solo = Ok(vec![OwnedMacosCandidate {
        file_url: Some(
            "https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.2/GitTurtle.zip"
                .to_owned(),
        ),
        content_length: 27_260_564,
        ..evil_higher_parent
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&version_override_solo))
            .is_err()
    );

    // Default channel normalization (`None` vs `Some("")`) detects duplicates and allows parity.
    let empty_chan_parent = OwnedMacosCandidate {
        channel: Some(String::new()),
        ..parent.clone()
    };
    let single_empty_chan = Ok(vec![empty_chan_parent.clone()]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&single_empty_chan))
            .is_ok()
    );
    let dup_default_chan = Ok(vec![
        parent.clone(),
        OwnedMacosCandidate {
            deltas: vec![],
            ..empty_chan_parent
        },
    ]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&dup_default_chan))
            .is_err()
    );

    // Divergent release notes / info URLs between delta and parent fail closed.
    let divergent_notes = Ok(vec![OwnedMacosCandidate {
        release_notes_url: None,
        ..parent.clone()
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&divergent_notes))
            .is_err()
    );
    let divergent_info = Ok(vec![OwnedMacosCandidate {
        info_url: Some("https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1".to_owned()),
        ..parent.clone()
    }]);
    assert!(
        validate_loaded_macos_candidate(&installed, 1, &delta_item, Some(&divergent_info)).is_err()
    );

    // Non-delta full parent candidate validates independently without needing the appcast snapshot.
    assert!(validate_loaded_macos_candidate(&installed, 1, &parent, None).is_ok());
}

#[cfg(unix)]
#[test]
fn backup_prune_retries_strictly_on_already_locked_and_stops_on_other_errors() {
    // Production retry schedule totals 2 seconds.
    let total: Duration = BACKUP_PRUNE_RETRY_DELAYS.iter().copied().sum();
    assert_eq!(total, Duration::from_secs(2));

    let fast_delays = [
        Duration::from_millis(1),
        Duration::from_millis(1),
        Duration::from_millis(1),
    ];

    // Retries on AlreadyLocked and succeeds once the exiting process releases flock.
    let mut attempts = 0usize;
    let res = prune_previous_backups_with_retry(&fast_delays, || {
        attempts += 1;
        if attempts < 3 {
            Err(UpdaterError::AlreadyLocked)
        } else {
            Ok(2)
        }
    });
    assert_eq!(res, Ok(2));
    assert_eq!(attempts, 3);

    // Non-lock errors fail immediately without retrying.
    let mut non_lock_attempts = 0usize;
    let non_lock = prune_previous_backups_with_retry(&fast_delays, || {
        non_lock_attempts += 1;
        Err(UpdaterError::UnsafePath("symlinked dir"))
    });
    assert!(matches!(non_lock, Err(UpdaterError::UnsafePath(_))));
    assert_eq!(non_lock_attempts, 1);

    // Exhausting all retries returns AlreadyLocked cleanly.
    let mut locked_attempts = 0usize;
    let exhausted = prune_previous_backups_with_retry(&fast_delays, || {
        locked_attempts += 1;
        Err(UpdaterError::AlreadyLocked)
    });
    assert_eq!(exhausted, Err(UpdaterError::AlreadyLocked));
    assert_eq!(locked_attempts, fast_delays.len() + 1);
}

#[test]
fn sparkle_manual_check_re_queries_can_check_for_updates_when_previously_disabled() {
    let mut snap = UpdaterSnapshot::default_uninitialized();
    snap.origin = InstallOrigin::MacosBundle;
    snap.uses_sparkle = true;
    snap.recompute_derived(Some(false));
    assert!(!snap.can_check_manually);

    // After Sparkle's first-run dialog closes, re-querying flips can_check_manually to true.
    let (can_proceed, changed) = refresh_sparkle_before_manual_check(&mut snap, |s| {
        s.consent = UpdateConsent::Allowed;
        s.auto_check_updates = true;
        true
    });
    assert!(can_proceed);
    assert!(changed);
    assert!(snap.can_check_manually);
    assert_eq!(snap.consent, UpdateConsent::Allowed);

    // Corrupt store still blocks manual checks even if Sparkle reports canCheckForUpdates = true.
    let mut corrupt_snap = UpdaterSnapshot::default_uninitialized();
    corrupt_snap.origin = InstallOrigin::MacosBundle;
    corrupt_snap.uses_sparkle = true;
    corrupt_snap.store_corrupt = Some("invalid json".to_owned());
    corrupt_snap.recompute_derived(Some(false));
    let (can_proceed, changed) = refresh_sparkle_before_manual_check(&mut corrupt_snap, |_| true);
    assert!(!can_proceed);
    assert!(!changed);
    assert!(!corrupt_snap.can_check_manually);

    // Draining for restart still blocks manual checks.
    let mut draining_snap = UpdaterSnapshot::default_uninitialized();
    draining_snap.origin = InstallOrigin::MacosBundle;
    draining_snap.uses_sparkle = true;
    draining_snap.draining_for_restart = true;
    draining_snap.recompute_derived(Some(false));
    let (can_proceed, changed) = refresh_sparkle_before_manual_check(&mut draining_snap, |_| true);
    assert!(!can_proceed);
    assert!(!changed);
    assert!(!draining_snap.can_check_manually);
}

#[cfg(unix)]
#[gpui::test]
fn gpui_corrupt_store_reset_failure_populates_sanitized_reset_error_and_avoids_duplicate_path(
    cx: &mut TestAppContext,
) {
    use std::os::unix::fs::PermissionsExt;

    cx.executor().allow_parking();
    let dir = tempfile::tempdir().expect("tempdir");
    let locked_subdir = dir.path().join("readonly");
    fs::create_dir(&locked_subdir).expect("create subdir");
    let store_path = locked_subdir.join("updater-state.json");
    fs::write(&store_path, b"{corrupt!!!").expect("write corrupt store");

    let loaded = updater_state::load_at(&store_path);
    assert!(loaded.is_corrupt());

    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test_at(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            store_path.clone(),
            loaded,
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });

    // Initial corrupt summary holds only the reason (never duplicates store_path).
    let initial = cx.read(AppUpdater::snapshot);
    let reason = initial.store_corrupt.as_deref().expect("corrupt reason");
    assert!(
        !reason.contains(&store_path.display().to_string()),
        "store_corrupt must not duplicate store_path: {reason:?}"
    );
    assert_eq!(initial.store_path.as_deref(), Some(store_path.as_path()));
    assert_eq!(initial.reset_error, None);
    assert!(!initial.reset_in_flight);

    struct RestoreDirMode(PathBuf);
    impl Drop for RestoreDirMode {
        fn drop(&mut self) {
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }

    // Make parent directory read-only so atomic temp-file creation during reset fails.
    fs::set_permissions(&locked_subdir, fs::Permissions::from_mode(0o555)).expect("chmod 0555");
    let _restore_guard = RestoreDirMode(locked_subdir.clone());

    cx.update(AppUpdater::reset_corrupt_store);
    let during = cx.read(AppUpdater::snapshot);
    assert!(during.reset_in_flight);
    assert_eq!(during.status_summary, "Resetting updater state file…");

    flush_prefs_writer(cx);
    let failed = cx.read(AppUpdater::snapshot);
    assert!(!failed.reset_in_flight);
    assert!(
        failed.store_corrupt.is_some(),
        "failed reset must keep corrupt fail-closed state latched"
    );
    assert!(
        failed.reset_error.is_some(),
        "failed reset must surface reset_error inside snapshot"
    );
    assert!(
        failed
            .status_summary
            .starts_with("Could not reset updater state:"),
        "status summary must surface reset_error instead of masking it: {:?}",
        failed.status_summary
    );

    // Restoring directory permissions allows a follow-up reset to succeed and clear reset_error.
    fs::set_permissions(&locked_subdir, fs::Permissions::from_mode(0o755)).expect("chmod 0755");
    cx.update(AppUpdater::reset_corrupt_store);
    flush_prefs_writer(cx);
    let recovered = cx.read(AppUpdater::snapshot);
    assert!(!recovered.reset_in_flight);
    assert_eq!(recovered.store_corrupt, None);
    assert_eq!(recovered.reset_error, None);
    assert!(recovered.can_check_manually);
}

#[cfg(unix)]
#[gpui::test]
fn gpui_restart_install_reopens_gate_and_surfaces_error_when_confined_helpers_time_out(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_helper_stop_override_for_test(Some(false), cx);
        AppUpdater::begin_linux_restart_install_for_test(
            AvailableUpdate {
                version: "0.1.1".to_owned(),
                build: 2,
                published_at: "2026-12-15T18:00:00Z".to_owned(),
                summary: "Update".to_owned(),
                release_notes_url: "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1"
                    .to_owned(),
                archive_size: Some(1024),
                stale_feed_note: None,
            },
            cx,
        );
    });

    let gate = cx.read(AppUpdater::shutdown_gate_for_test);
    wait_until(cx, "helper teardown timeout to reopen drain gate", |cx| {
        !gate.is_draining() && !cx.read(AppUpdater::snapshot).draining_for_restart
    });
    let snap = cx.read(AppUpdater::snapshot);
    assert!(!gate.is_draining());
    assert!(!snap.draining_for_restart);
    assert!(
        matches!(snap.state, EngineState::Error { ref message } if message.contains("helper")),
        "expected helper-stop timeout error, got {:?}",
        snap.state
    );
}

#[gpui::test]
fn gpui_graceful_quit_still_exits_cleanly_when_confined_helpers_time_out(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_helper_stop_override_for_test(Some(false), cx);
        AppUpdater::begin_graceful_quit(cx);
    });

    wait_until(
        cx,
        "graceful quit to finish even after helper stop timeout",
        |cx| cx.read(AppUpdater::quit_dispatched_for_test),
    );
    assert!(cx.read(AppUpdater::quit_dispatched_for_test));
}

#[test]
fn app_quit_mode_is_explicit_so_linux_last_window_close_drains_and_swaps() {
    assert_eq!(crate::app_quit_mode(), gpui::QuitMode::Explicit);
}

#[gpui::test]
fn gpui_graceful_quit_sets_is_quitting_and_waits_for_write_drain_before_quitting(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let gate = cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_helper_stop_override_for_test(Some(true), cx);
        AppUpdater::shutdown_gate_for_test(cx)
    });

    let write_exec = SerialExecutor::new_write_with_gate("updater-quit-drain", Arc::clone(&gate));
    let (started_tx, started_rx) = std_mpsc::channel();
    let (release_tx, release_rx) = std_mpsc::channel();
    let _write_reply = write_exec.submit(move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv_timeout(test_wait());
        Ok(())
    });
    started_rx
        .recv_timeout(test_wait())
        .expect("held write should start before graceful quit");

    cx.update(|cx| {
        assert!(!AppUpdater::is_quitting(cx));
        assert!(!AppUpdater::is_shutting_down(cx));
        AppUpdater::begin_graceful_quit(cx);
        assert!(AppUpdater::is_quitting(cx));
        assert!(AppUpdater::is_shutting_down(cx));
    });

    cx.executor().run_until_parked();
    assert!(
        !cx.read(AppUpdater::quit_dispatched_for_test),
        "graceful quit must wait for active Git writes before dispatching cx.quit()"
    );
    assert!(cx.read(AppUpdater::is_quitting));
    assert!(cx.read(AppUpdater::is_shutting_down));

    let _ = release_tx.send(());
    wait_until(
        cx,
        "graceful quit to dispatch cx.quit() after write drain",
        |cx| cx.read(AppUpdater::quit_dispatched_for_test),
    );
    assert!(cx.read(AppUpdater::quit_dispatched_for_test));
}

#[gpui::test]
fn gpui_graceful_quit_blocks_late_ready_to_install_restart_hijack(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let gate = cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_helper_stop_override_for_test(Some(false), cx);
        AppUpdater::shutdown_gate_for_test(cx)
    });

    let write_exec = SerialExecutor::new_write_with_gate("updater-quit-hijack", Arc::clone(&gate));
    let (started_tx, started_rx) = std_mpsc::channel();
    let (release_tx, release_rx) = std_mpsc::channel();
    let _write_reply = write_exec.submit(move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv_timeout(test_wait());
        Ok(())
    });
    started_rx
        .recv_timeout(test_wait())
        .expect("held write should start before graceful quit");

    let update = AvailableUpdate {
        version: "0.1.1".to_owned(),
        build: 2,
        published_at: "2026-12-06T00:00:00Z".to_owned(),
        summary: "Test update".to_owned(),
        release_notes_url: "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1".to_owned(),
        archive_size: Some(128),
        stale_feed_note: None,
    };

    cx.update(|cx| {
        AppUpdater::begin_graceful_quit(cx);
        let generation = cx
            .try_global::<AppUpdater>()
            .and_then(|updater| match &updater.backend {
                super::Backend::Worker(worker) => Some(worker.generation()),
                _ => None,
            })
            .expect("worker backend active");
        // Simulate a late manual download finishing while graceful quit is
        // draining, plus a direct restart-install call. Neither may hijack or
        // overwrite the in-flight graceful quit drain task.
        super::handle_worker_event(
            super::worker::WorkerEvent::ReadyToInstall {
                generation,
                update: update.clone(),
                install_on_quit: false,
            },
            cx,
        );
        AppUpdater::begin_linux_restart_install(update, cx);
        let snap = AppUpdater::snapshot(cx);
        assert!(AppUpdater::is_quitting(cx));
        assert!(AppUpdater::is_shutting_down(cx));
        assert!(
            !matches!(
                snap.state,
                EngineState::WaitingForGitWrites { .. } | EngineState::Installing { .. }
            ),
            "late manual ReadyToInstall must not hijack graceful quit into restart install: {:?}",
            snap.state
        );
    });

    cx.executor().run_until_parked();
    assert!(!cx.read(AppUpdater::quit_dispatched_for_test));

    let _ = release_tx.send(());
    wait_until(
        cx,
        "graceful quit to finish cleanly without being hijacked by late manual ReadyToInstall",
        |cx| cx.read(AppUpdater::quit_dispatched_for_test),
    );
    assert!(cx.read(AppUpdater::quit_dispatched_for_test));
}

#[cfg(not(target_os = "macos"))]
#[gpui::test]
fn gpui_restart_install_failure_when_windowless_dispatches_quit_on_linux(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_helper_stop_override_for_test(Some(false), cx);
        AppUpdater::begin_linux_restart_install(
            AvailableUpdate {
                version: "0.1.1".to_owned(),
                build: 2,
                published_at: "2026-12-06T00:00:00Z".to_owned(),
                summary: "Test update".to_owned(),
                release_notes_url: "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1"
                    .to_owned(),
                archive_size: Some(128),
                stale_feed_note: None,
            },
            cx,
        );
    });

    wait_until(
        cx,
        "windowless Linux restart failure to dispatch cx.quit() under QuitMode::Explicit",
        |cx| cx.read(AppUpdater::quit_dispatched_for_test),
    );
    assert!(cx.read(AppUpdater::quit_dispatched_for_test));
}

#[gpui::test]
fn gpui_cancel_during_graceful_quit_drain_reopens_gate_and_clears_shutting_down(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let transport = MockTransport::with_feed(MANIFEST_V0_1_1, SIG_V0_1_1);
    let gate = cx.update(|cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/user/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::set_helper_stop_override_for_test(Some(true), cx);
        AppUpdater::shutdown_gate_for_test(cx)
    });

    let write_exec = SerialExecutor::new_write_with_gate("updater-cancel-quit", Arc::clone(&gate));
    let (started_tx, started_rx) = std_mpsc::channel();
    let (release_tx, release_rx) = std_mpsc::channel();
    let _write_reply = write_exec.submit(move || {
        let _ = started_tx.send(());
        let _ = release_rx.recv_timeout(test_wait());
        Ok(())
    });
    started_rx
        .recv_timeout(test_wait())
        .expect("held write should start before graceful quit");

    cx.update(|cx| {
        AppUpdater::begin_graceful_quit(cx);
        assert!(AppUpdater::is_quitting(cx));
        assert!(AppUpdater::is_shutting_down(cx));
        assert!(gate.is_draining());

        AppUpdater::cancel_active_operation(cx);
        assert!(!AppUpdater::is_quitting(cx));
        assert!(!AppUpdater::is_shutting_down(cx));
        assert!(!gate.is_draining());
    });

    let _ = release_tx.send(());
    cx.executor().run_until_parked();
    assert!(!cx.read(AppUpdater::quit_dispatched_for_test));
}
