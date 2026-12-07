//! Dedicated durable persistence for in-app updater consent and anti-rollback state.
//!
//! Stored in `updater-state.json` beside `settings.json` so stale preference
//! snapshots or unrelated malformed preference sections can never reset or lower
//! `highest_seen_build`. All reads are strictly fail-closed: an unreadable,
//! oversized, symlinked, or malformed store is preserved byte-for-byte on disk
//! and blocks subsequent writes until explicitly recovered via [`reset_corrupt`]
//! or [`reset_corrupt_at`].

use std::error::Error;
use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, MapAccess, Visitor};
use serde::{Deserialize, Serialize};

use crate::preferences;

/// Current on-disk schema version for `updater-state.json`.
pub const SCHEMA_VERSION: u32 = 1;

/// Hard upper bound on `updater-state.json` file size (64 KiB).
pub const MAX_BYTES: u64 = 64 * 1024;

/// Maximum accepted decimal machine build number (`10^19 - 1`).
const MAX_BUILD_NUMBER: u64 = 9_999_999_999_999_999_999;

/// Maximum characters echoed from an untrusted JSON key name in error messages.
const MAX_KEY_PREVIEW_CHARS: usize = 64;

/// User consent state for automatic background update checks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateConsent {
    #[default]
    Unasked,
    Declined,
    Allowed,
}

/// Durable updater preferences and monotonic anti-rollback floor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdaterState {
    pub first_launch_recorded: bool,
    pub update_consent: UpdateConsent,
    pub auto_check_updates: bool,
    pub auto_install_on_quit: bool,
    pub highest_seen_build: u64,
    pub last_checked_unix: Option<i64>,
    pub skipped_build: Option<u64>,
}

impl UpdaterState {
    /// Returns `true` only when the user explicitly consented and enabled
    /// automatic background update checks.
    pub fn background_check_enabled(&self) -> bool {
        self.update_consent == UpdateConsent::Allowed && self.auto_check_updates
    }

    /// Returns `true` only when automatic background checks are enabled and
    /// silent download-and-install on quit is opted in.
    pub fn background_install_on_quit_enabled(&self) -> bool {
        self.background_check_enabled() && self.auto_install_on_quit
    }

    /// Returns `true` on launches after the first settled launch while consent
    /// has not yet been decided.
    pub fn should_prompt_consent_on_launch(&self) -> bool {
        self.first_launch_recorded && self.update_consent == UpdateConsent::Unasked
    }
}

/// Result of attempting to load `updater-state.json`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// No store exists on disk yet; returns default silent state without
    /// creating any directory or file.
    Missing(UpdaterState),
    /// A valid v1 store was parsed and validated from disk.
    Loaded(UpdaterState),
    /// The store exists in an invalid, unsupported, oversized, symlinked, or
    /// unreadable state and was preserved untouched on disk.
    Corrupt { path: PathBuf, reason: String },
}

impl LoadOutcome {
    pub fn is_corrupt(&self) -> bool {
        matches!(self, Self::Corrupt { .. })
    }

    pub fn state(&self) -> Option<&UpdaterState> {
        match self {
            Self::Missing(state) | Self::Loaded(state) => Some(state),
            Self::Corrupt { .. } => None,
        }
    }

    pub fn highest_seen_build(&self) -> Option<u64> {
        self.state().map(|state| state.highest_seen_build)
    }

    pub fn corrupt_reason(&self) -> Option<&str> {
        match self {
            Self::Corrupt { reason, .. } => Some(reason.as_str()),
            Self::Missing(_) | Self::Loaded(_) => None,
        }
    }
}

/// Structured errors returned by `updater-state.json` operations.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    PathUnavailable(String),
    Corrupt { path: PathBuf, reason: String },
    InvalidValue(String),
    Io(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PathUnavailable(reason) => {
                write!(f, "updater state path is unavailable: {reason}")
            }
            Self::Corrupt { path, reason } => {
                write!(
                    f,
                    "updater state at {} is malformed or unreadable (existing file preserved): {reason}",
                    path.display()
                )
            }
            Self::InvalidValue(reason) => write!(f, "invalid updater state value: {reason}"),
            Self::Io(reason) => write!(f, "failed to persist updater state: {reason}"),
        }
    }
}

impl Error for StoreError {}

/// Outcome of recording a clean startup for the currently running binary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StartupRecord {
    pub state: UpdaterState,
    pub prior_highest_seen_build: u64,
    pub advanced_build: bool,
    pub was_first_launch_recorded: bool,
}

/// Returns the default `updater-state.json` path beside `settings.json`.
pub fn store_path() -> Result<PathBuf, StoreError> {
    preferences::settings_path()
        .map(|path| path.with_file_name("updater-state.json"))
        .map_err(|error| StoreError::PathUnavailable(error.to_string()))
}

/// Loads `updater-state.json` from [`store_path`]. Strictly read-only.
pub fn load() -> LoadOutcome {
    match store_path() {
        Ok(path) => load_at(&path),
        Err(error) => LoadOutcome::Corrupt {
            path: PathBuf::new(),
            reason: error.to_string(),
        },
    }
}

/// Loads `updater-state.json` from `path` using bounded, non-following,
/// non-blocking file reads. Strictly read-only: never creates or modifies files
/// or parent directories.
pub fn load_at(path: &Path) -> LoadOutcome {
    let bytes = match preferences::read_store(path, MAX_BYTES) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return LoadOutcome::Missing(UpdaterState::default());
        }
        Err(error) => {
            return LoadOutcome::Corrupt {
                path: path.to_path_buf(),
                reason: error.to_string(),
            };
        }
    };

    match parse_strict(&bytes) {
        Ok(state) => LoadOutcome::Loaded(state),
        Err(reason) => LoadOutcome::Corrupt {
            path: path.to_path_buf(),
            reason,
        },
    }
}

