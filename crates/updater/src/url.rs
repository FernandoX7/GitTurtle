//! Byte/timeout caps and strict per-request-kind HTTPS URL allowlists
//! (`docs/updater.md` Section 4).

use std::net::Ipv4Addr;

use crate::error::UpdaterError;
use crate::keys::{
    GITHUB_RELEASES_URL, LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL, MACOS_FEED_URL,
    MACOS_RELEASE_NOTES_BASE_URL,
};
use crate::version::SemVer;

/// Maximum feed manifest size (`appcast.xml` / `linux.json`): 256 KiB.
pub const MAX_MANIFEST_BYTES: usize = 256 * 1024;

/// Maximum detached `.minisig` signature size: 4 KiB.
pub const MAX_MINISIG_BYTES: usize = 4 * 1024;

/// Maximum HTTP response header dump size (`curl -D`): 32 KiB.
pub const MAX_HEADER_DUMP_BYTES: usize = 32 * 1024;

/// Maximum macOS external HTML release-notes document size: 128 KiB.
pub const MAX_NOTES_HTML_BYTES: usize = 128 * 1024;

/// Maximum macOS `.delta` binary patch size: 64 MiB.
pub const MAX_DELTA_BYTES: u64 = 64 * 1024 * 1024;

/// Maximum full update archive size (`.zip` / `.tar.gz`): 128 MiB.
pub const MAX_ARCHIVE_BYTES: u64 = 128 * 1024 * 1024;

/// Maximum expanded Linux archive payload bytes: 512 MiB.
pub const MAX_EXPANDED_ARCHIVE_BYTES: u64 = 512 * 1024 * 1024;

/// Maximum Linux archive member entries.
pub const MAX_ARCHIVE_ENTRIES: usize = 4_000;

/// Maximum accepted URL length in ASCII bytes.
pub const MAX_URL_BYTES: usize = 4_096;

/// Maximum plain-text manifest `summary` length in UTF-8 bytes.
pub const MAX_SUMMARY_BYTES: usize = 1_024;

/// Maximum HTTP redirect hops allowed on payload downloads.
pub const MAX_REDIRECTS: usize = 3;

/// TCP/TLS connect timeout in seconds.
pub const CONNECT_TIMEOUT_SECS: u64 = 15;

/// Total request timeout for manifests and detached signatures in seconds.
pub const MANIFEST_TIMEOUT_SECS: u64 = 30;

/// Total request timeout for update payload downloads in seconds.
pub const PAYLOAD_TIMEOUT_SECS: u64 = 300;

const WEBSITE_HOST: &str = "gitturtle.com";
const GITHUB_HOST: &str = "github.com";
const GITHUB_DOWNLOAD_PREFIX: &str = "/FernandoX7/GitTurtle/releases/download/v";
const GITHUB_TAG_PREFIX: &str = "/FernandoX7/GitTurtle/releases/tag/v";
const MACOS_NOTES_PATH_PREFIX: &str = "/updates/macos/notes/";
const PAYLOAD_REDIRECT_HOSTS: &[&str] = &[
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
];

/// Classification of an updater HTTPS request used to enforce separate allowlists
/// and redirect policies.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RequestKind {
    /// macOS Sparkle signed appcast feed (`gitturtle.com`).
    MacosAppcast,
    /// macOS signed release-notes HTML page (`gitturtle.com`).
    MacosReleaseNotes,
    /// Linux signed JSON manifest (`gitturtle.com`).
    LinuxManifest,
    /// Linux detached manifest signature (`gitturtle.com`).
    LinuxManifestSignature,
    /// Initial release payload or `.minisig` URL (`github.com`).
    PayloadInitial,
    /// GitHub Releases CDN redirect target (`objects.githubusercontent.com` /
    /// `release-assets.githubusercontent.com`).
    PayloadRedirect,
    /// Browser-opened GitHub release tag page (`github.com`).
    ReleaseNotesPage,
}

/// Returns `true` iff `name` matches `^[A-Za-z0-9][A-Za-z0-9._-]{0,199}$` and contains no `..`.
#[must_use]
pub fn is_valid_asset_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 200 {
        return false;
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return false;
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        return false;
    }
    !name.contains("..")
}

/// Returns `true` iff `value` is 40 lowercase ASCII hexadecimal digits.
#[must_use]
pub fn is_valid_commit_sha(value: &str) -> bool {
    is_lower_hex_len(value, 40)
}

/// Returns `true` iff `value` is 64 lowercase ASCII hexadecimal digits.
#[must_use]
pub fn is_valid_sha256_hex(value: &str) -> bool {
    is_lower_hex_len(value, 64)
}

