//! Fixed-arg hardened `curl` HTTPS transport with strict per-request-kind redirect
//! filtering, bounded header dump parsing, and `cap + 1` streaming enforcement
//! (`docs/updater.md` Section 4).

use std::sync::atomic::AtomicBool;

use crate::error::UpdaterError;
use crate::url::{MAX_HEADER_DUMP_BYTES, MAX_URL_BYTES, RequestKind};

#[cfg(unix)]
use std::io::{self, Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(unix)]
use std::path::PathBuf;
#[cfg(unix)]
use std::process::{Child, Command, Stdio};
#[cfg(unix)]
use std::sync::atomic::Ordering;
#[cfg(unix)]
use std::thread;
#[cfg(unix)]
use std::time::{Duration, Instant};

#[cfg(unix)]
use crate::keys::encode_hex_lower;
#[cfg(unix)]
use crate::origin::verify_system_tool;
#[cfg(unix)]
use crate::proc::{child_pgid, kill_group_and_reap};
#[cfg(unix)]
use crate::url::{
    CONNECT_TIMEOUT_SECS, MAX_ARCHIVE_BYTES, MAX_REDIRECTS, validate_redirect, validate_request_url,
};

/// Callback receiving `(downloaded_bytes, total_expected_bytes)` during streaming downloads.
pub type ProgressCallback<'a> = &'a mut (dyn FnMut(u64, Option<u64>) + Send);

