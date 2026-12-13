use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use gitturtle_prefs::updater_state::{LoadOutcome, UpdateConsent, UpdaterState as StoredState};
use gitturtle_ui::a11y::written;
use gitturtle_ui::actions::CheckForUpdates;
use gitturtle_ui::appearance::{ThemeChoice, ThemeChoiceExt as _};
use gitturtle_ui::operations::{global_shutdown_gate, test_wait};
use gitturtle_ui::{button, image_lifetime};
use gitturtle_updater::{
    AvailableUpdate, HttpTransport, InstallOrigin, InstalledIdentity, KeyRing,
    LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL, LINUX_TARGET_X86_64, ProgressCallback, RequestKind,
    UpdaterError, UpdaterState as EngineState,
};
use gpui_kit::component::{Root, WindowExt};
use gpui_kit::gpui::{self, accesskit::Role as AccessKitRole};
use gpui_kit::{
    AppContext as _, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement, Modifiers,
    ParentElement as _, Render, Styled as _, Subscription, TestAppContext, VisualTestContext,
    Window, div,
};

use crate::ui::{
    current_unix_secs, open_update_review_dialog_body, render_updater_banner_from_snapshot,
    safe_release_notes_url,
};
use crate::{AppUpdater, UpdaterSnapshot};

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

struct TestUpdaterHostView {
    trigger_focus: FocusHandle,
    _global_observer: Subscription,
}

impl TestUpdaterHostView {
    fn new(cx: &mut Context<Self>) -> Self {
        let subscription = cx.observe_global::<AppUpdater>(|_, cx| {
            cx.notify();
        });
        Self {
            trigger_focus: cx.focus_handle(),
            _global_observer: subscription,
        }
    }

    fn trigger_focus(&self) -> FocusHandle {
        self.trigger_focus.clone()
    }
}

impl Render for TestUpdaterHostView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let snap = AppUpdater::snapshot(cx);
        let banner =
            render_updater_banner_from_snapshot(&snap, window, open_update_review_dialog_body, cx);
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_action(|_: &CheckForUpdates, window, cx| {
                let snap = AppUpdater::snapshot(cx);
                if snap.draining_for_restart {
                    return;
                }
                if snap.can_check_manually && !snap.state.is_busy() {
                    AppUpdater::check_for_updates_manual(cx);
                }
                open_update_review_dialog_body(window, cx);
            })
            .children(banner)
            .child(
                div().p_3().child(
                    button("test-updates-trigger", "Check for Updates", "", false)
                        .track_focus(&self.trigger_focus),
                ),
            )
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

fn open_host_window(cx: &mut TestAppContext) -> (Entity<TestUpdaterHostView>, VisualTestContext) {
    cx.executor().allow_parking();
    gitturtle_prefs::preferences::fresh_test_settings_directory();
    cx.update(|cx| {
        gpui_kit::init(cx);
        image_lifetime::init(cx);
        cx.set_reduce_motion(true);
        ThemeChoice::Midnight.apply(None, cx);
    });
    let mut created: Option<Entity<TestUpdaterHostView>> = None;
    let handle = cx.add_window(|window, cx| {
        let view = cx.new(TestUpdaterHostView::new);
        created = Some(view.clone());
        Root::new(view, window, cx)
    });
    let host = created.expect("TestUpdaterHostView created");
    let mut visual = VisualTestContext::from_window(handle.into(), cx);
    host.update_in(&mut visual, |this, window, cx| {
        this.trigger_focus().focus(window, cx);
    });
    draw(&mut visual);
    (host, visual)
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
        let (_host, mut visual) = open_host_window(cx);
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
    let (_host, mut visual) = open_host_window(cx);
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
    cx.update(|window, cx| {
        open_update_review_dialog_body(window, cx);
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
    let (_host, mut visual) = open_host_window(cx);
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

    written::forget();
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
    let node = written::get("updater-banner-status")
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
async fn update_review_dialog_keyboard_escape_closes_and_restores_focus(cx: &mut TestAppContext) {
    let (host, mut visual) = open_host_window(cx);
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
    draw(cx);

    let trigger_focus = host.update_in(cx, |this, window, cx| {
        let handle = this.trigger_focus();
        handle.focus(window, cx);
        handle
    });
    draw(cx);
    assert!(
        cx.update(|window, _| trigger_focus.is_focused(window)),
        "trigger button should hold focus before opening dialog"
    );

    cx.update(|window, cx| {
        open_update_review_dialog_body(window, cx);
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
async fn second_launch_consent_banner_allow_and_dismiss_accessibility(cx: &mut TestAppContext) {
    cx.executor().allow_parking();

    // Case 1: Dismiss ("Not Now") leaves consent Unasked and triggers zero network calls.
    let dismiss_transport = CountingTransport::with_v0_1_1();
    let (_host, mut visual) = open_host_window(cx);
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
    written::forget();
    draw(cx);

    assert!(cx.debug_bounds("updater-banner-consent").is_some());
    let node = written::get("updater-banner-status")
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
    let now = current_unix_secs();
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