fn is_lower_hex_len(value: &str, expected_len: usize) -> bool {
    value.len() == expected_len
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// Validates a URL against common Section 4 strict HTTPS rules and returns `(host, path)`.
///
/// Percent-encoded path separators (`%2e`, `%2f`, `%5c`, case-insensitive) are rejected
/// across the path and authority. On `PayloadRedirect` (the only kind where `allow_query`
/// is `true`), signed GitHub Releases CDN query tokens (for example base64 HMAC parameters
/// containing `%2F`) remain permitted while still rejecting control/whitespace bytes,
/// backslashes, `#`, non-ASCII characters, and URLs exceeding `MAX_URL_BYTES`.
fn parse_strict_https(
    url: &str,
    allow_query: bool,
    allow_explicit_443: bool,
) -> Result<(&str, &str), UpdaterError> {
    if url.is_empty() {
        return Err(UpdaterError::InvalidUrl("URL is empty"));
    }
    if url.len() > MAX_URL_BYTES {
        return Err(UpdaterError::InvalidUrl("URL exceeds 4096-byte limit"));
    }
    if !url.is_ascii() {
        return Err(UpdaterError::InvalidUrl("URL must be ASCII"));
    }
    if url.bytes().any(|byte| byte <= 0x20 || byte == 0x7F) {
        return Err(UpdaterError::InvalidUrl(
            "URL contains whitespace or control bytes",
        ));
    }
    if url.contains('\\') || url.contains('#') {
        return Err(UpdaterError::InvalidUrl(
            "URL contains forbidden backslash or fragment",
        ));
    }
    if !allow_query && url.contains('?') {
        return Err(UpdaterError::InvalidUrl(
            "query string is not allowed for this request kind",
        ));
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(UpdaterError::InvalidUrl(
            "URL must use exact https:// scheme",
        ));
    };

    let Some(slash_idx) = rest.find('/') else {
        return Err(UpdaterError::InvalidUrl("URL must contain a '/' path"));
    };
    let authority = &rest[..slash_idx];
    let path_and_query = &rest[slash_idx..];

    if authority.is_empty() {
        return Err(UpdaterError::InvalidUrl("URL authority is empty"));
    }
    if authority.contains('?') {
        return Err(UpdaterError::InvalidUrl(
            "URL must contain a path before '?'",
        ));
    }
    if authority.contains('@') {
        return Err(UpdaterError::InvalidUrl("URL must not contain userinfo"));
    }
    if authority.contains('[') || authority.contains(']') {
        return Err(UpdaterError::InvalidUrl(
            "URL host must not be an IPv6 literal",
        ));
    }

    let host = if let Some((h, port)) = authority.split_once(':') {
        if !allow_explicit_443 {
            return Err(UpdaterError::InvalidUrl(
                "explicit port is not allowed on canonical update URLs",
            ));
        }
        if port != "443" {
            return Err(UpdaterError::InvalidUrl(
                "only canonical port 443 is allowed on redirect URLs",
            ));
        }
        h
    } else {
        authority
    };

    if !is_valid_lowercase_hostname(host) {
        return Err(UpdaterError::InvalidUrl(
            "URL host must be a lowercase ASCII DNS hostname without trailing dot or IP literal",
        ));
    }

    let path = match path_and_query.split_once('?') {
        Some((p, query)) => {
            if !allow_query {
                return Err(UpdaterError::InvalidUrl(
                    "query string is not allowed for this request kind",
                ));
            }
            if query.is_empty() {
                return Err(UpdaterError::InvalidUrl("empty trailing '?' in URL"));
            }
            p
        }
        None => path_and_query,
    };

    if !path.starts_with('/') || path.contains("//") {
        return Err(UpdaterError::InvalidUrl("URL path is invalid"));
    }
    if contains_forbidden_percent_escape(path) {
        return Err(UpdaterError::InvalidUrl(
            "URL path contains forbidden percent-encoded separator",
        ));
    }
    for segment in path[1..].split('/') {
        if matches!(segment, "" | "." | "..") {
            return Err(UpdaterError::InvalidUrl(
                "URL path contains empty or dot segment",
            ));
        }
    }

    Ok((host, path))
}

fn is_valid_lowercase_hostname(host: &str) -> bool {
    if host.is_empty() || host.len() > 253 || host.starts_with('.') || host.ends_with('.') {
        return false;
    }
    if host.parse::<Ipv4Addr>().is_ok() {
        return false;
    }
    let mut last_label = "";
    for label in host.split('.') {
        let bytes = label.as_bytes();
        if bytes.is_empty() || bytes.len() > 63 {
            return false;
        }
        if !(bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit()) {
            return false;
        }
        if !(bytes[bytes.len() - 1].is_ascii_lowercase() || bytes[bytes.len() - 1].is_ascii_digit())
        {
            return false;
        }
        if !bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-')
        {
            return false;
        }
        last_label = label;
    }
    // Reject all-numeric final labels (covers decimal/octal shorthand IPv4 literals).
    !last_label.bytes().all(|b| b.is_ascii_digit())
}

fn contains_forbidden_percent_escape(input: &str) -> bool {
    let bytes = input.as_bytes();
    let mut idx = 0;
    while idx + 2 < bytes.len() {
        if bytes[idx] == b'%' {
            let h1 = bytes[idx + 1].to_ascii_lowercase();
            let h2 = bytes[idx + 2].to_ascii_lowercase();
            if matches!((h1, h2), (b'2', b'e' | b'f') | (b'5', b'c')) {
                return true;
            }
        }
        idx += 1;
    }
    false
}

/// Validates the exact canonical macOS appcast feed URL.
pub fn validate_macos_appcast_url(url: &str) -> Result<(), UpdaterError> {
    parse_strict_https(url, false, false)?;
    if url != MACOS_FEED_URL {
        return Err(UpdaterError::InvalidUrl(
            "macOS appcast URL does not match canonical feed",
        ));
    }
    Ok(())
}

/// Validates `https://gitturtle.com/updates/macos/notes/<version>.html`.
pub fn validate_macos_release_notes_url(url: &str, version: &str) -> Result<(), UpdaterError> {
    SemVer::parse_strict(version)?;
    parse_strict_https(url, false, false)?;
    let expected = format!("{MACOS_RELEASE_NOTES_BASE_URL}{version}.html");
    if url != expected {
        return Err(UpdaterError::InvalidUrl(
            "macOS release notes URL does not match canonical path",
        ));
    }
    Ok(())
}

/// Validates a macOS `infoURL` / `fullReleaseNotesURL`, allowing either the exact
/// GitHub release tag URL or the exact signed `gitturtle.com` notes HTML URL.
pub fn validate_macos_info_url(url: &str, version: &str) -> Result<(), UpdaterError> {
    if validate_release_notes_page_url(url, version).is_ok()
        || validate_macos_release_notes_url(url, version).is_ok()
    {
        Ok(())
    } else {
        Err(UpdaterError::InvalidUrl(
            "macOS info URL must match canonical GitHub tag or release notes HTML URL",
        ))
    }
}

/// Validates the exact canonical Linux manifest URL.
pub fn validate_linux_manifest_url(url: &str) -> Result<(), UpdaterError> {
    parse_strict_https(url, false, false)?;
    if url != LINUX_MANIFEST_URL {
        return Err(UpdaterError::InvalidUrl(
            "Linux manifest URL does not match canonical feed",
        ));
    }
    Ok(())
}

/// Validates the exact canonical Linux manifest detached signature URL.
pub fn validate_linux_manifest_sig_url(url: &str) -> Result<(), UpdaterError> {
    parse_strict_https(url, false, false)?;
    if url != LINUX_MANIFEST_SIG_URL {
        return Err(UpdaterError::InvalidUrl(
            "Linux manifest signature URL does not match canonical feed",
        ));
    }
    Ok(())
}

/// Validates `https://github.com/FernandoX7/GitTurtle/releases/download/v<version>/<asset>`
/// and returns the single validated `<asset>` filename segment.
pub fn validate_payload_initial_url<'a>(
    url: &'a str,
    version: &str,
) -> Result<&'a str, UpdaterError> {
    SemVer::parse_strict(version)?;
    let (host, path) = parse_strict_https(url, false, false)?;
    if host != GITHUB_HOST {
        return Err(UpdaterError::InvalidUrl(
            "initial payload URL must target github.com",
        ));
    }
    let expected_prefix = format!("{GITHUB_DOWNLOAD_PREFIX}{version}/");
    let Some(asset) = path.strip_prefix(&expected_prefix) else {
        return Err(UpdaterError::InvalidUrl(
            "initial payload URL path does not match release download prefix",
        ));
    };
    if asset.contains('/') || !is_valid_asset_name(asset) {
        return Err(UpdaterError::InvalidUrl(
            "initial payload URL asset filename is invalid",
        ));
    }
    Ok(asset)
}