/// Abstract HTTPS transport allowing deterministic offline mock implementations in tests.
pub trait HttpTransport: Send + Sync {
    /// Fetches a small HTTPS resource (`linux.json`, `.minisig`) into memory up to `max_bytes`.
    fn fetch_bytes(
        &self,
        url: &str,
        kind: RequestKind,
        max_bytes: usize,
        timeout_secs: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdaterError>;

    /// Streams an HTTPS payload directly into `dest`, enforcing exact `expected_size`.
    #[expect(clippy::too_many_arguments)]
    fn download_to_file(
        &self,
        url: &str,
        kind: RequestKind,
        dest: &mut std::fs::File,
        expected_size: u64,
        timeout_secs: u64,
        cancel: &AtomicBool,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<u64, UpdaterError>;
}

/// Parsed terminal HTTP response status block from a `curl -D` header dump.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HttpHead {
    pub status: u16,
    pub location: Option<String>,
    pub content_length: Option<u64>,
}

/// Parses a `curl -D` HTTP response header dump (`<= 32 KiB`), skipping `1xx` interim
/// blocks, forbidding duplicate `Location` headers, rejecting obsolete line folding and
/// control bytes, and rejecting extra trailing response blocks.
pub fn parse_http_headers(raw: &[u8]) -> Result<HttpHead, UpdaterError> {
    if raw.is_empty() {
        return Err(UpdaterError::TransportFailed("empty HTTP response headers"));
    }
    if raw.len() > MAX_HEADER_DUMP_BYTES {
        return Err(UpdaterError::SizeCapExceeded(
            "HTTP response header dump exceeds 32 KiB limit",
        ));
    }
    if raw.contains(&0x00) {
        return Err(UpdaterError::TransportFailed(
            "HTTP response headers contain NUL byte",
        ));
    }

    let mut lines: Vec<&[u8]> = Vec::new();
    let mut start = 0usize;
    let mut idx = 0usize;
    while idx < raw.len() {
        if raw[idx] == b'\r' {
            if idx + 1 >= raw.len() || raw[idx + 1] != b'\n' {
                return Err(UpdaterError::TransportFailed(
                    "HTTP response headers contain bare CR byte",
                ));
            }
            lines.push(&raw[start..idx]);
            idx += 2;
            start = idx;
        } else if raw[idx] == b'\n' {
            lines.push(&raw[start..idx]);
            idx += 1;
            start = idx;
        } else {
            idx += 1;
        }
    }
    if start < raw.len() {
        lines.push(&raw[start..]);
    }

    let mut blocks: Vec<&[&[u8]]> = Vec::new();
    let mut block_start: Option<usize> = None;
    for (line_idx, line) in lines.iter().enumerate() {
        if line.is_empty() {
            if let Some(begin) = block_start.take() {
                blocks.push(&lines[begin..line_idx]);
            }
        } else if block_start.is_none() {
            block_start = Some(line_idx);
        }
    }
    if let Some(begin) = block_start {
        blocks.push(&lines[begin..]);
    }

    if blocks.is_empty() {
        return Err(UpdaterError::TransportFailed("missing HTTP status line"));
    }

    let mut final_block: Option<(u16, &[&[u8]])> = None;
    for block in blocks {
        if final_block.is_some() {
            return Err(UpdaterError::TransportFailed(
                "unexpected extra HTTP header block",
            ));
        }
        let status = parse_status_line(block[0])?;
        if (100..200).contains(&status) {
            // Skip `1xx` interim responses (for example 100 Continue, 103 Early Hints).
            continue;
        }
        final_block = Some((status, &block[1..]));
    }

    let Some((status, header_lines)) = final_block else {
        return Err(UpdaterError::TransportFailed(
            "HTTP response contained only interim 1xx headers",
        ));
    };

    let mut location: Option<String> = None;
    let mut content_length: Option<u64> = None;

    for &line in header_lines {
        if matches!(line.first(), Some(b' ' | b'\t')) {
            return Err(UpdaterError::TransportFailed(
                "HTTP header line folding is disallowed",
            ));
        }
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            return Err(UpdaterError::TransportFailed(
                "malformed HTTP header without ':'",
            ));
        };
        let name_bytes = &line[..colon];
        if name_bytes.is_empty() || !name_bytes.iter().all(|&b| is_http_token_byte(b)) {
            return Err(UpdaterError::TransportFailed("invalid HTTP header name"));
        }
        let value_bytes = trim_ows(&line[colon + 1..]);
        if value_bytes
            .iter()
            .any(|&b| (b < 0x20 && b != b'\t') || b == 0x7F)
        {
            return Err(UpdaterError::TransportFailed(
                "HTTP header value contains control byte",
            ));
        }

        if name_bytes.eq_ignore_ascii_case(b"location") {
            if location.is_some() {
                return Err(UpdaterError::RedirectDisallowed(
                    "duplicate HTTP Location header",
                ));
            }
            let loc = std::str::from_utf8(value_bytes).map_err(|_| {
                UpdaterError::RedirectDisallowed("HTTP Location header is not valid UTF-8")
            })?;
            location = Some(loc.to_owned());
        } else if name_bytes.eq_ignore_ascii_case(b"content-length") {
            let text = std::str::from_utf8(value_bytes).map_err(|_| {
                UpdaterError::TransportFailed("invalid Content-Length header bytes")
            })?;
            if text.is_empty() || !text.bytes().all(|b| b.is_ascii_digit()) {
                return Err(UpdaterError::TransportFailed(
                    "invalid Content-Length header value",
                ));
            }
            let parsed = text.parse::<u64>().map_err(|_| {
                UpdaterError::TransportFailed("Content-Length header overflows u64")
            })?;
            if let Some(prev) = content_length
                && prev != parsed
            {
                return Err(UpdaterError::TransportFailed(
                    "conflicting duplicate Content-Length headers",
                ));
            }
            content_length = Some(parsed);
        }
    }

    Ok(HttpHead {
        status,
        location,
        content_length,
    })
}

fn parse_status_line(line: &[u8]) -> Result<u16, UpdaterError> {
    let Some(rest) = line.strip_prefix(b"HTTP/") else {
        return Err(UpdaterError::TransportFailed("invalid HTTP status line"));
    };
    let Some(sp) = rest.iter().position(|&b| b == b' ') else {
        return Err(UpdaterError::TransportFailed(
            "HTTP status line missing code",
        ));
    };
    let version = &rest[..sp];
    if version.is_empty()
        || !version.iter().all(|&b| b.is_ascii_digit() || b == b'.')
        || version.starts_with(b".")
        || version.ends_with(b".")
    {
        return Err(UpdaterError::TransportFailed("invalid HTTP version token"));
    }
    let after_sp = &rest[sp + 1..];
    if after_sp.len() < 3
        || !after_sp[0..3].iter().all(u8::is_ascii_digit)
        || (after_sp.len() > 3 && after_sp[3] != b' ')
    {
        return Err(UpdaterError::TransportFailed("invalid HTTP status code"));
    }
    let code = u16::from(after_sp[0] - b'0') * 100
        + u16::from(after_sp[1] - b'0') * 10
        + u16::from(after_sp[2] - b'0');
    if !(100..=599).contains(&code) {
        return Err(UpdaterError::TransportFailed(
            "HTTP status code out of range",
        ));
    }
    Ok(code)
}

