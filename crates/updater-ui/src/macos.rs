//! Dynamic `objc2` runtime bridge to embedded `Sparkle.framework` (`2.10.1`)
//! and AppKit `applicationShouldTerminate:` write-drain coordination on macOS.
//!
//! `Sparkle.framework` is loaded dynamically from the running `.app` bundle's
//! `Contents/Frameworks/Sparkle.framework` directory (never hard-linked via
//! `-framework Sparkle`) so unpackaged `cargo run` and `cargo test` builds work
//! without crashing or touching the network.
//!
//! All `unsafe` code for the app updater lives strictly inside this module.
//! Every Objective-C callback wraps its entire body in `catch_unwind` so a Rust
//! panic never unwinds across Objective-C FFI, and never borrows GPUI `App`
//! synchronously (wakeups flow through an `mpsc` channel to the app-lifetime
//! GPUI drain task).

use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use block2::{Block, RcBlock};
use futures::channel::mpsc;
use gitturtle_prefs::updater_state::UpdateConsent;
use gitturtle_ui::operations::global_shutdown_gate;
use gitturtle_updater::{
    APPLICATION_ID, DEFAULT_CHECK_INTERVAL_SECS, InstalledIdentity, MACOS_FEED_URL,
    MIN_CHECK_INTERVAL_SECS, MacosCandidate, PAYLOAD_TIMEOUT_SECS, SemVer, parse_build_number_str,
    validate_macos_appcast_url, validate_macos_update_candidate, validate_sparkle_public_ed_key,
};
use objc2::rc::{Allocated, Retained};
use objc2::runtime::{AnyClass, AnyObject, Bool, NSObject, NSObjectProtocol};
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send};
use objc2_foundation::{
    NSArray, NSBundle, NSDate, NSDictionary, NSError, NSLocalizedDescriptionKey, NSOperationQueue,
    NSSet, NSString, NSURL, NSUserDefaults,
};

use crate::TerminateDecision;

const UPDATER_ERROR_DOMAIN: &str = "com.gitturtle.GitTurtle.updater";
const SPARKLE_ERROR_DOMAIN: &str = "SUSparkleErrorDomain";

/// `SPUUpdateCheckUpdates` in Sparkle 2.10.1 `SPUUpdateCheck.h`.
const SPU_UPDATE_CHECK_UPDATES: isize = 0;
/// `SPUUpdateCheckUpdatesInBackground` in Sparkle 2.10.1 `SPUUpdateCheck.h`.
const SPU_UPDATE_CHECK_UPDATES_IN_BACKGROUND: isize = 1;
/// `SPUUpdateCheckUpdateInformation` in Sparkle 2.10.1 `SPUUpdateCheck.h`.
const SPU_UPDATE_CHECK_UPDATE_INFORMATION: isize = 2;

/// `SUNoUpdateError` in Sparkle 2.10.1 `SUErrors.h`.
pub(super) const SPARKLE_ERR_NO_UPDATE: isize = 1001;
/// `SUInstallationCanceledError` in Sparkle 2.10.1 `SUErrors.h`.
pub(super) const SPARKLE_ERR_INSTALLATION_CANCELED: isize = 4007;

const ERR_CODE_DRAINING: isize = 1;
const ERR_CODE_STORE_CORRUPT: isize = 2;
const ERR_CODE_BACKGROUND_DISABLED: isize = 3;
const ERR_CODE_UNKNOWN_CHECK_TYPE: isize = 4;
const ERR_CODE_INVALID_CANDIDATE: isize = 10;
const ERR_CODE_INTERNAL_ABORT: isize = 99;
const MAX_APPCAST_ITEMS: usize = 256;
const MAX_DELTAS_PER_ITEM: usize = 64;

type LoadedAppcastSnapshot = Result<Vec<OwnedMacosCandidate>, &'static str>;

static TERMINATE_APPROVED: AtomicBool = AtomicBool::new(false);
static TERMINATE_DRAIN_IN_FLIGHT: AtomicBool = AtomicBool::new(false);

/// Why `Sparkle.framework` could not be initialized for the current process.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum UnavailableReason {
    /// Running outside a valid packaged `com.gitturtle.GitTurtle` `.app` bundle
    /// (for example `cargo run`, `cargo test`, or a bundle missing Sparkle keys
    /// or `Contents/Frameworks/Sparkle.framework`).
    DevBuild,
    /// `Sparkle.framework` failed to load dynamically or construct its controller.
    LoadFailed,
}

/// Snapshot of Sparkle's main-thread properties (persisted by Sparkle in `NSUserDefaults`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SparkleSettings {
    pub(super) consent: UpdateConsent,
    pub(super) automatically_checks: bool,
    pub(super) automatically_downloads: bool,
    pub(super) can_check_for_updates: bool,
    pub(super) session_in_progress: bool,
    pub(super) last_checked_unix: Option<i64>,
}

/// Non-reentrant events emitted by `GitTurtleSparkleDelegate` and the AppKit
/// `applicationShouldTerminate:` hook onto the app-lifetime GPUI task.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum SparkleEvent {
    FoundValidUpdate {
        version: String,
        build: u64,
    },
    DidNotFindUpdate,
    PostponeDrainRequested {
        version: String,
        build: u64,
    },
    WillRelaunch,
    WillInstallOnQuit {
        version: String,
        build: u64,
    },
    CycleEnded {
        error_code: Option<isize>,
        domain: Option<String>,
        aborted: bool,
    },
    AppTerminateDrainRequested,
}

struct DelegateIvars {
    installed: InstalledIdentity,
    user_agent: String,
    highest_seen_build: Arc<AtomicU64>,
    store_corrupt: Arc<AtomicBool>,
    events_tx: mpsc::UnboundedSender<SparkleEvent>,
    cancel_postponed: AtomicBool,
    postponed_active: AtomicBool,
    relaunching: AtomicBool,
    /// Main-thread-only retained copy of Sparkle's postponed `installHandler`
    /// block (`void (^)(void)`). Because `GitTurtleSparkleDelegate` is
    /// `MainThreadOnly`, no `unsafe impl Send` is needed for the block.
    pending_install_block: RefCell<Option<RcBlock<dyn Fn()>>>,
    /// Snapshot of top-level `SUAppcastItem` entries from the most recent
    /// `updater:didFinishLoadingAppcast:` callback for validating parent `.zip`
    /// fallback enclosures when Sparkle passes a delta `SUAppcastItem`
    /// (`isDeltaUpdate == YES`) to `updater:shouldProceedWithUpdate:updateCheck:error:`.
    loaded_appcast: RefCell<Option<LoadedAppcastSnapshot>>,
}

impl DelegateIvars {
    fn clear_pending_install_block(&self) {
        let old = self
            .pending_install_block
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take());
        drop(old);
    }

    fn clear_loaded_appcast(&self) {
        if let Ok(mut slot) = self.loaded_appcast.try_borrow_mut() {
            *slot = None;
        }
    }

    fn emit(&self, event: SparkleEvent) {
        let _ = self.events_tx.unbounded_send(event);
    }
}