/// Validates a GitHub Releases CDN redirect target (`objects.githubusercontent.com`
/// or `release-assets.githubusercontent.com`).
pub fn validate_payload_redirect_url(url: &str) -> Result<(), UpdaterError> {
    if url.starts_with("//") {
        return Err(UpdaterError::InvalidUrl(
            "scheme-relative redirect URLs are disallowed",
        ));
    }
    let (host, _path) = parse_strict_https(url, true, true)?;
    if !PAYLOAD_REDIRECT_HOSTS.contains(&host) {
        return Err(UpdaterError::InvalidUrl(
            "payload redirect host is not allowlisted",
        ));
    }
    Ok(())
}

/// Validates `https://github.com/FernandoX7/GitTurtle/releases/tag/v<version>`.
pub fn validate_release_notes_page_url(url: &str, version: &str) -> Result<(), UpdaterError> {
    SemVer::parse_strict(version)?;
    parse_strict_https(url, false, false)?;
    let expected = format!("{GITHUB_RELEASES_URL}/tag/v{version}");
    if url != expected {
        return Err(UpdaterError::InvalidUrl(
            "release notes URL does not match canonical GitHub release tag",
        ));
    }
    Ok(())
}

/// Validates an HTTP redirect `Location` value for `kind`.
///
/// Feed, manifest signature, and release-notes requests reject ALL redirects.
/// Payload requests may redirect only to allowlisted GitHub CDN hosts via absolute `https://` URLs.
pub fn validate_redirect(kind: RequestKind, location: &str) -> Result<(), UpdaterError> {
    match kind {
        RequestKind::MacosAppcast
        | RequestKind::MacosReleaseNotes
        | RequestKind::LinuxManifest
        | RequestKind::LinuxManifestSignature
        | RequestKind::ReleaseNotesPage => Err(UpdaterError::RedirectDisallowed(
            "redirects are disallowed for feed and release-notes requests",
        )),
        RequestKind::PayloadInitial | RequestKind::PayloadRedirect => {
            validate_payload_redirect_url(location).map_err(|_| {
                UpdaterError::RedirectDisallowed(
                    "payload redirect target failed strict HTTPS host allowlist",
                )
            })
        }
    }
}

