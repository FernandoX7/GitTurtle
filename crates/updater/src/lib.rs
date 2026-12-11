//! Pure, UI-framework-independent auto-updater verification, URL allowlists,
//! anti-rollback checks, state machine, Linux install-origin detection,
//! fixed-arg HTTPS transport, bounded archive extraction, and transactional swap.
#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

pub mod archive;
pub mod error;
#[cfg(unix)]
pub mod install;
pub mod keys;
pub mod manifest;
pub mod origin;
#[cfg(unix)]
mod proc;
pub mod state;
pub mod transport;
pub mod url;
pub mod version;

#[cfg(test)]
mod test_signer;
#[cfg(test)]
mod tests;

pub use archive::{
    ExtractedBundle, MAX_BUILD_INFO_BYTES, inspect_elf64_bytes, inspect_elf64_file,
    validate_tar_gz_stream, verify_build_info_json,
};
#[cfg(unix)]
pub use archive::{extract_tar_gz_to_dir, extract_tar_gz_to_dir_with_limits};
pub use error::UpdaterError;
#[cfg(all(unix, any(test, feature = "test-support")))]
pub use install::SwapFailPoint;
#[cfg(unix)]
pub use install::{
    AppliedSwap, CheckOutcome, InstallPaths, StagedUpdate, check_for_linux_update,
    prune_previous_backups, resolve_xdg_data_home, spawn_relaunch, stage_linux_update,
    walk_dir_nofollow,
};
pub use keys::{
    APPLICATION_ID, CHANNEL_STABLE, DEFAULT_CHECK_INTERVAL_SECS, GITHUB_RELEASES_URL, KeyNum,
    KeyRing, LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL, MACOS_FEED_URL,
    MACOS_RELEASE_NOTES_BASE_URL, MIN_CHECK_INTERVAL_SECS, ParsedSignature, SPARKLE_PUBLIC_ED_KEY,
    TRUSTED_PUBLIC_KEYS, TrustedKey, VerifiedStream, WEBSITE_URL, validate_sparkle_public_ed_key,
    verify_bytes_with_comment,
};
pub use manifest::{
    LINUX_TARGET_AARCH64, LINUX_TARGET_X86_64, LinuxManifest, SUPPORTED_LINUX_TARGETS, TargetAsset,
    expected_linux_archive_name, expected_linux_bundle_stem, parse_linux_manifest_strict,
    parse_unique_json_object, verify_and_parse_manifest,
};
#[cfg(target_os = "linux")]
pub use origin::detect_linux_origin;
#[cfg(target_os = "macos")]
pub use origin::detect_macos_origin;
#[cfg(unix)]
pub use origin::verify_system_tool;
pub use origin::{
    InstallOrigin, OriginProbe, UserLocalCheck, apt_sources_has_gitturtle_repo,
    classify_with_probes, escape_dpkg_glob, is_valid_package_name, parse_dpkg_query_owner,
    parse_pacman_owner,
};
pub use state::{AvailableUpdate, StateMachine, UpdaterState};
#[cfg(unix)]
pub use transport::CurlTransport;
pub use transport::{
    HttpHead, HttpTransport, ProgressCallback, normalize_no_proxy, normalize_proxy_url,
    parse_http_headers,
};
pub use url::{
    CONNECT_TIMEOUT_SECS, MANIFEST_TIMEOUT_SECS, MAX_ARCHIVE_BYTES, MAX_ARCHIVE_ENTRIES,
    MAX_DELTA_BYTES, MAX_EXPANDED_ARCHIVE_BYTES, MAX_HEADER_DUMP_BYTES, MAX_MANIFEST_BYTES,
    MAX_MINISIG_BYTES, MAX_NOTES_HTML_BYTES, MAX_REDIRECTS, MAX_SUMMARY_BYTES, MAX_URL_BYTES,
    PAYLOAD_TIMEOUT_SECS, RequestKind, is_valid_asset_name, is_valid_commit_sha,
    is_valid_sha256_hex, validate_linux_manifest_sig_url, validate_linux_manifest_url,
    validate_macos_appcast_url, validate_macos_info_url, validate_macos_release_notes_url,
    validate_payload_initial_url, validate_payload_redirect_url, validate_redirect,
    validate_release_notes_page_url, validate_request_url,
};
pub use version::{
    InstalledIdentity, MAX_BUILD_NUMBER, MacosCandidate, SemVer, check_candidate_upgrade,
    is_manifest_older_than_build, parse_build_number_str, parse_rfc3339_utc_unix,
    validate_build_number, validate_macos_update_candidate, validate_plain_summary,
};