define_class!(
    // SAFETY: `NSObject` has no subclassing requirements; `SPUUpdaterDelegate`
    // is annotated `NS_SWIFT_UI_ACTOR` (main-thread-only) in Sparkle 2.10.1,
    // matching `MainThreadOnly`; `GitTurtleSparkleDelegate` does not implement
    // `Drop`, and `define_class!` drops `DelegateIvars` during `dealloc`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = DelegateIvars]
    struct GitTurtleSparkleDelegate;

    unsafe impl NSObjectProtocol for GitTurtleSparkleDelegate {}

    impl GitTurtleSparkleDelegate {
        #[unsafe(method(updater:mayPerformUpdateCheck:error:))]
        fn may_perform_update_check(
            &self,
            updater: *mut AnyObject,
            update_check: isize,
            error: *mut *mut NSError,
        ) -> Bool {
            catch_unwind(AssertUnwindSafe(|| {
                let ivars = self.ivars();
                if global_shutdown_gate().is_draining() {
                    write_out_error(
                        error,
                        ERR_CODE_DRAINING,
                        "GitTurtle is finishing active work before restarting to update.",
                    );
                    return Bool::NO;
                }
                if ivars.store_corrupt.load(Ordering::Acquire) {
                    write_out_error(
                        error,
                        ERR_CODE_STORE_CORRUPT,
                        "Updater state file is unreadable. Review or reset it in Settings before checking for updates.",
                    );
                    return Bool::NO;
                }
                match update_check {
                    SPU_UPDATE_CHECK_UPDATES => {
                        ivars.clear_loaded_appcast();
                        Bool::YES
                    }
                    SPU_UPDATE_CHECK_UPDATES_IN_BACKGROUND | SPU_UPDATE_CHECK_UPDATE_INFORMATION => {
                        if updater.is_null() {
                            write_out_error(
                                error,
                                ERR_CODE_BACKGROUND_DISABLED,
                                "Automatic background update checks are disabled.",
                            );
                            return Bool::NO;
                        }
                        // SAFETY: `updater` is a non-null `SPUUpdater *` supplied by Sparkle on the
                        // main thread; `-[SPUUpdater automaticallyChecksForUpdates]` returns `BOOL`.
                        let auto_checks: Bool =
                            unsafe { msg_send![updater, automaticallyChecksForUpdates] };
                        if auto_checks.as_bool() {
                            ivars.clear_loaded_appcast();
                            Bool::YES
                        } else {
                            write_out_error(
                                error,
                                ERR_CODE_BACKGROUND_DISABLED,
                                "Automatic background update checks are disabled.",
                            );
                            Bool::NO
                        }
                    }
                    _ => {
                        write_out_error(
                            error,
                            ERR_CODE_UNKNOWN_CHECK_TYPE,
                            "Unsupported update check type.",
                        );
                        Bool::NO
                    }
                }
            }))
            .unwrap_or_else(|_| {
                write_out_error(
                    error,
                    ERR_CODE_INTERNAL_ABORT,
                    "Update check refused after an internal error.",
                );
                Bool::NO
            })
        }

        #[unsafe(method_id(allowedChannelsForUpdater:))]
        fn allowed_channels_for_updater(&self, _updater: *mut AnyObject) -> Retained<NSSet<NSString>> {
            catch_unwind(AssertUnwindSafe(NSSet::new)).unwrap_or_else(|_| std::process::abort())
        }

        #[unsafe(method_id(feedURLStringForUpdater:))]
        fn feed_url_string_for_updater(&self, _updater: *mut AnyObject) -> Retained<NSString> {
            catch_unwind(AssertUnwindSafe(|| NSString::from_str(MACOS_FEED_URL)))
                .unwrap_or_else(|_| std::process::abort())
        }

        #[unsafe(method_id(feedParametersForUpdater:sendingSystemProfile:))]
        fn feed_parameters_for_updater(
            &self,
            _updater: *mut AnyObject,
            _sending_profile: Bool,
        ) -> Retained<NSArray<AnyObject>> {
            catch_unwind(AssertUnwindSafe(NSArray::new)).unwrap_or_else(|_| std::process::abort())
        }

        #[unsafe(method_id(allowedSystemProfileKeysForUpdater:))]
        fn allowed_system_profile_keys_for_updater(
            &self,
            _updater: *mut AnyObject,
        ) -> Retained<NSArray<NSString>> {
            catch_unwind(AssertUnwindSafe(NSArray::new)).unwrap_or_else(|_| std::process::abort())
        }

        #[unsafe(method(updater:didFinishLoadingAppcast:))]
        fn did_finish_loading_appcast(&self, _updater: *mut AnyObject, appcast: *mut AnyObject) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let ivars = self.ivars();
                // Clear any previous snapshot first so a panic inside extraction never
                // leaves stale appcast items active in the same update cycle.
                ivars.clear_loaded_appcast();
                let snapshot = if appcast.is_null() {
                    Err("Loaded appcast object was null.")
                } else {
                    // SAFETY: `appcast` was checked non-null and is an `SUAppcast *` supplied by
                    // Sparkle on the main thread (`SPUUpdaterDelegate.h:170`, `SUAppcast.h:41`).
                    unsafe { extract_appcast_items(appcast) }
                };
                if let Ok(mut slot) = ivars.loaded_appcast.try_borrow_mut() {
                    *slot = Some(snapshot);
                }
            }));
        }

        #[unsafe(method(updater:shouldProceedWithUpdate:updateCheck:error:))]
        fn should_proceed_with_update(
            &self,
            _updater: *mut AnyObject,
            update_item: *mut AnyObject,
            _update_check: isize,
            error: *mut *mut NSError,
        ) -> Bool {
            catch_unwind(AssertUnwindSafe(|| {
                let ivars = self.ivars();
                if ivars.store_corrupt.load(Ordering::Acquire) {
                    write_out_error(
                        error,
                        ERR_CODE_STORE_CORRUPT,
                        "Updater state file is unreadable. Review or reset it in Settings before installing updates.",
                    );
                    return Bool::NO;
                }
                if update_item.is_null() {
                    write_out_error(
                        error,
                        ERR_CODE_INVALID_CANDIDATE,
                        "Missing update candidate metadata.",
                    );
                    return Bool::NO;
                }
                // SAFETY: `update_item` was checked non-null and is an `SUAppcastItem *` supplied
                // by Sparkle on the main thread matching `SUAppcastItem.h` (Sparkle 2.10.1).
                let extracted = match unsafe { extract_owned_candidate(update_item) } {
                    Ok(candidate) => candidate,
                    Err(reason) => {
                        write_out_error(error, ERR_CODE_INVALID_CANDIDATE, reason);
                        return Bool::NO;
                    }
                };
                let Ok(mut loaded_slot) = ivars.loaded_appcast.try_borrow_mut() else {
                    write_out_error(
                        error,
                        ERR_CODE_INTERNAL_ABORT,
                        "Update candidate validation could not read loaded appcast state.",
                    );
                    return Bool::NO;
                };
                // Sparkle invokes `shouldProceedWithUpdate:` at most once per
                // `didFinishLoadingAppcast:`; consume and release the snapshot immediately.
                let loaded_snapshot = loaded_slot.take();
                drop(loaded_slot);
                match validate_loaded_macos_candidate(
                    &ivars.installed,
                    ivars.highest_seen_build.load(Ordering::Acquire),
                    &extracted,
                    loaded_snapshot.as_ref(),
                ) {
                    Ok(()) => Bool::YES,
                    Err(message) => {
                        write_out_error(error, ERR_CODE_INVALID_CANDIDATE, &message);
                        Bool::NO
                    }
                }
            }))
            .unwrap_or_else(|_| {
                write_out_error(
                    error,
                    ERR_CODE_INTERNAL_ABORT,
                    "Update candidate validation refused after an internal error.",
                );
                Bool::NO
            })
        }

        #[unsafe(method(updater:willDownloadUpdate:withRequest:))]
        fn will_download_update(
            &self,
            _updater: *mut AnyObject,
            _item: *mut AnyObject,
            request: *mut AnyObject,
        ) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                if request.is_null() {
                    return;
                }
                let timeout = PAYLOAD_TIMEOUT_SECS as f64;
                let ua_value = NSString::from_str(&self.ivars().user_agent);
                let ua_header = NSString::from_str("User-Agent");
                // SAFETY: `request` was checked non-null and is an `NSMutableURLRequest *` supplied
                // by Sparkle; `setTimeoutInterval:` takes `NSTimeInterval` (`f64`) and
                // `setValue:forHTTPHeaderField:` takes `NSString *` arguments.
                unsafe {
                    let _: () = msg_send![request, setTimeoutInterval: timeout];
                    let _: () = msg_send![
                        request,
                        setValue: &*ua_value,
                        forHTTPHeaderField: &*ua_header
                    ];
                }
            }));
        }

        #[unsafe(method(updater:shouldPostponeRelaunchForUpdate:untilInvokingBlock:))]
        fn should_postpone_relaunch(
            &self,
            _updater: *mut AnyObject,
            item: *mut AnyObject,
            install_handler: *mut Block<dyn Fn()>,
        ) -> Bool {
            catch_unwind(AssertUnwindSafe(|| {
                // Unconditionally latch draining on entry so no new Git write can slip
                // between returning from this callback and `NSApp terminate:`.
                global_shutdown_gate().latch_draining();
                let ivars = self.ivars();
                ivars.cancel_postponed.store(false, Ordering::Release);
                ivars.postponed_active.store(true, Ordering::Release);
                ivars.relaunching.store(false, Ordering::Release);

                if install_handler.is_null() {
                    return Bool::NO;
                }
                // SAFETY: `install_handler` is a non-null Objective-C `void (^)(void)` block
                // passed by Sparkle per `SPUUpdaterDelegate.h:889`; `RcBlock::copy` retains a
                // heap copy (`_Block_copy`) that remains valid until dropped or invoked on the
                // main thread.
                let Some(copied) = (unsafe { RcBlock::copy(install_handler) }) else {
                    return Bool::NO;
                };
                let previous = ivars
                    .pending_install_block
                    .try_borrow_mut()
                    .ok()
                    .map(|mut slot| slot.replace(copied));
                let Some(previous) = previous else {
                    return Bool::NO;
                };
                drop(previous);

                let (version, build) = extract_item_version_and_build(item);
                ivars.emit(SparkleEvent::PostponeDrainRequested { version, build });
                Bool::YES
            }))
            .unwrap_or_else(|_| {
                global_shutdown_gate().latch_draining();
                Bool::NO
            })
        }

        #[unsafe(method(updaterShouldRelaunchApplication:))]
        fn should_relaunch_application(&self, _updater: *mut AnyObject) -> Bool {
            catch_unwind(AssertUnwindSafe(|| {
                let ivars = self.ivars();
                if ivars.cancel_postponed.load(Ordering::Acquire) {
                    ivars.clear_pending_install_block();
                    ivars.postponed_active.store(false, Ordering::Release);
                    ivars.relaunching.store(false, Ordering::Release);
                    if !TERMINATE_DRAIN_IN_FLIGHT.load(Ordering::Acquire) {
                        reset_terminate_state();
                        global_shutdown_gate().reopen();
                    }
                    Bool::NO
                } else {
                    Bool::YES
                }
            }))
            .unwrap_or(Bool::NO)
        }

        #[unsafe(method(updaterWillRelaunchApplication:))]
        fn will_relaunch_application(&self, _updater: *mut AnyObject) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                // Never advance `highest_seen_build` here; clean startup of the newly
                // relaunched binary advances the monotonic anti-rollback floor instead.
                global_shutdown_gate().latch_draining();
                let ivars = self.ivars();
                ivars.postponed_active.store(false, Ordering::Release);
                ivars.relaunching.store(true, Ordering::Release);
                ivars.clear_pending_install_block();
                ivars.emit(SparkleEvent::WillRelaunch);
            }));
        }

        #[unsafe(method(updater:willInstallUpdateOnQuit:immediateInstallationBlock:))]
        fn will_install_update_on_quit(
            &self,
            _updater: *mut AnyObject,
            item: *mut AnyObject,
            _immediate_install_handler: *mut AnyObject,
        ) -> Bool {
            catch_unwind(AssertUnwindSafe(|| {
                let (version, build) = extract_item_version_and_build(item);
                self.ivars()
                    .emit(SparkleEvent::WillInstallOnQuit { version, build });
                // Return NO so Sparkle keeps control of its normal install-on-quit scheduler.
                Bool::NO
            }))
            .unwrap_or(Bool::NO)
        }

        #[unsafe(method(updater:didAbortWithError:))]
        fn did_abort_with_error(&self, _updater: *mut AnyObject, error: *mut NSError) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let ivars = self.ivars();
                ivars.clear_pending_install_block();
                ivars.clear_loaded_appcast();
                let was_postponed = ivars.postponed_active.swap(false, Ordering::AcqRel);
                let was_relaunching = ivars.relaunching.swap(false, Ordering::AcqRel);
                if (was_postponed || was_relaunching)
                    && !TERMINATE_DRAIN_IN_FLIGHT.load(Ordering::Acquire)
                {
                    reset_terminate_state();
                    global_shutdown_gate().reopen();
                }
                let (domain, error_code) = extract_error_code(error);
                ivars.emit(SparkleEvent::CycleEnded {
                    error_code,
                    domain,
                    aborted: true,
                });
            }));
        }

        #[unsafe(method(updater:didFinishUpdateCycleForUpdateCheck:error:))]
        fn did_finish_update_cycle(
            &self,
            _updater: *mut AnyObject,
            _update_check: isize,
            error: *mut NSError,
        ) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let ivars = self.ivars();
                ivars.clear_loaded_appcast();
                if !ivars.relaunching.load(Ordering::Acquire) {
                    ivars.clear_pending_install_block();
                    if ivars.postponed_active.swap(false, Ordering::AcqRel)
                        && !TERMINATE_DRAIN_IN_FLIGHT.load(Ordering::Acquire)
                    {
                        reset_terminate_state();
                        global_shutdown_gate().reopen();
                    }
                }
                let (domain, error_code) = extract_error_code(error);
                ivars.emit(SparkleEvent::CycleEnded {
                    error_code,
                    domain,
                    aborted: false,
                });
            }));
        }

        #[unsafe(method(updater:didFindValidUpdate:))]
        fn did_find_valid_update(&self, _updater: *mut AnyObject, item: *mut AnyObject) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                let (version, build) = extract_item_version_and_build(item);
                self.ivars()
                    .emit(SparkleEvent::FoundValidUpdate { version, build });
            }));
        }

        #[unsafe(method(updaterDidNotFindUpdate:error:))]
        fn did_not_find_update(&self, _updater: *mut AnyObject, _error: *mut NSError) {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                self.ivars().emit(SparkleEvent::DidNotFindUpdate);
            }));
        }
    }
);

