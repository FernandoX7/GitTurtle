#!/usr/bin/env python3
"""Fail-closed offline update signing, feed generation, and public-key verification.

Supports GitTurtle's split Phase 5 auto-updater design (ADR 0005 / docs/updater.md):
- macOS (`aarch64-apple-darwin`): Sparkle 2.10.1 signed `appcast.xml` (trailing
  `<!-- sparkle-signatures: ... -->` comment), signed post-staple notarized `.zip`
  enclosure (strictly AFTER `stapler staple` and appending `build-info.json`),
  optional `.delta` patches (v0.1.1+), and CSP-hardened signed HTML release notes.
- Linux (`x86_64-unknown-linux-gnu` + `aarch64-unknown-linux-gnu`): strict JSON
  `linux.json` manifest + prehashed BLAKE2b (`ED`, never legacy `Ed`) detached
  `minisign` signatures for `linux.json` and both `.tar.gz` archives with exact
  canonical trusted-comment byte binding and identical `keynum` enforcement.

Security properties:
- Production signing uses only pinned external `sign_update` (Sparkle 2.10.1) or
  `minisign` (2.0.0) binaries with stripped subprocess environments and zero
  subprocess stdout/stderr echo on failure (upstream `sign_update` prints bad
  base64 inputs on error, so keys are strictly pre-validated before spawning).
- Private keys/passphrases are never passed on CLI arguments, logged, or placed
  in reports. Any temporary secret file lives inside a `0700` directory under
  `/private/tmp` (when present) created with `O_CREAT | O_EXCL | O_NOFOLLOW` at
  mode `0600` and best-effort shredded (random + zeros + fsync + truncate +
  unlink) inside a signal-guarded `finally` block (including `SIGINT`/`SIGTERM`).
  (On copy-on-write filesystems such as APFS/SSDs, userspace overwrite is
  defense-in-depth alongside disposable runners and `0700` directories.)
- Every generated signature is independently self-verified against ONLY the
  committed public key(s) via pure-stdlib RFC 8032 `_ed25519` before outputs are
  published or exit code 0 is returned.
"""
from __future__ import annotations

import argparse
import base64
import binascii
from contextlib import contextmanager
from dataclasses import dataclass
from datetime import datetime, timezone
from email.utils import format_datetime, parsedate_to_datetime
import gzip
import hashlib
from html import escape as html_escape
from html.parser import HTMLParser
import importlib.util
import ipaddress
import json
import os
from pathlib import Path, PurePosixPath
import plistlib
import re
import selectors
import shutil
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.parse
import xml.parsers.expat
from xml.sax.saxutils import escape as xml_escape, quoteattr as xml_quoteattr
import zipfile

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[1]
DEFAULT_CONFIG = SCRIPT_DIR / "updater-config.json"


def _load_sibling(name: str, filename: str):
    if name in sys.modules:
        return sys.modules[name]
    path = SCRIPT_DIR / filename
    if not path.is_file():
        raise RuntimeError(f"Required release helper module is missing: {path}")
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load release helper module: {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


ed25519 = _load_sibling("gitturtle_release_ed25519", "_ed25519.py")
macos_bundle = _load_sibling("gitturtle_macos_bundle", "macos_bundle.py")

APP_ID = "com.gitturtle.GitTurtle"
CHANNEL = "stable"
REPOSITORY = "FernandoX7/GitTurtle"
WEBSITE_HOST = "gitturtle.com"
GITHUB_HOST = "github.com"
MAC_TARGET = "aarch64-apple-darwin"
LINUX_TARGETS = ("x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu")
LINUX_ARCH_LABELS = {
    "x86_64-unknown-linux-gnu": "linux-x86_64",
    "aarch64-unknown-linux-gnu": "linux-aarch64",
}
ELF_MACHINES = {
    "x86_64-unknown-linux-gnu": 62,
    "aarch64-unknown-linux-gnu": 183,
}
SPARKLE_NS = "http://www.andymatuschak.org/xml-namespaces/sparkle"
MIN_MACOS_VERSION = "12.0"

# Byte & protocol caps (docs/updater.md Section 4).
MAX_MANIFEST_BYTES = 256 * 1024
MAX_MINISIG_BYTES = 4 * 1024
MAX_NOTES_HTML_BYTES = 128 * 1024
MAX_DELTA_BYTES = 64 * 1024 * 1024
MAX_ARCHIVE_BYTES = 128 * 1024 * 1024
MAX_URL_BYTES = 4096
MAX_SUMMARY_BYTES = 1024
MAX_DELTAS_PER_ITEM = 3
MAX_APPCAST_ITEMS = 200
MAX_TOOL_OUTPUT = 256 * 1024
MAX_TAR_ENTRIES = 4000
MAX_TAR_EXPANDED = 512 * 1024 * 1024
MAX_SECRET_ENV_BYTES = 16 * 1024
MAX_PASSWORD_BYTES = 4096
MINISIGN_SECKEY_BYTES = 158
MINISIGN_PUBKEY_BYTES = 42
MINISIGN_SIG_BYTES = 74
DEFAULT_TOOL_TIMEOUT = 120
HASH_CHUNK_BYTES = 1024 * 1024

EXPECTED_NOTES_CSP = "default-src 'none'; style-src 'unsafe-inline'"
SPARKLE_SIG_PREFIX = b"<!-- sparkle-signatures:\n"
SPARKLE_SIG_SUFFIX = b"-->"

SEMVER_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
BUILD_RE = re.compile(r"^[1-9][0-9]{0,18}$")
COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
RFC3339_UTC_RE = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")
ASSET_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9._-]{0,199}$")
DELTA_NAME_RE = re.compile(r"^GitTurtle-[A-Za-z0-9._-]{1,180}\.delta$")
LOCALE_LIST_RE = re.compile(r"^[A-Za-z0-9_-]+(?:,[A-Za-z0-9_-]+)*$")
HOST_RE = re.compile(r"^[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?(?:\.[a-z0-9](?:[a-z0-9-]{0,61}[a-z0-9])?)*$")
FORBIDDEN_PERCENT_RE = re.compile(r"%2[ef]|%5c", re.IGNORECASE)
CSS_DANGEROUS_RE = re.compile(
    r"url\s*\(|@import|expression\s*\(|-moz-binding|behavior\s*:|javascript\s*:|data\s*:|"
    r"(?:-webkit-)?image-set\s*\(|\bimage\s*\(|\bsrc\s*\(|https?\s*:|\\",
    re.IGNORECASE,
)
_NON_LF_LINE_SEPARATORS = frozenset("\r\x0b\x0c\x1c\x1d\x1e\x85\u2028\u2029")
VOID_NOTES_TAGS = frozenset({"meta", "br", "hr"})
HEAD_ALLOWED_TAGS = frozenset({"meta", "title", "style"})

# Forbidden Unicode bidi controls (docs/updater.md Section 3.2).
BIDI_CODEPOINTS = frozenset({
    0x061C,
    0x200E,
    0x200F,
    *range(0x202A, 0x202F),
    *range(0x2066, 0x206A),
})

ALLOWED_NOTES_TAGS = frozenset({
    "html", "head", "meta", "title", "style", "body", "main", "article",
    "section", "header", "h1", "h2", "h3", "h4", "p", "ul", "ol", "li",
    "code", "pre", "strong", "em", "b", "i", "br", "hr", "a", "span",
    "div", "dl", "dt", "dd", "blockquote", "small",
})
FORBIDDEN_ATTR_NAMES = frozenset({
    "src", "srcdoc", "srcset", "action", "formaction", "poster", "data",
    "ping", "xlink:href", "background", "dynsrc", "lowsrc", "xmlns",
})
ALLOWED_ATTRS_BY_TAG = {
    "html": frozenset({"lang"}),
    "meta": frozenset({"charset", "http-equiv", "content", "name"}),
    "a": frozenset({"href", "rel"}),
    "style": frozenset(),
}
GLOBAL_ALLOWED_ATTRS = frozenset({"class", "id", "style", "title"})


class FeedError(ValueError):
    """Safe, sanitized error; never embeds private keys, passwords, or child output."""


class FeedCancelled(FeedError):
    """Raised on SIGINT/SIGTERM so signal-guarded secret shredding always completes."""


@dataclass(frozen=True)
class DeltaInput:
    path: Path
    from_build: int
    sparkle_executable_size: int
    sparkle_locales: str


@dataclass(frozen=True)
class ParsedDelta:
    url: str
    from_build: int
    sparkle_executable_size: int
    sparkle_locales: str
    length: int
    ed_signature: str


@dataclass(frozen=True)
class ParsedAppcastItem:
    title: str
    pub_date: str
    build: int
    version: str
    minimum_system_version: str
    release_notes_url: str
    release_notes_signature: str
    release_notes_length: int
    enclosure_url: str
    enclosure_length: int
    enclosure_signature: str
    deltas: tuple[ParsedDelta, ...] = ()


# ---------------------------------------------------------------------------
# Strict primitive / JSON / base64 / URL / text validators
# ---------------------------------------------------------------------------

def unique_json_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise FeedError(f"Duplicate JSON key: {key}")
        result[key] = value
    return result


def loads_strict_json(raw: bytes, label: str, *, limit: int = MAX_MANIFEST_BYTES) -> dict[str, object]:
    if len(raw) > limit:
        raise FeedError(f"{label} exceeds size cap")
    try:
        text = raw.decode("utf-8", errors="strict")
        value = json.loads(text, object_pairs_hook=unique_json_object)
    except (UnicodeDecodeError, ValueError) as error:
        if isinstance(error, FeedError):
            raise
        raise FeedError(f"Invalid {label} JSON") from None
    if not isinstance(value, dict):
        raise FeedError(f"{label} must be a JSON object")
    return value


def _split_lf_strict(text: str, label: str, *, allow_trailing_lf: bool = True) -> list[str]:
    """Split strictly on ASCII LF (`\\n`), forbidding CR and non-LF Unicode/C0 line breaks."""
    if "\x00" in text or any(ch in _NON_LF_LINE_SEPARATORS for ch in text):
        raise FeedError(f"{label} contains forbidden CR or non-LF line separator")
    if allow_trailing_lf and text.endswith("\n"):
        text = text[:-1]
    return text.split("\n")


def _open_regular_readonly(path: Path, label: str) -> tuple[int, os.stat_result]:
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    try:
        fd = os.open(path, flags)
    except OSError:
        raise FeedError(f"{label} is missing, symlinked, or unreadable") from None
    try:
        info = os.fstat(fd)
    except OSError:
        os.close(fd)
        raise FeedError(f"{label} could not be stated") from None
    if not stat.S_ISREG(info.st_mode):
        os.close(fd)
        raise FeedError(f"{label} must be a regular file (symlinks/special files rejected)")
    return fd, info


def read_regular_file(path: Path, limit: int, label: str) -> bytes:
    fd, info = _open_regular_readonly(path, label)
    try:
        if info.st_size > limit:
            raise FeedError(f"{label} exceeds size cap")
        with os.fdopen(fd, "rb", closefd=False) as stream:
            data = stream.read(limit + 1)
    finally:
        os.close(fd)
    if len(data) > limit:
        raise FeedError(f"{label} exceeds size cap")
    return data


def _is_darwin_root_alias(component: Path) -> bool:
    if sys.platform != "darwin":
        return False
    expected = {"/tmp": "private/tmp", "/var": "private/var"}.get(str(component))
    if expected is None:
        return False
    try:
        return os.readlink(component) == expected
    except OSError:
        return False


def no_symlink_components(path: Path, label: str, *, allow_root_alias_leaf: bool = False) -> None:
    if not path.is_absolute():
        path = Path(os.getcwd()) / path
    if ".." in path.parts:
        # Check every prefix prior to lexical normalization so `symlink/..` cannot slip past.
        cursor = Path(path.anchor) if path.anchor else Path("/")
        for part in path.parts[1:]:
            if part == ".":
                continue
            if part == "..":
                cursor = cursor.parent
                continue
            cursor = cursor / part
            if cursor.is_symlink() and not _is_darwin_root_alias(cursor):
                raise FeedError(f"{label} contains a symlinked path component")
    if path.is_symlink() and not (allow_root_alias_leaf and _is_darwin_root_alias(path)):
        raise FeedError(f"{label} contains a symlinked path component")
    for component in path.parents:
        if component.is_symlink() and not _is_darwin_root_alias(component):
            raise FeedError(f"{label} contains a symlinked path component")


def stream_file_hashes(path: Path, *, max_bytes: int, label: str) -> tuple[int, str, bytes]:
    """Single-pass regular-file size + SHA-256 hex + BLAKE2b-512 digest via `O_NOFOLLOW`."""
    fd, info = _open_regular_readonly(path, label)
    sha256 = hashlib.sha256()
    blake = hashlib.blake2b(digest_size=64)
    total = 0
    try:
        if info.st_size < 1 or info.st_size > max_bytes:
            raise FeedError(f"{label} is empty or exceeds size cap")
        with os.fdopen(fd, "rb", closefd=False) as stream:
            while chunk := stream.read(HASH_CHUNK_BYTES):
                total += len(chunk)
                if total > max_bytes:
                    raise FeedError(f"{label} exceeds size cap")
                sha256.update(chunk)
                blake.update(chunk)
    finally:
        os.close(fd)
    if total < 1:
        raise FeedError(f"{label} is empty")
    return total, sha256.hexdigest(), blake.digest()


def decode_canonical_b64(text: str, expected_len: int, label: str) -> bytes:
    if not isinstance(text, str) or not text or not text.isascii():
        raise FeedError(f"Invalid base64 {label}")
    if any(ch.isspace() for ch in text):
        raise FeedError(f"Whitespace is forbidden in base64 {label}")
    try:
        raw = base64.b64decode(text.encode("ascii"), validate=True)
    except (binascii.Error, ValueError):
        raise FeedError(f"Malformed base64 {label}") from None
    if len(raw) != expected_len or base64.b64encode(raw).decode("ascii") != text:
        raise FeedError(f"Non-canonical or wrong-length base64 {label}")
    return raw


def parse_semver(version: str) -> tuple[int, int, int]:
    if not isinstance(version, str):
        raise FeedError("Version must be a string")
    match = SEMVER_RE.fullmatch(version)
    if match is None:
        raise FeedError("Version must be exact numeric major.minor.patch without leading zeros")
    return (int(match.group(1)), int(match.group(2)), int(match.group(3)))


def parse_build_number(value: object) -> int:
    if isinstance(value, bool):
        raise FeedError("Build number must be a positive integer")
    if isinstance(value, int):
        if value < 1 or value > 9_999_999_999_999_999_999:
            raise FeedError("Build number must be a positive integer")
        return value
    if isinstance(value, str):
        if not BUILD_RE.fullmatch(value):
            raise FeedError("Build number must be a positive decimal integer without leading zeros")
        return int(value)
    raise FeedError("Build number must be a positive integer")


def validate_commit(commit: str) -> str:
    if not isinstance(commit, str) or not COMMIT_RE.fullmatch(commit):
        raise FeedError("Source revision must be 40 lowercase hex digits")
    return commit


def validate_sha256(value: str, label: str = "SHA-256") -> str:
    if not isinstance(value, str) or not SHA256_RE.fullmatch(value):
        raise FeedError(f"Invalid {label} digest")
    return value