const fn is_http_token_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric()
        || matches!(
            byte,
            b'!' | b'#'
                | b'$'
                | b'%'
                | b'&'
                | b'\''
                | b'*'
                | b'+'
                | b'-'
                | b'.'
                | b'^'
                | b'_'
                | b'`'
                | b'|'
                | b'~'
        )
}

fn trim_ows(mut slice: &[u8]) -> &[u8] {
    while let Some(&first) = slice.first() {
        if matches!(first, b' ' | b'\t') {
            slice = &slice[1..];
        } else {
            break;
        }
    }
    while let Some(&last) = slice.last() {
        if matches!(last, b' ' | b'\t') {
            slice = &slice[..slice.len() - 1];
        } else {
            break;
        }
    }
    slice
}

/// Validates and normalizes an `HTTPS_PROXY` / `https_proxy` value.
///
/// Only `https://` and `http://` schemes are allowed; control bytes, whitespace,
/// backslashes, fragments, and query strings are rejected. Never log the returned value.
#[must_use]
pub fn normalize_proxy_url(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_URL_BYTES || !raw.is_ascii() {
        return None;
    }
    if raw
        .bytes()
        .any(|b| b <= 0x20 || b == 0x7F || matches!(b, b'\\' | b'#' | b'?'))
    {
        return None;
    }
    let (scheme, rest) = if raw.len() > 8 && raw[..8].eq_ignore_ascii_case("https://") {
        ("https://", &raw[8..])
    } else if raw.len() > 7 && raw[..7].eq_ignore_ascii_case("http://") {
        ("http://", &raw[7..])
    } else {
        return None;
    };
    let authority = rest.split('/').next().unwrap_or("");
    let host_port = authority.rsplit('@').next().unwrap_or("");
    if host_port.is_empty() || host_port.starts_with(':') {
        return None;
    }
    Some(format!("{scheme}{rest}"))
}

/// Validates and normalizes a `NO_PROXY` / `no_proxy` comma-separated list.
#[must_use]
pub fn normalize_no_proxy(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.len() > MAX_URL_BYTES || !raw.is_ascii() {
        return None;
    }
    if raw.bytes().any(|b| b < 0x20 || b == 0x7F) {
        return None;
    }
    let mut parts = Vec::new();
    for entry in raw.split(',') {
        let trimmed = entry.trim_matches(|ch| ch == ' ' || ch == '\t');
        if trimmed.is_empty() {
            continue;
        }
        if !trimmed.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(b, b'.' | b'-' | b'_' | b':' | b'/' | b'*' | b'[' | b']')
        }) {
            return None;
        }
        parts.push(trimmed);
    }
    if parts.is_empty() {
        return None;
    }
    Some(parts.join(","))
}

#[cfg(unix)]
const DEFAULT_CURL_PATH: &str = "/usr/bin/curl";
#[cfg(unix)]
const CURL_POLL_INTERVAL: Duration = Duration::from_millis(10);
#[cfg(unix)]
const CURL_READ_CHUNK_BYTES: usize = 32 * 1024;
#[cfg(unix)]
const CURL_TIMEOUT_EXIT_CODE: i32 = 28;
#[cfg(unix)]
const REDIRECT_BODY_GRACE_BYTES: usize = 16 * 1024;