/// Atomically reads, mutates, validates, and writes `updater-state.json` at
/// [`store_path`], preserving `highest_seen_build` monotonicity and refusing to
/// overwrite corrupt stores.
pub fn update(mutate: impl FnOnce(&mut UpdaterState)) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    update_at(&path, mutate)
}

/// Atomically reads, mutates, validates, and writes `updater-state.json` at
/// `path`, preserving `highest_seen_build` monotonicity and refusing to
/// overwrite corrupt stores.
pub fn update_at(
    path: &Path,
    mutate: impl FnOnce(&mut UpdaterState),
) -> Result<UpdaterState, StoreError> {
    let mut current = match load_at(path) {
        LoadOutcome::Missing(state) | LoadOutcome::Loaded(state) => state,
        LoadOutcome::Corrupt { path, reason } => {
            return Err(StoreError::Corrupt { path, reason });
        }
    };

    let prior_highest = current.highest_seen_build;
    mutate(&mut current);
    current.highest_seen_build = current.highest_seen_build.max(prior_highest);
    validate_state(&current)?;
    write_state(path, &current)?;
    Ok(current)
}

/// Records a clean startup at [`store_path`], marking `first_launch_recorded`
/// and advancing `highest_seen_build = max(stored, installed_build)`.
pub fn record_clean_startup(installed_build: u64) -> Result<StartupRecord, StoreError> {
    let path = store_path()?;
    record_clean_startup_at(&path, installed_build)
}

/// Records a clean startup at `path`, marking `first_launch_recorded` and
/// advancing `highest_seen_build = max(stored, installed_build)`.
///
/// Rejects `installed_build == 0` (and values above `9_999_999_999_999_999_999`).
/// Refuses to overwrite a corrupt store.
pub fn record_clean_startup_at(
    path: &Path,
    installed_build: u64,
) -> Result<StartupRecord, StoreError> {
    validate_positive_build("installed_build", installed_build)?;

    let (already_persisted, mut current) = match load_at(path) {
        LoadOutcome::Missing(state) => (false, state),
        LoadOutcome::Loaded(state) => (true, state),
        LoadOutcome::Corrupt { path, reason } => {
            return Err(StoreError::Corrupt { path, reason });
        }
    };

    let was_first_launch_recorded = current.first_launch_recorded;
    let prior_highest_seen_build = current.highest_seen_build;
    let next_highest = prior_highest_seen_build.max(installed_build);
    let advanced_build = next_highest > prior_highest_seen_build;

    if already_persisted && was_first_launch_recorded && !advanced_build {
        return Ok(StartupRecord {
            state: current,
            prior_highest_seen_build,
            advanced_build: false,
            was_first_launch_recorded: true,
        });
    }

    current.first_launch_recorded = true;
    current.highest_seen_build = next_highest;
    validate_state(&current)?;
    write_state(path, &current)?;

    Ok(StartupRecord {
        state: current,
        prior_highest_seen_build,
        advanced_build,
        was_first_launch_recorded,
    })
}

/// Records the user's update consent decision at [`store_path`].
pub fn set_consent(
    consent: UpdateConsent,
    enable_auto_check: bool,
) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    set_consent_at(&path, consent, enable_auto_check)
}

/// Records the user's update consent decision at `path`.
///
/// When `consent != UpdateConsent::Allowed`, both `auto_check_updates` and
/// `auto_install_on_quit` are forced to `false`.
pub fn set_consent_at(
    path: &Path,
    consent: UpdateConsent,
    enable_auto_check: bool,
) -> Result<UpdaterState, StoreError> {
    update_at(path, |state| {
        state.update_consent = consent;
        if consent == UpdateConsent::Allowed {
            state.auto_check_updates = enable_auto_check;
        } else {
            state.auto_check_updates = false;
            state.auto_install_on_quit = false;
        }
    })
}

/// Updates the automatic background check toggle at [`store_path`].
pub fn set_auto_check(enabled: bool) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    set_auto_check_at(&path, enabled)
}

/// Updates the automatic background check toggle at `path`.
///
/// Enabling sets `update_consent` to [`UpdateConsent::Allowed`]. Disabling
/// keeps `Allowed` if already allowed, otherwise records `Declined`, and keeps
/// `auto_install_on_quit` untouched (background install-on-quit remains
/// disabled while `auto_check_updates` is `false`).
pub fn set_auto_check_at(path: &Path, enabled: bool) -> Result<UpdaterState, StoreError> {
    update_at(path, |state| {
        if enabled {
            state.update_consent = UpdateConsent::Allowed;
            state.auto_check_updates = true;
        } else {
            if state.update_consent != UpdateConsent::Allowed {
                state.update_consent = UpdateConsent::Declined;
            }
            state.auto_check_updates = false;
        }
    })
}

/// Updates the optional silent install-on-quit toggle at [`store_path`].
pub fn set_auto_install_on_quit(enabled: bool) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    set_auto_install_on_quit_at(&path, enabled)
}

/// Updates the optional silent install-on-quit toggle at `path`.
pub fn set_auto_install_on_quit_at(path: &Path, enabled: bool) -> Result<UpdaterState, StoreError> {
    update_at(path, |state| {
        state.auto_install_on_quit = enabled;
    })
}