def parse_rfc3339_utc(value: str) -> datetime:
    if not isinstance(value, str) or not RFC3339_UTC_RE.fullmatch(value):
        raise FeedError("published_at must use UTC RFC 3339 format YYYY-MM-DDTHH:MM:SSZ")
    try:
        return datetime.strptime(value, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError:
        raise FeedError("published_at is not a valid calendar timestamp") from None


def format_rfc2822_utc(moment: datetime) -> str:
    utc = moment.astimezone(timezone.utc)
    return format_datetime(utc, usegmt=False).replace("-0000", "+0000")


def validate_rfc2822_utc(value: str) -> str:
    if not isinstance(value, str) or not value.isascii() or len(value) > 64:
        raise FeedError("Invalid appcast pubDate")
    if any(ord(ch) < 32 or ord(ch) == 127 for ch in value):
        raise FeedError("Control character in appcast pubDate")
    try:
        parsed = parsedate_to_datetime(value)
    except (TypeError, ValueError):
        raise FeedError("Invalid appcast pubDate") from None
    if parsed.tzinfo is None:
        raise FeedError("Appcast pubDate must include timezone")
    return value


def validate_plain_text(text: str, *, max_bytes: int, label: str, allow_newlines: bool = False) -> str:
    if not isinstance(text, str) or not text.strip():
        raise FeedError(f"{label} must be a non-empty string")
    encoded = text.encode("utf-8", errors="strict")
    if len(encoded) > max_bytes:
        raise FeedError(f"{label} exceeds {max_bytes}-byte limit")
    for ch in text:
        code = ord(ch)
        if allow_newlines and ch in ("\n", "\r", "\t"):
            continue
        if code <= 0x1F or 0x7F <= code <= 0x9F or code in BIDI_CODEPOINTS:
            raise FeedError(f"{label} contains forbidden control or bidirectional character")
    return text


def validate_strict_https_url(url: str, *, expected_host: str, label: str) -> urllib.parse.SplitResult:
    """Enforce docs/updater.md Section 4 common HTTPS URL rules (no query/fragment/port/userinfo)."""
    if not isinstance(url, str) or not url or not url.isascii():
        raise FeedError(f"{label} URL must be non-empty ASCII")
    if len(url.encode("ascii")) > MAX_URL_BYTES:
        raise FeedError(f"{label} URL exceeds {MAX_URL_BYTES}-byte cap")
    if any(ord(ch) <= 0x20 or ord(ch) == 0x7F for ch in url):
        raise FeedError(f"{label} URL contains whitespace or control bytes")
    if "\\" in url or "#" in url or "?" in url:
        raise FeedError(f"{label} URL contains forbidden backslash, fragment, or query")
    if not url.startswith("https://"):
        raise FeedError(f"{label} URL must use exact https:// scheme")
    if FORBIDDEN_PERCENT_RE.search(url):
        raise FeedError(f"{label} URL contains forbidden percent-encoded separator")
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme != "https" or parsed.query or parsed.fragment:
        raise FeedError(f"{label} URL must be a plain https:// URL without query or fragment")
    authority = parsed.netloc
    if "@" in authority or ":" in authority or not authority or authority.endswith("."):
        raise FeedError(f"{label} URL must not include userinfo, explicit port, or trailing dot")
    if authority != expected_host or not HOST_RE.fullmatch(authority):
        raise FeedError(f"{label} URL host is not allowlisted")
    try:
        ipaddress.ip_address(authority)
        raise FeedError(f"{label} URL host cannot be an IP literal")
    except ValueError:
        pass
    path = parsed.path
    if not path.startswith("/") or "//" in path:
        raise FeedError(f"{label} URL path is invalid")
    segments = path.split("/")[1:]
    if any(seg in ("", ".", "..") for seg in segments):
        raise FeedError(f"{label} URL contains empty or dot path segment")
    if url != f"https://{expected_host}{path}":
        raise FeedError(f"{label} URL is not canonical")
    return parsed


def canonical_release_notes_tag_url(version: str) -> str:
    parse_semver(version)
    return f"https://{GITHUB_HOST}/{REPOSITORY}/releases/tag/v{version}"


def canonical_github_download_url(version: str, asset_name: str) -> str:
    parse_semver(version)
    if not ASSET_NAME_RE.fullmatch(asset_name) or ".." in asset_name:
        raise FeedError("Invalid release asset filename")
    url = f"https://{GITHUB_HOST}/{REPOSITORY}/releases/download/v{version}/{asset_name}"
    validate_strict_https_url(url, expected_host=GITHUB_HOST, label="download")
    return url


def canonical_macos_notes_url(version: str) -> str:
    parse_semver(version)
    url = f"https://{WEBSITE_HOST}/updates/macos/notes/{version}.html"
    validate_strict_https_url(url, expected_host=WEBSITE_HOST, label="macOS release notes")
    return url


def expected_macos_zip_name(version: str, commit: str) -> str:
    parse_semver(version)
    validate_commit(commit)
    return f"GitTurtle-{version}-{MAC_TARGET}-{commit[:12]}-notarized.zip"


def expected_macos_dmg_name(version: str, commit: str) -> str:
    parse_semver(version)
    validate_commit(commit)
    return f"GitTurtle-{version}-{MAC_TARGET}-{commit[:12]}-notarized.dmg"


def expected_linux_archive_name(version: str, commit: str, target: str) -> str:
    parse_semver(version)
    validate_commit(commit)
    if target not in LINUX_ARCH_LABELS:
        raise FeedError("Unsupported Linux target")
    return f"GitTurtle-{version}-{commit[:12]}-{LINUX_ARCH_LABELS[target]}-release.tar.gz"


def canonical_linux_manifest_comment(version: str, build: int, commit: str) -> str:
    parse_semver(version)
    build = parse_build_number(build)
    validate_commit(commit)
    return f"app={APP_ID} kind=manifest channel={CHANNEL} version={version} build={build} rev={commit}"


def canonical_linux_archive_comment(
    target: str, version: str, build: int, commit: str, sha256: str, size: int,
) -> str:
    if target not in LINUX_TARGETS:
        raise FeedError("Unsupported Linux target")
    parse_semver(version)
    build = parse_build_number(build)
    validate_commit(commit)
    validate_sha256(sha256)
    if type(size) is not int or not 1 <= size <= MAX_ARCHIVE_BYTES:
        raise FeedError("Invalid archive size")
    return (
        f"app={APP_ID} kind=archive channel={CHANNEL} target={target} "
        f"version={version} build={build} rev={commit} sha256={sha256} size={size}"
    )


# ---------------------------------------------------------------------------
# Public key & config parsing
# ---------------------------------------------------------------------------

def parse_sparkle_public_key(b64: str) -> bytes:
    raw = decode_canonical_b64(b64, 32, "Sparkle Ed25519 public key")
    if not ed25519.is_valid_public_key(raw):
        raise FeedError("Sparkle Ed25519 public key is not a valid prime-order point")
    return raw


def parse_minisign_public_key(text: str) -> tuple[bytes, bytes]:
    """Return `(keynum_8B, ed25519_pubkey_32B)` from a single base64 line or 2-line `.pub`."""
    if not isinstance(text, str) or not text.strip():
        raise FeedError("Empty minisign public key")
    lines = _split_lf_strict(text.strip(" \t\n"), "minisign public key", allow_trailing_lf=False)
    if len(lines) == 2 and lines[0].startswith("untrusted comment: "):
        b64 = lines[1]
    elif len(lines) == 1:
        b64 = lines[0]
    else:
        raise FeedError("Malformed minisign public key")
    raw = decode_canonical_b64(b64, MINISIGN_PUBKEY_BYTES, "minisign public key")
    if raw[:2] != b"Ed":
        raise FeedError("Minisign public key must use Ed25519 algorithm prefix 'Ed'")
    keynum = raw[2:10]
    pubkey = raw[10:42]
    if not ed25519.is_valid_public_key(pubkey):
        raise FeedError("Minisign Ed25519 public key is not a valid prime-order point")
    return keynum, pubkey


def parse_minisign_public_keys(items: list[str] | tuple[str, ...]) -> dict[bytes, bytes]:
    """Parse trusted minisign public keys, requiring at least one and distinct `keynum`s."""
    if not items:
        raise FeedError("At least one minisign public key is required")
    by_id: dict[bytes, bytes] = {}
    for item in items:
        keynum, pubkey = parse_minisign_public_key(item)
        if keynum in by_id:
            raise FeedError("Duplicate minisign keynum in trusted public keys")
        by_id[keynum] = pubkey
    return by_id


def load_config(path: Path = DEFAULT_CONFIG, *, require_keys: bool = False) -> dict[str, object]:
    data = loads_strict_json(read_regular_file(path, 64 * 1024, "updater-config.json"), "updater-config.json")
    if data.get("schema_version") != 1 or data.get("application") != APP_ID or data.get("channel") != CHANNEL:
        raise FeedError("Unsupported updater-config.json header")
    parse_build_number(data.get("build_number"))
    macos = data.get("macos")
    linux = data.get("linux")
    if not isinstance(macos, dict) or not isinstance(linux, dict):
        raise FeedError("Malformed updater-config.json platform sections")
    if macos.get("minimum_system_version") != MIN_MACOS_VERSION:
        raise FeedError("updater-config.json macOS minimum_system_version mismatch")
    validate_strict_https_url(macos.get("feed_url", ""), expected_host=WEBSITE_HOST, label="feed_url")
    if macos.get("feed_url") != f"https://{WEBSITE_HOST}/updates/macos/appcast.xml":
        raise FeedError("Unexpected macOS feed_url in updater-config.json")
    if macos.get("release_notes_base_url") != f"https://{WEBSITE_HOST}/updates/macos/notes/":
        raise FeedError("Unexpected macOS release_notes_base_url in updater-config.json")
    if linux.get("manifest_url") != f"https://{WEBSITE_HOST}/updates/linux.json":
        raise FeedError("Unexpected Linux manifest_url in updater-config.json")
    if linux.get("manifest_signature_url") != f"https://{WEBSITE_HOST}/updates/linux.json.minisig":
        raise FeedError("Unexpected Linux manifest_signature_url in updater-config.json")
    sparkle_pub = macos.get("sparkle_public_ed_key")
    if not isinstance(sparkle_pub, str):
        raise FeedError("sparkle_public_ed_key must be a string")
    if sparkle_pub:
        parse_sparkle_public_key(sparkle_pub)
    elif require_keys:
        raise FeedError("sparkle_public_ed_key is not configured in updater-config.json")
    linux_pubs = linux.get("minisign_public_keys")
    if not isinstance(linux_pubs, list) or any(not isinstance(k, str) for k in linux_pubs):
        raise FeedError("minisign_public_keys must be a list of strings")
    if linux_pubs:
        parse_minisign_public_keys(linux_pubs)
    elif require_keys:
        raise FeedError("minisign_public_keys is not configured in updater-config.json")
    return data


# ---------------------------------------------------------------------------
# Strict HTML release notes CSP validator & deterministic renderer
# ---------------------------------------------------------------------------

def _allowed_notes_href(href: str) -> bool:
    if not isinstance(href, str) or not href or not href.isascii():
        return False
    if href == f"https://{GITHUB_HOST}/{REPOSITORY}":
        return True
    try:
        if href.startswith(f"https://{GITHUB_HOST}/"):
            parsed = validate_strict_https_url(href, expected_host=GITHUB_HOST, label="release-notes link")
            return bool(re.fullmatch(
                r"/FernandoX7/GitTurtle/releases(?:/latest|/tag/v(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))?",
                parsed.path,
            ))
        if href.startswith(f"https://{WEBSITE_HOST}/"):
            validate_strict_https_url(href, expected_host=WEBSITE_HOST, label="release-notes link")
            return True
    except FeedError:
        return False
    return False


class _NotesHTMLValidator(HTMLParser):
    def __init__(self) -> None:
        super().__init__(convert_charrefs=False)
        self.csp_count = 0
        self.in_html = False
        self.in_head = False
        self.head_count = 0
        self.in_body = False
        self.body_count = 0
        self.in_style = False
        self.in_title = False
        self.seen_html = False
        self.seen_body = False
        self.seen_style = False
        self._style_chunks: list[str] = []

    def handle_decl(self, decl: str) -> None:
        if decl.strip().lower() != "doctype html":
            raise FeedError("Release notes HTML contains disallowed declaration")

    def unknown_decl(self, data: str) -> None:
        raise FeedError("Release notes HTML contains disallowed CDATA or unknown declaration")

    def handle_comment(self, data: str) -> None:
        raise FeedError("Release notes HTML must not contain HTML comments")

    def handle_pi(self, data: str) -> None:
        raise FeedError("Release notes HTML must not contain processing instructions")

    def handle_startendtag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        tag_l = tag.lower()
        if tag_l not in VOID_NOTES_TAGS:
            raise FeedError(f"Release notes HTML forbids self-closing non-void tag <{tag_l}/>")
        self.handle_starttag(tag, attrs)

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        tag_l = tag.lower()
        if self.in_style or self.in_title:
            raise FeedError("Release notes HTML forbids nested tags inside <title> or <style>")
        if tag_l not in ALLOWED_NOTES_TAGS:
            raise FeedError(f"Release notes HTML contains disallowed tag <{tag_l}>")
        if tag_l == "html":
            if self.seen_html:
                raise FeedError("Release notes HTML contains duplicate <html>")
            self.seen_html = True
            self.in_html = True
        elif tag_l == "head":
            if not self.in_html or self.head_count > 0 or self.seen_body or self.in_head:
                raise FeedError("Release notes HTML must contain one <head> strictly before <body>")
            self.head_count += 1
            self.in_head = True
        elif tag_l == "body":
            if not self.in_html or self.in_head or self.head_count != 1 or self.body_count > 0:
                raise FeedError("Release notes HTML must contain one <body> strictly after </head>")
            self.body_count += 1
            self.seen_body = True
            self.in_body = True
        elif self.in_head:
            if tag_l not in HEAD_ALLOWED_TAGS:
                raise FeedError(f"Release notes HTML forbids <{tag_l}> inside <head>")
            if tag_l == "style":
                if self.csp_count != 1:
                    raise FeedError("Release notes HTML requires CSP <meta> inside <head> before <style>")
                self.in_style = True
                self.seen_style = True
                self._style_chunks = []
            elif tag_l == "title":
                self.in_title = True
        else:
            if not self.in_body:
                raise FeedError(f"Release notes HTML tag <{tag_l}> must appear inside <head> or <body>")
            if tag_l in HEAD_ALLOWED_TAGS:
                raise FeedError(f"Release notes HTML forbids <{tag_l}> inside <body>")

        seen_attrs: dict[str, str] = {}
        allowed = GLOBAL_ALLOWED_ATTRS | ALLOWED_ATTRS_BY_TAG.get(tag_l, frozenset())
        for raw_name, raw_value in attrs:
            name = raw_name.lower()
            if name in seen_attrs:
                raise FeedError(f"Release notes HTML contains duplicate attribute {name}")
            if name.startswith("on") or name in FORBIDDEN_ATTR_NAMES or name not in allowed:
                raise FeedError(f"Release notes HTML contains disallowed attribute {name}")
            value = "" if raw_value is None else raw_value
            if name == "style" and CSS_DANGEROUS_RE.search(value):
                raise FeedError("Release notes HTML contains disallowed inline CSS construct")
            seen_attrs[name] = value
        if tag_l == "meta":
            if "http-equiv" in seen_attrs:
                if not self.in_head or self.in_title or self.in_style or self.seen_style:
                    raise FeedError("CSP meta tag must appear inside <head> before any <style>")
                if seen_attrs["http-equiv"].lower() != "content-security-policy":
                    raise FeedError("Release notes HTML contains disallowed meta http-equiv")
                if seen_attrs.get("content") != EXPECTED_NOTES_CSP:
                    raise FeedError("Release notes HTML CSP meta tag does not match exact policy")
                self.csp_count += 1
            elif "charset" in seen_attrs:
                if seen_attrs["charset"].lower() != "utf-8":
                    raise FeedError("Release notes HTML charset must be utf-8")
            elif seen_attrs.get("name", "").lower() == "viewport":
                pass
            else:
                raise FeedError("Release notes HTML contains disallowed <meta> tag")
        if tag_l == "a" and "href" in seen_attrs:
            if not _allowed_notes_href(seen_attrs["href"]):
                raise FeedError("Release notes HTML contains disallowed hyperlink URL")

    def handle_endtag(self, tag: str) -> None:
        tag_l = tag.lower()
        if tag_l not in ALLOWED_NOTES_TAGS or tag_l in VOID_NOTES_TAGS:
            raise FeedError(f"Release notes HTML contains disallowed end tag </{tag_l}>")
        if tag_l == "style":
            if not self.in_style:
                raise FeedError("Unmatched </style> in release notes HTML")
            css_text = "".join(self._style_chunks)
            self._style_chunks = []
            self.in_style = False
            if CSS_DANGEROUS_RE.search(css_text):
                raise FeedError("Release notes HTML <style> contains disallowed CSS construct")
        elif tag_l == "title":
            if not self.in_title:
                raise FeedError("Unmatched </title> in release notes HTML")
            self.in_title = False
        elif tag_l == "head":
            if not self.in_head or self.in_style or self.in_title:
                raise FeedError("Malformed </head> in release notes HTML")
            self.in_head = False
        elif tag_l == "body":
            if not self.in_body:
                raise FeedError("Unmatched </body> in release notes HTML")
            self.in_body = False
        elif tag_l == "html":
            if not self.in_html or self.in_head or self.in_body:
                raise FeedError("Malformed </html> in release notes HTML")
            self.in_html = False
        elif self.in_style or self.in_title or self.in_head:
            raise FeedError(f"Unexpected </{tag_l}> inside <head>, <title>, or <style>")

    def handle_data(self, data: str) -> None:
        if self.in_style:
            self._style_chunks.append(data)
        elif self.in_head and not self.in_title and data.strip():
            raise FeedError("Release notes HTML forbids non-whitespace text directly inside <head>")
        elif not self.in_body and not self.in_title and data.strip():
            raise FeedError("Release notes HTML forbids non-whitespace text outside <title>/<body>")

    def handle_charref(self, name: str) -> None:
        if self.in_style:
            self._style_chunks.append(f"&#{name};")
        elif not self.in_body and not self.in_title:
            raise FeedError("Release notes HTML forbids character references outside <title>/<body>")

    def handle_entityref(self, name: str) -> None:
        if self.in_style:
            self._style_chunks.append(f"&{name};")
        elif not self.in_body and not self.in_title:
            raise FeedError("Release notes HTML forbids entity references outside <title>/<body>")


def validate_release_notes_html(data: bytes) -> None:
    """Require strict CSP meta tag and reject scripts, frames, forms, and remote subresources."""
    if not data or len(data) > MAX_NOTES_HTML_BYTES:
        raise FeedError("Release notes HTML is empty or exceeds 128 KiB cap")
    if b"\x00" in data:
        raise FeedError("Release notes HTML contains NUL bytes")
    try:
        text = data.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        raise FeedError("Release notes HTML must be valid UTF-8") from None
    validate_plain_text(text, max_bytes=MAX_NOTES_HTML_BYTES, label="Release notes HTML", allow_newlines=True)
    validator = _NotesHTMLValidator()
    validator.feed(text)
    validator.close()
    if (
        not validator.seen_html
        or validator.head_count != 1
        or not validator.seen_body
        or validator.body_count != 1
        or validator.in_html
        or validator.in_head
        or validator.in_body
        or validator.in_style
        or validator.in_title
        or validator.csp_count != 1
    ):
        raise FeedError("Release notes HTML must include closed <html>, <head>, <body>, and exactly one CSP <meta>")


def render_release_notes_html(version: str, summary: str, highlights: list[str] | tuple[str, ...] = ()) -> bytes:
    """Render deterministic, CSP-locked static release notes HTML for Sparkle WKWebView."""
    parse_semver(version)
    clean_summary = validate_plain_text(summary, max_bytes=MAX_SUMMARY_BYTES, label="summary")
    clean_items = [
        validate_plain_text(item, max_bytes=MAX_SUMMARY_BYTES, label="highlight")
        for item in highlights
    ]
    tag_url = canonical_release_notes_tag_url(version)
    list_block = ""
    if clean_items:
        rows = "\n".join(f"    <li>{html_escape(item, quote=True)}</li>" for item in clean_items)
        list_block = f"\n  <ul>\n{rows}\n  </ul>"
    doc = (
        "<!DOCTYPE html>\n"
        '<html lang="en">\n'
        "<head>\n"
        '  <meta charset="utf-8">\n'
        f'  <meta http-equiv="Content-Security-Policy" content="{EXPECTED_NOTES_CSP}">\n'
        f"  <title>GitTurtle {html_escape(version, quote=True)}</title>\n"
        "  <style>\n"
        "    :root { color-scheme: light dark; }\n"
        "    body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; "
        "font-size: 13px; line-height: 1.5; margin: 16px; }\n"
        "    h1 { font-size: 16px; margin: 0 0 8px; }\n"
        "    p, ul { margin: 0 0 10px; }\n"
        "    ul { padding-left: 20px; }\n"
        "  </style>\n"
        "</head>\n"
        "<body>\n"
        f"  <h1>GitTurtle {html_escape(version, quote=True)}</h1>\n"
        f"  <p>{html_escape(clean_summary, quote=True)}</p>"
        f"{list_block}\n"
        f'  <p><a href="{html_escape(tag_url, quote=True)}" rel="noopener noreferrer">'
        "Full release notes and checksums on GitHub</a></p>\n"
        "</body>\n"
        "</html>\n"
    ).encode("utf-8")
    validate_release_notes_html(doc)
    return doc


# ---------------------------------------------------------------------------
# Private key hygiene, shredding, signal handling & stripped subprocess runner
# ---------------------------------------------------------------------------

def _private_tmp_root() -> Path:
    private_tmp = Path("/private/tmp")
    try:
        info = private_tmp.lstat()
        if stat.S_ISDIR(info.st_mode):
            return private_tmp
    except OSError:
        pass
    return Path(tempfile.gettempdir()).resolve(strict=True)


def secure_wipe_file(path: Path) -> None:
    """Best-effort overwrite (random + zeros + fsync + truncate) and unlink without following symlinks."""
    try:
        fd = os.open(path, os.O_RDWR | getattr(os, "O_NOFOLLOW", 0))
        try:
            info = os.fstat(fd)
            if stat.S_ISREG(info.st_mode):
                size = info.st_size
                if size > 0:
                    def _write_all(buf: bytes) -> None:
                        view = memoryview(buf)
                        off = 0
                        while off < len(view):
                            step = os.write(fd, view[off:])
                            if step <= 0:
                                break
                            off += step

                    remaining = size
                    while remaining > 0:
                        chunk = os.urandom(min(remaining, 65536))
                        _write_all(chunk)
                        remaining -= len(chunk)
                    os.fsync(fd)
                    os.lseek(fd, 0, os.SEEK_SET)
                    zeros = b"\x00" * 65536
                    remaining = size
                    while remaining > 0:
                        n = min(remaining, len(zeros))
                        _write_all(zeros[:n])
                        remaining -= n
                    os.fsync(fd)
                os.ftruncate(fd, 0)
                os.fsync(fd)
        finally:
            os.close(fd)
    except OSError:
        pass
    try:
        path.unlink(missing_ok=True)
    except OSError:
        pass


def write_secret_file(directory: Path, name: str, data: bytes) -> Path:
    """Create a `0600` regular secret file atomically with `O_CREAT | O_EXCL | O_NOFOLLOW`."""
    if "/" in name or "\\" in name or name in ("", ".", ".."):
        raise FeedError("Invalid secret filename")
    path = directory / name
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o600)
    try:
        view = memoryview(data)
        written = 0
        while written < len(view):
            written += os.write(fd, view[written:])
        os.fsync(fd)
    except BaseException:
        os.close(fd)
        secure_wipe_file(path)
        raise
    os.close(fd)
    return path