/// Hardened Unix HTTPS transport invoking `/usr/bin/curl` with fixed arguments,
/// cleared environment, private `0600` `-D` header dump, and per-hop redirect allowlisting.
#[cfg(unix)]
#[derive(Clone, Debug)]
pub struct CurlTransport {
    binary: PathBuf,
    verify_binary: bool,
    in_flatpak: bool,
    user_agent_version: String,
    #[cfg(any(test, feature = "test-support"))]
    proxy_override: Option<(Option<String>, Option<String>)>,
}

#[cfg(unix)]
impl CurlTransport {
    /// Creates a production transport pointing strictly to `/usr/bin/curl`.
    #[must_use]
    pub fn new(user_agent_version: String, in_flatpak: bool) -> Self {
        Self {
            binary: PathBuf::from(DEFAULT_CURL_PATH),
            verify_binary: true,
            in_flatpak,
            user_agent_version: sanitize_ua_version(&user_agent_version),
            #[cfg(any(test, feature = "test-support"))]
            proxy_override: None,
        }
    }

    /// Creates a transport targeting a custom mock executable path (tests / `test-support` only).
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_binary(binary: PathBuf, user_agent_version: String) -> Self {
        Self {
            binary,
            verify_binary: false,
            in_flatpak: false,
            user_agent_version: sanitize_ua_version(&user_agent_version),
            proxy_override: None,
        }
    }

    /// Overrides proxy environment inputs without mutating process environment variables.
    #[cfg(any(test, feature = "test-support"))]
    #[must_use]
    pub fn with_proxy_env(mut self, https_proxy: Option<String>, no_proxy: Option<String>) -> Self {
        self.proxy_override = Some((https_proxy, no_proxy));
        self
    }

    fn resolve_proxy_env(&self) -> (Option<String>, Option<String>) {
        #[cfg(any(test, feature = "test-support"))]
        if let Some((ref proxy, ref no_proxy)) = self.proxy_override {
            return (
                proxy.as_deref().and_then(normalize_proxy_url),
                no_proxy.as_deref().and_then(normalize_no_proxy),
            );
        }

        let https_proxy = read_normalized_env("HTTPS_PROXY", normalize_proxy_url)
            .or_else(|| read_normalized_env("https_proxy", normalize_proxy_url));
        let no_proxy = read_normalized_env("NO_PROXY", normalize_no_proxy)
            .or_else(|| read_normalized_env("no_proxy", normalize_no_proxy));
        (https_proxy, no_proxy)
    }

    fn ensure_binary_safe(&self) -> Result<(), UpdaterError> {
        if self.verify_binary {
            verify_system_tool(&self.binary, self.in_flatpak)
        } else {
            Ok(())
        }
    }

    fn execute_with_redirects(
        &self,
        url: &str,
        kind: RequestKind,
        timeout_secs: u64,
        cancel: &AtomicBool,
        sink: &mut BodySink<'_, '_>,
    ) -> Result<u64, UpdaterError> {
        self.ensure_binary_safe()?;
        validate_request_url(kind, url)?;

        let (https_proxy, no_proxy) = self.resolve_proxy_env();
        let overall_timeout = Duration::from_secs(timeout_secs.max(1));
        let deadline = Instant::now() + overall_timeout;

        let mut current_url = url.to_owned();
        let mut current_kind = kind;
        let mut hops = 0usize;

        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(UpdaterError::Cancelled);
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err(UpdaterError::Timeout("HTTPS update request timed out"));
            }
            let hop_timeout_secs = remaining.as_secs().max(1);

            sink.reset()?;
            let stream_cap = sink.stream_cap_for(current_kind);
            let hop = self.run_single_hop(
                &current_url,
                hop_timeout_secs,
                deadline,
                https_proxy.as_deref(),
                no_proxy.as_deref(),
                stream_cap,
                cancel,
                sink,
            )?;

            let is_redirect = matches!(hop.head.status, 301 | 302 | 303 | 307 | 308);
            if is_redirect {
                if hops >= MAX_REDIRECTS {
                    return Err(UpdaterError::TooManyRedirects);
                }
                let Some(location) = hop.head.location.as_deref() else {
                    return Err(UpdaterError::RedirectDisallowed(
                        "HTTP redirect missing Location header",
                    ));
                };
                validate_redirect(current_kind, location)?;
                current_url = location.to_owned();
                current_kind = RequestKind::PayloadRedirect;
                hops += 1;
                continue;
            }