/// Persists the last completed update check timestamp at [`store_path`].
pub fn record_check_time(unix_secs: i64) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    record_check_time_at(&path, unix_secs)
}

/// Persists the last completed update check timestamp at `path`.
pub fn record_check_time_at(path: &Path, unix_secs: i64) -> Result<UpdaterState, StoreError> {
    update_at(path, |state| {
        state.last_checked_unix = Some(unix_secs);
    })
}

/// Sets or clears the skipped update build number at [`store_path`].
pub fn set_skipped_build(build: Option<u64>) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    set_skipped_build_at(&path, build)
}

/// Sets or clears the skipped update build number at `path`.
///
/// Rejects `Some(0)` and values above `9_999_999_999_999_999_999`.
pub fn set_skipped_build_at(path: &Path, build: Option<u64>) -> Result<UpdaterState, StoreError> {
    if let Some(build) = build {
        validate_positive_build("skipped_build", build)?;
    }
    update_at(path, |state| {
        state.skipped_build = build;
    })
}

/// Explicit user recovery action replacing a corrupt `updater-state.json` at
/// [`store_path`] with a fresh v1 store seeded with `current_installed_build`.
pub fn reset_corrupt(current_installed_build: u64) -> Result<UpdaterState, StoreError> {
    let path = store_path()?;
    reset_corrupt_at(&path, current_installed_build)
}

/// Explicit user recovery action replacing a corrupt `updater-state.json` at
/// `path` with a fresh v1 store seeded with `current_installed_build` and
/// consent-off defaults.
///
/// Rejects `current_installed_build == 0`, refuses symlinks and non-regular
/// files, and writes atomically with private `0600` Unix permissions.
pub fn reset_corrupt_at(
    path: &Path,
    current_installed_build: u64,
) -> Result<UpdaterState, StoreError> {
    validate_positive_build("current_installed_build", current_installed_build)?;

    match fs::symlink_metadata(path) {
        Ok(metadata) => {
            let file_type = metadata.file_type();
            if file_type.is_symlink() {
                return Err(StoreError::InvalidValue(format!(
                    "refusing to reset updater state at {}: path is a symlink",
                    path.display()
                )));
            }
            if !file_type.is_file() {
                return Err(StoreError::InvalidValue(format!(
                    "refusing to reset updater state at {}: path is not a regular file",
                    path.display()
                )));
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(StoreError::Io(error.to_string())),
    }

    let state = UpdaterState {
        first_launch_recorded: true,
        update_consent: UpdateConsent::Unasked,
        auto_check_updates: false,
        auto_install_on_quit: false,
        highest_seen_build: current_installed_build,
        last_checked_unix: None,
        skipped_build: None,
    };
    write_state(path, &state)?;
    Ok(state)
}

#[derive(Serialize)]
struct WireState {
    schema_version: u32,
    first_launch_recorded: bool,
    update_consent: UpdateConsent,
    auto_check_updates: bool,
    auto_install_on_quit: bool,
    highest_seen_build: u64,
    last_checked_unix: Option<i64>,
    skipped_build: Option<u64>,
}

fn validate_positive_build(field: &str, value: u64) -> Result<(), StoreError> {
    if value == 0 {
        return Err(StoreError::InvalidValue(format!(
            "`{field}` must be greater than 0"
        )));
    }
    if value > MAX_BUILD_NUMBER {
        return Err(StoreError::InvalidValue(format!(
            "`{field}` exceeds maximum allowed build number ({MAX_BUILD_NUMBER})"
        )));
    }
    Ok(())
}

fn validate_state(state: &UpdaterState) -> Result<(), StoreError> {
    if state.highest_seen_build > MAX_BUILD_NUMBER {
        return Err(StoreError::InvalidValue(format!(
            "`highest_seen_build` exceeds maximum allowed build number ({MAX_BUILD_NUMBER})"
        )));
    }
    if let Some(skipped) = state.skipped_build {
        validate_positive_build("skipped_build", skipped)?;
    }
    Ok(())
}

fn write_state(path: &Path, state: &UpdaterState) -> Result<(), StoreError> {
    let wire = WireState {
        schema_version: SCHEMA_VERSION,
        first_launch_recorded: state.first_launch_recorded,
        update_consent: state.update_consent,
        auto_check_updates: state.auto_check_updates,
        auto_install_on_quit: state.auto_install_on_quit,
        highest_seen_build: state.highest_seen_build,
        last_checked_unix: state.last_checked_unix,
        skipped_build: state.skipped_build,
    };
    let mut bytes =
        serde_json::to_vec_pretty(&wire).map_err(|error| StoreError::Io(error.to_string()))?;
    bytes.push(b'\n');
    if bytes.len() as u64 > MAX_BYTES {
        return Err(StoreError::InvalidValue(format!(
            "encoded updater state exceeds maximum size ({MAX_BYTES} bytes)"
        )));
    }
    preferences::atomic_write(path, &bytes).map_err(|error| StoreError::Io(error.to_string()))
}

fn parse_strict(bytes: &[u8]) -> Result<UpdaterState, String> {
    let mut deserializer = serde_json::Deserializer::from_slice(bytes);
    let state = deserializer
        .deserialize_map(UpdaterStateVisitor)
        .map_err(|error| error.to_string())?;
    deserializer
        .end()
        .map_err(|error| format!("trailing data after updater state JSON object: {error}"))?;
    Ok(state)
}

/// Strict string-only wrapper for [`UpdateConsent`] so externally tagged JSON
/// maps such as `{"unasked": null}` are rejected on read.
struct StrictUpdateConsent(UpdateConsent);

impl<'de> Deserialize<'de> for StrictUpdateConsent {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        struct ConsentVisitor;

        impl Visitor<'_> for ConsentVisitor {
            type Value = StrictUpdateConsent;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("one of \"unasked\", \"declined\", or \"allowed\"")
            }

            fn visit_str<E>(self, value: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                match value {
                    "unasked" => Ok(StrictUpdateConsent(UpdateConsent::Unasked)),
                    "declined" => Ok(StrictUpdateConsent(UpdateConsent::Declined)),
                    "allowed" => Ok(StrictUpdateConsent(UpdateConsent::Allowed)),
                    _ => Err(E::custom(
                        "expected one of \"unasked\", \"declined\", or \"allowed\"",
                    )),
                }
            }
        }

        deserializer.deserialize_str(ConsentVisitor)
    }
}