def _wipe_tree(root: Path) -> bool:
    """Shred every regular file inside `root` without following symlinks, then remove `root`."""
    if not os.path.lexists(root):
        return True
    try:
        for directory, dirs, files in os.walk(root, topdown=False, followlinks=False):
            for fname in files:
                secure_wipe_file(Path(directory) / fname)
            for dname in dirs:
                dpath = Path(directory) / dname
                try:
                    if dpath.is_symlink():
                        dpath.unlink(missing_ok=True)
                    else:
                        dpath.rmdir()
                except OSError:
                    pass
        root.rmdir()
    except OSError:
        shutil.rmtree(root, ignore_errors=True)
    return not os.path.lexists(root)


@contextmanager
def private_key_workspace(prefix: str = "gitturtle-update-sign-"):
    """Own a `0700` workspace under `/private/tmp` (when available); shred and remove on exit/signal."""
    base = _private_tmp_root()
    created = Path(tempfile.mkdtemp(prefix=prefix, dir=str(base)))
    os.chmod(created, 0o700)
    info = created.lstat()
    if not stat.S_ISDIR(info.st_mode) or stat.S_IMODE(info.st_mode) != 0o700:
        _wipe_tree(created)
        raise FeedError("Private key workspace could not enforce mode 0700")
    try:
        yield created
    finally:
        previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
        try:
            cleaned = _wipe_tree(created)
        finally:
            for sig, handler in previous.items():
                signal.signal(sig, handler)
        if not cleaned:
            raise FeedError("Private key workspace cleanup failed; outputs withheld")


@contextmanager
def cancellation_handler():
    def _cancel(signum, _frame):
        raise FeedCancelled(f"Cancelled by signal {signum}")

    previous = {sig: signal.signal(sig, _cancel) for sig in (signal.SIGINT, signal.SIGTERM)}
    try:
        yield
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


def _validate_tool_binary(path: Path, label: str) -> Path:
    if not path.is_absolute():
        path = Path(os.path.abspath(path))
    try:
        resolved = path.resolve(strict=True)
        info = resolved.lstat()
    except OSError:
        raise FeedError(f"{label} binary is missing or unreadable") from None
    if not stat.S_ISREG(info.st_mode) or not os.access(resolved, os.X_OK):
        raise FeedError(f"{label} must be an executable regular file")
    return resolved