            if hop.head.status != 200 {
                return Err(UpdaterError::HttpStatus(hop.head.status));
            }
            if !hop.exit_ok {
                if hop.exit_code == Some(CURL_TIMEOUT_EXIT_CODE) {
                    return Err(UpdaterError::Timeout("curl timed out during transfer"));
                }
                return Err(UpdaterError::TransportFailed(
                    "curl exited with an error before completing transfer",
                ));
            }
            if hop.bytes_written > sink.terminal_max_bytes() {
                return Err(UpdaterError::SizeCapExceeded(
                    "HTTP response body exceeded size cap",
                ));
            }
            return Ok(hop.bytes_written);
        }
    }

    #[expect(clippy::too_many_arguments)]
    fn run_single_hop(
        &self,
        url: &str,
        hop_timeout_secs: u64,
        deadline: Instant,
        https_proxy: Option<&str>,
        no_proxy: Option<&str>,
        stream_cap: u64,
        cancel: &AtomicBool,
        sink: &mut BodySink<'_, '_>,
    ) -> Result<HopResult, UpdaterError> {
        let header_guard = PrivateHeaderFile::create()?;

        let mut cmd = Command::new(&self.binary);
        cmd.env_clear()
            .env("LC_ALL", "C")
            .env("TZ", "UTC")
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);

        if let Some(proxy) = https_proxy {
            cmd.env("HTTPS_PROXY", proxy);
        }
        if let Some(bypass) = no_proxy {
            cmd.env("NO_PROXY", bypass);
        }

        // Fixed argument list starting with `-q` FIRST to disable `~/.curlrc`.
        cmd.arg("-q")
            .arg("-g")
            .args(["--proto", "=https"])
            .args(["--proto-redir", "=https"])
            .args(["--proto-default", "https"])
            .arg("--tlsv1.2")
            .arg("--no-netrc")
            .args(["--max-redirs", "0"])
            .arg("--path-as-is")
            .arg("--suppress-connect-headers")
            .arg("--silent")
            .arg("--show-error")
            .args(["--connect-timeout", &CONNECT_TIMEOUT_SECS.to_string()])
            .args(["--max-time", &hop_timeout_secs.to_string()])
            .args([
                "--user-agent",
                &format!("GitTurtle/{}", self.user_agent_version),
            ])
            .arg("-D")
            .arg(header_guard.file_path());

        if https_proxy.is_some_and(|p| p.starts_with("https://")) {
            cmd.arg("--proxy-tlsv1.2");
        }
        cmd.arg("--").arg(url);

        let child = cmd
            .spawn()
            .map_err(|_| UpdaterError::TransportUnavailable("failed to spawn curl"))?;
        let mut child_guard = CurlChildGuard::new(child);
        let mut stdout_pipe =
            child_guard
                .child
                .stdout
                .take()
                .ok_or(UpdaterError::TransportFailed(
                    "curl stdout pipe unavailable",
                ))?;
        let stderr_pipe = child_guard
            .child
            .stderr
            .take()
            .ok_or(UpdaterError::TransportFailed(
                "curl stderr pipe unavailable",
            ))?;

        // Set non-blocking mode on stdout so cancellation and deadlines preempt stalled streams.
        let fl = rustix::fs::fcntl_getfl(&stdout_pipe)
            .map_err(|_| UpdaterError::TransportFailed("failed querying curl stdout flags"))?;
        rustix::fs::fcntl_setfl(&stdout_pipe, fl | rustix::fs::OFlags::NONBLOCK).map_err(|_| {
            UpdaterError::TransportFailed("failed setting non-blocking curl stdout")
        })?;

        // Drain and discard stderr so curl never blocks writing diagnostics and never leaks secrets.
        child_guard.stderr_handle = Some(thread::spawn(move || {
            let mut pipe = stderr_pipe;
            let mut discard = [0u8; 4_096];
            loop {
                match pipe.read(&mut discard) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }));

        let mut written = 0u64;
        let mut buf = [0u8; CURL_READ_CHUNK_BYTES];
        let mut eof = false;

        while !eof {
            if cancel.load(Ordering::Relaxed) {
                return Err(UpdaterError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(UpdaterError::Timeout("curl transfer timed out"));
            }
            match stdout_pipe.read(&mut buf) {
                Ok(0) => eof = true,
                Ok(n) => {
                    written = written.saturating_add(n as u64);
                    if written > stream_cap {
                        return Err(UpdaterError::SizeCapExceeded(
                            "HTTP response body exceeded size cap",
                        ));
                    }
                    sink.write_chunk(&buf[..n])?;
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
                    thread::sleep(CURL_POLL_INTERVAL);
                }
                Err(_) => {
                    return Err(UpdaterError::TransportFailed("failed reading curl stdout"));
                }
            }
        }

        let status = loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(UpdaterError::Cancelled);
            }
            match child_guard.child.try_wait() {
                Ok(Some(st)) => break st,
                Ok(None) => {
                    if Instant::now() >= deadline {
                        return Err(UpdaterError::Timeout("curl process exit timed out"));
                    }
                    thread::sleep(CURL_POLL_INTERVAL);
                }
                Err(_) => {
                    return Err(UpdaterError::TransportFailed("failed waiting for curl"));
                }
            }
        };

        child_guard.finish_reaped();

        let header_bytes = header_guard.read_capped(MAX_HEADER_DUMP_BYTES)?;
        if header_bytes.is_empty() {
            if status.code() == Some(CURL_TIMEOUT_EXIT_CODE) {
                return Err(UpdaterError::Timeout("curl request timed out"));
            }
            return Err(UpdaterError::TransportFailed(
                "curl did not receive HTTP response headers",
            ));
        }

        let head = parse_http_headers(&header_bytes)?;
        Ok(HopResult {
            head,
            exit_ok: status.success(),
            exit_code: status.code(),
            bytes_written: written,
        })
    }
}

