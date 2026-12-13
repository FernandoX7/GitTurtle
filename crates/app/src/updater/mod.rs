//! In-app auto-updater host bridge (`gitturtle-updater-ui`).
//!
//! All updater state orchestration, Sparkle/Linux backends, and banner/modal
//! components live in [`gitturtle_updater_ui`]. This module registers the
//! application host callbacks (`UpdaterHost`) and exposes `GitTurtle`'s menu,
//! banner, and dialog entry points.

#[forbid(unsafe_code)]
mod ui;
#[cfg(test)]
#[forbid(unsafe_code)]
mod ui_tests;

use std::sync::Once;

use gitturtle_prefs::updater_state::LoadOutcome;
pub(crate) use gitturtle_updater_ui::{
    UpdaterSnapshot, current_unix_secs, format_last_checked, sanitize_ui_text,
};
use gpui_kit::App;

static HOST_REGISTERED: Once = Once::new();

fn updater_host() -> gitturtle_updater_ui::UpdaterHost {
    gitturtle_updater_ui::UpdaterHost {
        installed_identity: crate::build_info::installed_identity,
        app_version: crate::build_info::VERSION,
        notify_all_windows: crate::notify_all_app_windows,
        flush_all_drafts_non_destructive: crate::flush_all_drafts_non_destructive,
        stop_confined_helpers_within: crate::stop_confined_helpers_within,
        set_single_instance_rejecting: {
            #[cfg(target_os = "linux")]
            {
                crate::set_single_instance_rejecting
            }
            #[cfg(not(target_os = "linux"))]
            {
                |_| {}
            }
        },
        shutdown_single_instance_listener: crate::shutdown_single_instance_listener,
        restore_single_instance_listener: {
            #[cfg(target_os = "linux")]
            {
                crate::restore_single_instance_listener
            }
            #[cfg(not(target_os = "linux"))]
            {
                |_| {}
            }
        },
        preferences_writer: crate::shared_preferences_writer,
        #[cfg(target_os = "macos")]
        set_should_terminate_handler: |handler| {
            gpui_macos::set_should_terminate_handler(handler.map(|cb| {
                Box::new(move || match cb() {
                    gitturtle_updater_ui::TerminateDecision::Now => {
                        gpui_macos::TerminateDecision::Now
                    }
                    gitturtle_updater_ui::TerminateDecision::Later => {
                        gpui_macos::TerminateDecision::Later
                    }
                }) as Box<dyn Fn() -> gpui_macos::TerminateDecision + Send + Sync>
            }));
        },
        #[cfg(target_os = "macos")]
        reply_to_application_should_terminate: gpui_macos::reply_to_application_should_terminate,
    }
}

fn ensure_host() {
    HOST_REGISTERED.call_once(|| {
        gitturtle_updater_ui::register_host(updater_host());
    });
}

/// Application facade around [`gitturtle_updater_ui::AppUpdater`] ensuring host
/// callbacks are registered before any entry point executes.
pub(crate) struct AppUpdater;

impl AppUpdater {
    pub(crate) fn init(initial_store: LoadOutcome, cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::init(initial_store, cx);
    }

    pub(crate) fn record_clean_startup_after_settle(cx: &mut App) {
        #[cfg(test)]
        {
            let _ = cx;
        }
        #[cfg(not(test))]
        {
            ensure_host();
            gitturtle_updater_ui::AppUpdater::record_clean_startup_after_settle(cx);
        }
    }

    #[must_use]
    pub(crate) fn snapshot(cx: &App) -> UpdaterSnapshot {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::snapshot(cx)
    }

    pub(crate) fn refresh_sparkle_settings(cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::refresh_sparkle_settings(cx);
    }

    pub(crate) fn check_for_updates_manual(cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::check_for_updates_manual(cx);
    }

    pub(crate) fn set_auto_check(enabled: bool, cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::set_auto_check(enabled, cx);
    }

    pub(crate) fn set_auto_install_on_quit(enabled: bool, cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::set_auto_install_on_quit(enabled, cx);
    }

    pub(crate) fn cancel_active_operation(cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::cancel_active_operation(cx);
    }

    pub(crate) fn reset_corrupt_store(cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::reset_corrupt_store(cx);
    }

    #[cfg(target_os = "linux")]
    #[must_use]
    pub(crate) fn is_shutting_down(cx: &App) -> bool {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::is_shutting_down(cx)
    }

    pub(crate) fn begin_graceful_quit(cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::begin_graceful_quit(cx);
    }

    #[cfg(test)]
    pub(crate) fn set_snapshot_for_test(snapshot: UpdaterSnapshot, cx: &mut App) {
        ensure_host();
        gitturtle_updater_ui::AppUpdater::set_snapshot_for_test(snapshot, cx);
    }
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    #[test]
    fn app_quit_mode_is_explicit_so_linux_last_window_close_drains_and_swaps() {
        assert_eq!(crate::app_quit_mode(), gpui_kit::gpui::QuitMode::Explicit);
    }
}
