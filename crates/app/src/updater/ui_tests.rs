use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gitturtle_prefs::updater_state::{LoadOutcome, UpdateConsent, UpdaterState as StoredState};
use gitturtle_updater::{
    AvailableUpdate, HttpTransport, InstallOrigin, InstalledIdentity, KeyRing,
    LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL, LINUX_TARGET_X86_64, ProgressCallback, RequestKind,
    UpdaterError, UpdaterState as EngineState,
};
use gpui::accesskit::Role as AccessKitRole;
use gpui_kit::component::{Root, WindowExt};
use gpui_kit::{
    AppContext as _, Bounds, Entity, Modifiers, Pixels, Size, TestAppContext, VisualTestContext,
    px, size,
};

use super::ui::safe_release_notes_url;
use super::{AppUpdater, UpdaterSnapshot};
use crate::appearance::{self, Density, ThemeChoice, ThemeChoiceExt as _};
use crate::operations::{global_shutdown_gate, test_wait};
use crate::preferences::Preferences;
use crate::{
    CheckForUpdates, GitTurtle, ShowCommandPalette, activity, gpui, native_accessibility,
    recovery_drafts, repository_tabs, settings, shortcuts, views,
};

/// Disposable ephemeral RFC 8032 Ed25519 minisign public key generated solely
/// for deterministic offline UI tests (never a production signing key).
const TEST_PUBLIC_KEY: &str = "RWQRIjNEVWZ3iM7qRGlMsyqQaXIFXMgOQkPBEJaGUisO+xUp8dd0oR9+";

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

struct CountingTransport {
    responses: Mutex<BTreeMap<String, Result<Vec<u8>, UpdaterError>>>,
    fetch_calls: AtomicUsize,
    download_calls: AtomicUsize,
}

impl CountingTransport {
    fn with_v0_1_1() -> Arc<Self> {
        let mut responses = BTreeMap::new();
        responses.insert(
            LINUX_MANIFEST_URL.to_owned(),
            Ok(MANIFEST_V0_1_1.as_bytes().to_vec()),
        );
        responses.insert(
            LINUX_MANIFEST_SIG_URL.to_owned(),
            Ok(SIG_V0_1_1.as_bytes().to_vec()),
        );
        Arc::new(Self {
            responses: Mutex::new(responses),
            fetch_calls: AtomicUsize::new(0),
            download_calls: AtomicUsize::new(0),
        })
    }

    fn total_requests(&self) -> usize {
        self.fetch_calls.load(Ordering::Acquire) + self.download_calls.load(Ordering::Acquire)
    }
}

impl HttpTransport for CountingTransport {
    fn fetch_bytes(
        &self,
        url: &str,
        _kind: RequestKind,
        _max_bytes: usize,
        _timeout_secs: u64,
        _cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdaterError> {
        self.fetch_calls.fetch_add(1, Ordering::AcqRel);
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
            "unexpected download in UI test transport",
        ))
    }
}