#[cfg(unix)]
impl HttpTransport for CurlTransport {
    fn fetch_bytes(
        &self,
        url: &str,
        kind: RequestKind,
        max_bytes: usize,
        timeout_secs: u64,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, UpdaterError> {
        let mut buffer = Vec::new();
        let mut sink = BodySink::Memory {
            buf: &mut buffer,
            max_bytes,
        };
        let _ = self.execute_with_redirects(url, kind, timeout_secs, cancel, &mut sink)?;
        Ok(buffer)
    }

    fn download_to_file(
        &self,
        url: &str,
        kind: RequestKind,
        dest: &mut std::fs::File,
        expected_size: u64,
        timeout_secs: u64,
        cancel: &AtomicBool,
        on_progress: Option<ProgressCallback<'_>>,
    ) -> Result<u64, UpdaterError> {
        if expected_size == 0 || expected_size > MAX_ARCHIVE_BYTES {
            return Err(UpdaterError::SizeCapExceeded(
                "expected payload size is zero or exceeds 128 MiB limit",
            ));
        }
        let mut sink = BodySink::File {
            file: dest,
            expected_size,
            written: 0,
            on_progress,
        };
        let written = self.execute_with_redirects(url, kind, timeout_secs, cancel, &mut sink)?;
        if written != expected_size {
            return Err(UpdaterError::TransportFailed(
                "downloaded payload byte count does not match signed manifest size",
            ));
        }
        Ok(written)
    }
}

#[cfg(unix)]
struct CurlChildGuard {
    child: Child,
    pgid: Option<rustix::process::Pid>,
    stderr_handle: Option<thread::JoinHandle<()>>,
    reaped: bool,
}

#[cfg(unix)]
impl CurlChildGuard {
    fn new(child: Child) -> Self {
        let pgid = child_pgid(&child);
        Self {
            child,
            pgid,
            stderr_handle: None,
            reaped: false,
        }
    }