def run_signing_tool(
    label: str,
    argv: list[str],
    *,
    stdin_bytes: bytes = b"",
    cwd: Path,
    timeout: int = DEFAULT_TOOL_TIMEOUT,
) -> bytes:
    """Run a signing binary with stripped env, stdin pipe, bounded output, and zero error echo."""
    env = {"PATH": "/usr/bin:/bin", "LANG": "C", "LC_ALL": "C"}
    process = None
    started = time.monotonic()
    try:
        process = subprocess.Popen(
            [str(item) for item in argv],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            cwd=str(cwd),
            env=env,
            start_new_session=True,
        )
        assert process.stdin is not None and process.stdout is not None and process.stderr is not None
        if stdin_bytes:
            try:
                process.stdin.write(stdin_bytes)
                process.stdin.flush()
            except BrokenPipeError:
                pass
        process.stdin.close()
        process.stdin = None

        streams = {process.stdout: bytearray(), process.stderr: bytearray()}
        total = 0
        with selectors.DefaultSelector() as selector:
            for stream in streams:
                selector.register(stream, selectors.EVENT_READ)
            while selector.get_map():
                if time.monotonic() - started > timeout:
                    raise FeedError(f"{label} timed out")
                for key, _ in selector.select(timeout=0.1):
                    chunk = os.read(key.fileobj.fileno(), 65536)
                    if not chunk:
                        selector.unregister(key.fileobj)
                    else:
                        total += len(chunk)
                        if total > MAX_TOOL_OUTPUT:
                            raise FeedError(f"{label} exceeded output limit")
                        streams[key.fileobj].extend(chunk)
        remaining = max(0.1, timeout - (time.monotonic() - started))
        code = process.wait(timeout=remaining)
        if code != 0:
            # Never echo stdout/stderr: upstream sign_update prints invalid base64 inputs.
            raise FeedError(f"{label} failed (exit {code})")
        return bytes(streams[process.stdout])
    except (OSError, subprocess.TimeoutExpired):
        raise FeedError(f"{label} could not complete") from None
    finally:
        if process is not None:
            previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
            try:
                try:
                    os.killpg(process.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    pass
                try:
                    process.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    pass
                for stream in (process.stdin, process.stdout, process.stderr):
                    if stream is not None:
                        try:
                            stream.close()
                        except OSError:
                            pass
            finally:
                for sig, handler in previous.items():
                    signal.signal(sig, handler)


def _validate_sparkle_private_key_env(raw: str) -> bytes:
    """Validate Sparkle 2 private key (32-byte raw Ed25519 seed, base64) BEFORE spawning sign_update."""
    if not isinstance(raw, str) or not raw:
        raise FeedError("Sparkle EdDSA private key environment variable is missing or empty")
    if len(raw.encode("utf-8", errors="replace")) > MAX_SECRET_ENV_BYTES:
        raise FeedError("Sparkle EdDSA private key exceeds size limit")
    stripped = raw.strip()
    if "\n" in stripped or "\r" in stripped or "\x00" in stripped:
        raise FeedError("Sparkle EdDSA private key must be a single base64 line")
    try:
        decoded = base64.b64decode(stripped.encode("ascii"), validate=True)
    except (UnicodeEncodeError, binascii.Error, ValueError):
        raise FeedError("Sparkle EdDSA private key is not valid base64") from None
    if len(decoded) != 32 or base64.b64encode(decoded).decode("ascii") != stripped:
        raise FeedError("Sparkle EdDSA private key must be a canonical base64 32-byte Ed25519 seed")
    return (stripped + "\n").encode("ascii")


def _parse_minisign_secret_key_env(raw: str) -> tuple[bytes, bool]:
    """Validate raw or base64-encoded 2-line minisign Ed25519 secret key; return `(key_bytes, encrypted)`."""
    if not isinstance(raw, str) or not raw.strip():
        raise FeedError("Linux minisign private key environment variable is missing or empty")
    if len(raw.encode("utf-8", errors="replace")) > MAX_SECRET_ENV_BYTES:
        raise FeedError("Linux minisign private key exceeds size limit")
    candidate = raw.strip(" \t\n")
    if "\n" not in candidate and not any(ch in _NON_LF_LINE_SEPARATORS for ch in candidate):
        try:
            decoded_text = base64.b64decode(candidate.encode("ascii"), validate=True).decode("utf-8", errors="strict")
        except (UnicodeError, binascii.Error, ValueError):
            raise FeedError("Linux minisign private key is malformed") from None
        candidate = decoded_text.strip(" \t\n")
    lines = _split_lf_strict(candidate, "Linux minisign private key", allow_trailing_lf=False)
    if len(lines) != 2 or not lines[0].startswith("untrusted comment: "):
        raise FeedError("Linux minisign private key must contain two lines")
    key_blob = decode_canonical_b64(lines[1], MINISIGN_SECKEY_BYTES, "minisign secret key")
    if key_blob[:2] != b"Ed":
        raise FeedError("Linux minisign private key must be an Ed25519 key ('Ed')")
    kdf_alg = key_blob[2:4]
    if kdf_alg == b"Sc":
        encrypted = True
    elif kdf_alg == b"\x00\x00":
        encrypted = False
    else:
        raise FeedError("Unsupported minisign secret key KDF algorithm")
    return (f"{lines[0]}\n{lines[1]}\n").encode("utf-8"), encrypted


# ---------------------------------------------------------------------------
# Archive target / architecture sanity checks (catches wrong-arch swaps)
# ---------------------------------------------------------------------------

def _read_zip_member_bounded(archive: zipfile.ZipFile, name: str, limit: int, label: str) -> bytes:
    with archive.open(name) as stream:
        data = stream.read(limit + 1)
    if len(data) > limit:
        raise FeedError(f"macOS ZIP {label} exceeds size cap")
    return data


def verify_macos_zip_identity(
    zip_path: Path,
    *,
    version: str,
    build: int,
    expected_public_ed_key: str,
    expected_commit: str | None = None,
    require_sparkle: bool = True,
) -> None:
    """Enforce closed Sparkle 2.10.1 layout, stapled ticket, arm64 Mach-O, Info.plist, and build-info.json."""
    try:
        macos_bundle.verify_zip_entries(
            zip_path,
            FeedError,
            roots=("GitTurtle.app", "build-info.json"),
            max_entries=macos_bundle.MAX_BUNDLE_ENTRIES,
            max_expanded=macos_bundle.MAX_TREE_BYTES,
            require_sparkle=require_sparkle,
            require_build_info=True,
            check_crc=True,
        )
        with zipfile.ZipFile(zip_path) as archive:
            names = set(archive.namelist())
            exe_name = "GitTurtle.app/Contents/MacOS/gitturtle"
            plist_name = "GitTurtle.app/Contents/Info.plist"
            ticket_name = "GitTurtle.app/Contents/CodeResources"
            if exe_name not in names or plist_name not in names:
                raise FeedError("macOS ZIP is missing GitTurtle executable or Info.plist")
            if ticket_name not in names:
                raise FeedError("macOS ZIP is missing stapled ticket (GitTurtle.app/Contents/CodeResources)")
            if "build-info.json" not in names:
                raise FeedError("macOS ZIP is missing appended build-info.json (must sign final post-append ZIP)")
            with archive.open(exe_name) as stream:
                header = stream.read(32)
            if len(header) < 8 or header[:4] != b"\xcf\xfa\xed\xfe" or int.from_bytes(header[4:8], "little") != 0x0100000C:
                raise FeedError("macOS ZIP executable is not an aarch64-apple-darwin arm64 Mach-O binary")
            info = plistlib.loads(_read_zip_member_bounded(archive, plist_name, 256 * 1024, "Info.plist"))
            macos_bundle.validate_info_plist(
                info,
                FeedError,
                version=version,
                build_number=build,
                expected_public_ed_key=expected_public_ed_key,
                require_updater_keys=True,
            )
            build_info = loads_strict_json(
                _read_zip_member_bounded(archive, "build-info.json", 1024 * 1024, "build-info.json"),
                "macOS ZIP build-info.json",
            )
            compiled = build_info.get("compiled_identity")
            if (
                build_info.get("format") != 2
                or build_info.get("application") != "GitTurtle"
                or build_info.get("bundle_id") != APP_ID
                or build_info.get("target") != MAC_TARGET
                or build_info.get("signing") != "developer-id-notarized"
                or build_info.get("distribution") != "complete-notices"
                or not isinstance(compiled, dict)
                or compiled.get("application") != "GitTurtle"
                or compiled.get("version") != version
                or type(compiled.get("build")) is not int
                or compiled.get("build") != build
                or compiled.get("target") != MAC_TARGET
                or compiled.get("source_tree") != "clean"
                or compiled.get("profile") != "release"
                or (expected_commit is not None and (
                    compiled.get("source_revision") != expected_commit
                    or build_info.get("packaged_from_revision") != expected_commit
                ))
            ):
                raise FeedError("macOS ZIP build-info.json does not certify a clean notarized release for this version/build/commit")
    except (zipfile.BadZipFile, plistlib.InvalidFileException, KeyError, ValueError) as error:
        if isinstance(error, FeedError):
            raise
        raise FeedError("macOS ZIP could not be verified") from None


class _BoundedStream:
    """Cap total decompressed bytes yielded from gzip before tar header parsing."""

    def __init__(self, inner, limit: int) -> None:
        self._inner = inner
        self._limit = limit
        self._read = 0

    def read(self, size: int = -1) -> bytes:
        chunk = self._inner.read(size)
        if chunk:
            self._read += len(chunk)
            if self._read > self._limit:
                raise FeedError("Linux tarball decompressed stream exceeds byte cap")
        return chunk


def verify_linux_tarball_arch(tar_path: Path, *, target: str, version: str, build: int, commit: str) -> None:
    """Stream-inspect a Linux `.tar.gz` archive to verify single root, safe entries, modes, ELF, and build-info.json."""
    expected_name = expected_linux_archive_name(version, commit, target)
    if tar_path.name != expected_name:
        raise FeedError(f"Linux archive filename does not match target {target}")
    stem = expected_name.removesuffix(".tar.gz")
    exe_member = f"{stem}/bin/gitturtle"
    info_member = f"{stem}/build-info.json"
    allowed_execs = {exe_member, f"{stem}/install.py"}
    found_exe = False
    found_info = False
    entries = 0
    expanded = 0
    seen_folded: set[str] = set()
    fd, _ = _open_regular_readonly(tar_path, f"Linux archive ({target})")
    try:
        with os.fdopen(fd, "rb", closefd=False) as raw_stream, \
                gzip.GzipFile(fileobj=raw_stream, mode="rb") as gz, \
                tarfile.open(fileobj=_BoundedStream(gz, MAX_TAR_EXPANDED + 16 * 1024 * 1024), mode="r|") as archive:
            for member in archive:
                entries += 1
                if entries > MAX_TAR_ENTRIES:
                    raise FeedError("Linux tarball exceeds entry cap")
                if not (member.isfile() or member.isdir()) or member.issparse():
                    raise FeedError("Linux tarball contains forbidden link, special, or sparse entry")
                if member.mode & 0o7000:
                    raise FeedError("Linux tarball contains forbidden special mode bits")
                if any(ord(ch) < 32 or ord(ch) == 127 for ch in member.name):
                    raise FeedError("Linux tarball member name contains control bytes")
                raw_name = member.name.rstrip("/")
                parts = raw_name.split("/")
                if (
                    raw_name.startswith("/")
                    or "\\" in raw_name
                    or any(part in ("", ".", "..") for part in parts)
                    or parts[0] != stem
                ):
                    raise FeedError("Linux tarball contains unsafe path or unexpected root directory")
                folded = raw_name.casefold()
                if folded in seen_folded:
                    raise FeedError("Linux tarball contains duplicate or case-colliding member")
                seen_folded.add(folded)
                if member.size < 0:
                    raise FeedError("Linux tarball member has negative size")
                expanded += member.size
                if expanded > MAX_TAR_EXPANDED:
                    raise FeedError("Linux tarball exceeds expanded byte cap")
                if member.isfile() and (member.mode & 0o111) and raw_name not in allowed_execs:
                    raise FeedError(f"Linux tarball contains unexpected executable entry: {raw_name}")
                if raw_name == exe_member:
                    if not member.isfile() or member.size < 32 or not (member.mode & 0o111):
                        raise FeedError("Linux tarball executable is invalid")
                    stream = archive.extractfile(member)
                    if stream is None:
                        raise FeedError("Linux tarball executable could not be read")
                    header = stream.read(32)
                    if (
                        len(header) != 32
                        or header[:6] != b"\x7fELF\x02\x01"
                        or int.from_bytes(header[18:20], "little") != ELF_MACHINES[target]
                    ):
                        raise FeedError(f"Linux tarball executable ELF architecture mismatch for {target}")
                    found_exe = True
                elif raw_name == info_member:
                    if not member.isfile() or member.size < 2 or member.size > 1024 * 1024:
                        raise FeedError("Linux tarball build-info.json is invalid")
                    stream = archive.extractfile(member)
                    if stream is None:
                        raise FeedError("Linux tarball build-info.json could not be read")
                    raw_info = stream.read(1024 * 1024 + 1)
                    if len(raw_info) > 1024 * 1024:
                        raise FeedError("Linux tarball build-info.json exceeds size cap")
                    binfo = loads_strict_json(raw_info, "Linux tarball build-info.json")
                    compiled = binfo.get("compiled_identity")
                    if (
                        binfo.get("format") != 2
                        or binfo.get("application") != "GitTurtle"
                        or binfo.get("bundle_id") != APP_ID
                        or binfo.get("target") != target
                        or binfo.get("signing") != "unsigned"
                        or binfo.get("distribution") != "complete-notices"
                        or binfo.get("packaged_from_revision") != commit
                        or not isinstance(compiled, dict)
                        or compiled.get("application") != "GitTurtle"
                        or compiled.get("version") != version
                        or type(compiled.get("build")) is not int
                        or compiled.get("build") != build
                        or compiled.get("source_revision") != commit
                        or compiled.get("target") != target
                        or compiled.get("source_tree") != "clean"
                        or compiled.get("profile") != "release"
                    ):
                        raise FeedError(f"Linux tarball build-info.json identity mismatch for {target}")
                    found_info = True
    except (OSError, tarfile.TarError, EOFError) as error:
        if isinstance(error, FeedError):
            raise
        raise FeedError("Linux tarball could not be verified") from None
    finally:
        os.close(fd)
    if not found_exe:
        raise FeedError("Linux tarball is missing bin/gitturtle")
    if not found_info:
        raise FeedError("Linux tarball is missing build-info.json")


# ---------------------------------------------------------------------------
# Sparkle 2.10.1 signed appcast XML parsing, generation & verification
# ---------------------------------------------------------------------------

def extract_sparkle_feed_signature(raw: bytes) -> tuple[bytes, bytes, int]:
    """Extract `(content_bytes, signature_64B, declared_length)` strictly from a signed `appcast.xml`."""
    if not raw or len(raw) > MAX_MANIFEST_BYTES:
        raise FeedError("appcast.xml is empty or exceeds 256 KiB cap")
    first = raw.find(SPARKLE_SIG_PREFIX)
    if first < 0:
        raise FeedError("appcast.xml is missing sparkle-signatures trailing comment")
    if raw.find(SPARKLE_SIG_PREFIX, first + 1) >= 0:
        raise FeedError("appcast.xml contains duplicate sparkle-signatures comments")
    content = raw[:first]
    block_start = first + len(SPARKLE_SIG_PREFIX)
    block_end = raw.find(SPARKLE_SIG_SUFFIX, block_start)
    if block_end < 0:
        raise FeedError("appcast.xml sparkle-signatures comment is unterminated")
    trailing = raw[block_end + len(SPARKLE_SIG_SUFFIX):]
    if trailing not in (b"", b"\n"):
        raise FeedError("appcast.xml contains unexpected trailing bytes after sparkle-signatures comment")
    try:
        block_text = raw[block_start:block_end].decode("ascii", errors="strict")
    except UnicodeDecodeError:
        raise FeedError("appcast.xml sparkle-signatures block must be ASCII") from None
    if not block_text.endswith("\n"):
        raise FeedError("appcast.xml sparkle-signatures block must end with LF before -->")
    fields: dict[str, str] = {}
    for line in _split_lf_strict(block_text, "sparkle-signatures block", allow_trailing_lf=True):
        if ": " not in line:
            raise FeedError("Malformed line inside sparkle-signatures block")
        key, value = line.split(": ", 1)
        if key not in ("edSignature", "length") or key in fields:
            raise FeedError("Unexpected or duplicate field inside sparkle-signatures block")
        fields[key] = value
    if set(fields) != {"edSignature", "length"}:
        raise FeedError("sparkle-signatures block must contain exact edSignature and length fields")
    sig = decode_canonical_b64(fields["edSignature"], 64, "appcast edSignature")
    if not BUILD_RE.fullmatch(fields["length"]):
        raise FeedError("sparkle-signatures length must be a positive decimal integer")
    declared_len = int(fields["length"])
    if declared_len != len(content):
        raise FeedError("appcast.xml content length does not match signed length")
    return content, sig, declared_len


class _StrictXMLNode:
    __slots__ = ("tag", "attrs", "children", "text_parts")

    def __init__(self, tag: str, attrs: dict[str, str]) -> None:
        self.tag = tag
        self.attrs = attrs
        self.children: list[_StrictXMLNode] = []
        self.text_parts: list[str] = []

    @property
    def text(self) -> str:
        return "".join(self.text_parts)


def _parse_xml_strict(content: bytes) -> _StrictXMLNode:
    """Parse XML with expat, refusing DOCTYPE, ENTITY, external refs, and extra PIs."""
    if b"\x00" in content:
        raise FeedError("appcast.xml contains NUL bytes")
    parser = xml.parsers.expat.ParserCreate(encoding="UTF-8", namespace_separator=" ")
    parser.buffer_text = True
    root: list[_StrictXMLNode] = []
    stack: list[_StrictXMLNode] = []

    def _forbid(*_args):
        raise FeedError("appcast.xml contains forbidden DOCTYPE, entity, or processing instruction")

    def _start(name: str, attrs: dict[str, str]) -> None:
        if len(stack) > 12:
            raise FeedError("appcast.xml nesting exceeds limit")
        node = _StrictXMLNode(name, dict(attrs))
        if stack:
            stack[-1].children.append(node)
        else:
            if root:
                raise FeedError("appcast.xml has multiple root elements")
            root.append(node)
        stack.append(node)

    def _end(_name: str) -> None:
        stack.pop()

    def _data(chunk: str) -> None:
        if stack:
            stack[-1].text_parts.append(chunk)

    parser.StartDoctypeDeclHandler = _forbid
    parser.EntityDeclHandler = _forbid
    parser.UnparsedEntityDeclHandler = _forbid
    parser.NotationDeclHandler = _forbid
    parser.ExternalEntityRefHandler = lambda *_a: (_forbid() or 0)
    parser.ProcessingInstructionHandler = _forbid
    parser.StartElementHandler = _start
    parser.EndElementHandler = _end
    parser.CharacterDataHandler = _data
    try:
        parser.Parse(content, True)
    except xml.parsers.expat.ExpatError:
        raise FeedError("appcast.xml is not well-formed XML") from None
    if len(root) != 1 or stack:
        raise FeedError("appcast.xml structure is incomplete")
    return root[0]


def _sp(local: str) -> str:
    return f"{SPARKLE_NS} {local}"


def parse_appcast_items(content: bytes) -> list[ParsedAppcastItem]:
    """Validate full appcast XML schema with strict duplicate-element and allowlist checks."""
    rss = _parse_xml_strict(content)
    if rss.tag != "rss" or rss.attrs != {"version": "2.0"}:
        raise FeedError("appcast.xml root must be <rss version='2.0'>")
    if rss.text.strip():
        raise FeedError("Unexpected text inside <rss>")
    if len(rss.children) != 1 or rss.children[0].tag != "channel" or rss.children[0].attrs:
        raise FeedError("appcast.xml must contain exactly one <channel>")
    channel = rss.children[0]
    if channel.text.strip():
        raise FeedError("Unexpected text inside <channel>")
    expected_meta = {
        "title": "GitTurtle Updates",
        "link": f"https://{WEBSITE_HOST}",
        "description": "Signed release feed for GitTurtle on Apple Silicon macOS.",
        "language": "en",
    }
    seen_meta: dict[str, str] = {}
    items: list[ParsedAppcastItem] = []
    for child in channel.children:
        if child.tag in expected_meta:
            if child.tag in seen_meta or child.attrs or child.children:
                raise FeedError(f"Duplicate or malformed <{child.tag}> in appcast <channel>")
            seen_meta[child.tag] = child.text
        elif child.tag == "item":
            if child.attrs or child.text.strip():
                raise FeedError("Malformed <item> in appcast <channel>")
            items.append(_parse_item_node(child))
        else:
            raise FeedError("Unexpected element inside appcast <channel>")
    if seen_meta != expected_meta:
        raise FeedError("appcast.xml <channel> metadata mismatch")
    if not items or len(items) > MAX_APPCAST_ITEMS:
        raise FeedError("appcast.xml must contain between 1 and 200 items")
    for prev, curr in zip(items, items[1:]):
        if curr.build >= prev.build:
            raise FeedError("appcast.xml items must have strictly descending sparkle:version")
        if parse_semver(curr.version) >= parse_semver(prev.version):
            raise FeedError("appcast.xml items must have strictly descending shortVersionString")
    return items


def _parse_item_node(node: _StrictXMLNode) -> ParsedAppcastItem:
    by_tag: dict[str, _StrictXMLNode] = {}
    allowed_tags = {
        "title",
        "pubDate",
        _sp("version"),
        _sp("shortVersionString"),
        _sp("minimumSystemVersion"),
        _sp("releaseNotesLink"),
        "enclosure",
        _sp("deltas"),
    }
    for child in node.children:
        if child.tag == _sp("channel"):
            raise FeedError("Non-stable sparkle:channel items are rejected")
        if child.tag not in allowed_tags:
            raise FeedError("Unexpected element inside appcast <item>")
        if child.tag in by_tag:
            raise FeedError("Duplicate element inside appcast <item>")
        by_tag[child.tag] = child
    required = allowed_tags - {_sp("deltas")}
    if not required <= set(by_tag):
        raise FeedError("appcast <item> is missing required element(s)")
    for plain in ("title", "pubDate", _sp("version"), _sp("shortVersionString"), _sp("minimumSystemVersion")):
        if by_tag[plain].attrs or by_tag[plain].children:
            raise FeedError("Unexpected attributes or children on scalar appcast element")

    version = by_tag[_sp("shortVersionString")].text
    parse_semver(version)
    build = parse_build_number(by_tag[_sp("version")].text)
    title = by_tag["title"].text
    if title != f"GitTurtle {version}":
        raise FeedError("appcast <item> title must equal 'GitTurtle <version>'")
    pub_date = validate_rfc2822_utc(by_tag["pubDate"].text)
    min_os = by_tag[_sp("minimumSystemVersion")].text
    if min_os != MIN_MACOS_VERSION:
        raise FeedError("appcast <item> minimumSystemVersion must be 12.0")

    rn = by_tag[_sp("releaseNotesLink")]
    if rn.children or set(rn.attrs) != {_sp("edSignature"), _sp("length")}:
        raise FeedError("Malformed sparkle:releaseNotesLink element")
    rn_url = rn.text
    if rn_url != canonical_macos_notes_url(version):
        raise FeedError("sparkle:releaseNotesLink URL does not match canonical notes URL")
    rn_sig = rn.attrs[_sp("edSignature")]
    decode_canonical_b64(rn_sig, 64, "releaseNotesLink edSignature")
    if not BUILD_RE.fullmatch(rn.attrs[_sp("length")]):
        raise FeedError("Invalid sparkle:releaseNotesLink length")
    rn_len = int(rn.attrs[_sp("length")])
    if not 1 <= rn_len <= MAX_NOTES_HTML_BYTES:
        raise FeedError("sparkle:releaseNotesLink length exceeds 128 KiB cap")

    enc = by_tag["enclosure"]
    if enc.children or enc.text.strip():
        raise FeedError("Malformed <enclosure> element")
    if set(enc.attrs) != {"url", "length", "type", _sp("edSignature")}:
        raise FeedError("Unexpected or missing <enclosure> attributes")
    if enc.attrs["type"] != "application/octet-stream":
        raise FeedError("Invalid <enclosure> MIME type")
    enc_url = enc.attrs["url"]
    parsed_enc = validate_strict_https_url(enc_url, expected_host=GITHUB_HOST, label="enclosure")
    enc_prefix = f"/{REPOSITORY}/releases/download/v{version}/"
    if not parsed_enc.path.startswith(enc_prefix):
        raise FeedError("enclosure URL does not match GitTurtle release download path")
    asset_name = parsed_enc.path[len(enc_prefix):]
    if not re.fullmatch(
        rf"GitTurtle-{re.escape(version)}-{re.escape(MAC_TARGET)}-[0-9a-f]{{12}}-notarized\.zip",
        asset_name,
    ):
        raise FeedError("enclosure URL filename does not match Apple Silicon notarized ZIP naming")
    enc_sig = enc.attrs[_sp("edSignature")]
    decode_canonical_b64(enc_sig, 64, "enclosure edSignature")
    if not BUILD_RE.fullmatch(enc.attrs["length"]):
        raise FeedError("Invalid <enclosure> length")
    enc_len = int(enc.attrs["length"])
    if not 1 <= enc_len <= MAX_ARCHIVE_BYTES:
        raise FeedError("enclosure length exceeds 128 MiB cap")

    deltas: list[ParsedDelta] = []
    if _sp("deltas") in by_tag:
        dnode = by_tag[_sp("deltas")]
        if dnode.attrs or dnode.text.strip() or not dnode.children:
            raise FeedError("Malformed <sparkle:deltas> container")
        if len(dnode.children) > MAX_DELTAS_PER_ITEM:
            raise FeedError("Too many delta enclosures in appcast <item>")
        seen_from: set[int] = set()
        expected_delta_attrs = {
            "url",
            _sp("deltaFrom"),
            _sp("deltaFromSparkleExecutableSize"),
            _sp("deltaFromSparkleLocales"),
            "length",
            "type",
            _sp("edSignature"),
        }
        for child in dnode.children:
            if child.tag != "enclosure" or child.children or child.text.strip():
                raise FeedError("Unexpected child inside <sparkle:deltas>")
            if set(child.attrs) != expected_delta_attrs:
                raise FeedError("Unexpected or missing delta <enclosure> attributes")
            if child.attrs["type"] != "application/octet-stream":
                raise FeedError("Invalid delta <enclosure> MIME type")
            d_url = child.attrs["url"]
            parsed_d = validate_strict_https_url(d_url, expected_host=GITHUB_HOST, label="delta enclosure")
            if not parsed_d.path.startswith(enc_prefix):
                raise FeedError("Delta enclosure URL does not match GitTurtle release path")
            d_name = parsed_d.path[len(enc_prefix):]
            if not DELTA_NAME_RE.fullmatch(d_name) or ".." in d_name:
                raise FeedError("Invalid delta filename in appcast")
            from_build = parse_build_number(child.attrs[_sp("deltaFrom")])
            if from_build >= build or from_build in seen_from:
                raise FeedError("Delta deltaFrom must be strictly less than item build and unique")
            seen_from.add(from_build)
            sp_size = parse_build_number(child.attrs[_sp("deltaFromSparkleExecutableSize")])
            locales = child.attrs[_sp("deltaFromSparkleLocales")]
            if not LOCALE_LIST_RE.fullmatch(locales) or len(locales) > 512:
                raise FeedError("Invalid sparkle:deltaFromSparkleLocales")
            if not BUILD_RE.fullmatch(child.attrs["length"]):
                raise FeedError("Invalid delta length")
            d_len = int(child.attrs["length"])
            if not 1 <= d_len <= MAX_DELTA_BYTES:
                raise FeedError("Delta length exceeds 64 MiB cap")
            d_sig = child.attrs[_sp("edSignature")]
            decode_canonical_b64(d_sig, 64, "delta edSignature")
            deltas.append(ParsedDelta(
                url=d_url,
                from_build=from_build,
                sparkle_executable_size=sp_size,
                sparkle_locales=locales,
                length=d_len,
                ed_signature=d_sig,
            ))

    return ParsedAppcastItem(
        title=title,
        pub_date=pub_date,
        build=build,
        version=version,
        minimum_system_version=min_os,
        release_notes_url=rn_url,
        release_notes_signature=rn_sig,
        release_notes_length=rn_len,
        enclosure_url=enc_url,
        enclosure_length=enc_len,
        enclosure_signature=enc_sig,
        deltas=tuple(deltas),
    )


def render_appcast_xml(items: list[ParsedAppcastItem]) -> bytes:
    """Render deterministic unsigned appcast XML (trailing signature comment appended separately)."""
    if not items:
        raise FeedError("Cannot render empty appcast")
    ordered = sorted(items, key=lambda item: item.build, reverse=True)
    lines = [
        '<?xml version="1.0" encoding="utf-8"?>',
        f'<rss version="2.0" xmlns:sparkle={xml_quoteattr(SPARKLE_NS)}>',
        "  <channel>",
        "    <title>GitTurtle Updates</title>",
        f"    <link>https://{WEBSITE_HOST}</link>",
        "    <description>Signed release feed for GitTurtle on Apple Silicon macOS.</description>",
        "    <language>en</language>",
    ]
    for item in ordered:
        lines.extend([
            "    <item>",
            f"      <title>{xml_escape(item.title)}</title>",
            f"      <pubDate>{xml_escape(item.pub_date)}</pubDate>",
            f"      <sparkle:version>{item.build}</sparkle:version>",
            f"      <sparkle:shortVersionString>{xml_escape(item.version)}</sparkle:shortVersionString>",
            f"      <sparkle:minimumSystemVersion>{xml_escape(item.minimum_system_version)}</sparkle:minimumSystemVersion>",
            "      <sparkle:releaseNotesLink",
            f"        sparkle:edSignature={xml_quoteattr(item.release_notes_signature)}",
            f'        sparkle:length="{item.release_notes_length}">{xml_escape(item.release_notes_url)}</sparkle:releaseNotesLink>',
            "      <enclosure",
            f"        url={xml_quoteattr(item.enclosure_url)}",
            f'        length="{item.enclosure_length}"',
            '        type="application/octet-stream"',
            f"        sparkle:edSignature={xml_quoteattr(item.enclosure_signature)} />",
        ])
        if item.deltas:
            lines.append("      <sparkle:deltas>")
            for delta in sorted(item.deltas, key=lambda d: d.from_build, reverse=True):
                lines.extend([
                    "        <enclosure",
                    f"          url={xml_quoteattr(delta.url)}",
                    f'          sparkle:deltaFrom="{delta.from_build}"',
                    f'          sparkle:deltaFromSparkleExecutableSize="{delta.sparkle_executable_size}"',
                    f"          sparkle:deltaFromSparkleLocales={xml_quoteattr(delta.sparkle_locales)}",
                    f'          length="{delta.length}"',
                    '          type="application/octet-stream"',
                    f"          sparkle:edSignature={xml_quoteattr(delta.ed_signature)} />",
                ])
            lines.append("      </sparkle:deltas>")
        lines.append("    </item>")
    lines.extend([
        "  </channel>",
        "</rss>",
        "",
    ])
    encoded = "\n".join(lines).encode("utf-8")
    # Reserve space for trailing signature block (~140 bytes).
    if len(encoded) + 256 > MAX_MANIFEST_BYTES:
        raise FeedError("Rendered appcast.xml exceeds 256 KiB cap")
    return encoded


def verify_macos_feed(
    appcast_path: Path,
    public_keys: list[str] | tuple[str, ...],
    *,
    zip_path: Path | None = None,
    notes_dir: Path | None = None,
    notes_file: Path | None = None,
    delta_paths: dict[str, Path] | None = None,
    expected_version: str | None = None,
    expected_build: int | None = None,
    expected_commit: str | None = None,
    bundle_public_key: str | None = None,
) -> dict[str, object]:
    """Independently verify a signed `appcast.xml` and optional local payload/notes bytes."""
    if not public_keys:
        raise FeedError("At least one Sparkle Ed25519 public key is required")
    parsed_keys: list[tuple[str, bytes]] = []
    seen_raw: set[bytes] = set()
    for b64 in public_keys:
        raw_key = parse_sparkle_public_key(b64)
        if raw_key in seen_raw:
            raise FeedError("Duplicate Sparkle Ed25519 public key")
        seen_raw.add(raw_key)
        parsed_keys.append((b64, raw_key))

    raw = read_regular_file(appcast_path, MAX_MANIFEST_BYTES, "appcast.xml")
    content, feed_sig, _declared_len = extract_sparkle_feed_signature(raw)
    matched_b64 = None
    matched_key = None
    for b64, raw_key in parsed_keys:
        if ed25519.verify(raw_key, content, feed_sig):
            matched_b64 = b64
            matched_key = raw_key
            break
    if matched_key is None or matched_b64 is None:
        raise FeedError("appcast.xml EdDSA signature failed verification")

    items = parse_appcast_items(content)
    latest = items[0]
    if expected_version is not None and latest.version != expected_version:
        raise FeedError("appcast.xml latest shortVersionString mismatch")
    if expected_build is not None and latest.build != parse_build_number(expected_build):
        raise FeedError("appcast.xml latest sparkle:version mismatch")
    if expected_commit is not None:
        expected_url = canonical_github_download_url(latest.version, expected_macos_zip_name(latest.version, expected_commit))
        if latest.enclosure_url != expected_url:
            raise FeedError("appcast.xml latest enclosure URL does not match expected commit")

    verified_zip_sha = None
    if zip_path is not None:
        no_symlink_components(zip_path, "macOS ZIP")
        expected_name = latest.enclosure_url.rsplit("/", 1)[-1]
        if zip_path.name != expected_name:
            raise FeedError("Local macOS ZIP filename does not match appcast latest enclosure")
        enc_sig_bytes = decode_canonical_b64(latest.enclosure_signature, 64, "enclosure edSignature")
        valid, actual_size, actual_sha = ed25519.verify_file(
            matched_key, zip_path, enc_sig_bytes,
            expected_size=latest.enclosure_length, max_size=MAX_ARCHIVE_BYTES,
        )
        if not valid or actual_size != latest.enclosure_length:
            raise FeedError("macOS ZIP EdDSA signature or byte length failed verification")
        expected_plist_key = matched_b64
        if bundle_public_key is not None:
            parse_sparkle_public_key(bundle_public_key)
            expected_plist_key = bundle_public_key
        verify_macos_zip_identity(
            zip_path,
            version=latest.version,
            build=latest.build,
            expected_public_ed_key=expected_plist_key,
            expected_commit=expected_commit,
        )
        verified_zip_sha = actual_sha

    if notes_file is not None:
        notes_bytes = read_regular_file(notes_file, MAX_NOTES_HTML_BYTES, "macOS release notes HTML")
        validate_release_notes_html(notes_bytes)
        rn_sig_bytes = decode_canonical_b64(latest.release_notes_signature, 64, "releaseNotesLink edSignature")
        if len(notes_bytes) != latest.release_notes_length or not ed25519.verify(matched_key, notes_bytes, rn_sig_bytes):
            raise FeedError("macOS release notes HTML signature or length failed verification")

    if notes_dir is not None and notes_dir.is_dir():
        for item in items:
            candidate = notes_dir / f"{item.version}.html"
            if os.path.lexists(candidate):
                notes_bytes = read_regular_file(candidate, MAX_NOTES_HTML_BYTES, f"notes/{item.version}.html")
                validate_release_notes_html(notes_bytes)
                rn_sig_bytes = decode_canonical_b64(item.release_notes_signature, 64, "releaseNotesLink edSignature")
                if len(notes_bytes) != item.release_notes_length or not any(
                    ed25519.verify(k, notes_bytes, rn_sig_bytes) for _, k in parsed_keys
                ):
                    raise FeedError(f"Release notes signature failed verification for {item.version}")

    verified_deltas: dict[str, str] = {}
    if delta_paths:
        by_name = {d.url.rsplit("/", 1)[-1]: d for d in latest.deltas}
        if set(delta_paths) != set(by_name):
            raise FeedError("Delta files do not match appcast latest item deltas")
        for name, dpath in sorted(delta_paths.items()):
            no_symlink_components(dpath, f"delta archive ({name})")
            delta = by_name[name]
            d_sig_bytes = decode_canonical_b64(delta.ed_signature, 64, "delta edSignature")
            valid, d_size, d_sha = ed25519.verify_file(
                matched_key, dpath, d_sig_bytes,
                expected_size=delta.length, max_size=MAX_DELTA_BYTES,
            )
            if not valid or d_size != delta.length:
                raise FeedError(f"Delta EdDSA signature or length failed verification: {name}")
            verified_deltas[name] = d_sha

    return {
        "status": "verified",
        "matched_public_key_sha256": hashlib.sha256(matched_key).hexdigest(),
        "item_count": len(items),
        "latest_version": latest.version,
        "latest_build": latest.build,
        "appcast_sha256": hashlib.sha256(raw).hexdigest(),
        "appcast_bytes": len(raw),
        "zip_sha256": verified_zip_sha,
        "delta_sha256": verified_deltas,
        "items": items,
    }


def _sign_with_sparkle_cli(sign_update: Path, target: Path, key_stdin: bytes, cwd: Path, *, is_feed: bool) -> str:
    argv = [str(sign_update), "--ed-key-file", "-", "--disable-signing-warning"]
    if not is_feed:
        argv.append("-p")
    argv.append(str(target))
    stdout = run_signing_tool("sparkle-sign-update", argv, stdin_bytes=key_stdin, cwd=cwd)
    if is_feed:
        return ""
    lines = [line.strip() for line in stdout.decode("ascii", errors="strict").splitlines() if line.strip()]
    if len(lines) != 1:
        raise FeedError("sparkle-sign-update did not emit a single signature line")
    decode_canonical_b64(lines[0], 64, "Sparkle signature output")
    return lines[0]


def _verify_macos_signing_result(
    result_path: Path,
    *,
    version: str,
    build: int,
    commit: str,
    expected_bundle_public_key: str,
    zip_name: str,
    zip_sha: str,
    zip_bytes: int,
    dmg_path: Path | None,
) -> dict[str, object] | None:
    report = loads_strict_json(read_regular_file(result_path, 2 * 1024 * 1024, "signing-result.json"), "signing-result.json")
    if (
        report.get("schema_version") != 1
        or report.get("status") != "signed-notarized-stapled"
        or report.get("version") != version
        or type(report.get("build_number")) is not int
        or report.get("build_number") != build
        or report.get("source_revision") != commit
        or report.get("target") != MAC_TARGET
        or report.get("sparkle_public_ed_key") != expected_bundle_public_key
        or report.get("staple_validation") != "passed"
        or report.get("dmg_staple_validation") != "passed"
        or report.get("dmg_app_matches_zip") is not True
    ):
        raise FeedError("macOS signing-result.json does not certify signed, notarized, stapled artifacts for this build/key")
    rel_zip = report.get("release_archive")
    if rel_zip != {"name": zip_name, "sha256": zip_sha, "bytes": zip_bytes}:
        raise FeedError("macOS ZIP does not match post-staple release_archive in signing-result.json")
    helper_zip = report.get("final_archive")
    if (
        not isinstance(helper_zip, dict)
        or not isinstance(helper_zip.get("sha256"), str)
        or not SHA256_RE.fullmatch(helper_zip["sha256"])
    ):
        raise FeedError("macOS signing-result.json is missing valid pre-append final_archive SHA-256")
    if helper_zip["sha256"] == zip_sha:
        raise FeedError("Refusing to sign pre-build-info.json ZIP; sign the final post-append release_archive")
    dmg_record = None
    if dmg_path is not None:
        dmg_bytes, dmg_sha, _ = stream_file_hashes(dmg_path, max_bytes=MAX_ARCHIVE_BYTES, label="macOS DMG")
        expected_dmg = expected_macos_dmg_name(version, commit)
        if dmg_path.name != expected_dmg:
            raise FeedError("macOS DMG filename mismatch")
        dmg_record = {"name": dmg_path.name, "sha256": dmg_sha, "bytes": dmg_bytes}
        if report.get("release_dmg") != dmg_record or report.get("final_dmg") != dmg_record:
            raise FeedError("macOS DMG does not match stapled release_dmg in signing-result.json")
    return dmg_record


def sign_macos(
    *,
    version: str,
    build: int,
    commit: str,
    published_at: str,
    zip_path: Path,
    notes_html_path: Path,
    output_dir: Path,
    sign_update_bin: Path,
    public_key: str,
    private_key_env_value: str,
    signing_result_path: Path,
    dmg_path: Path | None = None,
    deltas: list[DeltaInput] | tuple[DeltaInput, ...] = (),
    existing_appcast_path: Path | None = None,
    previous_public_keys: list[str] | tuple[str, ...] = (),
    flat_notes_name: str | None = None,
    bundle_public_key: str | None = None,
) -> dict[str, object]:
    """Sign final post-staple macOS update assets and emit self-verified `appcast.xml`."""
    parse_semver(version)
    build = parse_build_number(build)
    validate_commit(commit)
    moment = parse_rfc3339_utc(published_at)
    pub_date = format_rfc2822_utc(moment)
    pub_raw = parse_sparkle_public_key(public_key)
    expected_bundle_pub = public_key
    if bundle_public_key is not None:
        parse_sparkle_public_key(bundle_public_key)
        expected_bundle_pub = bundle_public_key
    key_stdin = _validate_sparkle_private_key_env(private_key_env_value)
    sign_update = _validate_tool_binary(sign_update_bin, "sign_update")

    if signing_result_path is None:
        raise FeedError("macOS signing-result.json is required to prove notarized, stapled, post-append state")
    no_symlink_components(zip_path, "macOS ZIP")
    no_symlink_components(notes_html_path, "macOS release notes")
    no_symlink_components(signing_result_path, "signing-result.json")
    no_symlink_components(output_dir.parent, "output parent directory", allow_root_alias_leaf=True)
    if dmg_path is not None:
        no_symlink_components(dmg_path, "macOS DMG")
    if os.path.lexists(output_dir):
        raise FeedError("Output directory already exists; refusing to overwrite")
    expected_zip = expected_macos_zip_name(version, commit)
    if zip_path.name != expected_zip:
        raise FeedError("macOS ZIP filename does not match version/commit/arm64 contract")
    zip_size, zip_sha, _ = stream_file_hashes(zip_path, max_bytes=MAX_ARCHIVE_BYTES, label="macOS ZIP")
    dmg_record = _verify_macos_signing_result(
        signing_result_path,
        version=version,
        build=build,
        commit=commit,
        expected_bundle_public_key=expected_bundle_pub,
        zip_name=zip_path.name,
        zip_sha=zip_sha,
        zip_bytes=zip_size,
        dmg_path=dmg_path,
    )
    verify_macos_zip_identity(
        zip_path,
        version=version,
        build=build,
        expected_public_ed_key=expected_bundle_pub,
        expected_commit=commit,
    )

    notes_bytes = read_regular_file(notes_html_path, MAX_NOTES_HTML_BYTES, "macOS release notes HTML")
    validate_release_notes_html(notes_bytes)
    notes_sha = hashlib.sha256(notes_bytes).hexdigest()

    if len(deltas) > MAX_DELTAS_PER_ITEM:
        raise FeedError("Too many delta archives specified")
    seen_delta_from: set[int] = set()
    seen_delta_names: set[str] = set()
    delta_hashes: dict[str, tuple[int, str]] = {}
    for delta in deltas:
        no_symlink_components(delta.path, "delta archive")
        if not DELTA_NAME_RE.fullmatch(delta.path.name) or ".." in delta.path.name:
            raise FeedError("Invalid delta archive filename")
        if delta.path.name in seen_delta_names:
            raise FeedError("Duplicate delta archive filename")
        seen_delta_names.add(delta.path.name)
        from_b = parse_build_number(delta.from_build)
        if from_b >= build or from_b in seen_delta_from:
            raise FeedError("Delta deltaFrom must be strictly less than build and unique")
        seen_delta_from.add(from_b)
        parse_build_number(delta.sparkle_executable_size)
        if not LOCALE_LIST_RE.fullmatch(delta.sparkle_locales) or len(delta.sparkle_locales) > 512:
            raise FeedError("Invalid delta locales string")
        d_size, d_sha, _ = stream_file_hashes(delta.path, max_bytes=MAX_DELTA_BYTES, label="delta archive")
        delta_hashes[delta.path.name] = (d_size, d_sha)

    prior_items: list[ParsedAppcastItem] = []
    if existing_appcast_path is not None:
        no_symlink_components(existing_appcast_path, "existing appcast.xml")
        verify_keys = [public_key] + [k for k in previous_public_keys if k != public_key]
        existing = verify_macos_feed(existing_appcast_path, verify_keys)
        prior_items = list(existing["items"])
        if prior_items:
            if build <= prior_items[0].build:
                raise FeedError("Version downgrade/replay refused: build must exceed existing appcast latest build")
            if parse_semver(version) <= parse_semver(prior_items[0].version):
                raise FeedError("Version downgrade/replay refused: version must exceed existing appcast latest version")

    notes_rel = flat_notes_name if flat_notes_name is not None else f"notes/{version}.html"
    if flat_notes_name is not None and (not ASSET_NAME_RE.fullmatch(flat_notes_name) or ".." in flat_notes_name):
        raise FeedError("Invalid flat notes filename")

    output_dir.mkdir(mode=0o700)
    try:
        with private_key_workspace("gitturtle-sparkle-sign-") as work:
            staged_notes = work / f"{version}.html"
            staged_notes.write_bytes(notes_bytes)
            os.chmod(staged_notes, 0o600)
            notes_sig = _sign_with_sparkle_cli(sign_update, staged_notes, key_stdin, work, is_feed=False)
            if staged_notes.read_bytes() != notes_bytes:
                raise FeedError("sign_update unexpectedly mutated release notes HTML bytes")

            zip_sig = _sign_with_sparkle_cli(sign_update, zip_path, key_stdin, work, is_feed=False)

            parsed_deltas: list[ParsedDelta] = []
            delta_records: list[dict[str, object]] = []
            delta_map: dict[str, Path] = {}
            for delta in sorted(deltas, key=lambda d: d.from_build, reverse=True):
                d_size, d_sha = delta_hashes[delta.path.name]
                d_sig = _sign_with_sparkle_cli(sign_update, delta.path, key_stdin, work, is_feed=False)
                d_url = canonical_github_download_url(version, delta.path.name)
                parsed_deltas.append(ParsedDelta(
                    url=d_url,
                    from_build=delta.from_build,
                    sparkle_executable_size=delta.sparkle_executable_size,
                    sparkle_locales=delta.sparkle_locales,
                    length=d_size,
                    ed_signature=d_sig,
                ))
                delta_records.append({
                    "name": delta.path.name,
                    "url": d_url,
                    "from_build": delta.from_build,
                    "sparkle_executable_size": delta.sparkle_executable_size,
                    "sparkle_locales": delta.sparkle_locales,
                    "bytes": d_size,
                    "sha256": d_sha,
                    "ed_signature": d_sig,
                })
                delta_map[delta.path.name] = delta.path

            new_item = ParsedAppcastItem(
                title=f"GitTurtle {version}",
                pub_date=pub_date,
                build=build,
                version=version,
                minimum_system_version=MIN_MACOS_VERSION,
                release_notes_url=canonical_macos_notes_url(version),
                release_notes_signature=notes_sig,
                release_notes_length=len(notes_bytes),
                enclosure_url=canonical_github_download_url(version, zip_path.name),
                enclosure_length=zip_size,
                enclosure_signature=zip_sig,
                deltas=tuple(parsed_deltas),
            )
            unsigned_xml = render_appcast_xml([new_item, *prior_items])
            staged_appcast = work / "appcast.xml"
            staged_appcast.write_bytes(unsigned_xml)
            os.chmod(staged_appcast, 0o600)
            _sign_with_sparkle_cli(sign_update, staged_appcast, key_stdin, work, is_feed=True)
            signed_appcast_bytes = read_regular_file(staged_appcast, MAX_MANIFEST_BYTES, "signed appcast.xml")

            # Verify sign_update preserved exact XML bytes before appending signature block.
            content_after, _sig_after, _len_after = extract_sparkle_feed_signature(signed_appcast_bytes)
            if content_after != unsigned_xml:
                raise FeedError("sign_update unexpectedly altered appcast XML body bytes")

            partial_appcast = output_dir / ".appcast.xml.partial"
            partial_appcast.write_bytes(signed_appcast_bytes)
            os.chmod(partial_appcast, 0o644)
            final_notes = output_dir / notes_rel
            final_notes.parent.mkdir(mode=0o755, parents=True, exist_ok=True)
            partial_notes = final_notes.with_name(f".{final_notes.name}.partial")
            partial_notes.write_bytes(notes_bytes)
            os.chmod(partial_notes, 0o644)

            # Mandatory independent public-key-only self-verification BEFORE exposing outputs.
            verified = verify_macos_feed(
                partial_appcast,
                [public_key],
                zip_path=zip_path,
                notes_file=partial_notes,
                delta_paths=delta_map if delta_map else None,
                expected_version=version,
                expected_build=build,
                expected_commit=commit,
                bundle_public_key=expected_bundle_pub,
            )
            if verified["zip_sha256"] != zip_sha:
                raise FeedError("macOS ZIP bytes changed during signing (post-signature mutation refused)")
            if hashlib.sha256(partial_notes.read_bytes()).hexdigest() != notes_sha:
                raise FeedError("macOS release notes changed during signing")
            for name, (_sz, expected_d_sha) in delta_hashes.items():
                if verified["delta_sha256"].get(name) != expected_d_sha:
                    raise FeedError(f"Delta archive changed during signing: {name}")

        # Private key workspace is now shredded and deleted; atomically expose outputs.
        final_appcast = output_dir / "appcast.xml"
        partial_appcast.replace(final_appcast)
        partial_notes.replace(final_notes)

        receipt = {
            "schema_version": 1,
            "application": APP_ID,
            "channel": CHANNEL,
            "target": MAC_TARGET,
            "version": version,
            "build": build,
            "source_revision": commit,
            "published_at": published_at,
            "public_key_sha256": hashlib.sha256(pub_raw).hexdigest(),
            "post_staple_verified": signing_result_path is not None,
            "appcast": {
                "name": "appcast.xml",
                "sha256": hashlib.sha256(signed_appcast_bytes).hexdigest(),
                "bytes": len(signed_appcast_bytes),
                "item_count": len(prior_items) + 1,
            },
            "release_notes": {
                "name": notes_rel,
                "url": canonical_macos_notes_url(version),
                "sha256": notes_sha,
                "bytes": len(notes_bytes),
                "ed_signature": notes_sig,
            },
            "enclosure": {
                "name": zip_path.name,
                "url": canonical_github_download_url(version, zip_path.name),
                "sha256": zip_sha,
                "bytes": zip_size,
                "ed_signature": zip_sig,
            },
            "dmg_reference": dmg_record,
            "deltas": delta_records,
            "self_verification": "passed",
            "key_workspace_cleanup": "passed",
        }
        receipt_path = output_dir / "macos-update-signing-result.json"
        partial_receipt = output_dir / ".macos-update-signing-result.json.partial"
        partial_receipt.write_bytes((json.dumps(receipt, indent=2, sort_keys=True) + "\n").encode("utf-8"))
        os.chmod(partial_receipt, 0o644)
        partial_receipt.replace(receipt_path)
        return receipt
    except BaseException:
        shutil.rmtree(output_dir, ignore_errors=True)
        raise


# ---------------------------------------------------------------------------
# Linux minisign (prehashed BLAKE2b `ED`, allow_legacy=False) & manifest
# ---------------------------------------------------------------------------

def parse_minisign_signature(raw: bytes) -> tuple[bytes, bytes, str, bytes]:
    """Parse a strict 4-line prehashed `ED` minisign file; ignore untrusted comment."""
    if not raw or len(raw) > MAX_MINISIG_BYTES:
        raise FeedError("minisign signature is empty or exceeds 4 KiB cap")
    if b"\x00" in raw or b"\r" in raw:
        raise FeedError("minisign signature contains NUL or CR bytes")
    try:
        text = raw.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        raise FeedError("minisign signature must be valid UTF-8") from None
    lines = _split_lf_strict(text, "minisign signature", allow_trailing_lf=True)
    if len(lines) != 4:
        raise FeedError("minisign signature must contain exactly 4 lines")
    # Line 1 is untrusted comment — required prefix only, never parsed/logged/displayed.
    if not lines[0].startswith("untrusted comment: "):
        raise FeedError("minisign signature missing untrusted comment header")
    sig_blob = decode_canonical_b64(lines[1], MINISIGN_SIG_BYTES, "minisign signature body")
    alg = sig_blob[:2]
    if alg == b"Ed":
        raise FeedError("Legacy non-prehashed minisign signature ('Ed') is forbidden; require 'ED'")
    if alg != b"ED":
        raise FeedError("Unsupported minisign signature algorithm")
    keynum = sig_blob[2:10]
    signature = sig_blob[10:74]
    if not lines[2].startswith("trusted comment: "):
        raise FeedError("minisign signature missing trusted comment header")
    trusted_comment = lines[2][len("trusted comment: "):]
    if not trusted_comment.isascii() or any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in trusted_comment):
        raise FeedError("minisign trusted comment must be printable ASCII")
    global_sig = decode_canonical_b64(lines[3], 64, "minisign global signature")
    return keynum, signature, trusted_comment, global_sig


