//! Strict numeric SemVer, build numbers, anti-rollback checks, macOS Sparkle
//! candidate validation, UTC RFC 3339 parsing, and plain-text sanitization.

use core::fmt;

use crate::error::UpdaterError;
use crate::url::{
    MAX_ARCHIVE_BYTES, MAX_DELTA_BYTES, MAX_SUMMARY_BYTES, validate_macos_info_url,
    validate_macos_release_notes_url, validate_payload_initial_url,
};

/// Upper bound matching `^[1-9][0-9]{0,18}$` in `scripts/release/update_feed.py`.
pub const MAX_BUILD_NUMBER: u64 = 9_999_999_999_999_999_999;

/// Exact three-component numeric SemVer (`MAJOR.MINOR.PATCH`, no leading zeros).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SemVer {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
}

impl SemVer {
    /// Parses an exact numeric `MAJOR.MINOR.PATCH` string without leading zeros,
    /// whitespace, prerelease, or build-metadata suffixes.
    pub fn parse_strict(raw: &str) -> Result<Self, UpdaterError> {
        let mut parts = raw.split('.');
        let major_s = parts
            .next()
            .ok_or(UpdaterError::InvalidManifest("missing major version"))?;
        let minor_s = parts
            .next()
            .ok_or(UpdaterError::InvalidManifest("missing minor version"))?;
        let patch_s = parts
            .next()
            .ok_or(UpdaterError::InvalidManifest("missing patch version"))?;
        if parts.next().is_some() {
            return Err(UpdaterError::InvalidManifest(
                "version must have exactly three numeric components",
            ));
        }
        Ok(Self {
            major: parse_semver_component(major_s)?,
            minor: parse_semver_component(minor_s)?,
            patch: parse_semver_component(patch_s)?,
        })
    }
}

impl fmt::Display for SemVer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

fn parse_semver_component(part: &str) -> Result<u64, UpdaterError> {
    let bytes = part.as_bytes();
    if bytes.is_empty() || !bytes.iter().all(u8::is_ascii_digit) {
        return Err(UpdaterError::InvalidManifest(
            "version component must contain only ASCII digits",
        ));
    }
    if bytes.len() > 1 && bytes[0] == b'0' {
        return Err(UpdaterError::InvalidManifest(
            "version component must not have a leading zero",
        ));
    }
    part.parse::<u64>()
        .map_err(|_| UpdaterError::InvalidManifest("version component overflows u64"))
}

/// Parses a strictly positive decimal build number matching `^[1-9][0-9]{0,18}$`.
pub fn parse_build_number_str(raw: &str) -> Result<u64, UpdaterError> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || bytes.len() > 19 {
        return Err(UpdaterError::InvalidManifest(
            "build number must be 1 to 19 ASCII digits",
        ));
    }
    if !(b'1'..=b'9').contains(&bytes[0]) || !bytes[1..].iter().all(u8::is_ascii_digit) {
        return Err(UpdaterError::InvalidManifest(
            "build number must be a positive decimal integer without leading zeros",
        ));
    }
    let parsed = raw
        .parse::<u64>()
        .map_err(|_| UpdaterError::InvalidManifest("build number out of range"))?;
    validate_build_number(parsed)
}

/// Validates that a numeric build number lies in `1..=MAX_BUILD_NUMBER`.
pub fn validate_build_number(value: u64) -> Result<u64, UpdaterError> {
    if (1..=MAX_BUILD_NUMBER).contains(&value) {
        Ok(value)
    } else {
        Err(UpdaterError::InvalidManifest(
            "build number must be in 1..=9999999999999999999",
        ))
    }
}

/// Compiled identity of the currently running GitTurtle executable, passed in by `crates/app`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledIdentity {
    pub version: String,
    pub build: u64,
    pub source_revision: String,
    pub target: String,
    pub build_unix_seconds: Option<i64>,
}

/// Candidate item fields surfaced by Sparkle's `shouldProceedWithUpdate:` delegate on macOS.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MacosCandidate<'a> {
    pub version_string: &'a str,
    pub display_version_string: &'a str,
    pub file_url: Option<&'a str>,
    pub content_length: u64,
    /// `true` when Sparkle selected a delta `SUAppcastItem` (`-[SUAppcastItem isDeltaUpdate]`).
    pub is_delta: bool,
    pub deltas: &'a [(&'a str, u64)],
    pub release_notes_url: Option<&'a str>,
    pub info_url: Option<&'a str>,
    pub full_release_notes_url: Option<&'a str>,
    pub channel: Option<&'a str>,
}