struct UpdaterStateVisitor;

impl<'de> Visitor<'de> for UpdaterStateVisitor {
    type Value = UpdaterState;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an updater state JSON object")
    }

    fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let mut schema_version: Option<u32> = None;
        let mut first_launch_recorded: Option<bool> = None;
        let mut update_consent: Option<UpdateConsent> = None;
        let mut auto_check_updates: Option<bool> = None;
        let mut auto_install_on_quit: Option<bool> = None;
        let mut highest_seen_build: Option<u64> = None;
        let mut last_checked_unix: Option<Option<i64>> = None;
        let mut skipped_build: Option<Option<u64>> = None;

        while let Some(key) = map.next_key::<String>()? {
            match key.as_str() {
                "schema_version" => {
                    if schema_version.is_some() {
                        return Err(de::Error::custom("duplicate field `schema_version`"));
                    }
                    let version = map.next_value::<u32>()?;
                    if version != SCHEMA_VERSION {
                        return Err(de::Error::custom(format!(
                            "unsupported updater state schema_version {version} (expected {SCHEMA_VERSION}); existing file was preserved"
                        )));
                    }
                    schema_version = Some(version);
                }
                "first_launch_recorded" => {
                    if first_launch_recorded.is_some() {
                        return Err(de::Error::custom("duplicate field `first_launch_recorded`"));
                    }
                    first_launch_recorded = Some(map.next_value::<bool>()?);
                }
                "update_consent" => {
                    if update_consent.is_some() {
                        return Err(de::Error::custom("duplicate field `update_consent`"));
                    }
                    update_consent = Some(map.next_value::<StrictUpdateConsent>()?.0);
                }
                "auto_check_updates" => {
                    if auto_check_updates.is_some() {
                        return Err(de::Error::custom("duplicate field `auto_check_updates`"));
                    }
                    auto_check_updates = Some(map.next_value::<bool>()?);
                }
                "auto_install_on_quit" => {
                    if auto_install_on_quit.is_some() {
                        return Err(de::Error::custom("duplicate field `auto_install_on_quit`"));
                    }
                    auto_install_on_quit = Some(map.next_value::<bool>()?);
                }
                "highest_seen_build" => {
                    if highest_seen_build.is_some() {
                        return Err(de::Error::custom("duplicate field `highest_seen_build`"));
                    }
                    let build = map.next_value::<u64>()?;
                    if build > MAX_BUILD_NUMBER {
                        return Err(de::Error::custom(format!(
                            "`highest_seen_build` exceeds maximum allowed build number ({MAX_BUILD_NUMBER})"
                        )));
                    }
                    highest_seen_build = Some(build);
                }
                "last_checked_unix" => {
                    if last_checked_unix.is_some() {
                        return Err(de::Error::custom("duplicate field `last_checked_unix`"));
                    }
                    last_checked_unix = Some(map.next_value::<Option<i64>>()?);
                }
                "skipped_build" => {
                    if skipped_build.is_some() {
                        return Err(de::Error::custom("duplicate field `skipped_build`"));
                    }
                    let build = map.next_value::<Option<u64>>()?;
                    if let Some(value) = build {
                        if value == 0 {
                            return Err(de::Error::custom(
                                "`skipped_build` must be greater than 0 when present",
                            ));
                        }
                        if value > MAX_BUILD_NUMBER {
                            return Err(de::Error::custom(format!(
                                "`skipped_build` exceeds maximum allowed build number ({MAX_BUILD_NUMBER})"
                            )));
                        }
                    }
                    skipped_build = Some(build);
                }
                unknown => {
                    return Err(de::Error::custom(format!(
                        "unknown field `{}`",
                        sanitize_field_name(unknown)
                    )));
                }
            }
        }

        let Some(_) = schema_version else {
            return Err(de::Error::missing_field("schema_version"));
        };
        let Some(first_launch_recorded) = first_launch_recorded else {
            return Err(de::Error::missing_field("first_launch_recorded"));
        };
        let Some(update_consent) = update_consent else {
            return Err(de::Error::missing_field("update_consent"));
        };
        let Some(auto_check_updates) = auto_check_updates else {
            return Err(de::Error::missing_field("auto_check_updates"));
        };
        let Some(auto_install_on_quit) = auto_install_on_quit else {
            return Err(de::Error::missing_field("auto_install_on_quit"));
        };
        let Some(highest_seen_build) = highest_seen_build else {
            return Err(de::Error::missing_field("highest_seen_build"));
        };
        let Some(last_checked_unix) = last_checked_unix else {
            return Err(de::Error::missing_field("last_checked_unix"));
        };
        let Some(skipped_build) = skipped_build else {
            return Err(de::Error::missing_field("skipped_build"));
        };

        Ok(UpdaterState {
            first_launch_recorded,
            update_consent,
            auto_check_updates,
            auto_install_on_quit,
            highest_seen_build,
            last_checked_unix,
            skipped_build,
        })
    }
}