    fn finish_reaped(mut self) {
        self.reaped = true;
        if let Some(pid) = self.pgid {
            let _ = rustix::process::kill_process_group(pid, rustix::process::Signal::KILL);
        }
        if let Some(handle) = self.stderr_handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(unix)]
impl Drop for CurlChildGuard {
    fn drop(&mut self) {
        if !self.reaped {
            kill_group_and_reap(self.pgid, &mut self.child);
        }
        if let Some(handle) = self.stderr_handle.take() {
            let _ = handle.join();
        }
    }
}

#[cfg(unix)]
struct HopResult {
    head: HttpHead,
    exit_ok: bool,
    exit_code: Option<i32>,
    bytes_written: u64,
}

#[cfg(unix)]
enum BodySink<'f, 'p> {
    Memory {
        buf: &'f mut Vec<u8>,
        max_bytes: usize,
    },
    File {
        file: &'f mut std::fs::File,
        expected_size: u64,
        written: u64,
        on_progress: Option<ProgressCallback<'p>>,
    },
}

#[cfg(unix)]
impl BodySink<'_, '_> {
    fn reset(&mut self) -> Result<(), UpdaterError> {
        match self {
            Self::Memory { buf, .. } => {
                buf.clear();
                Ok(())
            }
            Self::File { file, written, .. } => {
                *written = 0;
                file.set_len(0)
                    .map_err(|_| UpdaterError::Io("failed truncating download staging file"))?;
                file.seek(SeekFrom::Start(0))
                    .map_err(|_| UpdaterError::Io("failed rewinding download staging file"))?;
                Ok(())
            }
        }
    }

    fn stream_cap_for(&self, kind: RequestKind) -> u64 {
        let base = self.terminal_max_bytes();
        // Allow small HTML redirect bodies on payload requests that may exceed a tiny
        // `.minisig` 4 KiB terminal cap; terminal HTTP 200 still enforces `terminal_max_bytes()`.
        if matches!(
            kind,
            RequestKind::PayloadInitial | RequestKind::PayloadRedirect
        ) {
            base.max(REDIRECT_BODY_GRACE_BYTES as u64)
        } else {
            base
        }
    }

    fn terminal_max_bytes(&self) -> u64 {
        match self {
            Self::Memory { max_bytes, .. } => *max_bytes as u64,
            Self::File { expected_size, .. } => *expected_size,
        }
    }