impl GitTurtleSparkleDelegate {
    fn new(mtm: MainThreadMarker, ivars: DelegateIvars) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: `-[NSObject init]` is `NSObject`'s designated initializer on a
        // freshly allocated `GitTurtleSparkleDelegate` with initialized ivars.
        unsafe { msg_send![super(this), init] }
    }
}

/// Owns the dynamically loaded `SPUStandardUpdaterController` and strongly
/// retains its weakly referenced `GitTurtleSparkleDelegate`.
///
/// Field declaration order ensures `updater` and `controller` are released
/// before `delegate`.
pub(super) struct SparkleBridge {
    _mtm: MainThreadMarker,
    updater: Retained<AnyObject>,
    controller: Retained<AnyObject>,
    delegate: Retained<GitTurtleSparkleDelegate>,
    store_corrupt: Arc<AtomicBool>,
    started: bool,
}

impl SparkleBridge {
    /// Verifies the main bundle identity, plist keys, and non-symlinked
    /// `Contents/Frameworks/Sparkle.framework`, loads Sparkle dynamically, and
    /// initializes `SPUStandardUpdaterController` on the main thread.
    ///
    /// Starts the updater immediately only when `store_corrupt` is `false`.
    pub(super) fn try_load(
        installed: InstalledIdentity,
        highest_seen_build: Arc<AtomicU64>,
        store_corrupt: Arc<AtomicBool>,
        events_tx: mpsc::UnboundedSender<SparkleEvent>,
    ) -> Result<Self, UnavailableReason> {
        let Some(mtm) = MainThreadMarker::new() else {
            return Err(UnavailableReason::DevBuild);
        };

        let framework_path = validate_bundle_and_framework_path()?;
        let Some(framework_path_str) = framework_path.to_str() else {
            return Err(UnavailableReason::DevBuild);
        };
        let framework_url =
            NSURL::fileURLWithPath_isDirectory(&NSString::from_str(framework_path_str), true);
        let Some(framework_bundle) = NSBundle::bundleWithURL(&framework_url) else {
            return Err(UnavailableReason::LoadFailed);
        };
        // SAFETY: `framework_bundle` refers to the validated, non-symlinked
        // `Contents/Frameworks/Sparkle.framework` inside the running
        // `com.gitturtle.GitTurtle` `.app` bundle (subject to macOS Hardened Runtime
        // Library Validation), and `loadAndReturnError` is invoked on the main thread.
        if unsafe { framework_bundle.loadAndReturnError() }.is_err() {
            return Err(UnavailableReason::LoadFailed);
        }

        let Some(controller_class) = AnyClass::get(c"SPUStandardUpdaterController") else {
            return Err(UnavailableReason::LoadFailed);
        };

        let user_agent = format!("GitTurtle/{}", crate::host_app_version());
        let delegate = GitTurtleSparkleDelegate::new(
            mtm,
            DelegateIvars {
                installed,
                user_agent: user_agent.clone(),
                highest_seen_build,
                store_corrupt: Arc::clone(&store_corrupt),
                events_tx,
                cancel_postponed: AtomicBool::new(false),
                postponed_active: AtomicBool::new(false),
                relaunching: AtomicBool::new(false),
                pending_install_block: RefCell::new(None),
                loaded_appcast: RefCell::new(None),
            },
        );

        // SAFETY: `controller_class` is `SPUStandardUpdaterController` resolved from
        // loaded `Sparkle.framework` on the main thread; `alloc` returns a freshly
        // allocated uninitialized instance consumed by the designated initializer
        // `initWithStartingUpdater:updaterDelegate:userDriverDelegate:`
        // (`SPUStandardUpdaterController.h:98`). `delegate` outlives `controller`.
        let controller: Option<Retained<AnyObject>> = unsafe {
            let allocated: Allocated<AnyObject> = msg_send![controller_class, alloc];
            let delegate_ptr: *const AnyObject = Retained::as_ptr(&delegate).cast();
            msg_send![
                allocated,
                initWithStartingUpdater: Bool::NO,
                updaterDelegate: delegate_ptr,
                userDriverDelegate: ptr::null::<AnyObject>()
            ]
        };
        let Some(controller) = controller else {
            return Err(UnavailableReason::LoadFailed);
        };

        // SAFETY: `controller` is a valid retained `SPUStandardUpdaterController` on the
        // main thread; `updater` is a readonly property returning `SPUUpdater *`
        // (`SPUStandardUpdaterController.h:65`).
        let updater: Option<Retained<AnyObject>> = unsafe { msg_send![&*controller, updater] };
        let Some(updater) = updater else {
            return Err(UnavailableReason::LoadFailed);
        };

        let ua_ns = NSString::from_str(&user_agent);
        let min_interval = MIN_CHECK_INTERVAL_SECS as f64;
        let default_interval = DEFAULT_CHECK_INTERVAL_SECS as f64;
        // SAFETY: `updater` is a valid retained `SPUUpdater` on the main thread. Selectors
        // match `SPUUpdater.h:210,227,250,320,339,355`: `clearFeedURLFromUserDefaults` (returns
        // `nullable NSURL *`), `automaticallyChecksForUpdates` (`BOOL`),
        // `automaticallyDownloadsUpdates` (`BOOL`), `setAutomaticallyDownloadsUpdates:` (`BOOL`),
        // `setSendsSystemProfile:` (`BOOL`), `setUserAgentString:` (`NSString *`),
        // `updateCheckInterval` (`NSTimeInterval`/`f64`), and `setUpdateCheckInterval:` (`f64`).
        unsafe {
            let _cleared_feed: Option<Retained<NSURL>> =
                msg_send![&*updater, clearFeedURLFromUserDefaults];
            // Scrub stale `SUAutomaticallyUpdate = YES` when automatic checks are off so
            // Sparkle's own Software Update sheet does not pre-check automatic downloads.
            // Relies on `SUAllowsAutomaticUpdates = true` (enforced by `macos_bundle.py`),
            // because Sparkle treats `setAutomaticallyDownloadsUpdates:` as a no-op when
            // disallowed; leaves `SUEnableAutomaticChecks` untouched to preserve `unasked`.
            let auto_checks: Bool = msg_send![&*updater, automaticallyChecksForUpdates];
            let auto_downloads: Bool = msg_send![&*updater, automaticallyDownloadsUpdates];
            if should_scrub_stale_auto_downloads(auto_checks.as_bool(), auto_downloads.as_bool()) {
                let _: () = msg_send![&*updater, setAutomaticallyDownloadsUpdates: Bool::NO];
            }
            let _: () = msg_send![&*updater, setSendsSystemProfile: Bool::NO];
            let _: () = msg_send![&*updater, setUserAgentString: &*ua_ns];
            let interval: f64 = msg_send![&*updater, updateCheckInterval];
            if !interval.is_finite() || interval < min_interval {
                let _: () = msg_send![&*updater, setUpdateCheckInterval: default_interval];
            }
        }

        let mut bridge = Self {
            _mtm: mtm,
            updater,
            controller,
            delegate,
            store_corrupt,
            started: false,
        };
        if !bridge.store_corrupt.load(Ordering::Acquire) {
            bridge.start_if_needed();
        }
        Ok(bridge)
    }