fn test_keyring() -> KeyRing {
    KeyRing::from_base64_keys(&[TEST_PUBLIC_KEY]).expect("ephemeral test key parses")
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

fn sample_update() -> AvailableUpdate {
    AvailableUpdate {
        version: "0.1.1".to_owned(),
        build: 2,
        published_at: "2026-12-15T18:00:00Z".to_owned(),
        summary: "Bug fixes, sharper focus rings, and faster diff scrolling across large patches."
            .to_owned(),
        release_notes_url: "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1".to_owned(),
        archive_size: Some(24_117_248),
        stale_feed_note: None,
    }
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    cx.run_until_parked();
}

fn open_app_window(cx: &mut TestAppContext) -> (Entity<GitTurtle>, VisualTestContext) {
    // `GitTurtle::new` loads profiles on the background `gitturtle-preferences`
    // thread; allow parking so its reply never trips GPUI's cross-thread check.
    cx.executor().allow_parking();
    views::tests::init_app(cx);
    cx.update(|cx| {
        cx.set_reduce_motion(true);
        shortcuts::bind_keys(cx);
        ThemeChoice::Midnight.apply(None, cx);
    });
    let mut created: Option<Entity<GitTurtle>> = None;
    let handle = cx.add_window(|window, cx| {
        let view = cx.new(|cx| {
            GitTurtle::new(
                None,
                Preferences::default(),
                repository_tabs::Session::default(),
                activity::State::default(),
                recovery_drafts::State::default(),
                window,
                cx,
            )
        });
        created = Some(view.clone());
        Root::new(view, window, cx)
    });
    let app = created.expect("GitTurtle root entity created");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    draw(&mut visual);
    (app, visual)
}

fn wait_until(cx: &mut VisualTestContext, mut pred: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + test_wait();
    loop {
        cx.run_until_parked();
        if pred(cx) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for updater condition"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn assert_horizontally_within(bounds: Bounds<Pixels>, viewport: Size<Pixels>, label: &str) {
    assert!(
        bounds.size.width > px(0.) && bounds.size.height > px(0.),
        "{label} must have non-zero bounds, got {bounds:?}"
    );
    assert!(
        bounds.left() >= px(-0.5) && bounds.right() <= viewport.width + px(0.5),
        "{label} overflowed horizontally in {viewport:?}: {bounds:?}"
    );
}

#[test]
fn release_notes_url_validation_rejects_untrusted_targets() {
    let valid = sample_update();
    assert_eq!(
        safe_release_notes_url(&valid).as_deref(),
        Some("https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1")
    );

    for bad_url in [
        "http://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1",
        "https://evil.example/releases/tag/v0.1.1",
        "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.2",
        "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1?x=1",
        "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.1#frag",
        "javascript:alert(1)",
        "",
    ] {
        let mut candidate = sample_update();
        candidate.release_notes_url = bad_url.to_owned();
        assert!(
            safe_release_notes_url(&candidate).is_none(),
            "must reject untrusted release notes URL: {bad_url}"
        );
    }

    let mut bad_ver = sample_update();
    bad_ver.version = "0.1.1-beta.1".to_owned();
    assert!(safe_release_notes_url(&bad_ver).is_none());
}

#[gpui::test]
async fn macos_app_menu_places_check_for_updates_directly_after_about(cx: &mut TestAppContext) {
    let (_app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    cx.update(|_, cx| {
        let menus = cx.get_menus().expect("menu bar installed");
        let app_menu = menus
            .iter()
            .find(|menu| menu.name.as_ref() == "GitTurtle")
            .expect("GitTurtle application menu");
        assert!(
            matches!(
                app_menu.items.first(),
                Some(gpui::OwnedMenuItem::Action { name, .. }) if name == "About GitTurtle"
            ),
            "About GitTurtle must remain item index 0"
        );
        assert!(
            matches!(
                app_menu.items.get(1),
                Some(gpui::OwnedMenuItem::Action { name, disabled, .. })
                    if name == "Check for Updates…" && !disabled
            ),
            "Check for Updates… must immediately follow About GitTurtle at index 1 and be enabled"
        );
    });

    // When a staged update is ready on quit, the label reflects it without shifting indices.
    let mut ready_snap = cx.update(|_, cx| AppUpdater::snapshot(cx));
    ready_snap.ready_on_quit = Some(("0.1.1".to_owned(), 2));
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(ready_snap, cx));
    draw(cx);
    cx.update(|_, cx| {
        let menus = cx.get_menus().expect("menu bar installed");
        let app_menu = menus
            .iter()
            .find(|menu| menu.name.as_ref() == "GitTurtle")
            .expect("GitTurtle application menu");
        assert!(
            matches!(
                app_menu.items.first(),
                Some(gpui::OwnedMenuItem::Action { name, .. }) if name == "About GitTurtle"
            ),
            "About GitTurtle must stay item index 0"
        );
        assert!(
            matches!(
                app_menu.items.get(1),
                Some(gpui::OwnedMenuItem::Action { name, .. })
                    if name == "Check for Updates… (Ready on Quit)"
            ),
            "Ready-on-quit suffix must appear at index 1"
        );
    });
}

#[gpui::test]
async fn command_palette_exposes_and_dispatches_check_for_updates_and_swallows_action_when_open(
    cx: &mut TestAppContext,
) {
    let (_app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let mut snap = cx.update(|_, cx| AppUpdater::snapshot(cx));
    snap.origin = InstallOrigin::MacosDevBuild;
    snap.uses_sparkle = false;
    snap.can_check_manually = false;
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
    draw(cx);

    // Open command palette and verify CheckForUpdates action is swallowed while open.
    cx.dispatch_action(ShowCommandPalette);
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "command palette should open"
    );
    assert!(
        cx.debug_bounds("update-review-dialog").is_none(),
        "update review dialog should not be open yet"
    );

    cx.dispatch_action(CheckForUpdates);
    draw(cx);
    assert!(
        cx.debug_bounds("update-review-dialog").is_none(),
        "CheckForUpdates must be swallowed while the command palette is open"
    );

    // Filter to "Check for Updates" and activate via Enter.
    cx.simulate_input("Check for Updates");
    draw(cx);
    cx.simulate_keystrokes("enter");
    draw(cx);

    assert!(
        cx.debug_bounds("update-review-dialog").is_some(),
        "activating Check for Updates… from the command palette must open the Update Review dialog"
    );
    assert!(
        cx.debug_bounds("update-dev-build-notice").is_some(),
        "MacosDevBuild must display development-build disabled notice"
    );
}

#[gpui::test]
async fn consent_off_launch_triggers_zero_network_requests(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    for store in [
        LoadOutcome::Missing(StoredState::default()),
        LoadOutcome::Loaded(StoredState {
            first_launch_recorded: true,
            update_consent: UpdateConsent::Declined,
            auto_check_updates: false,
            auto_install_on_quit: false,
            highest_seen_build: 1,
            last_checked_unix: None,
            skipped_build: None,
        }),
    ] {
        let transport = CountingTransport::with_v0_1_1();
        let (_app, mut visual) = open_app_window(cx);
        let vcx = &mut visual;
        let transport_trait: Arc<dyn HttpTransport> = transport.clone();
        vcx.update(|_, cx| {
            AppUpdater::init_for_test(
                InstallOrigin::UserLocal {
                    executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
                },
                store,
                transport_trait,
                test_keyring(),
                test_installed_linux(),
                cx,
            );
            AppUpdater::record_clean_startup_for_test(cx);
        });
        wait_until(vcx, |cx| {
            cx.update(|_, cx| AppUpdater::snapshot(cx).revision_count >= 2)
        });
        draw(vcx);
        assert_eq!(
            transport.total_requests(),
            0,
            "fresh/declined launch must issue zero HTTP requests"
        );
        vcx.update(|_, cx| AppUpdater::cancel_active_operation(cx));
    }
}

#[gpui::test]
async fn manual_check_displays_available_update_and_skip_and_remind_later_work(
    cx: &mut TestAppContext,
) {
    cx.executor().allow_parking();
    let transport = CountingTransport::with_v0_1_1();
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let transport_trait: Arc<dyn HttpTransport> = transport.clone();
    cx.update(|_, cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
            },
            LoadOutcome::Missing(StoredState::default()),
            transport_trait,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
    });
    draw(cx);

    // Explicit manual check opens the review dialog and updates it reactively once verified.
    cx.dispatch_action(CheckForUpdates);
    draw(cx);
    assert!(
        cx.debug_bounds("update-review-dialog").is_some(),
        "manual check must open Update Review dialog"
    );
    wait_until(cx, |cx| {
        cx.update(|_, cx| {
            matches!(
                AppUpdater::snapshot(cx).state,
                EngineState::Available(ref u) if u.version == "0.1.1" && u.build == 2
            )
        })
    });
    draw(cx);
    assert!(
        cx.debug_bounds("update-available-heading").is_some(),
        "dialog must reactively display available update"
    );
    assert!(
        cx.debug_bounds("update-install-now").is_some(),
        "user-local install must expose Install & Restart"
    );
    assert!(
        cx.debug_bounds("update-release-notes").is_some(),
        "canonical GitHub release tag URL must expose View Release Notes"
    );
    assert!(
        cx.debug_bounds("updater-banner-available").is_some(),
        "available update banner should be visible"
    );

    // Clicking Remind Later closes dialog and dismisses banner for this session without skipping.
    let remind_bounds = cx
        .debug_bounds("update-remind-later")
        .expect("Remind Later button");
    cx.simulate_click(remind_bounds.center(), Modifiers::default());
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Remind Later must close the Update Review dialog"
    );
    assert!(
        cx.debug_bounds("updater-banner-available").is_none(),
        "Remind Later must dismiss the banner for build 2"
    );
    cx.update(|_, cx| {
        let snap = AppUpdater::snapshot(cx);
        assert_eq!(snap.banner_dismissed_build, Some(2));
        assert_eq!(snap.skipped_build, None);
    });

    // Reopen review dialog and click Skip This Version.
    app.update_in(cx, |this, window, cx| {
        this.open_update_review_dialog(window, cx);
    });
    draw(cx);
    let skip_bounds = cx
        .debug_bounds("update-skip-version")
        .expect("Skip This Version button");
    cx.simulate_click(skip_bounds.center(), Modifiers::default());
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Skip This Version must close the Update Review dialog"
    );
    cx.update(|_, cx| {
        let snap = AppUpdater::snapshot(cx);
        assert_eq!(snap.skipped_build, Some(2));
        assert_eq!(snap.state, EngineState::Idle);
    });
    assert!(transport.total_requests() >= 2);
}