fn sanitize_field_name(name: &str) -> String {
    let mut preview = String::new();
    for ch in name.chars().take(MAX_KEY_PREVIEW_CHARS) {
        if ch.is_ascii_graphic() && ch != '`' {
            preview.push(ch);
        } else {
            for escaped in ch.escape_default() {
                preview.push(escaped);
            }
        }
    }
    if name.chars().count() > MAX_KEY_PREVIEW_CHARS {
        preview.push_str("...");
    }
    preview
}

#[cfg(test)]
mod tests {
    use super::*;

    fn valid_json() -> &'static str {
        r#"{
  "schema_version": 1,
  "first_launch_recorded": true,
  "update_consent": "allowed",
  "auto_check_updates": true,
  "auto_install_on_quit": false,
  "highest_seen_build": 7,
  "last_checked_unix": 1765123456,
  "skipped_build": 9
}
"#
    }

    fn assert_corrupt_and_preserved(path: &Path, raw: &[u8]) {
        fs::write(path, raw).unwrap();
        let outcome = load_at(path);
        assert!(outcome.is_corrupt(), "expected Corrupt, got {outcome:?}");
        assert_eq!(outcome.state(), None);
        assert_eq!(outcome.highest_seen_build(), None);
        assert!(outcome.corrupt_reason().is_some_and(|r| !r.is_empty()));
        assert_eq!(
            fs::read(path).unwrap(),
            raw,
            "corrupt bytes modified on load"
        );

        let err = update_at(path, |state| state.highest_seen_build = 999).unwrap_err();
        assert!(matches!(err, StoreError::Corrupt { .. }), "got {err:?}");
        assert_eq!(
            fs::read(path).unwrap(),
            raw,
            "corrupt bytes modified on update_at"
        );

        let err = record_clean_startup_at(path, 999).unwrap_err();
        assert!(matches!(err, StoreError::Corrupt { .. }), "got {err:?}");
        assert_eq!(
            fs::read(path).unwrap(),
            raw,
            "corrupt bytes modified on record_clean_startup_at"
        );
    }

    #[test]
    fn missing_store_is_read_only_and_defaults_silent() {
        let dir = tempfile::tempdir().unwrap();
        let nested = dir.path().join("missing-parent").join("nested");
        let path = nested.join("updater-state.json");

        let outcome = load_at(&path);
        assert_eq!(outcome, LoadOutcome::Missing(UpdaterState::default()));
        assert!(!outcome.is_corrupt());
        assert_eq!(outcome.corrupt_reason(), None);
        assert_eq!(outcome.highest_seen_build(), Some(0));

        let state = outcome.state().unwrap();
        assert!(!state.first_launch_recorded);
        assert_eq!(state.update_consent, UpdateConsent::Unasked);
        assert!(!state.auto_check_updates);
        assert!(!state.auto_install_on_quit);
        assert_eq!(state.highest_seen_build, 0);
        assert_eq!(state.last_checked_unix, None);
        assert_eq!(state.skipped_build, None);
        assert!(!state.background_check_enabled());
        assert!(!state.background_install_on_quit_enabled());
        assert!(!state.should_prompt_consent_on_launch());

        assert!(!path.exists());
        assert!(!nested.exists());
        assert!(!dir.path().join("missing-parent").exists());
    }

    #[test]
    fn round_trip_persistence_and_unix_permissions() {
        let dir = tempfile::tempdir().unwrap();
        let store_dir = dir.path().join("app-data");
        let path = store_dir.join("updater-state.json");

        let saved = update_at(&path, |state| {
            state.first_launch_recorded = true;
            state.update_consent = UpdateConsent::Allowed;
            state.auto_check_updates = true;
            state.auto_install_on_quit = true;
            state.highest_seen_build = 42;
            state.last_checked_unix = Some(1_765_000_000);
            state.skipped_build = Some(43);
        })
        .unwrap();

        assert!(saved.background_check_enabled());
        assert!(saved.background_install_on_quit_enabled());
        assert!(!saved.should_prompt_consent_on_launch());

        let reloaded = load_at(&path);
        assert_eq!(reloaded, LoadOutcome::Loaded(saved));
        assert_eq!(reloaded.highest_seen_build(), Some(42));

        let raw = fs::read_to_string(&path).unwrap();
        assert!(raw.contains("\"schema_version\": 1"));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let file_mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(file_mode, 0o600);
            let dir_mode = fs::metadata(&store_dir).unwrap().permissions().mode() & 0o777;
            assert_eq!(dir_mode, 0o700);
        }
    }

    #[test]
    fn first_and_second_launch_consent_prompt_and_build_advancement() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        // First launch: no store yet, do not prompt.
        let before_first = load_at(&path);
        assert!(
            !before_first
                .state()
                .unwrap()
                .should_prompt_consent_on_launch()
        );

        // First interactive window settles.
        let first = record_clean_startup_at(&path, 1).unwrap();
        assert!(!first.was_first_launch_recorded);
        assert_eq!(first.prior_highest_seen_build, 0);
        assert!(first.advanced_build);
        assert!(first.state.first_launch_recorded);
        assert_eq!(first.state.highest_seen_build, 1);

        // Second launch: now prompt for consent while still Unasked.
        let second_load = load_at(&path);
        assert!(
            second_load
                .state()
                .unwrap()
                .should_prompt_consent_on_launch()
        );

        // Steady-state startup on same build does not advance build.
        let second = record_clean_startup_at(&path, 1).unwrap();
        assert!(second.was_first_launch_recorded);
        assert_eq!(second.prior_highest_seen_build, 1);
        assert!(!second.advanced_build);
        assert_eq!(second.state.highest_seen_build, 1);

        // Clean startup on upgraded build advances floor.
        let upgrade = record_clean_startup_at(&path, 3).unwrap();
        assert!(upgrade.was_first_launch_recorded);
        assert_eq!(upgrade.prior_highest_seen_build, 1);
        assert!(upgrade.advanced_build);
        assert_eq!(upgrade.state.highest_seen_build, 3);

        // Running an older binary never lowers highest_seen_build.
        let older = record_clean_startup_at(&path, 2).unwrap();
        assert!(older.was_first_launch_recorded);
        assert_eq!(older.prior_highest_seen_build, 3);
        assert!(!older.advanced_build);
        assert_eq!(older.state.highest_seen_build, 3);
    }

    #[test]
    fn rejects_unknown_fields_and_sanitizes_control_characters() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        let unknown = br#"{
  "schema_version": 1,
  "first_launch_recorded": true,
  "update_consent": "unasked",
  "auto_check_updates": false,
  "auto_install_on_quit": false,
  "highest_seen_build": 5,
  "last_checked_unix": null,
  "skipped_build": null,
  "extra_flag": true
}"#;
        assert_corrupt_and_preserved(&path, unknown);

        let control_key = br#"{
  "schema_version": 1,
  "bad\u001b[31mkey": true,
  "first_launch_recorded": false,
  "update_consent": "unasked",
  "auto_check_updates": false,
  "auto_install_on_quit": false,
  "highest_seen_build": 1,
  "last_checked_unix": null,
  "skipped_build": null
}"#;
        assert_corrupt_and_preserved(&path, control_key);
        let reason = load_at(&path).corrupt_reason().unwrap().to_owned();
        assert!(!reason.contains('\u{001b}'));
    }

    #[test]
    fn rejects_duplicate_keys_including_null_and_unicode_escapes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        let dup_build = br#"{
  "schema_version": 1,
  "first_launch_recorded": true,
  "update_consent": "allowed",
  "auto_check_updates": true,
  "auto_install_on_quit": false,
  "highest_seen_build": 10,
  "highest_seen_build": 1,
  "last_checked_unix": null,
  "skipped_build": null
}"#;
        assert_corrupt_and_preserved(&path, dup_build);

        let dup_escaped = br#"{
  "schema_version": 1,
  "first_launch_recorded": true,
  "update_consent": "allowed",
  "auto_check_updates": true,
  "auto_install_on_quit": false,
  "highest_seen_build": 10,
  "highest_\u0073een_build": 1,
  "last_checked_unix": null,
  "skipped_build": null
}"#;
        assert_corrupt_and_preserved(&path, dup_escaped);

        let dup_null_skipped = br#"{
  "schema_version": 1,
  "first_launch_recorded": true,
  "update_consent": "unasked",
  "auto_check_updates": false,
  "auto_install_on_quit": false,
  "highest_seen_build": 2,
  "last_checked_unix": null,
  "skipped_build": null,
  "skipped_build": null
}"#;
        assert_corrupt_and_preserved(&path, dup_null_skipped);

        let dup_version = br#"{
  "schema_version": 1,
  "schema_version": 1,
  "first_launch_recorded": false,
  "update_consent": "unasked",
  "auto_check_updates": false,
  "auto_install_on_quit": false,
  "highest_seen_build": 0,
  "last_checked_unix": null,
  "skipped_build": null
}"#;
        assert_corrupt_and_preserved(&path, dup_version);
    }

    #[test]
    fn rejects_truncated_or_missing_v1_fields() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        assert_corrupt_and_preserved(&path, br#"{"schema_version": 1}"#);

        let required_fields = [
            "schema_version",
            "first_launch_recorded",
            "update_consent",
            "auto_check_updates",
            "auto_install_on_quit",
            "highest_seen_build",
            "last_checked_unix",
            "skipped_build",
        ];
        for omitted in required_fields {
            let mut value: serde_json::Value = serde_json::from_str(valid_json()).unwrap();
            value.as_object_mut().unwrap().remove(omitted);
            let raw = serde_json::to_vec(&value).unwrap();
            assert_corrupt_and_preserved(&path, &raw);
        }
    }

    #[test]
    fn rejects_wrong_schema_versions() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        for bad_version in ["0", "2", "99999999999", "\"1\"", "1.0", "null"] {
            let raw = valid_json().replace(
                "\"schema_version\": 1",
                &format!("\"schema_version\": {bad_version}"),
            );
            assert_corrupt_and_preserved(&path, raw.as_bytes());
        }

        let future = valid_json().replace("\"schema_version\": 1", "\"schema_version\": 2");
        fs::write(&path, &future).unwrap();
        let reason = load_at(&path).corrupt_reason().unwrap().to_owned();
        assert!(reason.contains("schema_version 2"), "got {reason}");
    }

    #[test]
    fn rejects_wrong_field_types_and_trailing_bytes() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        let bad_payloads = [
            valid_json().replace(
                "\"update_consent\": \"allowed\"",
                "\"update_consent\": {\"allowed\": null}",
            ),
            valid_json().replace(
                "\"update_consent\": \"allowed\"",
                "\"update_consent\": \"Allowed\"",
            ),
            valid_json().replace(
                "\"first_launch_recorded\": true",
                "\"first_launch_recorded\": 1",
            ),
            valid_json().replace(
                "\"auto_check_updates\": true",
                "\"auto_check_updates\": \"true\"",
            ),
            valid_json().replace(
                "\"auto_install_on_quit\": false",
                "\"auto_install_on_quit\": null",
            ),
            valid_json().replace("\"highest_seen_build\": 7", "\"highest_seen_build\": 7.0"),
            valid_json().replace("\"highest_seen_build\": 7", "\"highest_seen_build\": -1"),
            valid_json().replace("\"highest_seen_build\": 7", "\"highest_seen_build\": \"7\""),
            valid_json().replace(
                "\"highest_seen_build\": 7",
                "\"highest_seen_build\": 10000000000000000000",
            ),
            valid_json().replace(
                "\"last_checked_unix\": 1765123456",
                "\"last_checked_unix\": 1.5",
            ),
            valid_json().replace("\"skipped_build\": 9", "\"skipped_build\": 0"),
            valid_json().replace(
                "\"skipped_build\": 9",
                "\"skipped_build\": 10000000000000000000",
            ),
            valid_json().replace("\"skipped_build\": 9", "\"skipped_build\": \"9\""),
            format!("{} trailing", valid_json()),
            format!("{}{{}}", valid_json()),
            format!("{}\0", valid_json()),
            "[]".to_owned(),
            "null".to_owned(),
            String::new(),
        ];

        for payload in bad_payloads {
            assert_corrupt_and_preserved(&path, payload.as_bytes());
        }

        // Trailing JSON whitespace is valid.
        let with_whitespace = format!("{}   \t\r\n", valid_json());
        fs::write(&path, with_whitespace).unwrap();
        assert!(matches!(load_at(&path), LoadOutcome::Loaded(_)));
    }

    #[test]
    fn corrupt_store_blocks_all_convenience_mutators_without_modification() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");
        let raw = b"{not-json";
        fs::write(&path, raw).unwrap();

        assert!(matches!(
            set_consent_at(&path, UpdateConsent::Allowed, true),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            set_auto_check_at(&path, true),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            set_auto_install_on_quit_at(&path, true),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            record_check_time_at(&path, 1234),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            set_skipped_build_at(&path, Some(5)),
            Err(StoreError::Corrupt { .. })
        ));
        assert_eq!(fs::read(&path).unwrap(), raw);
    }

    #[test]
    fn highest_seen_build_is_strictly_monotonic_and_bounded() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        let raised = update_at(&path, |state| state.highest_seen_build = 15).unwrap();
        assert_eq!(raised.highest_seen_build, 15);

        let clamped = update_at(&path, |state| state.highest_seen_build = 3).unwrap();
        assert_eq!(clamped.highest_seen_build, 15);
        assert_eq!(load_at(&path).highest_seen_build(), Some(15));

        let zeroed = update_at(&path, |state| state.highest_seen_build = 0).unwrap();
        assert_eq!(zeroed.highest_seen_build, 15);

        let overflow = update_at(&path, |state| {
            state.highest_seen_build = MAX_BUILD_NUMBER + 1;
        })
        .unwrap_err();
        assert!(matches!(overflow, StoreError::InvalidValue(_)));
        assert_eq!(load_at(&path).highest_seen_build(), Some(15));

        let max_ok = update_at(&path, |state| {
            state.highest_seen_build = MAX_BUILD_NUMBER;
        })
        .unwrap();
        assert_eq!(max_ok.highest_seen_build, MAX_BUILD_NUMBER);
    }

    #[test]
    fn rejects_zero_and_out_of_range_build_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        assert!(matches!(
            record_clean_startup_at(&path, 0),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(matches!(
            record_clean_startup_at(&path, MAX_BUILD_NUMBER + 1),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(matches!(
            set_skipped_build_at(&path, Some(0)),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(matches!(
            set_skipped_build_at(&path, Some(MAX_BUILD_NUMBER + 1)),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(matches!(
            update_at(&path, |state| state.skipped_build = Some(0)),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(matches!(
            reset_corrupt_at(&path, 0),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(matches!(
            reset_corrupt_at(&path, MAX_BUILD_NUMBER + 1),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(!path.exists());

        let skipped = set_skipped_build_at(&path, Some(12)).unwrap();
        assert_eq!(skipped.skipped_build, Some(12));
        let cleared = set_skipped_build_at(&path, None).unwrap();
        assert_eq!(cleared.skipped_build, None);
    }

    #[test]
    fn rejects_oversized_file_and_preserves_it() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        let mut raw = valid_json().as_bytes().to_vec();
        raw.resize((MAX_BYTES as usize) + 1, b' ');
        assert_corrupt_and_preserved(&path, &raw);
    }

    #[test]
    fn rejects_directory_at_store_path() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");
        fs::create_dir(&path).unwrap();

        assert!(load_at(&path).is_corrupt());
        assert!(matches!(
            update_at(&path, |state| state.highest_seen_build = 1),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            reset_corrupt_at(&path, 1),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(path.is_dir());
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlink_on_read_update_and_reset() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("real-state.json");
        fs::write(&target, valid_json()).unwrap();
        let link = dir.path().join("updater-state.json");
        symlink(&target, &link).unwrap();

        assert!(load_at(&link).is_corrupt());
        assert!(matches!(
            update_at(&link, |state| state.highest_seen_build = 99),
            Err(StoreError::Corrupt { .. })
        ));
        assert!(matches!(
            reset_corrupt_at(&link, 1),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read_to_string(&target).unwrap(), valid_json());

        // Dangling symlink must also be rejected rather than treated as Missing.
        let dangling = dir.path().join("dangling.json");
        symlink(dir.path().join("does-not-exist.json"), &dangling).unwrap();
        assert!(load_at(&dangling).is_corrupt());
        assert!(matches!(
            reset_corrupt_at(&dangling, 1),
            Err(StoreError::InvalidValue(_))
        ));
        assert!(
            fs::symlink_metadata(&dangling)
                .unwrap()
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn consent_and_toggle_helpers_enforce_silence_invariants() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");

        // Opting into install-on-quit alone never activates background actions.
        let s = set_auto_install_on_quit_at(&path, true).unwrap();
        assert!(s.auto_install_on_quit);
        assert_eq!(s.update_consent, UpdateConsent::Unasked);
        assert!(!s.background_check_enabled());
        assert!(!s.background_install_on_quit_enabled());

        // Allowing consent without auto-check keeps background actions off.
        let s = set_consent_at(&path, UpdateConsent::Allowed, false).unwrap();
        assert_eq!(s.update_consent, UpdateConsent::Allowed);
        assert!(!s.auto_check_updates);
        assert!(!s.background_check_enabled());
        assert!(!s.background_install_on_quit_enabled());

        // Enabling auto-check turns on background actions when install-on-quit is set.
        let s = set_auto_check_at(&path, true).unwrap();
        assert_eq!(s.update_consent, UpdateConsent::Allowed);
        assert!(s.auto_check_updates);
        assert!(s.background_check_enabled());
        assert!(s.background_install_on_quit_enabled());

        // Disabling auto-check from Allowed keeps Allowed and preserves install-on-quit flag
        // while keeping background_install_on_quit_enabled() false.
        let s = set_auto_check_at(&path, false).unwrap();
        assert_eq!(s.update_consent, UpdateConsent::Allowed);
        assert!(!s.auto_check_updates);
        assert!(s.auto_install_on_quit);
        assert!(!s.background_check_enabled());
        assert!(!s.background_install_on_quit_enabled());

        // Declining consent forces both auto-check and auto-install-on-quit false even if true passed.
        let s = set_consent_at(&path, UpdateConsent::Declined, true).unwrap();
        assert_eq!(s.update_consent, UpdateConsent::Declined);
        assert!(!s.auto_check_updates);
        assert!(!s.auto_install_on_quit);
        assert!(!s.background_check_enabled());
        assert!(!s.background_install_on_quit_enabled());

        // Resetting consent to Unasked also forces both toggles false.
        let _ = set_auto_check_at(&path, true).unwrap();
        let _ = set_auto_install_on_quit_at(&path, true).unwrap();
        let s = set_consent_at(&path, UpdateConsent::Unasked, true).unwrap();
        assert_eq!(s.update_consent, UpdateConsent::Unasked);
        assert!(!s.auto_check_updates);
        assert!(!s.auto_install_on_quit);

        // Disabling auto-check from Unasked transitions consent to Declined.
        let s = set_auto_check_at(&path, false).unwrap();
        assert_eq!(s.update_consent, UpdateConsent::Declined);
        assert!(!s.auto_check_updates);

        // Recording check time preserves other fields.
        let s = record_check_time_at(&path, 1_765_999_999).unwrap();
        assert_eq!(s.last_checked_unix, Some(1_765_999_999));
        assert_eq!(s.update_consent, UpdateConsent::Declined);
    }

    #[test]
    fn reset_corrupt_seeds_installed_build_with_silent_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("updater-state.json");
        fs::write(&path, b"corrupt bytes").unwrap();
        assert!(load_at(&path).is_corrupt());

        let reset = reset_corrupt_at(&path, 5).unwrap();
        assert_eq!(
            reset,
            UpdaterState {
                first_launch_recorded: true,
                update_consent: UpdateConsent::Unasked,
                auto_check_updates: false,
                auto_install_on_quit: false,
                highest_seen_build: 5,
                last_checked_unix: None,
                skipped_build: None,
            }
        );
        assert!(!reset.background_check_enabled());
        assert!(!reset.background_install_on_quit_enabled());
        assert!(reset.should_prompt_consent_on_launch());
        assert_eq!(load_at(&path), LoadOutcome::Loaded(reset));

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o600);
        }
    }

    #[test]
    fn store_path_sits_beside_settings_json() {
        let settings = preferences::settings_path().unwrap();
        let updater = store_path().unwrap();
        assert_eq!(updater.parent(), settings.parent());
        assert_eq!(
            updater.file_name().and_then(|name| name.to_str()),
            Some("updater-state.json")
        );
    }

    #[test]
    fn store_error_display_messages_are_descriptive() {
        let path = PathBuf::from("/tmp/updater-state.json");
        assert!(
            StoreError::PathUnavailable("no home".to_owned())
                .to_string()
                .contains("no home")
        );
        assert!(
            StoreError::Corrupt {
                path,
                reason: "bad json".to_owned(),
            }
            .to_string()
            .contains("existing file preserved")
        );
        assert!(
            StoreError::InvalidValue("zero".to_owned())
                .to_string()
                .contains("zero")
        );
        assert!(
            StoreError::Io("disk full".to_owned())
                .to_string()
                .contains("disk full")
        );
    }
}