    /// Starts Sparkle's updater once the local anti-rollback store is healthy.
    pub(super) fn start_if_needed(&mut self) {
        if self.started || self.store_corrupt.load(Ordering::Acquire) {
            return;
        }
        // SAFETY: `controller` is a valid retained `SPUStandardUpdaterController` on the
        // main thread (`self._mtm`); `-[SPUStandardUpdaterController startUpdater]` takes
        // no arguments and returns `void` (`SPUStandardUpdaterController.h:109`).
        unsafe {
            let _: () = msg_send![&*self.controller, startUpdater];
        }
        self.started = true;
    }

    /// Schedules Sparkle's interactive manual update check (`checkForUpdates:nil`)
    /// asynchronously on `NSOperationQueue::mainQueue()` so Sparkle never runs
    /// synchronously while GPUI holds mutable `App` or `Entity` borrows.
    ///
    /// Returns `true` only when `canCheckForUpdates` is currently true and the
    /// check block has been queued; returns `false` when the check cannot start.
    pub(super) fn check_for_updates(&mut self) -> bool {
        if self.store_corrupt.load(Ordering::Acquire) || global_shutdown_gate().is_draining() {
            return false;
        }
        self.start_if_needed();
        if !self.started {
            return false;
        }
        // SAFETY: `updater` is a valid retained `SPUUpdater` on the main thread
        // (`self._mtm`); `-[SPUUpdater canCheckForUpdates]` returns `BOOL`
        // (`SPUUpdater.h:300`).
        let can_check: Bool = unsafe { msg_send![&*self.updater, canCheckForUpdates] };
        if !can_check.as_bool() {
            return false;
        }

        // Field declaration order ensures `updater` and `controller` are
        // released before `_delegate` when the main-queue block drops.
        struct QueuedCheck {
            updater: Retained<AnyObject>,
            controller: Retained<AnyObject>,
            _delegate: Retained<GitTurtleSparkleDelegate>,
        }

        let target = QueuedCheck {
            updater: Retained::clone(&self.updater),
            controller: Retained::clone(&self.controller),
            _delegate: Retained::clone(&self.delegate),
        };
        let store_corrupt = Arc::clone(&self.store_corrupt);
        let events_tx = self.delegate.ivars().events_tx.clone();
        let block = RcBlock::new(move || {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                if store_corrupt.load(Ordering::Acquire) || global_shutdown_gate().is_draining() {
                    let _ = events_tx.unbounded_send(SparkleEvent::CycleEnded {
                        error_code: None,
                        domain: None,
                        aborted: true,
                    });
                    return;
                }
                // SAFETY: Submitted exclusively to `NSOperationQueue::mainQueue()`,
                // preserving Sparkle's `MainThreadOnly` invariant outside any GPUI
                // `App` or `Entity` borrow. `target.updater` is a valid retained
                // `SPUUpdater` and `target.controller` is a valid retained
                // `SPUStandardUpdaterController` kept alive alongside its delegate.
                let still_can_check: Bool =
                    unsafe { msg_send![&*target.updater, canCheckForUpdates] };
                if !still_can_check.as_bool() {
                    let _ = events_tx.unbounded_send(SparkleEvent::CycleEnded {
                        error_code: None,
                        domain: None,
                        aborted: true,
                    });
                    return;
                }
                // SAFETY: Same main-thread guarantee as above; `checkForUpdates:`
                // accepts a nullable `id sender` (`SPUStandardUpdaterController.h:124`).
                unsafe {
                    let _: () =
                        msg_send![&*target.controller, checkForUpdates: ptr::null::<AnyObject>()];
                }
            }));
        });
        // SAFETY: `NSOperationQueue::mainQueue()` runs `block` asynchronously on
        // the AppKit main run loop (matching `MainThreadOnly`) after the current
        // GPUI turn finishes and releases `App` / `GitTurtle` borrows.
        unsafe {
            NSOperationQueue::mainQueue().addOperationWithBlock(&block);
        }
        true
    }

    pub(super) fn set_automatically_checks(&self, enabled: bool) {
        let value = Bool::new(enabled);
        // SAFETY: `updater` is a valid retained `SPUUpdater` on the main thread;
        // `setAutomaticallyChecksForUpdates:` accepts `BOOL` (`SPUUpdater.h:339`).
        unsafe {
            let _: () = msg_send![&*self.updater, setAutomaticallyChecksForUpdates: value];
        }
    }

    pub(super) fn set_automatically_downloads(&self, enabled: bool) {
        let value = Bool::new(enabled);
        // SAFETY: `updater` is a valid retained `SPUUpdater` on the main thread;
        // `setAutomaticallyDownloadsUpdates:` accepts `BOOL` (`SPUUpdater.h:379`).
        unsafe {
            let _: () = msg_send![&*self.updater, setAutomaticallyDownloadsUpdates: value];
        }
    }

    pub(super) fn read_settings(&self) -> SparkleSettings {
        // SAFETY: `updater` is a valid retained `SPUUpdater` on the main thread;
        // selectors match `SPUUpdater.h:300,318,339,379,495`.
        let (automatically_checks, automatically_downloads, can_check, session_in_progress, date): (
            Bool,
            Bool,
            Bool,
            Bool,
            Option<Retained<NSDate>>,
        ) = unsafe {
            let auto_checks: Bool = msg_send![&*self.updater, automaticallyChecksForUpdates];
            let auto_downloads: Bool = msg_send![&*self.updater, automaticallyDownloadsUpdates];
            let can_check: Bool = msg_send![&*self.updater, canCheckForUpdates];
            let in_progress: Bool = msg_send![&*self.updater, sessionInProgress];
            let last_date: Option<Retained<NSDate>> = msg_send![&*self.updater, lastUpdateCheckDate];
            (auto_checks, auto_downloads, can_check, in_progress, last_date)
        };

        let last_checked_unix = date.and_then(|ns_date| {
            let secs = ns_date.timeIntervalSince1970();
            if secs.is_finite() && secs >= (i64::MIN as f64) && secs <= (i64::MAX as f64) {
                Some(secs.trunc() as i64)
            } else {
                None
            }
        });

        let auto_checks_bool = automatically_checks.as_bool();
        let consent = if auto_checks_bool {
            UpdateConsent::Allowed
        } else {
            let key = NSString::from_str("SUEnableAutomaticChecks");
            let has_saved_pref = NSUserDefaults::standardUserDefaults()
                .objectForKey(&key)
                .is_some();
            if has_saved_pref {
                UpdateConsent::Declined
            } else {
                UpdateConsent::Unasked
            }
        };

        SparkleSettings {
            consent,
            automatically_checks: auto_checks_bool,
            automatically_downloads: automatically_downloads.as_bool(),
            can_check_for_updates: can_check.as_bool(),
            session_in_progress: session_in_progress.as_bool(),
            last_checked_unix,
        }
    }

    pub(super) fn is_postponed_cancelled(&self) -> bool {
        self.delegate
            .ivars()
            .cancel_postponed
            .load(Ordering::Acquire)
    }

    pub(super) fn is_relaunching(&self) -> bool {
        self.delegate.ivars().relaunching.load(Ordering::Acquire)
    }

    /// Removes and returns Sparkle's stored postponed `installHandler` block on
    /// the main thread without invoking it, so callers drop any GPUI `App` and
    /// `AppUpdater` borrows before calling `block.call(())`.
    pub(super) fn take_pending_install_handler(&self) -> Option<RcBlock<dyn Fn()>> {
        let ivars = self.delegate.ivars();
        if ivars.cancel_postponed.load(Ordering::Acquire) {
            ivars.clear_pending_install_block();
            return None;
        }
        ivars
            .pending_install_block
            .try_borrow_mut()
            .ok()
            .and_then(|mut slot| slot.take())
    }

    /// Cancels a postponed restart, drops any stored `installHandler` block,
    /// and reopens [`UpdateShutdownGate`].
    pub(super) fn cancel_postponed_restart(&self) {
        let ivars = self.delegate.ivars();
        ivars.cancel_postponed.store(true, Ordering::Release);
        ivars.postponed_active.store(false, Ordering::Release);
        ivars.relaunching.store(false, Ordering::Release);
        ivars.clear_pending_install_block();
        // If `applicationShouldTerminate:` is actively awaiting a detached drain
        // task, leave `TERMINATE_DRAIN_IN_FLIGHT` set so that task observes
        // `DrainOutcome::Aborted` and issues the required 1:1
        // `replyToApplicationShouldTerminate:NO`.
        if !TERMINATE_DRAIN_IN_FLIGHT.load(Ordering::Acquire) {
            reset_terminate_state();
        }
        global_shutdown_gate().reopen();
    }
}