#[gpui::test]
async fn waiting_for_git_writes_banner_shows_and_cancel_reopens_shutdown_gate(
    cx: &mut TestAppContext,
) {
    let (_app, mut visual) = open_app_window(cx);
    let cx = &mut visual;

    let mut snap = UpdaterSnapshot {
        origin: InstallOrigin::UserLocal {
            executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
        },
        state: EngineState::WaitingForGitWrites {
            update: sample_update(),
        },
        consent: UpdateConsent::Allowed,
        auto_check_updates: true,
        auto_install_on_quit: false,
        last_checked_unix: Some(1_765_000_000),
        skipped_build: None,
        highest_seen_build: 1,
        store_corrupt: None,
        store_path: None,
        reset_error: None,
        reset_in_flight: false,
        show_consent_prompt: false,
        banner_dismissed_build: None,
        ready_on_quit: None,
        draining_for_restart: true,
        can_check_manually: false,
        uses_sparkle: false,
        status_summary: "Finishing active work before restarting to update…".to_owned(),
        revision_count: 1,
    };
    snap.revision_count = 2;

    native_accessibility::written::forget();
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
    let gate = cx.update(|_, cx| AppUpdater::shutdown_gate_for_test(cx));
    assert!(
        !Arc::ptr_eq(&gate, global_shutdown_gate()),
        "test AppUpdater must use an isolated shutdown gate"
    );
    gate.latch_draining();
    assert!(gate.is_draining());
    draw(cx);

    assert!(
        cx.debug_bounds("updater-banner-draining").is_some(),
        "draining banner must render while waiting for Git writes"
    );
    let node = native_accessibility::written::get("updater-banner-status")
        .expect("draining banner exposes AccessKit status node");
    assert_eq!(node.node.role(), AccessKitRole::Status);
    assert_eq!(
        node.node.label(),
        Some("Finishing active work before restarting to update…")
    );
    assert_eq!(
        node.node.value(),
        Some("Finishing active work before restarting to update…")
    );

    let cancel_bounds = cx
        .debug_bounds("updater-banner-cancel")
        .expect("Cancel button on draining banner");
    cx.simulate_click(cancel_bounds.center(), Modifiers::default());
    draw(cx);

    assert!(
        !gate.is_draining(),
        "Cancel must reopen AppUpdater's isolated shutdown gate"
    );
    assert!(
        cx.debug_bounds("updater-banner-draining").is_none(),
        "draining banner must disappear after Cancel"
    );
}