def verify_minisign_bytes(
    data: bytes,
    sig_raw: bytes,
    trusted_keys: dict[bytes, bytes],
    expected_trusted_comment: str,
    label: str,
) -> bytes:
    """Verify prehashed `ED` signature FIRST, then require exact trusted-comment byte equality."""
    keynum, signature, trusted_comment, global_sig = parse_minisign_signature(sig_raw)
    pubkey = trusted_keys.get(keynum)
    if pubkey is None:
        raise FeedError(f"{label} minisign signature uses untrusted keynum")
    prehash = hashlib.blake2b(data, digest_size=64).digest()
    if not ed25519.verify(pubkey, prehash, signature):
        raise FeedError(f"{label} minisign primary Ed25519 signature failed verification")
    if not ed25519.verify(pubkey, signature + trusted_comment.encode("ascii"), global_sig):
        raise FeedError(f"{label} minisign trusted-comment global signature failed verification")
    # Strictly AFTER Ed25519 verification succeeds: exact byte equality check.
    if trusted_comment.encode("ascii") != expected_trusted_comment.encode("ascii"):
        raise FeedError(f"{label} minisign trusted comment mismatch")
    return keynum


def verify_minisign_file(
    path: Path,
    sig_path: Path,
    trusted_keys: dict[bytes, bytes],
    expected_trusted_comment: str,
    *,
    expected_size: int,
    expected_sha256: str,
    label: str,
) -> bytes:
    """Stream-verify a prehashed `ED` minisign detached file signature in one read pass."""
    sig_raw = read_regular_file(sig_path, MAX_MINISIG_BYTES, f"{label} signature")
    keynum, signature, trusted_comment, global_sig = parse_minisign_signature(sig_raw)
    pubkey = trusted_keys.get(keynum)
    if pubkey is None:
        raise FeedError(f"{label} minisign signature uses untrusted keynum")
    actual_size, actual_sha, prehash = stream_file_hashes(path, max_bytes=MAX_ARCHIVE_BYTES, label=label)
    if actual_size != expected_size or actual_sha != expected_sha256:
        raise FeedError(f"{label} bytes or SHA-256 differ from signed manifest")
    if not ed25519.verify(pubkey, prehash, signature):
        raise FeedError(f"{label} minisign primary Ed25519 signature failed verification")
    if not ed25519.verify(pubkey, signature + trusted_comment.encode("ascii"), global_sig):
        raise FeedError(f"{label} minisign trusted-comment global signature failed verification")
    if trusted_comment.encode("ascii") != expected_trusted_comment.encode("ascii"):
        raise FeedError(f"{label} minisign trusted comment mismatch")
    return keynum