/// Unconditional `stable` anti-rollback rule (`docs/updater.md` Section 5):
/// accepts a candidate iff `candidate_build > max(installed_build, highest_seen_build)`
/// AND `candidate_version > installed_version`.
pub fn check_candidate_upgrade(
    installed_version: SemVer,
    installed_build: u64,
    highest_seen_build: u64,
    candidate_version: SemVer,
    candidate_build: u64,
) -> Result<(), UpdaterError> {
    if !(1..=MAX_BUILD_NUMBER).contains(&candidate_build) {
        return Err(UpdaterError::RollbackRejected(
            "candidate build number is out of allowed range",
        ));
    }
    let floor = installed_build.max(highest_seen_build);
    if candidate_build <= floor {
        return Err(UpdaterError::RollbackRejected(
            "candidate build does not strictly exceed installed and highest seen build",
        ));
    }
    if candidate_version <= installed_version {
        return Err(UpdaterError::RollbackRejected(
            "candidate version does not strictly exceed installed version",
        ));
    }
    Ok(())
}

/// Validates a macOS Sparkle update candidate against channel, version, anti-rollback,
/// URL allowlist, and size-cap invariants.
pub fn validate_macos_update_candidate(
    installed: &InstalledIdentity,
    highest_seen_build: u64,
    candidate: &MacosCandidate<'_>,
) -> Result<(SemVer, u64), UpdaterError> {
    if candidate.channel.is_some_and(|ch| !ch.is_empty()) {
        return Err(UpdaterError::UnsupportedChannel);
    }
    let installed_ver = SemVer::parse_strict(&installed.version)?;
    validate_build_number(installed.build)?;
    let candidate_build = parse_build_number_str(candidate.version_string)?;
    let candidate_ver = SemVer::parse_strict(candidate.display_version_string)?;

    check_candidate_upgrade(
        installed_ver,
        installed.build,
        highest_seen_build,
        candidate_ver,
        candidate_build,
    )?;

    let Some(file_url) = candidate.file_url else {
        return Err(UpdaterError::InvalidUrl(
            "macOS update candidate missing enclosure fileURL",
        ));
    };
    validate_payload_initial_url(file_url, candidate.display_version_string)?;

    if candidate.content_length == 0 {
        return Err(UpdaterError::InvalidManifest(
            "macOS update enclosure content length must be positive",
        ));
    }
    let (max_bytes, size_err) = if candidate.is_delta {
        (MAX_DELTA_BYTES, "macOS delta patch exceeds 64 MiB limit")
    } else {
        (
            MAX_ARCHIVE_BYTES,
            "macOS update enclosure exceeds 128 MiB limit",
        )
    };
    if candidate.content_length > max_bytes {
        return Err(UpdaterError::SizeCapExceeded(size_err));
    }
    if candidate.is_delta && !candidate.deltas.is_empty() {
        return Err(UpdaterError::InvalidManifest(
            "macOS delta update candidate must not declare nested deltas",
        ));
    }

    for &(delta_url, delta_length) in candidate.deltas {
        validate_payload_initial_url(delta_url, candidate.display_version_string)?;
        if delta_length == 0 {
            return Err(UpdaterError::InvalidManifest(
                "macOS delta patch length must be positive",
            ));
        }
        if delta_length > MAX_DELTA_BYTES {
            return Err(UpdaterError::SizeCapExceeded(
                "macOS delta patch exceeds 64 MiB limit",
            ));
        }
    }

    if let Some(notes_url) = candidate.release_notes_url {
        validate_macos_release_notes_url(notes_url, candidate.display_version_string)?;
    }
    if let Some(info_url) = candidate.info_url {
        validate_macos_info_url(info_url, candidate.display_version_string)?;
    }
    if let Some(full_notes_url) = candidate.full_release_notes_url {
        validate_macos_info_url(full_notes_url, candidate.display_version_string)?;
    }

    Ok((candidate_ver, candidate_build))
}