#[gpui::test]
async fn installing_state_hides_cancel_in_banner_dialog_and_settings(cx: &mut TestAppContext) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;

    let snap = UpdaterSnapshot {
        origin: InstallOrigin::UserLocal {
            executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
        },
        state: EngineState::Installing {
            update: sample_update(),
        },
        consent: UpdateConsent::Allowed,
        auto_check_updates: true,
        auto_install_on_quit: false,
        last_checked_unix: Some(1_765_000_000),
        skipped_build: None,
        highest_seen_build: 1,
        store_corrupt: None,
        store_path: None,
        reset_error: None,
        reset_in_flight: false,
        show_consent_prompt: false,
        banner_dismissed_build: None,
        ready_on_quit: None,
        draining_for_restart: true,
        can_check_manually: false,
        uses_sparkle: false,
        status_summary: "Installing GitTurtle 0.1.1…".to_owned(),
        revision_count: 1,
    };
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));
    draw(cx);

    assert!(
        cx.debug_bounds("updater-banner-installing").is_some(),
        "installing banner must render during EngineState::Installing"
    );
    assert!(
        cx.debug_bounds("updater-banner-cancel").is_none(),
        "installing banner must hide Cancel"
    );
    assert!(
        settings::shown(cx, "settings-updates-cancel").is_none(),
        "Settings must hide Cancel during EngineState::Installing"
    );

    native_accessibility::written::forget();
    app.update_in(cx, |this, window, cx| {
        this.open_update_review_dialog(window, cx);
    });
    draw(cx);

    let dialog_status = native_accessibility::written::get("update-dialog-status")
        .expect("dialog exposes AccessKit status node while installing");
    assert_eq!(dialog_status.node.role(), AccessKitRole::Status);
    assert_eq!(
        dialog_status.node.label(),
        Some("Installing GitTurtle 0.1.1…")
    );
    assert_eq!(
        dialog_status.node.value(),
        Some("Installing GitTurtle 0.1.1…")
    );
    assert!(
        cx.debug_bounds("update-cancel-op").is_none(),
        "Update Review dialog must hide Cancel during EngineState::Installing even when draining_for_restart is true"
    );
}

#[gpui::test]
async fn error_and_corrupt_dialog_expose_status_role_and_system_readonly_copy(
    cx: &mut TestAppContext,
) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;

    // SystemReadOnly uses distinct read-only copy in Settings and Error dialog has Role::Status.
    let err_snap = UpdaterSnapshot {
        origin: InstallOrigin::SystemReadOnly {
            reason: "root-owned /opt/gitturtle".to_owned(),
        },
        state: EngineState::Error {
            message: "HTTP\x1B 503\u{202E}".to_owned(),
        },
        consent: UpdateConsent::Allowed,
        auto_check_updates: true,
        auto_install_on_quit: false,
        last_checked_unix: None,
        skipped_build: None,
        highest_seen_build: 1,
        store_corrupt: None,
        store_path: None,
        reset_error: None,
        reset_in_flight: false,
        show_consent_prompt: false,
        banner_dismissed_build: None,
        ready_on_quit: None,
        draining_for_restart: false,
        can_check_manually: true,
        uses_sparkle: false,
        status_summary: "HTTP 503".to_owned(),
        revision_count: 1,
    };
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(err_snap, cx));
    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));
    draw(cx);

    let (_, desc) = settings::switch_built("settings-updates-auto-install")
        .expect("auto-install switch recorded");
    assert_eq!(
        desc,
        "System or read-only installs cannot self-update automatically."
    );

    native_accessibility::written::forget();
    app.update_in(cx, |this, window, cx| {
        this.open_update_review_dialog(window, cx);
    });
    draw(cx);
    let err_node = native_accessibility::written::get("update-dialog-status")
        .expect("error notice exposes AccessKit status node");
    assert_eq!(err_node.node.role(), AccessKitRole::Status);
    assert_eq!(err_node.node.label(), Some("Update check failed. HTTP 503"));
    assert_eq!(err_node.node.value(), Some("Update check failed. HTTP 503"));

    // Corrupt store notice exposes Role::Status and strips controls/bidi from path_line.
    let mut corrupt_snap = cx.update(|_, cx| AppUpdater::snapshot(cx));
    corrupt_snap.store_corrupt = Some("bad\x07 json\u{2066}".to_owned());
    corrupt_snap.store_path = Some(PathBuf::from("/tmp/dir\u{202E}\x1B/updater-state.json"));
    native_accessibility::written::forget();
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(corrupt_snap, cx));
    draw(cx);
    let corrupt_node = native_accessibility::written::get("update-dialog-status")
        .expect("corrupt store notice exposes AccessKit status node");
    assert_eq!(corrupt_node.node.role(), AccessKitRole::Status);
    let expected =
        "Updater state file could not be read. bad json. File: /tmp/dir/updater-state.json";
    assert_eq!(corrupt_node.node.label(), Some(expected));
    assert_eq!(corrupt_node.node.value(), Some(expected));
}