def validate_linux_manifest_schema(manifest: dict[str, object]) -> dict[str, object]:
    """Enforce exact `linux.json` schema (`schema_version == 1`, deny unknown fields)."""
    expected_root = {
        "schema_version", "application", "channel", "published_at",
        "version", "build", "source_revision", "release_notes_url",
        "summary", "targets",
    }
    if set(manifest) != expected_root:
        raise FeedError("linux.json has missing or unexpected root fields")
    if type(manifest["schema_version"]) is not int or manifest["schema_version"] != 1:
        raise FeedError("linux.json schema_version must be integer 1")
    if manifest["application"] != APP_ID:
        raise FeedError("linux.json application mismatch")
    if manifest["channel"] != CHANNEL:
        raise FeedError("linux.json channel must be 'stable'")
    parse_rfc3339_utc(manifest["published_at"])
    version = manifest["version"]
    parse_semver(version)
    if type(manifest["build"]) is not int or manifest["build"] < 1:
        raise FeedError("linux.json build must be a positive integer")
    build = parse_build_number(manifest["build"])
    commit = validate_commit(manifest["source_revision"])
    if manifest["release_notes_url"] != canonical_release_notes_tag_url(version):
        raise FeedError("linux.json release_notes_url must match canonical GitHub release tag URL")
    validate_plain_text(manifest["summary"], max_bytes=MAX_SUMMARY_BYTES, label="linux.json summary")

    targets = manifest["targets"]
    if not isinstance(targets, dict) or set(targets) != set(LINUX_TARGETS):
        raise FeedError("linux.json targets must declare exact x86_64 and aarch64 Linux targets")
    expected_entry = {"url", "signature_url", "size", "sha256"}
    for target in LINUX_TARGETS:
        entry = targets[target]
        if not isinstance(entry, dict) or set(entry) != expected_entry:
            raise FeedError(f"linux.json target {target} has missing or unexpected fields")
        archive_name = expected_linux_archive_name(version, commit, target)
        expected_url = canonical_github_download_url(version, archive_name)
        expected_sig_url = canonical_github_download_url(version, archive_name + ".minisig")
        if entry["url"] != expected_url:
            raise FeedError(f"linux.json target {target} url mismatch")
        if entry["signature_url"] != expected_sig_url:
            raise FeedError(f"linux.json target {target} signature_url mismatch")
        size = entry["size"]
        if type(size) is not int or not 1 <= size <= MAX_ARCHIVE_BYTES:
            raise FeedError(f"linux.json target {target} size out of range")
        validate_sha256(entry["sha256"], f"{target} sha256")
    return manifest