/// Installs the process-wide `applicationShouldTerminate:` handler via the
/// host's `vendor/gpui-pre-macos` hook so Dock Quit, AppleEvents, and Sparkle
/// install-on-quit drain active Git writes and pending drafts asynchronously
/// via `NSTerminateLater`.
pub(super) fn install_should_terminate_handler(events_tx: mpsc::UnboundedSender<SparkleEvent>) {
    reset_terminate_state();
    (crate::host().set_should_terminate_handler)(Some(Box::new(move || {
        if TERMINATE_APPROVED.load(Ordering::Acquire) {
            return TerminateDecision::Now;
        }
        global_shutdown_gate().latch_draining();
        if TERMINATE_DRAIN_IN_FLIGHT
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
            && events_tx
                .unbounded_send(SparkleEvent::AppTerminateDrainRequested)
                .is_err()
        {
            TERMINATE_DRAIN_IN_FLIGHT.store(false, Ordering::Release);
            return TerminateDecision::Now;
        }
        TerminateDecision::Later
    })));
}

/// Completes a deferred `applicationShouldTerminate:` decision once async
/// draining finishes or is aborted.
pub(super) fn complete_deferred_terminate(should_terminate: bool) {
    TERMINATE_APPROVED.store(should_terminate, Ordering::Release);
    TERMINATE_DRAIN_IN_FLIGHT.store(false, Ordering::Release);
    (crate::host().reply_to_application_should_terminate)(should_terminate);
}