    fn write_chunk(&mut self, chunk: &[u8]) -> Result<(), UpdaterError> {
        match self {
            Self::Memory { buf, .. } => {
                buf.extend_from_slice(chunk);
                Ok(())
            }
            Self::File {
                file,
                expected_size,
                written,
                on_progress,
            } => {
                file.write_all(chunk)
                    .map_err(|_| UpdaterError::Io("failed writing downloaded payload bytes"))?;
                *written = written.saturating_add(chunk.len() as u64);
                if let Some(cb) = on_progress.as_deref_mut() {
                    cb(*written, Some(*expected_size));
                }
                Ok(())
            }
        }
    }
}

#[cfg(unix)]
struct PrivateHeaderFile {
    parent_fd: rustix::fd::OwnedFd,
    dir_name: String,
    dir_fd: rustix::fd::OwnedFd,
    file_path: PathBuf,
}

#[cfg(unix)]
impl PrivateHeaderFile {
    fn create() -> Result<Self, UpdaterError> {
        use rustix::fs::{CWD, FileType, Mode, OFlags, fstat, mkdirat, openat, unlinkat};
        use rustix::io::Errno;

        let tmp_root = std::env::temp_dir();
        let parent_fd = openat(
            CWD,
            &tmp_root,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::Io("failed opening system temporary directory"))?;

        let mode_0700 = Mode::RUSR | Mode::WUSR | Mode::XUSR;
        let mode_0600 = Mode::RUSR | Mode::WUSR;
        let euid = rustix::process::geteuid().as_raw();

        for _ in 0..8 {
            let mut rnd = [0u8; 8];
            getrandom::fill(&mut rnd)
                .map_err(|_| UpdaterError::Io("failed generating random temp directory suffix"))?;
            let dir_name = format!(".gitturtle-curl-{}", encode_hex_lower(&rnd));
            match mkdirat(&parent_fd, &dir_name, mode_0700) {
                Ok(()) => {}
                Err(Errno::EXIST) => continue,
                Err(_) => {
                    return Err(UpdaterError::Io(
                        "failed creating private curl header directory",
                    ));
                }
            }

            let Ok(dir_fd) = openat(
                &parent_fd,
                &dir_name,
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            ) else {
                let _ = unlinkat(&parent_fd, &dir_name, rustix::fs::AtFlags::REMOVEDIR);
                return Err(UpdaterError::UnsafePath(
                    "private curl header directory could not be opened safely",
                ));
            };

            let Ok(st) = fstat(&dir_fd) else {
                let _ = unlinkat(&parent_fd, &dir_name, rustix::fs::AtFlags::REMOVEDIR);
                return Err(UpdaterError::Io(
                    "failed stating private curl header directory",
                ));
            };
            if FileType::from_raw_mode(st.st_mode) != FileType::Directory
                || st.st_uid != euid
                || (st.st_mode & 0o077) != 0
            {
                let _ = unlinkat(&parent_fd, &dir_name, rustix::fs::AtFlags::REMOVEDIR);
                return Err(UpdaterError::UnsafePath(
                    "private curl header directory permissions are unsafe",
                ));
            }

            if openat(
                &dir_fd,
                "headers",
                OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                mode_0600,
            )
            .is_err()
            {
                let _ = unlinkat(&parent_fd, &dir_name, rustix::fs::AtFlags::REMOVEDIR);
                return Err(UpdaterError::Io("failed creating private curl header file"));
            }

            let file_path = tmp_root.join(&dir_name).join("headers");
            return Ok(Self {
                parent_fd,
                dir_name,
                dir_fd,
                file_path,
            });
        }

        Err(UpdaterError::Io(
            "exhausted retries creating private curl header directory",
        ))
    }

    fn file_path(&self) -> &std::path::Path {
        &self.file_path
    }

    fn read_capped(&self, limit: usize) -> Result<Vec<u8>, UpdaterError> {
        use rustix::fs::{FileType, Mode, OFlags, fstat, openat};

        let fd = openat(
            &self.dir_fd,
            "headers",
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::TransportFailed("failed opening curl header dump"))?;
        let st = fstat(&fd)
            .map_err(|_| UpdaterError::TransportFailed("failed stating curl header dump"))?;
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
            return Err(UpdaterError::UnsafePath(
                "curl header dump is not a regular file",
            ));
        }
        let mut file = std::fs::File::from(fd);
        let mut out = Vec::new();
        let mut buf = [0u8; 4_096];
        loop {
            match file.read(&mut buf) {
                Ok(0) => return Ok(out),
                Ok(n) => {
                    if out.len().saturating_add(n) > limit {
                        return Err(UpdaterError::SizeCapExceeded(
                            "HTTP response header dump exceeds 32 KiB limit",
                        ));
                    }
                    out.extend_from_slice(&buf[..n]);
                }
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(_) => {
                    return Err(UpdaterError::TransportFailed(
                        "failed reading curl header dump",
                    ));
                }
            }
        }
    }
}

#[cfg(unix)]
impl Drop for PrivateHeaderFile {
    fn drop(&mut self) {
        use rustix::fs::{AtFlags, unlinkat};
        let _ = unlinkat(&self.dir_fd, "headers", AtFlags::empty());
        let _ = unlinkat(&self.parent_fd, &self.dir_name, AtFlags::REMOVEDIR);
    }
}

#[cfg(unix)]
fn read_normalized_env(name: &str, normalize: fn(&str) -> Option<String>) -> Option<String> {
    let raw = std::env::var_os(name)?;
    let text = raw.to_str()?;
    normalize(text)
}

#[cfg(unix)]
fn sanitize_ua_version(version: &str) -> String {
    let filtered: String = version
        .chars()
        .filter(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'))
        .take(64)
        .collect();
    if filtered.is_empty() {
        "0.0.0".to_owned()
    } else {
        filtered
    }
}