#[gpui::test]
async fn linux_managed_install_notice_shows_exact_command_and_disables_self_update(
    cx: &mut TestAppContext,
) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let cases: [(InstallOrigin, Option<&'static str>); 4] = [
        (
            InstallOrigin::Pacman {
                package: "gitturtle-bin".to_owned(),
            },
            Some("update-managed-command: paru -Syu"),
        ),
        (
            InstallOrigin::Dpkg {
                package: "gitturtle".to_owned(),
                apt_repo_configured: false,
            },
            None,
        ),
        (
            InstallOrigin::Dpkg {
                package: "gitturtle".to_owned(),
                apt_repo_configured: true,
            },
            Some("update-managed-command: sudo apt update && sudo apt upgrade"),
        ),
        (
            InstallOrigin::Flatpak,
            Some("update-managed-command: flatpak update com.gitturtle.GitTurtle"),
        ),
    ];

    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));
    draw(cx);

    for (origin, expected_cmd) in cases {
        let update = sample_update();
        let snap = UpdaterSnapshot {
            origin: origin.clone(),
            state: EngineState::ManagedByPackageManager {
                origin: origin.clone(),
                update,
            },
            consent: UpdateConsent::Allowed,
            auto_check_updates: true,
            auto_install_on_quit: false,
            last_checked_unix: Some(1_765_000_000),
            skipped_build: None,
            highest_seen_build: 1,
            store_corrupt: None,
            store_path: None,
            reset_error: None,
            reset_in_flight: false,
            show_consent_prompt: false,
            banner_dismissed_build: None,
            ready_on_quit: None,
            draining_for_restart: false,
            can_check_manually: true,
            uses_sparkle: false,
            status_summary: format!("GitTurtle 0.1.1 is available ({}).", origin.label()),
            revision_count: 1,
        };
        cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
        draw(cx);

        // Settings → Updates disables Download and install updates on quit with clear explanation.
        assert!(
            settings::page_shows(cx, "settings-section: Updates"),
            "Settings Updates section must render for {origin:?}"
        );
        let (name, desc) = settings::switch_built("settings-updates-auto-install")
            .expect("auto-install switch recorded");
        assert_eq!(name, "Download and install updates on quit");
        assert!(
            desc.contains("package manager"),
            "expected package-manager explanation for {origin:?}, got: {desc}"
        );
        // Attempting to toggle auto_install_on_quit remains false for managed origins.
        cx.update(|_, cx| AppUpdater::set_auto_install_on_quit(true, cx));
        assert!(
            !cx.update(|_, cx| AppUpdater::snapshot(cx).auto_install_on_quit),
            "managed origin {origin:?} must never enable auto_install_on_quit"
        );

        // Open Update Review dialog: must omit update-install-now and show command / guidance.
        native_accessibility::written::forget();
        app.update_in(cx, |this, window, cx| {
            this.open_update_review_dialog(window, cx);
        });
        draw(cx);
        assert!(
            cx.debug_bounds("update-install-now").is_none(),
            "managed origin {origin:?} must not render Install & Restart button"
        );
        assert!(
            cx.debug_bounds("update-managed-guidance").is_some(),
            "managed origin {origin:?} must display guidance box"
        );
        if let Some(cmd_selector) = expected_cmd {
            assert!(
                cx.debug_bounds(cmd_selector).is_some(),
                "expected exact command selector `{cmd_selector}` in dialog for {origin:?}"
            );
            assert!(
                cx.debug_bounds("update-copy-command").is_some(),
                "expected copy button in dialog for {origin:?}"
            );
        } else {
            let expected_guidance = origin.guidance();
            let node = native_accessibility::written::get("update-managed-guidance-text")
                .expect("Dpkg guidance exposes accessible static text node");
            assert_eq!(
                node.node.value().or_else(|| node.node.label()),
                Some(expected_guidance.as_str()),
                "expected Debian package guidance text in dialog for {origin:?}"
            );
            assert!(
                cx.debug_bounds("update-copy-command").is_none(),
                "Dpkg guidance without fixed single command omits copy button"
            );
        }
        cx.simulate_keystrokes("escape");
        draw(cx);
    }
}