def verify_linux_feed(
    manifest_path: Path,
    manifest_sig_path: Path,
    public_keys: list[str] | tuple[str, ...],
    *,
    archives: dict[str, tuple[Path, Path]] | None = None,
    expected_version: str | None = None,
    expected_build: int | None = None,
    expected_commit: str | None = None,
) -> dict[str, object]:
    """Verify `linux.json` + `linux.json.minisig` and optional per-target `.tar.gz` + `.minisig`."""
    trusted_keys = parse_minisign_public_keys(public_keys)
    manifest_raw = read_regular_file(manifest_path, MAX_MANIFEST_BYTES, "linux.json")
    manifest_sig_raw = read_regular_file(manifest_sig_path, MAX_MINISIG_BYTES, "linux.json.minisig")

    # Verify raw Ed25519 signature over manifest bytes BEFORE parsing JSON structure.
    keynum, signature, trusted_comment, global_sig = parse_minisign_signature(manifest_sig_raw)
    pubkey = trusted_keys.get(keynum)
    if pubkey is None:
        raise FeedError("linux.json.minisig uses untrusted keynum")
    prehash = hashlib.blake2b(manifest_raw, digest_size=64).digest()
    if not ed25519.verify(pubkey, prehash, signature):
        raise FeedError("linux.json.minisig primary Ed25519 signature failed verification")
    if not ed25519.verify(pubkey, signature + trusted_comment.encode("ascii"), global_sig):
        raise FeedError("linux.json.minisig trusted-comment global signature failed verification")

    manifest = validate_linux_manifest_schema(loads_strict_json(manifest_raw, "linux.json"))
    version = manifest["version"]
    build = manifest["build"]
    commit = manifest["source_revision"]
    expected_comment = canonical_linux_manifest_comment(version, build, commit)
    if trusted_comment.encode("ascii") != expected_comment.encode("ascii"):
        raise FeedError("linux.json.minisig trusted comment mismatch")

    if expected_version is not None and version != expected_version:
        raise FeedError("linux.json version mismatch")
    if expected_build is not None and build != parse_build_number(expected_build):
        raise FeedError("linux.json build mismatch")
    if expected_commit is not None and commit != validate_commit(expected_commit):
        raise FeedError("linux.json source_revision mismatch")

    verified_archives: dict[str, str] = {}
    if archives is not None:
        if set(archives) != set(LINUX_TARGETS):
            raise FeedError("Linux verification requires both x86_64 and aarch64 targets together")
        for target in LINUX_TARGETS:
            tar_path, sig_path = archives[target]
            entry = manifest["targets"][target]
            expected_name = expected_linux_archive_name(version, commit, target)
            if tar_path.name != expected_name or sig_path.name != expected_name + ".minisig":
                raise FeedError(f"Linux archive or signature filename mismatch for {target}")
            archive_comment = canonical_linux_archive_comment(
                target, version, build, commit, entry["sha256"], entry["size"],
            )
            archive_keynum = verify_minisign_file(
                tar_path,
                sig_path,
                trusted_keys,
                archive_comment,
                expected_size=entry["size"],
                expected_sha256=entry["sha256"],
                label=target,
            )
            if archive_keynum != keynum:
                raise FeedError("Manifest and archive minisign signatures must share the same keynum")
            verify_linux_tarball_arch(tar_path, target=target, version=version, build=build, commit=commit)
            verified_archives[target] = entry["sha256"]

    return {
        "status": "verified",
        "keynum_hex": keynum.hex(),
        "version": version,
        "build": build,
        "source_revision": commit,
        "manifest_sha256": hashlib.sha256(manifest_raw).hexdigest(),
        "manifest_bytes": len(manifest_raw),
        "manifest_sig_sha256": hashlib.sha256(manifest_sig_raw).hexdigest(),
        "archive_sha256": verified_archives,
    }


def _sign_with_minisign_cli(
    minisign_bin: Path,
    key_file: Path,
    input_file: Path,
    output_sig: Path,
    trusted_comment: str,
    password_stdin: bytes,
    cwd: Path,
) -> None:
    argv = [
        str(minisign_bin),
        "-S",
        "-H",
        "-s", str(key_file),
        "-c", "signature from GitTurtle release key",
        "-t", trusted_comment,
        "-x", str(output_sig),
        "-m", str(input_file),
    ]
    run_signing_tool("minisign", argv, stdin_bytes=password_stdin, cwd=cwd)


def sign_linux(
    *,
    version: str,
    build: int,
    commit: str,
    published_at: str,
    summary: str,
    x86_64_path: Path,
    aarch64_path: Path,
    output_dir: Path,
    minisign_bin: Path,
    public_keys: list[str] | tuple[str, ...],
    private_key_env_value: str,
    password_env_value: str = "",
    expected_x86_64_sha256: str | None = None,
    expected_aarch64_sha256: str | None = None,
    existing_manifest_path: Path | None = None,
    existing_signature_path: Path | None = None,
) -> dict[str, object]:
    """Generate and prehashed-minisign `linux.json` and both Linux `.tar.gz` archives."""
    parse_semver(version)
    build = parse_build_number(build)
    validate_commit(commit)
    parse_rfc3339_utc(published_at)
    clean_summary = validate_plain_text(summary, max_bytes=MAX_SUMMARY_BYTES, label="summary")
    parse_minisign_public_keys(public_keys)
    secret_bytes, encrypted = _parse_minisign_secret_key_env(private_key_env_value)
    if encrypted:
        if not password_env_value or len(password_env_value.encode("utf-8", errors="replace")) > MAX_PASSWORD_BYTES:
            raise FeedError("Encrypted minisign secret key requires a valid passphrase")
        if any(ch in password_env_value for ch in ("\x00", "\r", "\n")):
            raise FeedError("Minisign passphrase contains forbidden newline or NUL byte")
        password_stdin = (password_env_value + "\n").encode("utf-8")
    else:
        if password_env_value:
            raise FeedError("Passphrase supplied for an unencrypted minisign secret key")
        password_stdin = b""
    minisign = _validate_tool_binary(minisign_bin, "minisign")

    no_symlink_components(x86_64_path, "x86_64 Linux archive")
    no_symlink_components(aarch64_path, "aarch64 Linux archive")
    no_symlink_components(output_dir.parent, "output parent directory", allow_root_alias_leaf=True)
    if os.path.lexists(output_dir):
        raise FeedError("Output directory already exists; refusing to overwrite")

    if (existing_manifest_path is None) != (existing_signature_path is None):
        raise FeedError("Both --existing-manifest and --existing-signature must be provided together")
    if existing_manifest_path is not None and existing_signature_path is not None:
        no_symlink_components(existing_manifest_path, "existing linux.json")
        no_symlink_components(existing_signature_path, "existing linux.json.minisig")
        prev = verify_linux_feed(existing_manifest_path, existing_signature_path, public_keys)
        if build <= prev["build"]:
            raise FeedError("Version downgrade/replay refused: build must exceed existing linux.json build")
        if parse_semver(version) <= parse_semver(prev["version"]):
            raise FeedError("Version downgrade/replay refused: version must exceed existing linux.json version")

    target_paths = {
        "x86_64-unknown-linux-gnu": (x86_64_path, expected_x86_64_sha256),
        "aarch64-unknown-linux-gnu": (aarch64_path, expected_aarch64_sha256),
    }
    target_entries: dict[str, dict[str, object]] = {}
    for target in LINUX_TARGETS:
        path, expected_sha = target_paths[target]
        size, sha, _ = stream_file_hashes(path, max_bytes=MAX_ARCHIVE_BYTES, label=target)
        if expected_sha is not None and sha != validate_sha256(expected_sha, f"expected {target} sha256"):
            raise FeedError(f"Expected SHA-256 mismatch for {target}")
        verify_linux_tarball_arch(path, target=target, version=version, build=build, commit=commit)
        target_entries[target] = {
            "url": canonical_github_download_url(version, path.name),
            "signature_url": canonical_github_download_url(version, path.name + ".minisig"),
            "size": size,
            "sha256": sha,
        }

    manifest_obj = {
        "schema_version": 1,
        "application": APP_ID,
        "channel": CHANNEL,
        "published_at": published_at,
        "version": version,
        "build": build,
        "source_revision": commit,
        "release_notes_url": canonical_release_notes_tag_url(version),
        "summary": clean_summary,
        "targets": {target: target_entries[target] for target in LINUX_TARGETS},
    }
    validate_linux_manifest_schema(manifest_obj)
    manifest_bytes = (json.dumps(manifest_obj, indent=2, ensure_ascii=False) + "\n").encode("utf-8")
    if len(manifest_bytes) > MAX_MANIFEST_BYTES:
        raise FeedError("linux.json exceeds 256 KiB cap")

    output_dir.mkdir(mode=0o700)
    try:
        with private_key_workspace("gitturtle-linux-sign-") as work:
            key_file = write_secret_file(work, "minisign.key", secret_bytes)
            try:
                staged_manifest = work / "linux.json"
                staged_manifest.write_bytes(manifest_bytes)
                os.chmod(staged_manifest, 0o600)
                staged_manifest_sig = work / "linux.json.minisig"
                _sign_with_minisign_cli(
                    minisign,
                    key_file,
                    staged_manifest,
                    staged_manifest_sig,
                    canonical_linux_manifest_comment(version, build, commit),
                    password_stdin,
                    work,
                )
                staged_archive_sigs: dict[str, Path] = {}
                for target in LINUX_TARGETS:
                    tar_path = target_paths[target][0]
                    entry = target_entries[target]
                    sig_out = work / (tar_path.name + ".minisig")
                    _sign_with_minisign_cli(
                        minisign,
                        key_file,
                        tar_path,
                        sig_out,
                        canonical_linux_archive_comment(
                            target, version, build, commit, entry["sha256"], entry["size"],
                        ),
                        password_stdin,
                        work,
                    )
                    staged_archive_sigs[target] = sig_out
            finally:
                secure_wipe_file(key_file)

            partial_manifest = output_dir / ".linux.json.partial"
            partial_manifest.write_bytes(manifest_bytes)
            os.chmod(partial_manifest, 0o644)
            manifest_sig_bytes = read_regular_file(staged_manifest_sig, MAX_MINISIG_BYTES, "linux.json.minisig")
            partial_manifest_sig = output_dir / ".linux.json.minisig.partial"
            partial_manifest_sig.write_bytes(manifest_sig_bytes)
            os.chmod(partial_manifest_sig, 0o644)

            partial_sigs: dict[str, tuple[Path, Path, bytes]] = {}
            verify_map: dict[str, tuple[Path, Path]] = {}
            for target in LINUX_TARGETS:
                tar_path = target_paths[target][0]
                sig_bytes = read_regular_file(staged_archive_sigs[target], MAX_MINISIG_BYTES, f"{target}.minisig")
                final_sig = output_dir / (tar_path.name + ".minisig")
                # Name staged sig with exact `<archive>.minisig` inside private work dir for verification.
                partial_sig = output_dir / f".{final_sig.name}.partial"
                partial_sig.write_bytes(sig_bytes)
                os.chmod(partial_sig, 0o644)
                partial_sigs[target] = (partial_sig, final_sig, sig_bytes)
                verify_map[target] = (tar_path, staged_archive_sigs[target])

            verified = verify_linux_feed(
                partial_manifest,
                partial_manifest_sig,
                public_keys,
                archives=verify_map,
                expected_version=version,
                expected_build=build,
                expected_commit=commit,
            )
            for target in LINUX_TARGETS:
                if verified["archive_sha256"].get(target) != target_entries[target]["sha256"]:
                    raise FeedError(f"Linux archive bytes changed during signing: {target}")

        partial_manifest.replace(output_dir / "linux.json")
        partial_manifest_sig.replace(output_dir / "linux.json.minisig")
        sig_records: dict[str, dict[str, object]] = {}
        for target in LINUX_TARGETS:
            partial_sig, final_sig, sig_bytes = partial_sigs[target]
            partial_sig.replace(final_sig)
            sig_records[target] = {
                "archive": target_paths[target][0].name,
                "archive_sha256": target_entries[target]["sha256"],
                "archive_bytes": target_entries[target]["size"],
                "signature": final_sig.name,
                "signature_sha256": hashlib.sha256(sig_bytes).hexdigest(),
                "signature_bytes": len(sig_bytes),
            }

        receipt = {
            "schema_version": 1,
            "application": APP_ID,
            "channel": CHANNEL,
            "version": version,
            "build": build,
            "source_revision": commit,
            "published_at": published_at,
            "keynum_hex": verified["keynum_hex"],
            "manifest": {
                "name": "linux.json",
                "sha256": hashlib.sha256(manifest_bytes).hexdigest(),
                "bytes": len(manifest_bytes),
            },
            "manifest_signature": {
                "name": "linux.json.minisig",
                "sha256": hashlib.sha256(manifest_sig_bytes).hexdigest(),
                "bytes": len(manifest_sig_bytes),
            },
            "targets": sig_records,
            "self_verification": "passed",
            "key_workspace_cleanup": "passed",
        }
        partial_receipt = output_dir / ".linux-update-signing-result.json.partial"
        partial_receipt.write_bytes((json.dumps(receipt, indent=2, sort_keys=True) + "\n").encode("utf-8"))
        os.chmod(partial_receipt, 0o644)
        partial_receipt.replace(output_dir / "linux-update-signing-result.json")
        return receipt
    except BaseException:
        shutil.rmtree(output_dir, ignore_errors=True)
        raise