/// Marks active termination as already drained right before calling `cx.quit()`.
pub(super) fn approve_immediate_terminate() {
    TERMINATE_APPROVED.store(true, Ordering::Release);
    TERMINATE_DRAIN_IN_FLIGHT.store(false, Ordering::Release);
}

/// Resets cached termination flags after an aborted or cancelled update/quit.
pub(super) fn reset_terminate_state() {
    TERMINATE_APPROVED.store(false, Ordering::Release);
    TERMINATE_DRAIN_IN_FLIGHT.store(false, Ordering::Release);
}

pub(super) fn format_cycle_error(
    domain: Option<&str>,
    error_code: Option<isize>,
) -> Option<String> {
    let code = error_code?;
    if domain == Some(SPARKLE_ERROR_DOMAIN)
        && matches!(
            code,
            SPARKLE_ERR_NO_UPDATE | SPARKLE_ERR_INSTALLATION_CANCELED
        )
    {
        return None;
    }
    if domain == Some(UPDATER_ERROR_DOMAIN) {
        return Some(match code {
            ERR_CODE_DRAINING => "Finishing active work before restarting to update.".to_owned(),
            ERR_CODE_STORE_CORRUPT => {
                "Updater state file is unreadable. Review or reset it in Settings.".to_owned()
            }
            ERR_CODE_BACKGROUND_DISABLED => {
                "Automatic background update checks are disabled.".to_owned()
            }
            ERR_CODE_INVALID_CANDIDATE => "Update candidate failed security validation.".to_owned(),
            _ => "Update check could not proceed.".to_owned(),
        });
    }
    Some(format!("Update check failed (code {code})."))
}

fn validate_bundle_and_framework_path() -> Result<PathBuf, UnavailableReason> {
    let main_bundle = NSBundle::mainBundle();
    let Some(bundle_id) = main_bundle.bundleIdentifier() else {
        return Err(UnavailableReason::DevBuild);
    };
    if bundle_id.to_string() != APPLICATION_ID {
        return Err(UnavailableReason::DevBuild);
    }

    let bundle_path_str = main_bundle.bundlePath().to_string();
    if !bundle_path_str.ends_with(".app") {
        return Err(UnavailableReason::DevBuild);
    }
    let bundle_path = PathBuf::from(&bundle_path_str);
    if !is_real_directory(&bundle_path) {
        return Err(UnavailableReason::DevBuild);
    }

    let Some(info) = main_bundle.infoDictionary() else {
        return Err(UnavailableReason::DevBuild);
    };
    let feed_url = plist_string(&info, "SUFeedURL");
    let public_ed_key = plist_string(&info, "SUPublicEDKey");
    if !validate_bundle_plist_updater_keys(feed_url.as_deref(), public_ed_key.as_deref()) {
        return Err(UnavailableReason::DevBuild);
    }

    let Some(frameworks_url) = main_bundle.privateFrameworksURL() else {
        return Err(UnavailableReason::DevBuild);
    };
    let Some(frameworks_path_ns) = frameworks_url.path() else {
        return Err(UnavailableReason::DevBuild);
    };
    let frameworks_path = PathBuf::from(frameworks_path_ns.to_string());
    let expected_contents = bundle_path.join("Contents");
    let expected_frameworks = expected_contents.join("Frameworks");
    if frameworks_path != expected_frameworks
        || !is_real_directory(&expected_contents)
        || !is_real_directory(&frameworks_path)
    {
        return Err(UnavailableReason::DevBuild);
    }

    let framework_path = frameworks_path.join("Sparkle.framework");
    if !is_real_directory(&framework_path) {
        return Err(UnavailableReason::DevBuild);
    }

    Ok(framework_path)
}