/// Parses an exact UTC RFC 3339 timestamp `YYYY-MM-DDTHH:MM:SSZ` into Unix seconds,
/// validating real proleptic Gregorian calendar dates and leap years.
pub fn parse_rfc3339_utc_unix(raw: &str) -> Result<i64, UpdaterError> {
    let bytes = raw.as_bytes();
    if bytes.len() != 20
        || bytes[4] != b'-'
        || bytes[7] != b'-'
        || bytes[10] != b'T'
        || bytes[13] != b':'
        || bytes[16] != b':'
        || bytes[19] != b'Z'
    {
        return Err(UpdaterError::InvalidManifest(
            "published_at must use UTC RFC 3339 format YYYY-MM-DDTHH:MM:SSZ",
        ));
    }
    let year = parse_fixed_digits(&bytes[0..4])?;
    let month = parse_fixed_digits(&bytes[5..7])?;
    let day = parse_fixed_digits(&bytes[8..10])?;
    let hour = parse_fixed_digits(&bytes[11..13])?;
    let minute = parse_fixed_digits(&bytes[14..16])?;
    let second = parse_fixed_digits(&bytes[17..19])?;

    if !(1..=9999).contains(&year) || !(1..=12).contains(&month) {
        return Err(UpdaterError::InvalidManifest(
            "published_at year or month out of range",
        ));
    }
    let max_day = days_in_month(year, month);
    if !(1..=max_day).contains(&day) {
        return Err(UpdaterError::InvalidManifest(
            "published_at calendar day is invalid",
        ));
    }
    if hour > 23 || minute > 59 || second > 59 {
        return Err(UpdaterError::InvalidManifest(
            "published_at time component out of range",
        ));
    }

    let days = days_from_civil(year, month, day);
    Ok(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

fn parse_fixed_digits(bytes: &[u8]) -> Result<i64, UpdaterError> {
    let mut acc = 0i64;
    for &byte in bytes {
        if !byte.is_ascii_digit() {
            return Err(UpdaterError::InvalidManifest(
                "published_at contains non-digit character",
            ));
        }
        acc = acc * 10 + i64::from(byte - b'0');
    }
    Ok(acc)
}

const fn is_leap_year(year: i64) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

const fn days_in_month(year: i64, month: i64) -> i64 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap_year(year) => 29,
        2 => 28,
        _ => 0,
    }
}

/// Converts a validated proleptic Gregorian `(year, month, day)` to signed days since 1970-01-01
/// using Howard Hinnant's civil-date algorithm.
const fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let adjusted_year = year - if month <= 2 { 1 } else { 0 };
    let era = if adjusted_year >= 0 {
        adjusted_year
    } else {
        adjusted_year - 399
    } / 400;
    let yoe = adjusted_year - era * 400;
    let adjusted_month = month + if month > 2 { -3 } else { 9 };
    let doy = (153 * adjusted_month + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Returns `true` when the signed feed's `published_at` timestamp strictly predates
/// the running executable's compiled build timestamp.
#[must_use]
pub fn is_manifest_older_than_build(
    published_at_unix: i64,
    build_unix_seconds: Option<i64>,
) -> bool {
    build_unix_seconds.is_some_and(|build_ts| published_at_unix < build_ts)
}

/// Validates a plain-text release summary (`docs/updater.md` Section 3.2):
/// non-empty trimmed UTF-8, `<= 1024` bytes, forbidding C0 (`0x00..=0x1F`), DEL (`0x7F`),
/// C1 (`0x80..=0x9F`), and Unicode bidirectional control codepoints.
pub fn validate_plain_summary(text: &str) -> Result<(), UpdaterError> {
    if text.trim().is_empty() {
        return Err(UpdaterError::InvalidText("summary must not be empty"));
    }
    if text.len() > MAX_SUMMARY_BYTES {
        return Err(UpdaterError::InvalidText("summary exceeds 1024-byte limit"));
    }
    for ch in text.chars() {
        let code = ch as u32;
        if code <= 0x1F || (0x7F..=0x9F).contains(&code) || is_bidi_control(code) {
            return Err(UpdaterError::InvalidText(
                "summary contains forbidden control or bidirectional character",
            ));
        }
    }
    Ok(())
}

const fn is_bidi_control(code: u32) -> bool {
    matches!(
        code,
        0x061C | 0x200E | 0x200F | 0x202A..=0x202E | 0x2066..=0x2069
    )
}