# ---------------------------------------------------------------------------
# CLI interface
# ---------------------------------------------------------------------------

def _parse_delta_arg(spec: str) -> DeltaInput:
    """Parse `PATH|FROM_BUILD|SPARKLE_EXEC_SIZE|LOCALES`."""
    parts = spec.split("|")
    if len(parts) != 4:
        raise FeedError("--delta must have format PATH|FROM_BUILD|SPARKLE_EXEC_SIZE|LOCALES")
    path_str, from_str, size_str, locales = parts
    return DeltaInput(
        path=Path(os.path.abspath(path_str)),
        from_build=parse_build_number(from_str),
        sparkle_executable_size=parse_build_number(size_str),
        sparkle_locales=locales,
    )


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    sm = sub.add_parser("sign-macos", help="Sign post-staple macOS ZIP/notes/deltas and appcast.xml")
    sm.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    sm.add_argument("--version", required=True)
    sm.add_argument("--build", type=int, required=True)
    sm.add_argument("--commit", required=True)
    sm.add_argument("--published-at", required=True, help="UTC RFC 3339 timestamp YYYY-MM-DDTHH:MM:SSZ")
    sm.add_argument("--zip", type=Path, required=True, help="Final post-staple, post-build-info.json ZIP")
    sm.add_argument("--dmg", type=Path, help="Optional final stapled DMG for receipt cross-check")
    sm.add_argument("--signing-result", type=Path, required=True, help="Required macos-signing-result.json enforcing post-staple post-append order")
    sm.add_argument("--bundle-public-key", help="Optional Info.plist SUPublicEDKey during planned K1->K2 bridge key rotation")
    sm.add_argument("--notes-html", type=Path, required=True, help="CSP-hardened HTML release notes file")
    sm.add_argument("--flat-notes-name", help="Optional flat filename for notes output (for GitHub Release assets)")
    sm.add_argument("--delta", action="append", default=[], help="PATH|FROM_BUILD|SPARKLE_EXEC_SIZE|LOCALES")
    sm.add_argument("--existing-appcast", type=Path, help="Existing signed appcast.xml to append onto")
    sm.add_argument("--previous-public-key", action="append", default=[], help="Prior Sparkle public key during rotation")
    sm.add_argument("--public-key", help="Override Sparkle Ed25519 public key (default: updater-config.json)")
    sm.add_argument("--sign-update", type=Path, required=True, help="Path to pinned Sparkle sign_update binary")
    sm.add_argument("--key-env", default="SPARKLE_EDDSA_PRIVATE_KEY")
    sm.add_argument("--output-dir", type=Path, required=True)

    vm = sub.add_parser("verify-macos", help="Verify signed appcast.xml using public key(s) only")
    vm.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    vm.add_argument("--appcast", type=Path, required=True)
    vm.add_argument("--zip", type=Path)
    vm.add_argument("--notes-file", type=Path)
    vm.add_argument("--notes-dir", type=Path)
    vm.add_argument("--delta", action="append", type=Path, default=[])
    vm.add_argument("--public-key", action="append", default=[])
    vm.add_argument("--bundle-public-key", help="Optional Info.plist SUPublicEDKey during planned K1->K2 bridge key rotation")
    vm.add_argument("--expected-version")
    vm.add_argument("--expected-build", type=int)
    vm.add_argument("--expected-commit")

    sl = sub.add_parser("sign-linux", help="Generate and prehashed-minisign linux.json and both tarballs")
    sl.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    sl.add_argument("--version", required=True)
    sl.add_argument("--build", type=int, required=True)
    sl.add_argument("--commit", required=True)
    sl.add_argument("--published-at", required=True, help="UTC RFC 3339 timestamp YYYY-MM-DDTHH:MM:SSZ")
    sl.add_argument("--summary", required=True)
    sl.add_argument("--x86-64", dest="x86_64", type=Path, required=True)
    sl.add_argument("--aarch64", type=Path, required=True)
    sl.add_argument("--expected-x86-64-sha256")
    sl.add_argument("--expected-aarch64-sha256")
    sl.add_argument("--existing-manifest", type=Path)
    sl.add_argument("--existing-signature", type=Path)
    sl.add_argument("--public-key", action="append", default=[])
    sl.add_argument("--minisign", type=Path, required=True, help="Path to pinned minisign binary")
    sl.add_argument("--key-env", default="LINUX_MINISIGN_PRIVATE_KEY")
    sl.add_argument("--password-env", default="LINUX_MINISIGN_KEY_PASSWORD")
    sl.add_argument("--output-dir", type=Path, required=True)

    vl = sub.add_parser("verify-linux", help="Verify signed linux.json and optional tarballs using public key(s) only")
    vl.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    vl.add_argument("--manifest", type=Path, required=True)
    vl.add_argument("--signature", type=Path, required=True)
    vl.add_argument("--x86-64", dest="x86_64", type=Path)
    vl.add_argument("--x86-64-sig", dest="x86_64_sig", type=Path)
    vl.add_argument("--aarch64", type=Path)
    vl.add_argument("--aarch64-sig", dest="aarch64_sig", type=Path)
    vl.add_argument("--public-key", action="append", default=[])
    vl.add_argument("--expected-version")
    vl.add_argument("--expected-build", type=int)
    vl.add_argument("--expected-commit")

    rn = sub.add_parser("render-notes-html", help="Render deterministic CSP-hardened macOS release notes HTML")
    rn.add_argument("--version", required=True)
    rn.add_argument("--summary", required=True)
    rn.add_argument("--highlight", action="append", default=[])
    rn.add_argument("--output", type=Path, required=True)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    os.umask(0o077)
    try:
        with cancellation_handler():
            if args.command == "render-notes-html":
                if os.path.lexists(args.output):
                    raise FeedError("Release notes output already exists")
                html = render_release_notes_html(args.version, args.summary, args.highlight)
                args.output.parent.mkdir(parents=True, exist_ok=True)
                with args.output.open("xb") as stream:
                    stream.write(html)
                os.chmod(args.output, 0o644)
                print(f"Rendered {args.output.name} ({len(html)} bytes, sha256 {hashlib.sha256(html).hexdigest()})")
            elif args.command == "sign-macos":
                for raw_p, lbl, leaf_alias in (
                    (args.zip, "macOS ZIP", False),
                    (args.notes_html, "macOS release notes", False),
                    (args.signing_result, "signing-result.json", False),
                    (args.output_dir.parent, "output parent directory", True),
                    *(([(args.dmg, "macOS DMG", False)] if args.dmg else [])),
                    *(([(args.existing_appcast, "existing appcast.xml", False)] if args.existing_appcast else [])),
                ):
                    no_symlink_components(raw_p, lbl, allow_root_alias_leaf=leaf_alias)
                cfg = load_config(args.config, require_keys=(args.public_key is None))
                pub_key = args.public_key or cfg["macos"]["sparkle_public_ed_key"]
                key_val = os.environ.get(args.key_env, "")
                deltas = [_parse_delta_arg(spec) for spec in args.delta]
                receipt = sign_macos(
                    version=args.version,
                    build=args.build,
                    commit=args.commit,
                    published_at=args.published_at,
                    zip_path=Path(os.path.abspath(args.zip)),
                    notes_html_path=Path(os.path.abspath(args.notes_html)),
                    output_dir=Path(os.path.abspath(args.output_dir)),
                    sign_update_bin=args.sign_update,
                    public_key=pub_key,
                    private_key_env_value=key_val,
                    signing_result_path=Path(os.path.abspath(args.signing_result)),
                    dmg_path=Path(os.path.abspath(args.dmg)) if args.dmg else None,
                    deltas=deltas,
                    existing_appcast_path=Path(os.path.abspath(args.existing_appcast)) if args.existing_appcast else None,
                    previous_public_keys=args.previous_public_key,
                    flat_notes_name=args.flat_notes_name,
                    bundle_public_key=args.bundle_public_key,
                )
                print(
                    f"Signed and self-verified appcast.xml ({receipt['appcast']['bytes']} bytes, "
                    f"sha256 {receipt['appcast']['sha256']})"
                )
            elif args.command == "verify-macos":
                no_symlink_components(args.appcast, "appcast.xml")
                if args.zip:
                    no_symlink_components(args.zip, "macOS ZIP")
                if args.notes_file:
                    no_symlink_components(args.notes_file, "macOS release notes")
                for dp in args.delta:
                    no_symlink_components(dp, "delta archive")
                cfg = load_config(args.config, require_keys=(not args.public_key))
                keys = args.public_key or [cfg["macos"]["sparkle_public_ed_key"]]
                delta_map = {p.name: Path(os.path.abspath(p)) for p in args.delta} if args.delta else None
                result = verify_macos_feed(
                    Path(os.path.abspath(args.appcast)),
                    keys,
                    zip_path=Path(os.path.abspath(args.zip)) if args.zip else None,
                    notes_file=Path(os.path.abspath(args.notes_file)) if args.notes_file else None,
                    notes_dir=Path(os.path.abspath(args.notes_dir)) if args.notes_dir else None,
                    delta_paths=delta_map,
                    expected_version=args.expected_version,
                    expected_build=args.expected_build,
                    expected_commit=args.expected_commit,
                    bundle_public_key=args.bundle_public_key,
                )
                print(
                    f"Verified appcast.xml ({result['item_count']} item(s), "
                    f"latest {result['latest_version']} build {result['latest_build']})"
                )
            elif args.command == "sign-linux":
                no_symlink_components(args.x86_64, "x86_64 Linux archive")
                no_symlink_components(args.aarch64, "aarch64 Linux archive")
                no_symlink_components(args.output_dir.parent, "output parent directory", allow_root_alias_leaf=True)
                if args.existing_manifest:
                    no_symlink_components(args.existing_manifest, "existing linux.json")
                if args.existing_signature:
                    no_symlink_components(args.existing_signature, "existing linux.json.minisig")
                cfg = load_config(args.config, require_keys=(not args.public_key))
                keys = args.public_key or cfg["linux"]["minisign_public_keys"]
                key_val = os.environ.get(args.key_env, "")
                pw_val = os.environ.get(args.password_env, "")
                receipt = sign_linux(
                    version=args.version,
                    build=args.build,
                    commit=args.commit,
                    published_at=args.published_at,
                    summary=args.summary,
                    x86_64_path=Path(os.path.abspath(args.x86_64)),
                    aarch64_path=Path(os.path.abspath(args.aarch64)),
                    output_dir=Path(os.path.abspath(args.output_dir)),
                    minisign_bin=args.minisign,
                    public_keys=keys,
                    private_key_env_value=key_val,
                    password_env_value=pw_val,
                    expected_x86_64_sha256=args.expected_x86_64_sha256,
                    expected_aarch64_sha256=args.expected_aarch64_sha256,
                    existing_manifest_path=Path(os.path.abspath(args.existing_manifest)) if args.existing_manifest else None,
                    existing_signature_path=Path(os.path.abspath(args.existing_signature)) if args.existing_signature else None,
                )
                print(
                    f"Signed and self-verified linux.json ({receipt['manifest']['bytes']} bytes, "
                    f"keynum {receipt['keynum_hex']}, sha256 {receipt['manifest']['sha256']})"
                )
            elif args.command == "verify-linux":
                cfg = load_config(args.config, require_keys=(not args.public_key))
                keys = args.public_key or cfg["linux"]["minisign_public_keys"]
                archive_args = (args.x86_64, args.x86_64_sig, args.aarch64, args.aarch64_sig)
                archives = None
                if any(a is not None for a in archive_args):
                    if not all(a is not None for a in archive_args):
                        raise FeedError("Provide both Linux archives and both .minisig files together")
                    archives = {
                        "x86_64-unknown-linux-gnu": (Path(os.path.abspath(args.x86_64)), Path(os.path.abspath(args.x86_64_sig))),
                        "aarch64-unknown-linux-gnu": (Path(os.path.abspath(args.aarch64)), Path(os.path.abspath(args.aarch64_sig))),
                    }
                result = verify_linux_feed(
                    Path(os.path.abspath(args.manifest)),
                    Path(os.path.abspath(args.signature)),
                    keys,
                    archives=archives,
                    expected_version=args.expected_version,
                    expected_build=args.expected_build,
                    expected_commit=args.expected_commit,
                )
                print(
                    f"Verified linux.json (version {result['version']} build {result['build']}, "
                    f"keynum {result['keynum_hex']})"
                )
    except (FeedError, OSError, ValueError) as error:
        reason = str(error) if isinstance(error, FeedError) else "Update feed operation failed"
        print(f"Update feed refused: {reason}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