fn is_real_directory(path: &Path) -> bool {
    std::fs::symlink_metadata(path).is_ok_and(|meta| meta.file_type().is_dir())
}

pub(super) fn validate_bundle_plist_updater_keys(
    feed_url: Option<&str>,
    public_ed_key: Option<&str>,
) -> bool {
    let Some(feed_url) = feed_url else {
        return false;
    };
    let Some(public_ed_key) = public_ed_key else {
        return false;
    };
    validate_macos_appcast_url(feed_url).is_ok()
        && validate_sparkle_public_ed_key(public_ed_key).is_ok()
}

fn plist_string(info: &NSDictionary<NSString, AnyObject>, key: &str) -> Option<String> {
    let ns_key = NSString::from_str(key);
    let value = info.objectForKey(&ns_key)?;
    let text = value.downcast_ref::<NSString>()?;
    Some(text.to_string())
}

pub(super) fn should_scrub_stale_auto_downloads(
    automatically_checks: bool,
    automatically_downloads: bool,
) -> bool {
    !automatically_checks && automatically_downloads
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct OwnedMacosCandidate {
    pub(super) version_string: String,
    pub(super) display_version_string: String,
    pub(super) file_url: Option<String>,
    pub(super) content_length: u64,
    pub(super) is_delta: bool,
    pub(super) deltas: Vec<(String, u64)>,
    pub(super) release_notes_url: Option<String>,
    pub(super) info_url: Option<String>,
    pub(super) full_release_notes_url: Option<String>,
    pub(super) channel: Option<String>,
}

impl OwnedMacosCandidate {
    fn validate(
        &self,
        installed: &InstalledIdentity,
        highest_seen_build: u64,
    ) -> Result<(), String> {
        let delta_refs: Vec<(&str, u64)> = self
            .deltas
            .iter()
            .map(|(url, length)| (url.as_str(), *length))
            .collect();
        let candidate = MacosCandidate {
            version_string: &self.version_string,
            display_version_string: &self.display_version_string,
            file_url: self.file_url.as_deref(),
            content_length: self.content_length,
            is_delta: self.is_delta,
            deltas: &delta_refs,
            release_notes_url: self.release_notes_url.as_deref(),
            info_url: self.info_url.as_deref(),
            full_release_notes_url: self.full_release_notes_url.as_deref(),
            channel: self.channel.as_deref(),
        };
        validate_macos_update_candidate(installed, highest_seen_build, &candidate)
            .map(|_| ())
            .map_err(|err| err.to_string())
    }
}

fn normalize_channel(channel: Option<&str>) -> Option<&str> {
    channel.filter(|ch| !ch.is_empty())
}

/// Validates a Sparkle candidate returned to `updater:shouldProceedWithUpdate:updateCheck:error:`.
///
/// When Sparkle selects a matching delta patch, it passes the delta `SUAppcastItem`
/// (`isDeltaUpdate == YES`, `deltaUpdates == nil`) instead of the top-level release item.
/// Validate the delta item itself (enforcing the 64 MiB delta cap) **and** locate the unique
/// item across the entire `updater:didFinishLoadingAppcast:` snapshot declaring that exact
/// `(fileURL, contentLength)` delta (preventing `<enclosure>` `sparkle:version` /
/// `sparkle:shortVersionString` override parent-confusion against a benign decoy item), verify
/// metadata parity and `(version, display_version, channel)` uniqueness, and fully validate
/// the parent fallback `.zip` enclosure.
pub(super) fn validate_loaded_macos_candidate(
    installed: &InstalledIdentity,
    highest_seen_build: u64,
    candidate: &OwnedMacosCandidate,
    loaded_appcast: Option<&LoadedAppcastSnapshot>,
) -> Result<(), String> {
    candidate.validate(installed, highest_seen_build)?;
    if !candidate.is_delta {
        return Ok(());
    }
    let Some(snapshot) = loaded_appcast else {
        return Err("Missing loaded appcast metadata for delta update candidate.".to_owned());
    };
    let items = snapshot.as_ref().map_err(|reason| (*reason).to_owned())?;
    let candidate_url = candidate.file_url.as_deref();
    let declaring_parents: Vec<&OwnedMacosCandidate> = items
        .iter()
        .filter(|item| {
            item.deltas.iter().any(|(url, length)| {
                candidate_url == Some(url.as_str()) && *length == candidate.content_length
            })
        })
        .collect();
    let [parent] = declaring_parents.as_slice() else {
        return Err(if declaring_parents.is_empty() {
            "No matching parent release declares this delta update.".to_owned()
        } else {
            "Ambiguous parent release entries declare this delta update.".to_owned()
        });
    };
    let candidate_channel = normalize_channel(candidate.channel.as_deref());
    let parent_channel = normalize_channel(parent.channel.as_deref());
    if parent.is_delta
        || parent.version_string != candidate.version_string
        || parent.display_version_string != candidate.display_version_string
        || parent_channel != candidate_channel
        || parent.release_notes_url != candidate.release_notes_url
        || parent.info_url != candidate.info_url
        || parent.full_release_notes_url != candidate.full_release_notes_url
    {
        return Err("Delta update candidate metadata does not match parent release.".to_owned());
    }
    let version_matches = items
        .iter()
        .filter(|item| {
            !item.is_delta
                && item.version_string == candidate.version_string
                && item.display_version_string == candidate.display_version_string
                && normalize_channel(item.channel.as_deref()) == candidate_channel
        })
        .count();
    if version_matches != 1 {
        return Err("Ambiguous parent release entries in appcast for delta update.".to_owned());
    }
    parent.validate(installed, highest_seen_build)
}

/// # Safety
/// `appcast` must be a valid non-null `SUAppcast *` pointer on the main thread.
unsafe fn extract_appcast_items(appcast: *mut AnyObject) -> LoadedAppcastSnapshot {
    // SAFETY: Caller guarantees `appcast` is a valid non-null `SUAppcast *` on the main thread;
    // `-[SUAppcast items]` returns `NSArray<SUAppcastItem *> *` (`SUAppcast.h:41`).
    let items_ns: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![appcast, items] };
    let Some(items_ns) = items_ns else {
        return Err("Loaded appcast missing items array.");
    };
    let count = items_ns.count();
    if count > MAX_APPCAST_ITEMS {
        return Err("Loaded appcast exceeds maximum item limit.");
    }
    let mut items = Vec::with_capacity(count);
    for index in 0..count {
        let item_obj = items_ns.objectAtIndex(index);
        let item_ptr: *mut AnyObject = Retained::as_ptr(&item_obj).cast_mut();
        // SAFETY: Each element of `-[SUAppcast items]` is a non-null `SUAppcastItem *`
        // retained by `item_obj` for the duration of this loop body (`SUAppcast.h:41`).
        items.push(unsafe { extract_owned_candidate(item_ptr) }?);
    }
    Ok(items)
}