#[gpui::test]
async fn update_review_dialog_keyboard_escape_closes_and_restores_focus(cx: &mut TestAppContext) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let snap = UpdaterSnapshot {
        origin: InstallOrigin::UserLocal {
            executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
        },
        state: EngineState::Available(sample_update()),
        consent: UpdateConsent::Unasked,
        auto_check_updates: false,
        auto_install_on_quit: false,
        last_checked_unix: None,
        skipped_build: None,
        highest_seen_build: 1,
        store_corrupt: None,
        store_path: None,
        reset_error: None,
        reset_in_flight: false,
        show_consent_prompt: false,
        banner_dismissed_build: None,
        ready_on_quit: None,
        draining_for_restart: false,
        can_check_manually: true,
        uses_sparkle: false,
        status_summary: "GitTurtle 0.1.1 is available.".to_owned(),
        revision_count: 1,
    };
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));
    draw(cx);

    let trigger_focus = app.update_in(cx, |this, window, cx| {
        let handle = this.page_focus("settings-updates-review", cx);
        handle.focus(window, cx);
        handle
    });
    draw(cx);
    assert!(
        cx.update(|window, _| trigger_focus.is_focused(window)),
        "trigger button should hold focus before opening dialog"
    );

    app.update_in(cx, |this, window, cx| {
        this.open_update_review_dialog(window, cx);
    });
    draw(cx);
    assert!(
        cx.update(|window, cx| window.has_active_dialog(cx)),
        "Update Review dialog must open"
    );

    cx.simulate_keystrokes("escape");
    draw(cx);
    assert!(
        !cx.update(|window, cx| window.has_active_dialog(cx)),
        "Escape must close Update Review dialog"
    );
    assert!(
        cx.update(|window, _| trigger_focus.is_focused(window)),
        "closing dialog via Escape must restore focus to the trigger control"
    );
}

#[gpui::test]
async fn settings_updates_and_dialog_fit_narrow_460x480_at_18pt_both_densities_and_themes(
    cx: &mut TestAppContext,
) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let snap = UpdaterSnapshot {
        origin: InstallOrigin::UserLocal {
            executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
        },
        state: EngineState::Available(sample_update()),
        consent: UpdateConsent::Allowed,
        auto_check_updates: true,
        auto_install_on_quit: false,
        last_checked_unix: Some(1_765_000_000),
        skipped_build: None,
        highest_seen_build: 1,
        store_corrupt: None,
        store_path: None,
        reset_error: None,
        reset_in_flight: false,
        show_consent_prompt: false,
        banner_dismissed_build: None,
        ready_on_quit: None,
        draining_for_restart: false,
        can_check_manually: true,
        uses_sparkle: false,
        status_summary: "GitTurtle 0.1.1 is available.".to_owned(),
        revision_count: 1,
    };
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));

    let viewports = [
        (size(px(460.), px(480.)), 18u8),
        (size(px(1280.), px(800.)), 13u8),
    ];

    for theme in [ThemeChoice::Midnight, ThemeChoice::Daylight] {
        for density in [Density::Compact, Density::Comfortable] {
            for (viewport, text_pt) in viewports {
                let tag = format!("{theme:?}/{density:?}/{text_pt}pt/{viewport:?}");
                cx.simulate_resize(viewport);
                cx.update(|window, cx| {
                    theme.apply(None, cx);
                    appearance::apply_text_sizes(text_pt, 12, window, cx);
                });
                app.update_in(cx, |this, _, cx| {
                    this.settings.density = density;
                    this.notify_settings_page(cx);
                    cx.notify();
                });
                draw(cx);

                let banner = cx
                    .debug_bounds("updater-banner-available")
                    .unwrap_or_else(|| panic!("banner missing at {tag}"));
                assert_horizontally_within(banner, viewport, &format!("banner at {tag}"));

                let section = settings::shown(cx, "settings-section: Updates")
                    .unwrap_or_else(|| panic!("Updates section missing at {tag}"));
                assert_horizontally_within(section, viewport, &format!("Updates card at {tag}"));

                let summary = settings::shown(cx, "settings-updates-summary")
                    .unwrap_or_else(|| panic!("Updates summary missing at {tag}"));
                assert_horizontally_within(summary, viewport, &format!("Updates summary at {tag}"));

                let check_btn = settings::shown(cx, "settings-updates-check-now")
                    .unwrap_or_else(|| panic!("Check Now button missing at {tag}"));
                assert_horizontally_within(
                    check_btn,
                    viewport,
                    &format!("Check Now button at {tag}"),
                );

                // Open the Update Review dialog and assert fit + painted quads.
                app.update_in(cx, |this, window, cx| {
                    this.open_update_review_dialog(window, cx);
                });
                draw(cx);

                let quads = cx.update(|window, _| window.painted_quads().len());
                assert!(quads > 0, "expected non-empty painted quads at {tag}");

                let dialog = cx
                    .debug_bounds("update-review-dialog")
                    .unwrap_or_else(|| panic!("dialog body missing at {tag}"));
                assert_horizontally_within(dialog, viewport, &format!("dialog body at {tag}"));
                assert!(
                    dialog.bottom() <= viewport.height + px(0.5),
                    "dialog body overflowed vertically at {tag}: {dialog:?}"
                );

                for selector in [
                    "update-install-now",
                    "update-remind-later",
                    "update-skip-version",
                ] {
                    let btn = cx
                        .debug_bounds(selector)
                        .unwrap_or_else(|| panic!("{selector} missing at {tag}"));
                    assert_horizontally_within(btn, viewport, &format!("{selector} at {tag}"));
                }

                cx.simulate_keystrokes("escape");
                draw(cx);
            }
        }
    }

    cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
}