/// Validates an initial request URL given only its [`RequestKind`].
pub fn validate_request_url(kind: RequestKind, url: &str) -> Result<(), UpdaterError> {
    match kind {
        RequestKind::MacosAppcast => validate_macos_appcast_url(url),
        RequestKind::LinuxManifest => validate_linux_manifest_url(url),
        RequestKind::LinuxManifestSignature => validate_linux_manifest_sig_url(url),
        RequestKind::PayloadRedirect => validate_payload_redirect_url(url),
        RequestKind::MacosReleaseNotes => {
            let (host, path) = parse_strict_https(url, false, false)?;
            if host != WEBSITE_HOST {
                return Err(UpdaterError::InvalidUrl(
                    "macOS release notes URL must target gitturtle.com",
                ));
            }
            let rest = path
                .strip_prefix(MACOS_NOTES_PATH_PREFIX)
                .and_then(|s| s.strip_suffix(".html"))
                .ok_or(UpdaterError::InvalidUrl(
                    "macOS release notes URL path is invalid",
                ))?;
            if rest.contains('/') {
                return Err(UpdaterError::InvalidUrl(
                    "macOS release notes URL must be a single HTML filename",
                ));
            }
            SemVer::parse_strict(rest).map(|_| ())
        }
        RequestKind::PayloadInitial => {
            let (host, path) = parse_strict_https(url, false, false)?;
            if host != GITHUB_HOST {
                return Err(UpdaterError::InvalidUrl(
                    "initial payload URL must target github.com",
                ));
            }
            let rest =
                path.strip_prefix(GITHUB_DOWNLOAD_PREFIX)
                    .ok_or(UpdaterError::InvalidUrl(
                        "initial payload URL path does not match release download prefix",
                    ))?;
            let (version, asset) = rest.split_once('/').ok_or(UpdaterError::InvalidUrl(
                "initial payload URL missing asset filename",
            ))?;
            SemVer::parse_strict(version)?;
            if asset.contains('/') || !is_valid_asset_name(asset) {
                return Err(UpdaterError::InvalidUrl(
                    "initial payload URL asset filename is invalid",
                ));
            }
            Ok(())
        }
        RequestKind::ReleaseNotesPage => {
            let (host, path) = parse_strict_https(url, false, false)?;
            if host != GITHUB_HOST {
                return Err(UpdaterError::InvalidUrl(
                    "release notes URL must target github.com",
                ));
            }
            let version = path
                .strip_prefix(GITHUB_TAG_PREFIX)
                .ok_or(UpdaterError::InvalidUrl(
                    "release notes URL path is invalid",
                ))?;
            if version.contains('/') {
                return Err(UpdaterError::InvalidUrl(
                    "release notes URL has unexpected trailing segment",
                ));
            }
            SemVer::parse_strict(version).map(|_| ())
        }
    }
}