/// # Safety
/// `item` must be a valid non-null `SUAppcastItem *` pointer on the main thread.
unsafe fn extract_owned_candidate(
    item: *mut AnyObject,
) -> Result<OwnedMacosCandidate, &'static str> {
    // SAFETY: Caller guarantees `item` is a valid non-null `SUAppcastItem *`.
    // Every selector matches `SUAppcastItem.h` (Sparkle 2.10.1), including
    // `isDeltaUpdate` (`SUAppcastItem.h:421`) and `deltaUpdates` (`SUAppcastItem.h:391`).
    let (
        version_ns,
        display_version_ns,
        file_url_ns,
        content_length,
        is_delta,
        deltas_dict,
        release_notes_url_ns,
        info_url_ns,
        full_release_notes_url_ns,
        channel_ns,
    ) = unsafe {
        let version_ns: Option<Retained<NSString>> = msg_send![item, versionString];
        let display_version_ns: Option<Retained<NSString>> = msg_send![item, displayVersionString];
        let file_url_ns: Option<Retained<NSURL>> = msg_send![item, fileURL];
        let content_length: u64 = msg_send![item, contentLength];
        let is_delta: Bool = msg_send![item, isDeltaUpdate];
        let deltas_dict: Option<Retained<NSDictionary<NSString, AnyObject>>> =
            msg_send![item, deltaUpdates];
        let release_notes_url_ns: Option<Retained<NSURL>> = msg_send![item, releaseNotesURL];
        let info_url_ns: Option<Retained<NSURL>> = msg_send![item, infoURL];
        let full_release_notes_url_ns: Option<Retained<NSURL>> =
            msg_send![item, fullReleaseNotesURL];
        let channel_ns: Option<Retained<NSString>> = msg_send![item, channel];
        (
            version_ns,
            display_version_ns,
            file_url_ns,
            content_length,
            is_delta.as_bool(),
            deltas_dict,
            release_notes_url_ns,
            info_url_ns,
            full_release_notes_url_ns,
            channel_ns,
        )
    };

    let Some(version_string) = version_ns.map(|s| s.to_string()) else {
        return Err("macOS update candidate missing versionString");
    };
    let Some(display_version_string) = display_version_ns.map(|s| s.to_string()) else {
        return Err("macOS update candidate missing displayVersionString");
    };

    let mut deltas = Vec::new();
    if let Some(dict) = deltas_dict {
        if dict.count() > MAX_DELTAS_PER_ITEM {
            return Err("macOS update candidate exceeds maximum delta entry limit");
        }
        let values = dict.allValues();
        let count = values.count();
        if count > MAX_DELTAS_PER_ITEM {
            return Err("macOS update candidate exceeds maximum delta entry limit");
        }
        deltas.reserve(count);
        for index in 0..count {
            let delta_item = values.objectAtIndex(index);
            // SAFETY: Each value in `-[SUAppcastItem deltaUpdates]` is an `SUAppcastItem`
            // (`SUAppcastItem.h:391`); `fileURL` returns `nullable NSURL *` and
            // `contentLength` returns `uint64_t`.
            let (delta_url_ns, delta_len): (Option<Retained<NSURL>>, u64) = unsafe {
                (
                    msg_send![&*delta_item, fileURL],
                    msg_send![&*delta_item, contentLength],
                )
            };
            let Some(delta_url) = delta_url_ns
                .and_then(|url| url.absoluteString())
                .map(|s| s.to_string())
            else {
                return Err("macOS delta update entry missing fileURL");
            };
            deltas.push((delta_url, delta_len));
        }
    }

    Ok(OwnedMacosCandidate {
        version_string,
        display_version_string,
        file_url: url_to_optional_string(file_url_ns),
        content_length,
        is_delta,
        deltas,
        release_notes_url: url_to_optional_string(release_notes_url_ns),
        info_url: url_to_optional_string(info_url_ns),
        full_release_notes_url: url_to_optional_string(full_release_notes_url_ns),
        channel: channel_ns.map(|s| s.to_string()),
    })
}

/// Converts a nullable `NSURL` to `Option<String>`, preserving presence as
/// `Some("")` if `absoluteString` is unexpectedly `nil` so URL allowlists fail closed.
fn url_to_optional_string(url: Option<Retained<NSURL>>) -> Option<String> {
    url.map(|u| {
        u.absoluteString()
            .map(|s| s.to_string())
            .unwrap_or_default()
    })
}

pub(super) fn validated_display_version(raw: Option<String>) -> String {
    raw.filter(|s| s.len() <= 64 && SemVer::parse_strict(s).is_ok())
        .unwrap_or_default()
}

fn extract_item_version_and_build(item: *mut AnyObject) -> (String, u64) {
    if item.is_null() {
        return (String::new(), 0);
    }
    // SAFETY: `item` was checked non-null and is an `SUAppcastItem *` supplied by
    // Sparkle on the main thread (`SUAppcastItem.h:1069,1082`).
    let (version_ns, display_ns): (Option<Retained<NSString>>, Option<Retained<NSString>>) = unsafe {
        (
            msg_send![item, versionString],
            msg_send![item, displayVersionString],
        )
    };
    let version_raw = version_ns.map(|s| s.to_string()).unwrap_or_default();
    let display = validated_display_version(display_ns.map(|s| s.to_string()));
    let build = parse_build_number_str(&version_raw).unwrap_or(0);
    (display, build)
}

fn extract_error_code(error: *mut NSError) -> (Option<String>, Option<isize>) {
    if error.is_null() {
        return (None, None);
    }
    // SAFETY: `error` was checked non-null and points to a valid `NSError` for the
    // duration of the delegate callback.
    let Some(err_ref) = (unsafe { error.as_ref() }) else {
        return (None, None);
    };
    (Some(err_ref.domain().to_string()), Some(err_ref.code()))
}

fn write_out_error(out_error: *mut *mut NSError, code: isize, message: &str) {
    if out_error.is_null() {
        return;
    }
    let domain = NSString::from_str(UPDATER_ERROR_DOMAIN);
    let description = NSString::from_str(message);
    let description_obj: &AnyObject = description.as_ref();
    // SAFETY: `NSLocalizedDescriptionKey` is an immutable Foundation constant string.
    let key: &NSString = unsafe { NSLocalizedDescriptionKey };
    let user_info = NSDictionary::from_slices(&[key], &[description_obj]);
    // SAFETY: `user_info` maps `NSLocalizedDescriptionKey` strictly to an immutable
    // `NSString` value, satisfying Foundation's `NSError` user-info type contract.
    let err = unsafe { NSError::errorWithDomain_code_userInfo(&domain, code, Some(&user_info)) };
    // SAFETY: `out_error` is a non-null `NSError * __autoreleasing *` out-parameter
    // per `SPUUpdaterDelegate.h:620,785`; `Retained::autorelease_ptr` transfers
    // ownership to the enclosing Objective-C autorelease pool.
    unsafe {
        *out_error = Retained::autorelease_ptr(err);
    }
}