#[gpui::test]
async fn second_launch_consent_banner_allow_and_dismiss_accessibility(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    // Case 1: Dismiss ("Not Now") leaves consent Unasked and triggers zero network calls.
    let dismiss_transport = CountingTransport::with_v0_1_1();
    let (_app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let transport_trait: Arc<dyn HttpTransport> = dismiss_transport.clone();
    cx.update(|_, cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
            },
            LoadOutcome::Loaded(StoredState {
                first_launch_recorded: true,
                update_consent: UpdateConsent::Unasked,
                auto_check_updates: false,
                auto_install_on_quit: false,
                highest_seen_build: 1,
                last_checked_unix: None,
                skipped_build: None,
            }),
            transport_trait,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::record_clean_startup_for_test(cx);
    });
    wait_until(cx, |cx| {
        cx.update(|_, cx| AppUpdater::snapshot(cx).show_consent_prompt)
    });
    native_accessibility::written::forget();
    draw(cx);

    assert!(cx.debug_bounds("updater-banner-consent").is_some());
    let node = native_accessibility::written::get("updater-banner-status")
        .expect("consent banner exposes AccessKit status node");
    assert_eq!(node.node.role(), AccessKitRole::Status);
    assert_eq!(
        node.node.label(),
        Some(
            "Check for GitTurtle updates automatically? Checks once every 24 hours. Zero telemetry."
        )
    );
    assert_eq!(
        node.node.value(),
        Some(
            "Check for GitTurtle updates automatically? Checks once every 24 hours. Zero telemetry."
        )
    );

    let not_now = cx
        .debug_bounds("updater-consent-dismiss")
        .expect("Not Now button");
    cx.simulate_click(not_now.center(), Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("updater-banner-consent").is_none());
    assert_eq!(
        cx.update(|_, cx| AppUpdater::snapshot(cx).consent),
        UpdateConsent::Unasked
    );
    assert_eq!(
        dismiss_transport.total_requests(),
        0,
        "dismissing consent prompt must make zero network requests"
    );

    // Case 2: "Check Automatically" persists Allowed and hides the banner.
    let allow_trait: Arc<dyn HttpTransport> = CountingTransport::with_v0_1_1();
    let now = super::ui::current_unix_secs();
    cx.update(|_, cx| {
        AppUpdater::init_for_test(
            InstallOrigin::UserLocal {
                executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
            },
            LoadOutcome::Loaded(StoredState {
                first_launch_recorded: true,
                update_consent: UpdateConsent::Unasked,
                auto_check_updates: false,
                auto_install_on_quit: false,
                highest_seen_build: 1,
                last_checked_unix: Some(now),
                skipped_build: None,
            }),
            allow_trait,
            test_keyring(),
            test_installed_linux(),
            cx,
        );
        AppUpdater::record_clean_startup_for_test(cx);
    });
    wait_until(cx, |cx| {
        cx.update(|_, cx| AppUpdater::snapshot(cx).show_consent_prompt)
    });
    draw(cx);
    let allow = cx
        .debug_bounds("updater-consent-allow")
        .expect("Check Automatically button");
    cx.simulate_click(allow.center(), Modifiers::default());
    draw(cx);
    assert!(cx.debug_bounds("updater-banner-consent").is_none());
    cx.update(|_, cx| {
        let snap = AppUpdater::snapshot(cx);
        assert_eq!(snap.consent, UpdateConsent::Allowed);
        assert!(snap.auto_check_updates);
        AppUpdater::cancel_active_operation(cx);
    });
}

#[gpui::test]
async fn sparkle_settings_hides_noop_cancel_and_redundant_error_review(cx: &mut TestAppContext) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;
    let base = UpdaterSnapshot {
        origin: InstallOrigin::MacosBundle,
        state: EngineState::Checking,
        consent: UpdateConsent::Declined,
        auto_check_updates: false,
        auto_install_on_quit: false,
        last_checked_unix: None,
        skipped_build: None,
        highest_seen_build: 1,
        store_corrupt: None,
        store_path: None,
        reset_error: None,
        reset_in_flight: false,
        show_consent_prompt: false,
        banner_dismissed_build: None,
        ready_on_quit: None,
        draining_for_restart: false,
        can_check_manually: false,
        uses_sparkle: true,
        status_summary: "Checking for updates…".to_owned(),
        revision_count: 1,
    };

    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(base.clone(), cx));
    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));
    draw(cx);
    assert!(
        settings::shown(cx, "settings-updates-cancel").is_none(),
        "Settings must hide Cancel during active Sparkle checks (Sparkle owns check UI)"
    );

    let mut error_snap = base.clone();
    error_snap.state = EngineState::Error {
        message: "Update check failed (code 2001).".to_owned(),
    };
    error_snap.can_check_manually = true;
    error_snap.status_summary = "Update check failed (code 2001).".to_owned();
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(error_snap, cx));
    draw(cx);
    assert!(
        settings::shown(cx, "settings-updates-review").is_none(),
        "Settings must hide redundant Review Update button on Sparkle errors"
    );

    let mut available_snap = base.clone();
    available_snap.state = EngineState::Available(sample_update());
    available_snap.can_check_manually = true;
    available_snap.status_summary = "GitTurtle 0.1.1 is available.".to_owned();
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(available_snap, cx));
    draw(cx);
    assert!(
        settings::shown(cx, "settings-updates-review").is_some(),
        "Settings keeps Review Update button when a Sparkle update is available"
    );

    let mut draining_snap = base;
    draining_snap.state = EngineState::WaitingForGitWrites {
        update: sample_update(),
    };
    draining_snap.draining_for_restart = true;
    draining_snap.status_summary = "Finishing active work before restarting to update…".to_owned();
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(draining_snap, cx));
    draw(cx);
    assert!(
        settings::shown(cx, "settings-updates-cancel").is_some(),
        "Settings shows Cancel while postponing Sparkle restart for active Git writes"
    );
}

#[gpui::test]
async fn corrupt_store_reset_failure_and_in_flight_render_in_settings_and_modal(
    cx: &mut TestAppContext,
) {
    let (app, mut visual) = open_app_window(cx);
    let cx = &mut visual;

    let mut snap = cx.update(|_, cx| AppUpdater::snapshot(cx));
    snap.origin = InstallOrigin::UserLocal {
        executable: PathBuf::from("/home/tester/.local/bin/gitturtle"),
    };
    snap.uses_sparkle = false;
    snap.can_check_manually = false;
    snap.store_corrupt = Some("unexpected EOF".to_owned());
    snap.store_path = Some(PathBuf::from("/tmp/gt/updater-state.json"));
    snap.reset_error = Some("permission\x07 denied\u{202E}".to_owned());
    snap.reset_in_flight = false;
    snap.status_summary = "Could not reset updater state: permission denied".to_owned();

    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap.clone(), cx));
    app.update_in(cx, |this, window, cx| this.show_settings(window, cx));
    draw(cx);
    assert!(
        settings::shown(cx, "settings-updates-corrupt").is_some(),
        "Settings must render corrupt-store notice"
    );
    assert!(
        settings::shown(cx, "settings-updates-reset-error").is_some(),
        "Settings must render reset_error inside corrupt-store notice"
    );

    native_accessibility::written::forget();
    app.update_in(cx, |this, window, cx| {
        this.open_update_review_dialog(window, cx);
    });
    draw(cx);
    assert!(
        cx.debug_bounds("update-corrupt-notice").is_some(),
        "Modal must render corrupt-store notice"
    );
    assert!(
        cx.debug_bounds("update-corrupt-reset-error").is_some(),
        "Modal must render reset_error inside corrupt-store notice"
    );
    let node = native_accessibility::written::get("update-dialog-status")
        .expect("corrupt-store notice exposes AccessKit status node");
    let label = node.node.label().expect("status node label");
    assert!(
        label.contains("Reset failed: permission denied"),
        "AccessKit status must include sanitized reset_error: {label:?}"
    );
    assert_eq!(
        label.matches("/tmp/gt/updater-state.json").count(),
        1,
        "store path must appear exactly once without duplication: {label:?}"
    );

    // While reset is in flight, both modal and Settings stay rendered cleanly with reset disabled.
    snap.reset_in_flight = true;
    snap.reset_error = None;
    snap.status_summary = "Resetting updater state file…".to_owned();
    cx.update(|_, cx| AppUpdater::set_snapshot_for_test(snap, cx));
    draw(cx);
    assert!(cx.debug_bounds("update-reset-store").is_some());
    assert!(cx.debug_bounds("update-corrupt-reset-error").is_none());
}
