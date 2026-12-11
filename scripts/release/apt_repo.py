#!/usr/bin/env python3
"""Fail-closed static Debian/Ubuntu APT repository builder, signer, and verifier.

Implements ADR 0006 (`docs/decisions/0006-apt-repository-and-sparkle-deltas.md`):
- Serves tiny static signed APT metadata under `https://gitturtle.com/apt/`:
  - `gitturtle-archive-keyring.asc` (ASCII-armored OpenPGP public key)
  - `dists/stable/InRelease` (inline clearsigned release index, Ed25519 + SHA-512)
  - `dists/stable/main/binary-{amd64,arm64}/Packages`, `Packages.gz` (deterministic
    `mtime=0`), and content-addressed `by-hash/{SHA256,SHA512}/<hex>` (`Acquire-By-Hash: yes`)
- Maps immutable `.deb` pool paths via exact static `302` entries in
  `website/public/_redirects` to canonical GitHub Releases download URLs (avoiding
  Cloudflare Pages' 25 MiB per-file asset limit and Git binary bloat).

Security properties:
- Enforces offline Certify-only primary key isolation (`sec#` stub only in CI; refuses
  any live primary secret key import when `require_subkey_only=True`) and signs strictly
  with the pinned 2-year Ed25519 signing subkey (`--local-user <SUBKEY_FINGERPRINT>!`).
- Never passes private keys or passphrases on CLI arguments, logs, or reports. Runs
  `gpg` inside a signal-guarded `0700` `GNUPGHOME`, terminates `gpg-agent` via
  `gpgconf --kill all`, and shreds all temporary files in `finally`.
- Independently verifies every signed `InRelease` using `gpgv --status-fd 1 --output`
  (and `sqv` cross-verification when installed), consuming ONLY the verifier's
  authenticated output payload (never regex-slicing raw `InRelease` text).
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
import io
import json
import lzma
import os
from pathlib import Path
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
import zlib

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[1]
DEFAULT_CONFIG = SCRIPT_DIR / "updater-config.json"

APP_ID = "com.gitturtle.GitTurtle"
REPOSITORY = "FernandoX7/GitTurtle"
WEBSITE_HOST = "gitturtle.com"
GITHUB_HOST = "github.com"

APT_REPO_URL = f"https://{WEBSITE_HOST}/apt/"
APT_KEYRING_URL = f"https://{WEBSITE_HOST}/apt/gitturtle-archive-keyring.asc"
APT_KEYRING_NAME = "gitturtle-archive-keyring.asc"
APT_SUITE = "stable"
APT_COMPONENT = "main"
APT_ARCHITECTURES = ("amd64", "arm64")
APT_ORIGIN = "GitTurtle"
APT_LABEL = "GitTurtle"
APT_DESCRIPTION = "Signed APT repository for GitTurtle (Ubuntu 24.04+, Pop!_OS, Debian 13+)"
APT_POOL_PREFIX = "pool/main/g/gitturtle/"
DEFAULT_RETAIN_VERSIONS = 3
MAX_RETAIN_VERSIONS = 10

# Byte and tool caps.
MAX_CONFIG_BYTES = 64 * 1024
MAX_INRELEASE_BYTES = 128 * 1024
MAX_PACKAGES_BYTES = 256 * 1024
MAX_KEYRING_BYTES = 64 * 1024
MAX_CONTROL_BYTES = 64 * 1024
MAX_REDIRECTS_BYTES = 128 * 1024
MAX_DEB_BYTES = 128 * 1024 * 1024
MAX_SECRET_KEY_BYTES = 64 * 1024
MAX_PASSPHRASE_BYTES = 4096
MAX_TOOL_OUTPUT = 256 * 1024
DEFAULT_TOOL_TIMEOUT = 120
HASH_CHUNK_BYTES = 1024 * 1024

FINGERPRINT_RE = re.compile(r"^[0-9A-F]{40}$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
SHA512_RE = re.compile(r"^[0-9a-f]{128}$")
SEMVER_RE = re.compile(r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)$")
COMMIT_RE = re.compile(r"^[0-9a-f]{40}$")
RFC3339_UTC_RE = re.compile(r"^[0-9]{4}-[0-9]{2}-[0-9]{2}T[0-9]{2}:[0-9]{2}:[0-9]{2}Z$")
DEB_ASSET_RE = re.compile(
    r"^GitTurtle-(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-([0-9a-f]{12})-linux-(amd64|arm64)\.deb$"
)
_NON_LF_LINE_SEPARATORS = frozenset("\r\x0b\x0c\x1c\x1d\x1e\x85\u2028\u2029")

FORBIDDEN_CONTROL_FIELDS = frozenset({
    "filename", "size", "md5sum", "sha1", "sha256", "sha512",
})
REQUIRED_CONTROL_FIELDS = frozenset({
    "package", "version", "section", "priority", "architecture",
    "installed-size", "maintainer", "homepage", "depends", "description",
})
CANONICAL_STANZA_ORDER = (
    "Package",
    "Version",
    "Architecture",
    "Maintainer",
    "Installed-Size",
    "Depends",
    "Recommends",
    "Suggests",
    "Section",
    "Priority",
    "Homepage",
    "Filename",
    "Size",
    "SHA256",
    "SHA512",
    "Description",
)
ALLOWED_CONTROL_FIELDS = frozenset(
    key.casefold()
    for key in CANONICAL_STANZA_ORDER
    if key not in {"Filename", "Size", "SHA256", "SHA512"}
)
MAX_CONTROL_TAR_BYTES = 2 * 1024 * 1024
MAX_CONTROL_TAR_MEMBERS = 256
ALLOWED_RELEASE_FIELDS = frozenset({
    "Origin", "Label", "Suite", "Codename", "Date",
    "Architectures", "Components", "Acquire-By-Hash", "Description",
    "SHA256", "SHA512",
})


class AptRepoError(ValueError):
    """Sanitized APT repository error; never embeds private keys, passphrases, or raw stderr."""


class AptRepoCancelled(AptRepoError):
    """Raised on SIGINT/SIGTERM so signal-guarded secret shredding completes."""


@dataclass(frozen=True)
class PackageStanza:
    version: str
    commit12: str
    architecture: str
    filename: str
    size: int
    sha256: str
    sha512: str
    fields: dict[str, str]

    @property
    def deb_name(self) -> str:
        return self.filename.rsplit("/", 1)[-1]

    @property
    def redirect_source(self) -> str:
        return f"/apt/{self.filename}"

    @property
    def redirect_target(self) -> str:
        return f"https://{GITHUB_HOST}/{REPOSITORY}/releases/download/v{self.version}/{self.deb_name}"


# ---------------------------------------------------------------------------
# Strict low-level file, path, hash, JSON, and signal-guarded workspace helpers
# ---------------------------------------------------------------------------

def _unique_json_object(pairs: list[tuple[str, object]]) -> dict[str, object]:
    result: dict[str, object] = {}
    for key, value in pairs:
        if key in result:
            raise AptRepoError(f"Duplicate JSON key: {key}")
        result[key] = value
    return result


def loads_strict_json(raw: bytes, label: str, *, limit: int = MAX_CONFIG_BYTES) -> dict[str, object]:
    if len(raw) > limit:
        raise AptRepoError(f"{label} exceeds size cap")
    try:
        value = json.loads(raw.decode("utf-8", errors="strict"), object_pairs_hook=_unique_json_object)
    except (UnicodeDecodeError, ValueError) as error:
        if isinstance(error, AptRepoError):
            raise
        raise AptRepoError(f"Invalid {label} JSON") from None
    if not isinstance(value, dict):
        raise AptRepoError(f"{label} must be a JSON object")
    return value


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
        cursor = Path(path.anchor) if path.anchor else Path("/")
        for part in path.parts[1:]:
            if part == ".":
                continue
            if part == "..":
                cursor = cursor.parent
                continue
            cursor = cursor / part
            if cursor.is_symlink() and not _is_darwin_root_alias(cursor):
                raise AptRepoError(f"{label} contains a symlinked path component")
    if path.is_symlink() and not (allow_root_alias_leaf and _is_darwin_root_alias(path)):
        raise AptRepoError(f"{label} contains a symlinked path component")
    for component in path.parents:
        if component.is_symlink() and not _is_darwin_root_alias(component):
            raise AptRepoError(f"{label} contains a symlinked path component")


def _open_regular_readonly(path: Path, label: str) -> tuple[int, os.stat_result]:
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    try:
        fd = os.open(path, flags)
    except OSError:
        raise AptRepoError(f"{label} is missing, symlinked, or unreadable") from None
    try:
        info = os.fstat(fd)
    except OSError:
        os.close(fd)
        raise AptRepoError(f"{label} could not be stated") from None
    if not stat.S_ISREG(info.st_mode):
        os.close(fd)
        raise AptRepoError(f"{label} must be a regular file (symlinks/special files rejected)")
    return fd, info


def read_regular_file(path: Path, limit: int, label: str) -> bytes:
    no_symlink_components(path, label)
    fd, info = _open_regular_readonly(path, label)
    try:
        if info.st_size > limit:
            raise AptRepoError(f"{label} exceeds size cap")
        with os.fdopen(fd, "rb", closefd=False) as stream:
            data = stream.read(limit + 1)
    finally:
        os.close(fd)
    if len(data) > limit:
        raise AptRepoError(f"{label} exceeds size cap")
    return data


def stream_file_digests(path: Path, *, max_bytes: int, label: str) -> tuple[int, str, str]:
    """Single-pass regular-file size + SHA-256 + SHA-512 via `O_NOFOLLOW`."""
    no_symlink_components(path, label)
    fd, info = _open_regular_readonly(path, label)
    sha256 = hashlib.sha256()
    sha512 = hashlib.sha512()
    total = 0
    try:
        if info.st_size < 1 or info.st_size > max_bytes:
            raise AptRepoError(f"{label} is empty or exceeds size cap")
        with os.fdopen(fd, "rb", closefd=False) as stream:
            while chunk := stream.read(HASH_CHUNK_BYTES):
                total += len(chunk)
                if total > max_bytes:
                    raise AptRepoError(f"{label} exceeds size cap")
                sha256.update(chunk)
                sha512.update(chunk)
    finally:
        os.close(fd)
    if total < 1:
        raise AptRepoError(f"{label} is empty")
    return total, sha256.hexdigest(), sha512.hexdigest()


def parse_semver(version: str) -> tuple[int, int, int]:
    if not isinstance(version, str):
        raise AptRepoError("Version must be a string")
    match = SEMVER_RE.fullmatch(version)
    if match is None:
        raise AptRepoError("Version must be exact numeric major.minor.patch without leading zeros")
    return (int(match.group(1)), int(match.group(2)), int(match.group(3)))


def validate_fingerprint(value: object, label: str = "OpenPGP fingerprint") -> str:
    if not isinstance(value, str) or not FINGERPRINT_RE.fullmatch(value):
        raise AptRepoError(f"{label} must be 40 uppercase hex characters")
    return value


def validate_sha256(value: object, label: str = "SHA-256") -> str:
    if not isinstance(value, str) or not SHA256_RE.fullmatch(value):
        raise AptRepoError(f"Invalid {label} digest")
    return value


def validate_sha512(value: object, label: str = "SHA-512") -> str:
    if not isinstance(value, str) or not SHA512_RE.fullmatch(value):
        raise AptRepoError(f"Invalid {label} digest")
    return value


def validate_commit(commit: str) -> str:
    if not isinstance(commit, str) or not COMMIT_RE.fullmatch(commit):
        raise AptRepoError("Source revision must be 40 lowercase hex digits")
    return commit


def parse_rfc3339_utc(value: str) -> datetime:
    if not isinstance(value, str) or not RFC3339_UTC_RE.fullmatch(value):
        raise AptRepoError("published_at must use UTC RFC 3339 format YYYY-MM-DDTHH:MM:SSZ")
    try:
        return datetime.strptime(value, "%Y-%m-%dT%H:%M:%SZ").replace(tzinfo=timezone.utc)
    except ValueError:
        raise AptRepoError("published_at is not a valid calendar timestamp") from None


def format_apt_release_date(moment: datetime) -> str:
    utc = moment.astimezone(timezone.utc)
    return format_datetime(utc, usegmt=True).replace("GMT", "UTC")


def validate_apt_release_date(value: str) -> str:
    if not isinstance(value, str) or not value.isascii() or len(value) > 64:
        raise AptRepoError("Invalid APT Release Date header")
    if any(ord(ch) < 32 or ord(ch) == 127 for ch in value):
        raise AptRepoError("Control character in APT Release Date header")
    if not (value.endswith(" UTC") or value.endswith(" +0000") or value.endswith(" GMT")):
        raise AptRepoError("APT Release Date must use UTC timezone")
    try:
        parsed = parsedate_to_datetime(value)
    except (TypeError, ValueError):
        raise AptRepoError("Invalid APT Release Date header") from None
    if parsed.tzinfo is None:
        raise AptRepoError("APT Release Date must include timezone")
    return value


def _write_all(fd: int, data: bytes) -> None:
    view = memoryview(data)
    written = 0
    while written < len(data):
        step = os.write(fd, view[written:])
        if step <= 0:
            raise OSError("Short write while wiping temporary secret")
        written += step


def secure_wipe_file(path: Path) -> None:
    nofollow = getattr(os, "O_NOFOLLOW", 0)
    flags = os.O_RDWR | nofollow
    try:
        fd = os.open(path, flags)
    except PermissionError:
        try:
            rfd = os.open(path, os.O_RDONLY | nofollow)
            try:
                if stat.S_ISREG(os.fstat(rfd).st_mode):
                    os.fchmod(rfd, 0o600)
            finally:
                os.close(rfd)
            fd = os.open(path, flags)
        except OSError:
            try:
                path.unlink(missing_ok=True)
            except OSError:
                pass
            return
    except OSError:
        try:
            path.unlink(missing_ok=True)
        except OSError:
            pass
        return
    try:
        info = os.fstat(fd)
        if stat.S_ISREG(info.st_mode) and info.st_size > 0:
            size = min(info.st_size, 1024 * 1024)
            for pattern in (os.urandom(size), b"\x00" * size):
                os.lseek(fd, 0, os.SEEK_SET)
                _write_all(fd, pattern)
                os.fsync(fd)
            os.ftruncate(fd, 0)
            os.fsync(fd)
    except OSError:
        pass
    finally:
        try:
            os.close(fd)
        except OSError:
            pass
        try:
            path.unlink(missing_ok=True)
        except OSError:
            pass


def _wipe_tree(root: Path) -> None:
    if not root.exists():
        return
    for directory, _folders, files in os.walk(root, topdown=False, followlinks=False):
        for name in files:
            candidate = Path(directory) / name
            try:
                st = candidate.lstat()
            except OSError:
                continue
            if stat.S_ISREG(st.st_mode):
                secure_wipe_file(candidate)
            else:
                try:
                    candidate.unlink(missing_ok=True)
                except OSError:
                    pass
    shutil.rmtree(root, ignore_errors=True)


def _private_temp_base() -> Path:
    if sys.platform == "darwin" and Path("/private/tmp").is_dir():
        return Path("/private/tmp")
    return Path(tempfile.gettempdir()).resolve()


@contextmanager
def cancellation_handler():
    previous: dict[int, object] = {}

    def _handle(_signum, _frame):
        raise AptRepoCancelled("APT repository operation interrupted by signal")

    for sig in (signal.SIGINT, signal.SIGTERM):
        previous[sig] = signal.signal(sig, _handle)
    try:
        yield
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


@contextmanager
def private_workspace(prefix: str, *, before_wipe=None):
    base = _private_temp_base()
    work = Path(tempfile.mkdtemp(prefix=prefix, dir=str(base)))
    os.chmod(work, 0o700)
    try:
        yield work
    finally:
        previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
        try:
            if before_wipe is not None:
                try:
                    before_wipe(work)
                except Exception:
                    pass
            _wipe_tree(work)
        finally:
            for sig, handler in previous.items():
                signal.signal(sig, handler)


def _run_tool(
    name: str,
    argv: list[str],
    *,
    stdin_bytes: bytes = b"",
    cwd: Path,
    timeout: int = DEFAULT_TOOL_TIMEOUT,
    max_output: int = MAX_TOOL_OUTPUT,
    capture_stdout: bool = True,
) -> tuple[int, bytes]:
    """Run an external tool with a cleared environment, bounded output, and process-group teardown."""
    env = {
        "PATH": "/usr/bin:/bin",
        "LC_ALL": "C",
        "TZ": "UTC",
        "HOME": str(cwd),
    }
    proc = subprocess.Popen(
        argv,
        stdin=subprocess.PIPE,
        stdout=subprocess.PIPE if capture_stdout else subprocess.DEVNULL,
        stderr=subprocess.PIPE,
        cwd=str(cwd),
        env=env,
        start_new_session=True,
    )
    deadline = time.monotonic() + timeout
    stdout_buf = bytearray()
    stderr_len = 0
    in_view = memoryview(stdin_bytes)
    in_off = 0
    sel = selectors.DefaultSelector()
    try:
        if proc.stdin is not None:
            os.set_blocking(proc.stdin.fileno(), False)
            if in_off < len(in_view):
                sel.register(proc.stdin, selectors.EVENT_WRITE, "stdin")
            else:
                proc.stdin.close()
        if proc.stdout is not None:
            os.set_blocking(proc.stdout.fileno(), False)
            sel.register(proc.stdout, selectors.EVENT_READ, "stdout")
        if proc.stderr is not None:
            os.set_blocking(proc.stderr.fileno(), False)
            sel.register(proc.stderr, selectors.EVENT_READ, "stderr")

        while sel.get_map():
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise AptRepoError(f"{name} timed out after {timeout}s")
            for key, _mask in sel.select(timeout=min(remaining, 0.25)):
                tag = key.data
                stream = key.fileobj
                if tag == "stdin":
                    try:
                        wrote = os.write(stream.fileno(), in_view[in_off:in_off + 65536])
                        in_off += wrote
                        if in_off >= len(in_view):
                            sel.unregister(stream)
                            stream.close()
                    except (BrokenPipeError, OSError):
                        sel.unregister(stream)
                        try:
                            stream.close()
                        except OSError:
                            pass
                elif tag == "stdout":
                    chunk = os.read(stream.fileno(), 65536)
                    if not chunk:
                        sel.unregister(stream)
                        stream.close()
                    else:
                        stdout_buf.extend(chunk)
                        if len(stdout_buf) > max_output:
                            raise AptRepoError(f"{name} stdout exceeded {max_output}-byte cap")
                elif tag == "stderr":
                    chunk = os.read(stream.fileno(), 65536)
                    if not chunk:
                        sel.unregister(stream)
                        stream.close()
                    else:
                        stderr_len += len(chunk)
                        if stderr_len > max_output:
                            raise AptRepoError(f"{name} stderr exceeded {max_output}-byte cap")
        remaining = max(0.1, deadline - time.monotonic())
        try:
            rc = proc.wait(timeout=remaining)
        except subprocess.TimeoutExpired:
            raise AptRepoError(f"{name} timed out after {timeout}s") from None
        return rc, bytes(stdout_buf)
    except BaseException:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except OSError:
            pass
        try:
            proc.wait(timeout=5)
        except Exception:
            pass
        raise
    finally:
        sel.close()


def _validate_executable(path: Path | str | None, default_name: str, *, required: bool = True) -> Path | None:
    if path is None:
        found = shutil.which(default_name, path="/usr/bin:/bin")
        if found is None:
            if required:
                raise AptRepoError(f"Required system tool is missing: {default_name}")
            return None
        candidate = Path(found)
    else:
        candidate = Path(os.path.abspath(str(path)))
    no_symlink_components(candidate, default_name)
    try:
        info = candidate.lstat()
    except OSError:
        raise AptRepoError(f"Tool is missing or unreadable: {default_name}") from None
    if not stat.S_ISREG(info.st_mode) or (info.st_mode & 0o111) == 0 or (info.st_mode & 0o7022) != 0:
        raise AptRepoError(f"Tool has unsafe type or permissions: {default_name}")
    return candidate


# ---------------------------------------------------------------------------
# Pure-Python RFC 4880 ASCII-armor dearmoring (with exact CRC-24 verification)
# ---------------------------------------------------------------------------

def _crc24_openpgp(data: bytes) -> int:
    crc = 0xB704CE
    for byte in data:
        crc ^= byte << 16
        for _ in range(8):
            crc <<= 1
            if crc & 0x1000000:
                crc ^= 0x1864CFB
    return crc & 0xFFFFFF


def dearmor_pgp_public_key(armored: bytes) -> bytes:
    """Decode an ASCII-armored OpenPGP public key block with strict RFC 4880 CRC-24 verification."""
    if not armored or len(armored) > MAX_KEYRING_BYTES:
        raise AptRepoError("OpenPGP public keyring is empty or exceeds size cap")
    if b"\x00" in armored:
        raise AptRepoError("OpenPGP public keyring contains NUL bytes")
    try:
        text = armored.decode("ascii", errors="strict")
    except UnicodeDecodeError:
        raise AptRepoError("OpenPGP public keyring must be valid ASCII armor") from None
    lines = text.replace("\r\n", "\n").split("\n")
    while lines and not lines[-1]:
        lines.pop()
    while lines and not lines[0]:
        lines.pop(0)
    begin = "-----BEGIN PGP PUBLIC KEY BLOCK-----"
    end = "-----END PGP PUBLIC KEY BLOCK-----"
    if len(lines) < 4 or lines[0] != begin or lines[-1] != end:
        raise AptRepoError("OpenPGP public keyring must contain a single armored public key block")
    inner = lines[1:-1]
    if any(line in (begin, end) for line in inner):
        raise AptRepoError("OpenPGP public keyring must not contain multiple armor blocks")

    idx = 0
    while idx < len(inner) and inner[idx] != "":
        hdr = inner[idx]
        if ": " not in hdr or any(ord(ch) < 0x20 or ord(ch) == 0x7F for ch in hdr):
            raise AptRepoError("Malformed OpenPGP armor header")
        idx += 1
    if idx >= len(inner) or inner[idx] != "":
        raise AptRepoError("OpenPGP armor missing blank separator line after headers")
    body_lines = inner[idx + 1:]
    if not body_lines:
        raise AptRepoError("OpenPGP armor body is empty")

    expected_crc: int | None = None
    if body_lines[-1].startswith("="):
        crc_b64 = body_lines.pop()[1:]
        if len(crc_b64) != 4:
            raise AptRepoError("Malformed OpenPGP armor CRC-24 line")
        try:
            crc_raw = base64.b64decode(crc_b64.encode("ascii"), validate=True)
        except (binascii.Error, ValueError):
            raise AptRepoError("Invalid base64 in OpenPGP armor CRC-24") from None
        if len(crc_raw) != 3:
            raise AptRepoError("Invalid OpenPGP armor CRC-24 length")
        expected_crc = int.from_bytes(crc_raw, "big")

    if not body_lines or any(not line or any(ch.isspace() for ch in line) for line in body_lines):
        raise AptRepoError("Malformed base64 line in OpenPGP public keyring")
    b64_payload = "".join(body_lines)
    try:
        raw = base64.b64decode(b64_payload.encode("ascii"), validate=True)
    except (binascii.Error, ValueError):
        raise AptRepoError("Malformed base64 body in OpenPGP public keyring") from None
    if not raw or (raw[0] & 0x80) == 0:
        raise AptRepoError("Decoded OpenPGP public keyring lacks packet header bit")
    if expected_crc is not None and _crc24_openpgp(raw) != expected_crc:
        raise AptRepoError("OpenPGP public keyring CRC-24 checksum mismatch")
    return raw


# ---------------------------------------------------------------------------
# Configuration loader
# ---------------------------------------------------------------------------

def load_apt_config(path: Path = DEFAULT_CONFIG, *, require_keys: bool = False) -> dict[str, object]:
    raw = read_regular_file(path, MAX_CONFIG_BYTES, "updater-config.json")
    data = loads_strict_json(raw, "updater-config.json")
    if data.get("schema_version") != 1 or data.get("application") != APP_ID:
        raise AptRepoError("Unsupported updater-config.json header")
    apt = data.get("apt")
    if not isinstance(apt, dict):
        raise AptRepoError("updater-config.json is missing apt section")
    if apt.get("repo_url") != APT_REPO_URL:
        raise AptRepoError("Unexpected apt.repo_url in updater-config.json")
    if apt.get("suite") != APT_SUITE or apt.get("component") != APT_COMPONENT:
        raise AptRepoError("Unexpected apt suite/component in updater-config.json")
    if apt.get("architectures") != list(APT_ARCHITECTURES):
        raise AptRepoError("Unexpected apt architectures in updater-config.json")
    retain = apt.get("retain_versions")
    if type(retain) is not int or not 1 <= retain <= MAX_RETAIN_VERSIONS:
        raise AptRepoError("apt.retain_versions must be an integer between 1 and 10")
    if apt.get("keyring_url") != APT_KEYRING_URL:
        raise AptRepoError("Unexpected apt.keyring_url in updater-config.json")

    primary = apt.get("primary_fingerprint")
    subkeys = apt.get("signing_subkey_fingerprints")
    pub_sha = apt.get("public_key_sha256")
    if not isinstance(primary, str) or not isinstance(pub_sha, str):
        raise AptRepoError("apt fingerprints and public_key_sha256 must be strings")
    if not isinstance(subkeys, list) or any(not isinstance(item, str) for item in subkeys):
        raise AptRepoError("apt.signing_subkey_fingerprints must be a list of strings")

    any_key = bool(primary or subkeys or pub_sha)
    if any_key:
        validate_fingerprint(primary, "apt.primary_fingerprint")
        if not subkeys:
            raise AptRepoError("apt.signing_subkey_fingerprints must be non-empty when primary_fingerprint is set")
        seen: set[str] = set()
        for sub in subkeys:
            validate_fingerprint(sub, "apt.signing_subkey_fingerprints entry")
            if sub == primary:
                raise AptRepoError("apt signing subkey fingerprint must be distinct from offline Certify primary key")
            if sub in seen:
                raise AptRepoError("Duplicate fingerprint in apt.signing_subkey_fingerprints")
            seen.add(sub)
        validate_sha256(pub_sha, "apt.public_key_sha256")
    elif require_keys:
        raise AptRepoError("apt OpenPGP fingerprints are not configured in updater-config.json")
    return apt


# ---------------------------------------------------------------------------
# .deb control extraction, parsing, and Debian Packages stanza formatting
# ---------------------------------------------------------------------------

def _bounded_gzip_decompress(data: bytes, max_bytes: int, label: str) -> bytes:
    """Stream-decompress gzip payload with an upfront hard byte cap."""
    try:
        with gzip.GzipFile(fileobj=io.BytesIO(data), mode="rb") as gz:
            out = gz.read(max_bytes + 1)
    except (OSError, EOFError, zlib.error):
        raise AptRepoError(f"{label} is not valid gzip") from None
    if len(out) > max_bytes:
        raise AptRepoError(f"Expanded {label} exceeds {max_bytes}-byte cap")
    return out


def _bounded_xz_decompress(data: bytes, max_bytes: int, label: str) -> bytes:
    """Stream-decompress xz/lzma payload with an upfront hard byte cap."""
    try:
        decompressor = lzma.LZMADecompressor()
        out = decompressor.decompress(data, max_length=max_bytes + 1)
    except (lzma.LZMAError, EOFError, OSError):
        raise AptRepoError(f"{label} is not valid xz/lzma") from None
    if len(out) > max_bytes or not decompressor.eof or decompressor.unused_data:
        raise AptRepoError(f"Expanded {label} exceeds {max_bytes}-byte cap or contains trailing data")
    return out


def _extract_control_from_ar(deb_path: Path) -> bytes:
    """Pure-Python fallback reading `control.tar{,.gz,.xz}` from a Debian `ar` archive."""
    fd, info = _open_regular_readonly(deb_path, ".deb package")
    try:
        if info.st_size < 8 or info.st_size > MAX_DEB_BYTES:
            raise AptRepoError(".deb package is empty or exceeds size cap")
        with os.fdopen(fd, "rb", closefd=False) as stream:
            magic = stream.read(8)
            if magic != b"!<arch>\n":
                raise AptRepoError(".deb package is not a valid ar archive")
            seen = 0
            while True:
                header = stream.read(60)
                if not header:
                    break
                if len(header) != 60 or header[58:60] != b"`\n":
                    raise AptRepoError("Malformed ar header inside .deb package")
                seen += 1
                if seen > 16:
                    raise AptRepoError(".deb archive contains too many ar members")
                member_name = header[0:16].decode("ascii", errors="strict").strip().rstrip("/")
                try:
                    member_size = int(header[48:58].decode("ascii", errors="strict").strip())
                except ValueError:
                    raise AptRepoError("Malformed ar member size inside .deb package") from None
                if member_size < 0 or member_size > MAX_DEB_BYTES:
                    raise AptRepoError("Invalid ar member size inside .deb package")
                if member_name in ("control.tar", "control.tar.gz", "control.tar.xz"):
                    if member_size > 1024 * 1024:
                        raise AptRepoError(".deb control archive exceeds 1 MiB cap")
                    raw_tar = stream.read(member_size)
                    if len(raw_tar) != member_size:
                        raise AptRepoError("Truncated control archive inside .deb package")
                    if member_name == "control.tar.gz":
                        raw_tar = _bounded_gzip_decompress(raw_tar, MAX_CONTROL_TAR_BYTES, ".deb control archive")
                    elif member_name == "control.tar.xz":
                        raw_tar = _bounded_xz_decompress(raw_tar, MAX_CONTROL_TAR_BYTES, ".deb control archive")
                    elif len(raw_tar) > MAX_CONTROL_TAR_BYTES:
                        raise AptRepoError("Expanded .deb control archive exceeds 2 MiB cap")
                    try:
                        with tarfile.open(fileobj=io.BytesIO(raw_tar), mode="r:") as tf:
                            control_bytes: bytes | None = None
                            member_count = 0
                            for member in tf:
                                member_count += 1
                                if member_count > MAX_CONTROL_TAR_MEMBERS:
                                    raise AptRepoError(".deb control archive exceeds member cap")
                                if member.name in ("control", "./control"):
                                    if control_bytes is not None:
                                        raise AptRepoError(".deb control archive contains duplicate control entries")
                                    if not member.isfile() or member.issparse() or member.size > MAX_CONTROL_BYTES:
                                        raise AptRepoError("Invalid control member inside .deb package")
                                    extracted = tf.extractfile(member)
                                    if extracted is None:
                                        raise AptRepoError("Unable to read control member inside .deb package")
                                    control_bytes = extracted.read(MAX_CONTROL_BYTES + 1)
                            if control_bytes is None:
                                raise AptRepoError(".deb control archive is missing control file")
                            return control_bytes
                    except (tarfile.TarError, EOFError, OSError):
                        raise AptRepoError("Malformed tar stream in .deb control archive") from None
                stream.seek(member_size + (member_size & 1), os.SEEK_CUR)
    finally:
        os.close(fd)
    raise AptRepoError(".deb package is missing supported control archive (install dpkg-deb for zstd .deb)")


def extract_deb_control_bytes(deb_path: Path, *, dpkg_deb_bin: Path | None = None) -> bytes:
    no_symlink_components(deb_path, ".deb package")
    tool = _validate_executable(dpkg_deb_bin, "dpkg-deb", required=False)
    if tool is not None:
        with private_workspace("gitturtle-dpkg-deb-") as work:
            rc, out = _run_tool(
                "dpkg-deb",
                [str(tool), "-f", str(deb_path)],
                cwd=work,
                timeout=30,
                max_output=MAX_CONTROL_BYTES,
            )
        if rc != 0:
            raise AptRepoError("dpkg-deb failed to read .deb control metadata")
        return out
    return _extract_control_from_ar(deb_path)


def parse_rfc822_stanza(text: str, label: str) -> dict[str, str]:
    """Strictly parse one Debian RFC 822 control stanza (LF-only, no duplicate keys)."""
    if "\x00" in text or any(ch in _NON_LF_LINE_SEPARATORS for ch in text):
        raise AptRepoError(f"{label} contains forbidden NUL, CR, or non-LF separator")
    lines = text.rstrip("\n").split("\n")
    if not lines or any(line.strip() == "" for line in lines):
        raise AptRepoError(f"{label} contains an unexpected blank or whitespace-only line")
    fields: dict[str, str] = {}
    seen_lower: set[str] = set()
    current_key: str | None = None
    for line in lines:
        if any((ord(ch) < 0x20 and ch != "\t") or ord(ch) == 0x7F for ch in line):
            raise AptRepoError(f"{label} contains forbidden control character")
        if line.startswith((" ", "\t")):
            if current_key is None:
                raise AptRepoError(f"{label} has continuation line before any field")
            fields[current_key] = fields[current_key] + "\n" + line
            continue
        if ":" not in line:
            raise AptRepoError(f"{label} has malformed field line")
        key, val = line.split(":", 1)
        if not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9-]{0,63}", key):
            raise AptRepoError(f"{label} has invalid field name: {key}")
        lower = key.casefold()
        if lower in seen_lower:
            raise AptRepoError(f"{label} has duplicate field: {key}")
        seen_lower.add(lower)
        fields[key] = val.strip()
        current_key = key
    return fields


def validate_deb_filename(name: str) -> tuple[str, str, str]:
    match = DEB_ASSET_RE.fullmatch(name)
    if match is None:
        raise AptRepoError(f"Invalid GitTurtle .deb filename: {name}")
    version = f"{match.group(1)}.{match.group(2)}.{match.group(3)}"
    commit12 = match.group(4)
    arch = match.group(5)
    return version, commit12, arch


def build_stanza_from_deb(
    deb_path: Path,
    *,
    expected_version: str | None = None,
    expected_commit: str | None = None,
    expected_arch: str | None = None,
    expected_sha256: str | None = None,
    dpkg_deb_bin: Path | None = None,
) -> PackageStanza:
    deb_version, deb_commit12, deb_arch = validate_deb_filename(deb_path.name)
    if expected_version is not None:
        parse_semver(expected_version)
        if deb_version != expected_version:
            raise AptRepoError(".deb filename version does not match expected release version")
    if expected_commit is not None:
        validate_commit(expected_commit)
        if deb_commit12 != expected_commit[:12]:
            raise AptRepoError(".deb filename commit prefix does not match expected commit")
    if expected_arch is not None:
        if expected_arch not in APT_ARCHITECTURES or deb_arch != expected_arch:
            raise AptRepoError(".deb filename architecture does not match expected architecture")

    size, sha256, sha512 = stream_file_digests(deb_path, max_bytes=MAX_DEB_BYTES, label=deb_path.name)
    if expected_sha256 is not None and sha256 != validate_sha256(expected_sha256, "expected .deb sha256"):
        raise AptRepoError(f".deb SHA-256 mismatch for {deb_path.name}")

    control_raw = extract_deb_control_bytes(deb_path, dpkg_deb_bin=dpkg_deb_bin)
    if len(control_raw) > MAX_CONTROL_BYTES:
        raise AptRepoError(".deb control metadata exceeds 64 KiB cap")
    try:
        control_text = control_raw.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        raise AptRepoError(".deb control metadata must be valid UTF-8") from None
    fields = parse_rfc822_stanza(control_text, f"{deb_path.name} DEBIAN/control")
    lower_keys = {k.casefold() for k in fields}
    if lower_keys & FORBIDDEN_CONTROL_FIELDS:
        raise AptRepoError(".deb DEBIAN/control must not pre-declare repository index hash/filename fields")
    unexpected_keys = lower_keys - ALLOWED_CONTROL_FIELDS
    if unexpected_keys:
        raise AptRepoError(
            f".deb DEBIAN/control contains unsupported field(s): {', '.join(sorted(unexpected_keys))}"
        )
    if not REQUIRED_CONTROL_FIELDS <= lower_keys:
        raise AptRepoError(".deb DEBIAN/control is missing required fields")
    for key, val in fields.items():
        if key != "Description" and "\n" in val:
            raise AptRepoError(f".deb DEBIAN/control field {key} must be single-line")
    if not fields.get("Installed-Size", "").isdigit():
        raise AptRepoError(".deb DEBIAN/control Installed-Size must be a positive integer")
    if fields.get("Package") != "gitturtle":
        raise AptRepoError(".deb control Package must be gitturtle")
    if fields.get("Version") != deb_version:
        raise AptRepoError(".deb control Version does not match filename")
    if fields.get("Architecture") != deb_arch:
        raise AptRepoError(".deb control Architecture does not match filename")
    if fields.get("Homepage") != f"https://{WEBSITE_HOST}":
        raise AptRepoError(".deb control Homepage must be https://gitturtle.com")
    depends = fields.get("Depends", "")
    if not re.search(r"\blibc6 \(>= [0-9]+(?:\.[0-9]+)+\)", depends):
        raise AptRepoError(".deb control Depends is missing versioned libc6 floor")
    if "libdav1d" in depends:
        raise AptRepoError(".deb control Depends must not declare hard libdav1d dependency")

    filename = APT_POOL_PREFIX + deb_path.name
    merged = {
        **fields,
        "Filename": filename,
        "Size": str(size),
        "SHA256": sha256,
        "SHA512": sha512,
    }
    return PackageStanza(
        version=deb_version,
        commit12=deb_commit12,
        architecture=deb_arch,
        filename=filename,
        size=size,
        sha256=sha256,
        sha512=sha512,
        fields=merged,
    )


def format_stanza(stanza: PackageStanza) -> str:
    ordered_keys = [k for k in CANONICAL_STANZA_ORDER if k in stanza.fields]
    extras = sorted(k for k in stanza.fields if k not in CANONICAL_STANZA_ORDER)
    lines = []
    for key in [*ordered_keys, *extras]:
        val = stanza.fields[key]
        lines.append(f"{key}: {val}")
    return "\n".join(lines) + "\n"


def format_packages_index(stanzas: list[PackageStanza]) -> bytes:
    ordered = sorted(stanzas, key=lambda s: parse_semver(s.version), reverse=True)
    rendered = "\n".join(format_stanza(stanza) for stanza in ordered)
    data = rendered.encode("utf-8")
    if len(data) > MAX_PACKAGES_BYTES:
        raise AptRepoError("Packages index exceeds 256 KiB cap")
    return data


def compress_deterministic_gzip(data: bytes) -> bytes:
    buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=buf, compresslevel=9, mtime=0) as gz:
        gz.write(data)
    return buf.getvalue()


def parse_packages_index(raw: bytes, *, expected_arch: str) -> list[PackageStanza]:
    if not raw or len(raw) > MAX_PACKAGES_BYTES:
        raise AptRepoError(f"Packages ({expected_arch}) is empty or exceeds 256 KiB cap")
    if b"\x00" in raw or b"\r" in raw:
        raise AptRepoError(f"Packages ({expected_arch}) contains NUL or CR bytes")
    try:
        text = raw.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        raise AptRepoError(f"Packages ({expected_arch}) must be valid UTF-8") from None
    if not text.endswith("\n"):
        raise AptRepoError(f"Packages ({expected_arch}) must end with LF")
    body = text[:-1]
    if not body or body.startswith("\n") or body.endswith("\n") or "\n\n\n" in body:
        raise AptRepoError(f"Packages ({expected_arch}) contains leading, trailing, or repeated blank lines")
    blocks = body.split("\n\n")
    if not blocks or len(blocks) > MAX_RETAIN_VERSIONS:
        raise AptRepoError(f"Packages ({expected_arch}) stanza count out of bounds")

    stanzas: list[PackageStanza] = []
    seen_versions: set[str] = set()
    for block in blocks:
        fields = parse_rfc822_stanza(block, f"Packages ({expected_arch})")
        lower_keys = {k.casefold() for k in fields}
        required = REQUIRED_CONTROL_FIELDS | {"filename", "size", "sha256", "sha512"}
        if not required <= lower_keys:
            raise AptRepoError(f"Packages ({expected_arch}) stanza missing required fields")
        if lower_keys & {"md5sum", "sha1"}:
            raise AptRepoError(f"Packages ({expected_arch}) stanza must not emit weak MD5sum/SHA1 fields")
        if fields.get("Package") != "gitturtle":
            raise AptRepoError(f"Packages ({expected_arch}) stanza has unexpected Package")
        arch = fields.get("Architecture")
        if arch != expected_arch:
            raise AptRepoError(f"Packages ({expected_arch}) stanza architecture mismatch")
        version = fields.get("Version", "")
        parse_semver(version)
        if version in seen_versions:
            raise AptRepoError(f"Duplicate version {version} in Packages ({expected_arch})")
        seen_versions.add(version)
        filename = fields.get("Filename", "")
        if not filename.startswith(APT_POOL_PREFIX):
            raise AptRepoError(f"Packages ({expected_arch}) Filename outside pool allowlist")
        deb_name = filename[len(APT_POOL_PREFIX):]
        if "/" in deb_name:
            raise AptRepoError(f"Packages ({expected_arch}) Filename contains nested path segment")
        f_ver, f_commit12, f_arch = validate_deb_filename(deb_name)
        if f_ver != version or f_arch != expected_arch:
            raise AptRepoError(f"Packages ({expected_arch}) Filename does not match Version/Architecture")
        raw_size = fields.get("Size", "")
        if not re.fullmatch(r"[1-9][0-9]{0,12}", raw_size):
            raise AptRepoError(f"Packages ({expected_arch}) invalid Size field")
        size = int(raw_size)
        if size > MAX_DEB_BYTES:
            raise AptRepoError(f"Packages ({expected_arch}) Size exceeds {MAX_DEB_BYTES}-byte cap")
        sha256 = validate_sha256(fields.get("SHA256"), f"Packages ({expected_arch}) SHA256")
        sha512 = validate_sha512(fields.get("SHA512"), f"Packages ({expected_arch}) SHA512")
        if fields.get("Homepage") != f"https://{WEBSITE_HOST}":
            raise AptRepoError(f"Packages ({expected_arch}) Homepage mismatch")
        depends = fields.get("Depends", "")
        if not re.search(r"\blibc6 \(>= [0-9]+(?:\.[0-9]+)+\)", depends) or "libdav1d" in depends:
            raise AptRepoError(f"Packages ({expected_arch}) Depends invariant violated")
        stanzas.append(PackageStanza(
            version=version,
            commit12=f_commit12,
            architecture=expected_arch,
            filename=filename,
            size=size,
            sha256=sha256,
            sha512=sha512,
            fields=fields,
        ))
    # Enforce strict descending SemVer order.
    semvers = [parse_semver(s.version) for s in stanzas]
    if any(semvers[i] <= semvers[i + 1] for i in range(len(semvers) - 1)):
        raise AptRepoError(f"Packages ({expected_arch}) versions must be strictly descending")
    return stanzas


def render_release_body(published_at: str, index_files: dict[str, bytes]) -> bytes:
    """Render deterministic Debian `Release` metadata body with SHA256 & SHA512 blocks."""
    moment = parse_rfc3339_utc(published_at)
    date_hdr = format_apt_release_date(moment)
    expected_rels = (
        f"{APT_COMPONENT}/binary-amd64/Packages",
        f"{APT_COMPONENT}/binary-amd64/Packages.gz",
        f"{APT_COMPONENT}/binary-arm64/Packages",
        f"{APT_COMPONENT}/binary-arm64/Packages.gz",
    )
    if set(index_files) != set(expected_rels):
        raise AptRepoError("Release index file set does not match expected amd64/arm64 Packages files")
    lines = [
        f"Origin: {APT_ORIGIN}",
        f"Label: {APT_LABEL}",
        f"Suite: {APT_SUITE}",
        f"Codename: {APT_SUITE}",
        f"Date: {date_hdr}",
        f"Architectures: {' '.join(APT_ARCHITECTURES)}",
        f"Components: {APT_COMPONENT}",
        "Acquire-By-Hash: yes",
        f"Description: {APT_DESCRIPTION}",
        "SHA256:",
    ]
    for rel in expected_rels:
        raw = index_files[rel]
        lines.append(f" {hashlib.sha256(raw).hexdigest()} {len(raw):16d} {rel}")
    lines.append("SHA512:")
    for rel in expected_rels:
        raw = index_files[rel]
        lines.append(f" {hashlib.sha512(raw).hexdigest()} {len(raw):16d} {rel}")
    body = ("\n".join(lines) + "\n").encode("utf-8")
    if len(body) > MAX_INRELEASE_BYTES:
        raise AptRepoError("Release body exceeds size cap")
    return body


def parse_release_body(raw: bytes) -> dict[str, object]:
    """Strictly parse authenticated `Release` payload emitted by `gpgv --output`."""
    if not raw or len(raw) > MAX_INRELEASE_BYTES:
        raise AptRepoError("Verified Release payload is empty or exceeds cap")
    try:
        text = raw.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        raise AptRepoError("Verified Release payload is not valid UTF-8") from None
    # gpgv --output emits CRLF or LF depending on clearsign text mode; normalize CRLF strictly.
    normalized = text.replace("\r\n", "\n")
    if "\r" in normalized or "\x00" in normalized:
        raise AptRepoError("Verified Release payload contains stray CR or NUL bytes")
    lines = normalized.rstrip("\n").split("\n")
    headers: dict[str, str] = {}
    hashes: dict[str, dict[str, tuple[str, int]]] = {}
    current_hash: str | None = None
    for line in lines:
        if line == "":
            raise AptRepoError("Verified Release payload contains unexpected blank line")
        if line.startswith(" "):
            if current_hash is None:
                raise AptRepoError("Unexpected indented line in verified Release payload")
            parts = line.strip().split()
            if len(parts) != 3:
                raise AptRepoError(f"Malformed {current_hash} hash entry in Release payload")
            digest, size_str, rel = parts
            if current_hash == "SHA256":
                validate_sha256(digest, "Release SHA256")
            else:
                validate_sha512(digest, "Release SHA512")
            if not re.fullmatch(r"[1-9][0-9]{0,9}", size_str):
                raise AptRepoError(f"Invalid file size in Release {current_hash} block")
            if rel in hashes[current_hash]:
                raise AptRepoError(f"Duplicate entry {rel} in Release {current_hash} block")
            hashes[current_hash][rel] = (digest, int(size_str))
            continue
        if ":" not in line:
            raise AptRepoError("Malformed header line in verified Release payload")
        key, val = line.split(":", 1)
        if key not in ALLOWED_RELEASE_FIELDS:
            raise AptRepoError(f"Unexpected Release header: {key}")
        if key in headers or key in hashes:
            raise AptRepoError(f"Duplicate Release header: {key}")
        val = val.strip()
        if key in ("SHA256", "SHA512"):
            if val != "":
                raise AptRepoError(f"Release {key} header must not carry inline value")
            hashes[key] = {}
            current_hash = key
        else:
            headers[key] = val
            current_hash = None

    expected_headers = {
        "Origin": APT_ORIGIN,
        "Label": APT_LABEL,
        "Suite": APT_SUITE,
        "Codename": APT_SUITE,
        "Architectures": " ".join(APT_ARCHITECTURES),
        "Components": APT_COMPONENT,
        "Acquire-By-Hash": "yes",
        "Description": APT_DESCRIPTION,
    }
    for key, expected_val in expected_headers.items():
        if headers.get(key) != expected_val:
            raise AptRepoError(f"Release header {key} mismatch")
    if "Date" not in headers:
        raise AptRepoError("Release missing Date header")
    validate_apt_release_date(headers["Date"])
    if set(hashes) != {"SHA256", "SHA512"}:
        raise AptRepoError("Release must declare both SHA256 and SHA512 blocks")

    expected_rels = {
        f"{APT_COMPONENT}/binary-amd64/Packages",
        f"{APT_COMPONENT}/binary-amd64/Packages.gz",
        f"{APT_COMPONENT}/binary-arm64/Packages",
        f"{APT_COMPONENT}/binary-arm64/Packages.gz",
    }
    if set(hashes["SHA256"]) != expected_rels or set(hashes["SHA512"]) != expected_rels:
        raise AptRepoError("Release hash blocks do not match exact amd64/arm64 Packages file set")
    for rel in expected_rels:
        if hashes["SHA256"][rel][1] != hashes["SHA512"][rel][1]:
            raise AptRepoError(f"Release SHA256/SHA512 size mismatch for {rel}")
    return {"headers": headers, "hashes": hashes}


# ---------------------------------------------------------------------------
# Cloudflare Pages `_redirects` generation and strict validation
# ---------------------------------------------------------------------------

def render_apt_redirects(stanzas_by_arch: dict[str, list[PackageStanza]]) -> bytes:
    """Emit exact static Cloudflare Pages `302` redirect rules for every indexed `.deb`."""
    all_stanzas: list[PackageStanza] = []
    for arch in APT_ARCHITECTURES:
        all_stanzas.extend(stanzas_by_arch.get(arch, ()))
    all_stanzas.sort(key=lambda s: (-parse_semver(s.version)[0], -parse_semver(s.version)[1], -parse_semver(s.version)[2], s.architecture))
    lines = [
        f"{stanza.redirect_source} {stanza.redirect_target} 302"
        for stanza in all_stanzas
    ]
    data = ("\n".join(lines) + "\n").encode("ascii")
    if len(data) > MAX_REDIRECTS_BYTES:
        raise AptRepoError("_redirects exceeds 128 KiB cap")
    return data


def verify_apt_redirects(
    redirects_path: Path,
    expected_stanzas_by_arch: dict[str, list[PackageStanza]],
) -> list[tuple[str, str]]:
    """Enforce exact 1:1 static `302` Cloudflare Pages redirect parity with zero wildcards/orphans."""
    raw = read_regular_file(redirects_path, MAX_REDIRECTS_BYTES, "_redirects")
    if b"\x00" in raw or b"\r" in raw:
        raise AptRepoError("_redirects contains forbidden NUL or CR bytes")
    try:
        text = raw.decode("ascii", errors="strict")
    except UnicodeDecodeError:
        raise AptRepoError("_redirects must be pure ASCII") from None

    expected_map: dict[str, str] = {}
    for arch in APT_ARCHITECTURES:
        for stanza in expected_stanzas_by_arch.get(arch, ()):
            expected_map[stanza.redirect_source] = stanza.redirect_target

    actual_map: dict[str, str] = {}
    pairs: list[tuple[str, str]] = []
    for lineno, raw_line in enumerate(text.splitlines(), 1):
        stripped = raw_line.strip()
        if not stripped or stripped.startswith("#"):
            continue
        if len(raw_line) > 1000:
            raise AptRepoError(f"_redirects:{lineno}: rule exceeds Cloudflare Pages 1000-char limit")
        parts = stripped.split()
        if len(parts) != 3:
            raise AptRepoError(f"_redirects:{lineno}: expected '<source> <target> 302'")
        src, dst, code = parts
        if "*" in src or ":" in src or "*" in dst:
            raise AptRepoError(f"_redirects:{lineno}: wildcards and placeholders are forbidden")
        if code != "302":
            raise AptRepoError(f"_redirects:{lineno}: APT pool redirects must use status 302")
        if src in actual_map:
            raise AptRepoError(f"_redirects:{lineno}: duplicate redirect source {src}")
        if not src.startswith(f"/apt/{APT_POOL_PREFIX}"):
            raise AptRepoError(f"_redirects:{lineno}: unexpected redirect path outside /apt/{APT_POOL_PREFIX}")
        deb_name = src[len(f"/apt/{APT_POOL_PREFIX}"):]
        if "/" in deb_name:
            raise AptRepoError(f"_redirects:{lineno}: nested path segment forbidden in redirect source")
        ver, _rev12, _arch = validate_deb_filename(deb_name)
        canonical_dst = f"https://{GITHUB_HOST}/{REPOSITORY}/releases/download/v{ver}/{deb_name}"
        if dst != canonical_dst or "?" in dst or "#" in dst or "\\" in dst:
            raise AptRepoError(f"_redirects:{lineno}: redirect target is not canonical GitHub Releases URL")
        actual_map[src] = dst
        pairs.append((src, dst))

    if actual_map != expected_map:
        missing = sorted(set(expected_map) - set(actual_map))
        extra = sorted(set(actual_map) - set(expected_map))
        detail = []
        if missing:
            detail.append(f"missing {len(missing)}")
        if extra:
            detail.append(f"unexpected {len(extra)}")
        raise AptRepoError(f"_redirects does not match indexed APT packages ({', '.join(detail)})")
    return pairs


# ---------------------------------------------------------------------------
# GnuPG signing (subkey-only enforcement) and gpgv/sqv verification
# ---------------------------------------------------------------------------

def _kill_gpg_agent(gnupghome: Path, gpgconf_bin: Path | None) -> None:
    if gpgconf_bin is None or not gnupghome.exists():
        return
    try:
        _run_tool(
            "gpgconf",
            [str(gpgconf_bin), "--homedir", str(gnupghome), "--kill", "all"],
            cwd=gnupghome,
            timeout=15,
            capture_stdout=False,
        )
    except Exception:
        pass


def _parse_gpg_colons_keys(colons_text: str, *, secret: bool) -> dict[str, object]:
    """Parse `gpg --with-colons --list-{secret-}keys` enforcing Ed25519 key structure."""
    primary_tag = "sec" if secret else "pub"
    sub_tag = "ssb" if secret else "sub"
    primaries: list[dict[str, object]] = []
    subkeys: list[dict[str, object]] = []
    current: dict[str, object] | None = None

    for line in colons_text.splitlines():
        fields = line.split(":")
        tag = fields[0]
        if tag == primary_tag:
            current = {
                "kind": tag,
                "validity": fields[1] if len(fields) > 1 else "",
                "algo": fields[3] if len(fields) > 3 else "",
                "created": fields[5] if len(fields) > 5 else "",
                "expires": fields[6] if len(fields) > 6 else "",
                "caps": fields[11] if len(fields) > 11 else "",
                "token": fields[14] if len(fields) > 14 else "",
                "curve": fields[16] if len(fields) > 16 else "",
                "fpr": "",
            }
            primaries.append(current)
        elif tag == sub_tag:
            current = {
                "kind": tag,
                "validity": fields[1] if len(fields) > 1 else "",
                "algo": fields[3] if len(fields) > 3 else "",
                "created": fields[5] if len(fields) > 5 else "",
                "expires": fields[6] if len(fields) > 6 else "",
                "caps": fields[11] if len(fields) > 11 else "",
                "token": fields[14] if len(fields) > 14 else "",
                "curve": fields[16] if len(fields) > 16 else "",
                "fpr": "",
            }
            subkeys.append(current)
        elif tag == "fpr" and current is not None and not current["fpr"]:
            current["fpr"] = fields[9] if len(fields) > 9 else ""
            current = None
        elif tag in ("uid", "uat", "rvk"):
            current = None
    return {"primaries": primaries, "subkeys": subkeys}


def _validate_secret_key_env(raw_text: str) -> bytes:
    if not isinstance(raw_text, str) or not raw_text.strip():
        raise AptRepoError("APT OpenPGP private key environment variable is empty")
    encoded = raw_text.encode("utf-8", errors="strict")
    if len(encoded) > MAX_SECRET_KEY_BYTES or b"\x00" in encoded:
        raise AptRepoError("APT OpenPGP private key exceeds cap or contains NUL bytes")
    if "-----BEGIN PGP PRIVATE KEY BLOCK-----" not in raw_text or "-----END PGP PRIVATE KEY BLOCK-----" not in raw_text:
        raise AptRepoError("APT OpenPGP private key must be ASCII-armored PGP PRIVATE KEY BLOCK")
    return encoded


def _validate_passphrase_env(raw_text: str) -> bytes:
    if not isinstance(raw_text, str) or not raw_text:
        raise AptRepoError("APT OpenPGP key passphrase is required")
    if any(ch in raw_text for ch in ("\x00", "\r", "\n")):
        raise AptRepoError("APT OpenPGP key passphrase contains forbidden NUL/CR/LF bytes")
    encoded = (raw_text + "\n").encode("utf-8", errors="strict")
    if len(encoded) > MAX_PASSPHRASE_BYTES:
        raise AptRepoError("APT OpenPGP key passphrase exceeds cap")
    return encoded


def _inspect_keyring_public(
    keyring_asc_bytes: bytes,
    *,
    gpg_bin: Path | None = None,
    gpgconf_bin: Path | None = None,
) -> dict[str, object]:
    """Inspect armored public key with `gpg --show-keys --with-colons` (zero secret access)."""
    dearmor_pgp_public_key(keyring_asc_bytes)
    gpg = _validate_executable(gpg_bin, "gpg", required=True)
    gpgconf = _validate_executable(gpgconf_bin, "gpgconf", required=False)
    with private_workspace(
        "gitturtle-apt-inspect-",
        before_wipe=lambda w: _kill_gpg_agent(w / "gnupg", gpgconf),
    ) as work:
        gnupghome = work / "gnupg"
        gnupghome.mkdir(mode=0o700)
        rc, out = _run_tool(
            "gpg-show-keys",
            [str(gpg), "--homedir", str(gnupghome), "--batch", "--no-tty", "--with-colons", "--show-keys"],
            stdin_bytes=keyring_asc_bytes,
            cwd=work,
            timeout=30,
        )
        if rc != 0:
            raise AptRepoError("gpg failed to inspect OpenPGP public keyring")
        parsed = _parse_gpg_colons_keys(out.decode("utf-8", errors="strict"), secret=False)
    if len(parsed["primaries"]) != 1:
        raise AptRepoError("OpenPGP public keyring must contain exactly one primary key")
    primary = parsed["primaries"][0]
    primary_fingerprint = validate_fingerprint(primary["fpr"], "public primary fingerprint")
    if primary["algo"] != "22" or primary["curve"] != "ed25519":
        raise AptRepoError("OpenPGP primary key must be Ed25519")
    signing_subs: list[dict[str, str]] = []
    for sub in parsed["subkeys"]:
        if "s" in str(sub["caps"]):
            sub_fingerprint = validate_fingerprint(sub["fpr"], "public signing subkey fingerprint")
            if sub["algo"] != "22" or sub["curve"] != "ed25519":
                raise AptRepoError("OpenPGP signing subkey must be Ed25519")
            signing_subs.append({
                "fingerprint": sub_fingerprint,
                "validity": str(sub["validity"]),
                "expires": str(sub["expires"]),
                "caps": str(sub["caps"]),
            })
    if not signing_subs:
        raise AptRepoError("OpenPGP public keyring has no Ed25519 signing subkey")
    return {
        "primary_fingerprint": primary_fingerprint,
        "primary_caps": str(primary["caps"]),
        "primary_expires": str(primary["expires"]),
        "signing_subkeys": signing_subs,
        "public_key_sha256": hashlib.sha256(keyring_asc_bytes).hexdigest(),
    }


def _sign_inrelease_with_gpg(
    release_bytes: bytes,
    *,
    primary_fingerprint: str,
    signing_subkey_fingerprints: list[str] | tuple[str, ...],
    private_key_bytes: bytes,
    passphrase_stdin: bytes,
    gpg_bin: Path,
    gpgconf_bin: Path,
    require_subkey_only: bool = True,
) -> tuple[bytes, str]:
    """Import subkey-only secret key into a shredded `0700` `GNUPGHOME` and SHA-512 clearsign."""
    validate_fingerprint(primary_fingerprint, "primary_fingerprint")
    allowed_subs = [validate_fingerprint(f, "signing_subkey_fingerprint") for f in signing_subkey_fingerprints]
    if not allowed_subs:
        raise AptRepoError("At least one signing subkey fingerprint is required")
    if primary_fingerprint in allowed_subs:
        raise AptRepoError("signing_subkey_fingerprints must be distinct from offline primary_fingerprint")

    with private_workspace(
        "gitturtle-apt-sign-",
        before_wipe=lambda w: _kill_gpg_agent(w / "gnupg", gpgconf_bin),
    ) as work:
        gnupghome = work / "gnupg"
        gnupghome.mkdir(mode=0o700)
        agent_conf = gnupghome / "gpg-agent.conf"
        agent_conf.write_bytes(b"default-cache-ttl 0\nmax-cache-ttl 0\n")
        os.chmod(agent_conf, 0o600)

        rc, _ = _run_tool(
            "gpg-import",
            [str(gpg_bin), "--homedir", str(gnupghome), "--batch", "--no-tty", "--import"],
            stdin_bytes=private_key_bytes,
            cwd=work,
            timeout=30,
            capture_stdout=False,
        )
        if rc != 0:
            raise AptRepoError("gpg failed to import APT signing secret key")

        rc, colons = _run_tool(
            "gpg-list-secret",
            [str(gpg_bin), "--homedir", str(gnupghome), "--batch", "--no-tty", "--with-colons", "--list-secret-keys"],
            cwd=work,
            timeout=30,
        )
        if rc != 0:
            raise AptRepoError("gpg failed to list imported APT signing secret key")
        parsed = _parse_gpg_colons_keys(colons.decode("utf-8", errors="strict"), secret=True)
        if len(parsed["primaries"]) != 1:
            raise AptRepoError("APT signing secret key must contain exactly one primary key")
        primary = parsed["primaries"][0]
        if primary["fpr"] != primary_fingerprint:
            raise AptRepoError("Imported APT secret key primary fingerprint mismatch")
        if primary["algo"] != "22" or primary["curve"] != "ed25519":
            raise AptRepoError("Imported APT primary key must be Ed25519")
        if require_subkey_only and primary["token"] != "#":
            raise AptRepoError(
                "Refusing live primary secret key in CI signing environment; export signing subkey only (--export-secret-subkeys)"
            )

        now = int(time.time())
        matching_subs = []
        for sub in parsed["subkeys"]:
            if (
                sub["fpr"] in allowed_subs
                and sub["algo"] == "22"
                and sub["curve"] == "ed25519"
                and sub["token"] == "+"
                and "s" in str(sub["caps"])
                and str(sub["validity"]) not in ("r", "e", "d")
            ):
                exp = str(sub["expires"])
                if require_subkey_only:
                    if not exp.isdigit() or int(exp) <= now:
                        raise AptRepoError("APT signing subkey must carry a non-expired expiration timestamp")
                matching_subs.append(str(sub["fpr"]))
        if len(matching_subs) != 1:
            raise AptRepoError("Imported APT secret key must expose exactly one active pinned Ed25519 signing subkey")
        signing_fingerprint = matching_subs[0]

        release_in = work / "Release"
        inrelease_out = work / "InRelease"
        release_in.write_bytes(release_bytes)
        os.chmod(release_in, 0o600)
        rc, _ = _run_tool(
            "gpg-clearsign",
            [
                str(gpg_bin),
                "--homedir", str(gnupghome),
                "--batch", "--no-tty", "--yes",
                "--pinentry-mode", "loopback",
                "--passphrase-fd", "0",
                "--digest-algo", "SHA512",
                "--local-user", signing_fingerprint + "!",
                "--clearsign",
                "--output", str(inrelease_out),
                "--", str(release_in),
            ],
            stdin_bytes=passphrase_stdin,
            cwd=work,
            timeout=60,
            capture_stdout=False,
        )
        if rc != 0:
            raise AptRepoError("gpg failed to clearsign APT InRelease")
        signed_bytes = read_regular_file(inrelease_out, MAX_INRELEASE_BYTES, "signed InRelease")
    return signed_bytes, signing_fingerprint


def _check_inrelease_armor_framing(raw: bytes) -> None:
    """Reject trailing or leading unauthenticated garbage outside the single clearsign block."""
    if not raw or len(raw) > MAX_INRELEASE_BYTES or b"\x00" in raw:
        raise AptRepoError("InRelease is empty, oversized, or contains NUL bytes")
    try:
        text = raw.decode("utf-8", errors="strict")
    except UnicodeDecodeError:
        raise AptRepoError("InRelease must be valid UTF-8") from None
    normalized = text.replace("\r\n", "\n")
    if "\r" in normalized:
        raise AptRepoError("InRelease contains bare CR byte")
    lines = normalized.split("\n")
    while lines and lines[-1] == "":
        lines.pop()
    if len(lines) < 8 or lines[0] != "-----BEGIN PGP SIGNED MESSAGE-----":
        raise AptRepoError("InRelease must begin immediately with PGP SIGNED MESSAGE header")
    if lines[-1] != "-----END PGP SIGNATURE-----":
        raise AptRepoError("InRelease must end immediately at END PGP SIGNATURE")
    if lines.count("-----BEGIN PGP SIGNED MESSAGE-----") != 1:
        raise AptRepoError("InRelease must contain exactly one signed message block")
    if lines.count("-----BEGIN PGP SIGNATURE-----") != 1 or lines.count("-----END PGP SIGNATURE-----") != 1:
        raise AptRepoError("InRelease must contain exactly one PGP signature block")
    if lines[1] not in ("Hash: SHA512", "Hash: SHA256"):
        raise AptRepoError("InRelease must declare Hash: SHA512 or Hash: SHA256")
    if lines[2] != "":
        raise AptRepoError("InRelease missing blank separator after Hash header")


def verify_inrelease_signature(
    inrelease_path: Path,
    keyring_asc_path: Path,
    *,
    primary_fingerprint: str,
    signing_subkey_fingerprints: list[str] | tuple[str, ...],
    expected_public_key_sha256: str | None = None,
    gpgv_bin: Path | None = None,
    sqv_bin: Path | None = None,
) -> tuple[bytes, dict[str, str]]:
    """Cryptographically verify `InRelease` with `gpgv` (+ optional `sqv`) and return authenticated bytes."""
    validate_fingerprint(primary_fingerprint, "primary_fingerprint")
    allowed_subs = {validate_fingerprint(f, "signing_subkey_fingerprint") for f in signing_subkey_fingerprints}
    if not allowed_subs:
        raise AptRepoError("At least one trusted signing subkey fingerprint is required")
    if primary_fingerprint in allowed_subs:
        raise AptRepoError("signing_subkey_fingerprints must be distinct from offline primary_fingerprint")

    keyring_bytes = read_regular_file(keyring_asc_path, MAX_KEYRING_BYTES, "gitturtle-archive-keyring.asc")
    actual_key_sha = hashlib.sha256(keyring_bytes).hexdigest()
    if expected_public_key_sha256 is not None:
        if actual_key_sha != validate_sha256(expected_public_key_sha256, "expected public_key_sha256"):
            raise AptRepoError("gitturtle-archive-keyring.asc SHA-256 does not match updater-config.json")
    keyring_binary = dearmor_pgp_public_key(keyring_bytes)

    inrelease_raw = read_regular_file(inrelease_path, MAX_INRELEASE_BYTES, "InRelease")
    _check_inrelease_armor_framing(inrelease_raw)

    gpgv = _validate_executable(gpgv_bin, "gpgv", required=True)
    sqv = _validate_executable(sqv_bin, "sqv", required=False)

    with private_workspace("gitturtle-apt-verify-") as work:
        staged_inrelease = work / "InRelease"
        staged_inrelease.write_bytes(inrelease_raw)
        os.chmod(staged_inrelease, 0o600)
        keyring_gpg = work / "trusted.gpg"
        keyring_gpg.write_bytes(keyring_binary)
        os.chmod(keyring_gpg, 0o600)
        verified_out = work / "Release.verified"
        rc, status_out = _run_tool(
            "gpgv",
            [
                str(gpgv),
                "--status-fd", "1",
                "--keyring", str(keyring_gpg),
                "--output", str(verified_out),
                "--", str(staged_inrelease),
            ],
            cwd=work,
            timeout=30,
        )
        if rc != 0:
            raise AptRepoError("gpgv rejected InRelease signature")

        status_text = status_out.decode("utf-8", errors="strict")
        forbidden_tokens = ("BADSIG", "ERRSIG", "EXPSIG", "EXPKEYSIG", "REVKEYSIG", "NO_PUBKEY")
        validsigs: list[list[str]] = []
        for line in status_text.splitlines():
            if not line.startswith("[GNUPG:] "):
                continue
            parts = line[len("[GNUPG:] "):].split()
            if not parts:
                continue
            if parts[0] in forbidden_tokens:
                raise AptRepoError(f"gpgv reported rejected signature status: {parts[0]}")
            if parts[0] == "VALIDSIG":
                validsigs.append(parts[1:])
        if len(validsigs) != 1:
            raise AptRepoError("gpgv must confirm exactly one VALIDSIG on InRelease")
        vs = validsigs[0]
        if len(vs) < 10:
            raise AptRepoError("Malformed gpgv VALIDSIG status line")
        sig_fingerprint, sig_date, _sig_ts, _sig_exp, sig_ver, _res, pub_algo, hash_algo, sig_class, sig_primary_fingerprint = vs[:10]
        if sig_ver != "4":
            raise AptRepoError(f"InRelease signature packet version must be v4 (got {sig_ver})")
        if pub_algo != "22":
            raise AptRepoError(f"InRelease signature must use EdDSA/Ed25519 (got algo {pub_algo})")
        if hash_algo not in ("8", "10"):
            raise AptRepoError(f"InRelease signature must use SHA-256 or SHA-512 (got hash algo {hash_algo})")
        if sig_class != "01":
            raise AptRepoError(f"InRelease clearsign class must be 01 (got {sig_class})")
        if sig_primary_fingerprint != primary_fingerprint:
            raise AptRepoError("InRelease signature primary fingerprint mismatch")
        if sig_fingerprint not in allowed_subs:
            raise AptRepoError("InRelease signature subkey fingerprint is not allowlisted")

        verified_bytes = read_regular_file(verified_out, MAX_INRELEASE_BYTES, "verified Release payload")

        if sqv is not None:
            sqv_keyring = work / "trusted.asc"
            sqv_keyring.write_bytes(keyring_bytes)
            os.chmod(sqv_keyring, 0o600)
            sqv_out = work / "Release.sqv"
            rc_sqv, _ = _run_tool(
                "sqv",
                [
                    str(sqv),
                    "--keyring", str(sqv_keyring),
                    "--cleartext",
                    "--output", str(sqv_out),
                    "--", str(staged_inrelease),
                ],
                cwd=work,
                timeout=30,
                capture_stdout=False,
            )
            if rc_sqv != 0:
                raise AptRepoError("sqv cross-verification rejected InRelease signature")
            sqv_bytes = read_regular_file(sqv_out, MAX_INRELEASE_BYTES, "sqv verified Release payload")
            if sqv_bytes.replace(b"\r\n", b"\n") != verified_bytes.replace(b"\r\n", b"\n"):
                raise AptRepoError("gpgv and sqv authenticated Release payloads disagree")

    return verified_bytes, {
        "primary_fingerprint": sig_primary_fingerprint,
        "signing_subkey_fingerprint": sig_fingerprint,
        "signature_date": sig_date,
        "hash_algorithm": "SHA512" if hash_algo == "10" else "SHA256",
        "public_key_sha256": actual_key_sha,
        "inrelease_sha256": hashlib.sha256(inrelease_raw).hexdigest(),
        "inrelease_bytes": len(inrelease_raw),
    }


# ---------------------------------------------------------------------------
# Complete APT repository verification & signing operations
# ---------------------------------------------------------------------------

def verify_apt_repo(
    repo_dir: Path,
    *,
    primary_fingerprint: str,
    signing_subkey_fingerprints: list[str] | tuple[str, ...],
    expected_public_key_sha256: str | None = None,
    redirects_path: Path | None = None,
    deb_paths: dict[str, Path] | None = None,
    expected_version: str | None = None,
    expected_commit: str | None = None,
    retain_versions: int = MAX_RETAIN_VERSIONS,
    gpgv_bin: Path | None = None,
    sqv_bin: Path | None = None,
    dpkg_deb_bin: Path | None = None,
) -> dict[str, object]:
    """Verify the entire static APT repo tree against strict allowlist, signature, hashes, and `.deb` parity."""
    no_symlink_components(repo_dir, "APT repository directory")
    if not repo_dir.is_dir():
        raise AptRepoError("APT repository directory does not exist")

    keyring_path = repo_dir / APT_KEYRING_NAME
    inrelease_path = repo_dir / "dists" / APT_SUITE / "InRelease"
    verified_release_bytes, sig_meta = verify_inrelease_signature(
        inrelease_path,
        keyring_path,
        primary_fingerprint=primary_fingerprint,
        signing_subkey_fingerprints=signing_subkey_fingerprints,
        expected_public_key_sha256=expected_public_key_sha256,
        gpgv_bin=gpgv_bin,
        sqv_bin=sqv_bin,
    )
    release_info = parse_release_body(verified_release_bytes)
    hashes_256: dict[str, tuple[str, int]] = release_info["hashes"]["SHA256"]
    hashes_512: dict[str, tuple[str, int]] = release_info["hashes"]["SHA512"]

    expected_files: set[str] = {
        APT_KEYRING_NAME,
        f"dists/{APT_SUITE}/InRelease",
    }
    stanzas_by_arch: dict[str, list[PackageStanza]] = {}
    index_records: dict[str, dict[str, object]] = {}

    for arch in APT_ARCHITECTURES:
        rel_plain = f"{APT_COMPONENT}/binary-{arch}/Packages"
        rel_gz = f"{APT_COMPONENT}/binary-{arch}/Packages.gz"
        plain_path = repo_dir / "dists" / APT_SUITE / rel_plain
        gz_path = repo_dir / "dists" / APT_SUITE / rel_gz

        plain_bytes = read_regular_file(plain_path, MAX_PACKAGES_BYTES, rel_plain)
        gz_bytes = read_regular_file(gz_path, MAX_PACKAGES_BYTES, rel_gz)

        for rel, data in ((rel_plain, plain_bytes), (rel_gz, gz_bytes)):
            exp_256, exp_size = hashes_256[rel]
            exp_512, _ = hashes_512[rel]
            act_256 = hashlib.sha256(data).hexdigest()
            act_512 = hashlib.sha512(data).hexdigest()
            if len(data) != exp_size or act_256 != exp_256 or act_512 != exp_512:
                raise AptRepoError(f"{rel} bytes or digests do not match signed InRelease")
            by_hash_256_rel = f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash/SHA256/{act_256}"
            by_hash_256_bytes = read_regular_file(repo_dir / by_hash_256_rel, MAX_PACKAGES_BYTES, by_hash_256_rel)
            if by_hash_256_bytes != data:
                raise AptRepoError(f"{by_hash_256_rel} differs from {rel}")
            by_hash_512_rel = f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash/SHA512/{act_512}"
            by_hash_512_bytes = read_regular_file(repo_dir / by_hash_512_rel, MAX_PACKAGES_BYTES, by_hash_512_rel)
            if by_hash_512_bytes != data:
                raise AptRepoError(f"{by_hash_512_rel} differs from {rel}")
            expected_files.add(f"dists/{APT_SUITE}/{rel}")
            expected_files.add(by_hash_256_rel)
            expected_files.add(by_hash_512_rel)
            index_records[f"dists/{APT_SUITE}/{rel}"] = {
                "bytes": len(data),
                "sha256": act_256,
                "sha512": act_512,
                "by_hash_sha256_path": by_hash_256_rel,
                "by_hash_sha512_path": by_hash_512_rel,
            }

        decompressed = _bounded_gzip_decompress(gz_bytes, MAX_PACKAGES_BYTES, rel_gz)
        if decompressed != plain_bytes:
            raise AptRepoError(f"{rel_gz} does not decompress byte-for-byte to {rel_plain}")

        stanzas = parse_packages_index(plain_bytes, expected_arch=arch)
        if len(stanzas) > retain_versions:
            raise AptRepoError(f"Packages ({arch}) exceeds retain_versions={retain_versions}")
        stanzas_by_arch[arch] = stanzas

    # Closed allowlist walk: reject any symlink, hidden entry, `.deb`, or unreferenced file under `apt/`.
    allowed_dirs = {
        "dists",
        f"dists/{APT_SUITE}",
        f"dists/{APT_SUITE}/{APT_COMPONENT}",
        *(f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}" for arch in APT_ARCHITECTURES),
        *(f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash" for arch in APT_ARCHITECTURES),
        *(f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash/SHA256" for arch in APT_ARCHITECTURES),
        *(f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash/SHA512" for arch in APT_ARCHITECTURES),
    }
    actual_files: set[str] = set()
    for directory, folders, files in os.walk(repo_dir, topdown=True, followlinks=False):
        folders.sort()
        for dname in list(folders):
            dpath = Path(directory) / dname
            drel = dpath.relative_to(repo_dir).as_posix()
            if dpath.is_symlink() or dname.startswith(".") or drel not in allowed_dirs:
                raise AptRepoError(f"Unexpected or unsafe directory inside APT repo: {drel}")
        for fname in sorted(files):
            fpath = Path(directory) / fname
            frel = fpath.relative_to(repo_dir).as_posix()
            if fpath.is_symlink() or fname.startswith(".") or not fpath.is_file():
                raise AptRepoError(f"Unsafe or non-regular file inside APT repo: {frel}")
            actual_files.add(frel)
    if actual_files != expected_files:
        raise AptRepoError("APT repository file inventory does not match signed allowlist")

    amd_versions = [(s.version, s.commit12) for s in stanzas_by_arch["amd64"]]
    arm_versions = [(s.version, s.commit12) for s in stanzas_by_arch["arm64"]]
    if amd_versions != arm_versions:
        raise AptRepoError("APT amd64 and arm64 Packages indexes must list identical version sets")

    latest_version, latest_commit12 = amd_versions[0]
    if expected_version is not None:
        parse_semver(expected_version)
        if latest_version != expected_version:
            raise AptRepoError("APT repository latest version mismatch")
    if expected_commit is not None:
        validate_commit(expected_commit)
        if latest_commit12 != expected_commit[:12]:
            raise AptRepoError("APT repository latest commit prefix mismatch")

    if deb_paths is not None:
        if set(deb_paths) != set(APT_ARCHITECTURES):
            raise AptRepoError("APT .deb verification requires both amd64 and arm64 packages")
        for arch in APT_ARCHITECTURES:
            actual_stanza = build_stanza_from_deb(
                deb_paths[arch],
                expected_version=latest_version,
                expected_commit=expected_commit,
                expected_arch=arch,
                dpkg_deb_bin=dpkg_deb_bin,
            )
            indexed = stanzas_by_arch[arch][0]
            if (
                indexed.filename != actual_stanza.filename
                or indexed.size != actual_stanza.size
                or indexed.sha256 != actual_stanza.sha256
                or indexed.sha512 != actual_stanza.sha512
                or indexed.fields != actual_stanza.fields
            ):
                raise AptRepoError(f"APT indexed {arch} stanza does not match verified .deb package")

    if redirects_path is not None:
        verify_apt_redirects(redirects_path, stanzas_by_arch)

    return {
        "status": "verified",
        "suite": APT_SUITE,
        "component": APT_COMPONENT,
        "latest_version": latest_version,
        "latest_commit12": latest_commit12,
        "versions": [ver for ver, _ in amd_versions],
        "signature": {
            k: v for k, v in sig_meta.items() if k not in ("inrelease_sha256", "inrelease_bytes")
        },
        "inrelease_sha256": sig_meta["inrelease_sha256"],
        "inrelease_bytes": sig_meta["inrelease_bytes"],
        "indexes": index_records,
        "stanzas_by_arch": stanzas_by_arch,
    }


def sign_apt_repo(
    *,
    version: str,
    commit: str,
    published_at: str,
    amd64_deb: Path,
    arm64_deb: Path,
    keyring_asc_path: Path,
    output_dir: Path,
    primary_fingerprint: str,
    signing_subkey_fingerprints: list[str] | tuple[str, ...],
    private_key_env_value: str,
    passphrase_env_value: str,
    expected_amd64_sha256: str | None = None,
    expected_arm64_sha256: str | None = None,
    expected_public_key_sha256: str | None = None,
    existing_repo_dir: Path | None = None,
    existing_redirects_path: Path | None = None,
    previous_primary_fingerprint: str | None = None,
    previous_signing_subkey_fingerprints: list[str] | tuple[str, ...] = (),
    retain_versions: int = DEFAULT_RETAIN_VERSIONS,
    require_subkey_only: bool = True,
    gpg_bin: Path | None = None,
    gpgv_bin: Path | None = None,
    gpgconf_bin: Path | None = None,
    sqv_bin: Path | None = None,
    dpkg_deb_bin: Path | None = None,
) -> dict[str, object]:
    """Generate, clearsign, and independently self-verify a static APT repository bundle."""
    parse_semver(version)
    validate_commit(commit)
    parse_rfc3339_utc(published_at)
    validate_fingerprint(primary_fingerprint, "primary_fingerprint")
    if not signing_subkey_fingerprints:
        raise AptRepoError("At least one signing subkey fingerprint is required")
    for sub_fingerprint in signing_subkey_fingerprints:
        validate_fingerprint(sub_fingerprint, "signing_subkey_fingerprint")
    if primary_fingerprint in signing_subkey_fingerprints:
        raise AptRepoError("signing_subkey_fingerprints must be distinct from offline primary_fingerprint")
    if type(retain_versions) is not int or not 1 <= retain_versions <= MAX_RETAIN_VERSIONS:
        raise AptRepoError("retain_versions must be an integer between 1 and 10")

    private_key_bytes = _validate_secret_key_env(private_key_env_value)
    passphrase_stdin = _validate_passphrase_env(passphrase_env_value)
    gpg = _validate_executable(gpg_bin, "gpg", required=True)
    gpgv = _validate_executable(gpgv_bin, "gpgv", required=True)
    gpgconf = _validate_executable(gpgconf_bin, "gpgconf", required=True)
    sqv = _validate_executable(sqv_bin, "sqv", required=False)

    no_symlink_components(output_dir.parent, "output parent directory", allow_root_alias_leaf=True)
    if os.path.lexists(output_dir):
        raise AptRepoError("Output directory already exists; refusing to overwrite")

    keyring_bytes = read_regular_file(keyring_asc_path, MAX_KEYRING_BYTES, "gitturtle-archive-keyring.asc")
    actual_key_sha = hashlib.sha256(keyring_bytes).hexdigest()
    if expected_public_key_sha256 is not None:
        if actual_key_sha != validate_sha256(expected_public_key_sha256, "expected public_key_sha256"):
            raise AptRepoError("gitturtle-archive-keyring.asc SHA-256 does not match configuration")
    dearmor_pgp_public_key(keyring_bytes)

    new_stanzas = {
        "amd64": build_stanza_from_deb(
            amd64_deb,
            expected_version=version,
            expected_commit=commit,
            expected_arch="amd64",
            expected_sha256=expected_amd64_sha256,
            dpkg_deb_bin=dpkg_deb_bin,
        ),
        "arm64": build_stanza_from_deb(
            arm64_deb,
            expected_version=version,
            expected_commit=commit,
            expected_arch="arm64",
            expected_sha256=expected_arm64_sha256,
            dpkg_deb_bin=dpkg_deb_bin,
        ),
    }

    prior_by_arch: dict[str, list[PackageStanza]] = {arch: [] for arch in APT_ARCHITECTURES}
    if existing_repo_dir is not None:
        prev_primary = previous_primary_fingerprint or primary_fingerprint
        prev_subs = list(previous_signing_subkey_fingerprints) or list(signing_subkey_fingerprints)
        existing_verified = verify_apt_repo(
            existing_repo_dir,
            primary_fingerprint=prev_primary,
            signing_subkey_fingerprints=prev_subs,
            redirects_path=existing_redirects_path,
            gpgv_bin=gpgv,
            sqv_bin=sqv,
        )
        prev_latest = existing_verified["latest_version"]
        if parse_semver(version) <= parse_semver(prev_latest):
            raise AptRepoError("APT version downgrade/replay refused: version must exceed existing repository latest")
        for arch in APT_ARCHITECTURES:
            prior_by_arch[arch] = list(existing_verified["stanzas_by_arch"][arch])

    merged_by_arch: dict[str, list[PackageStanza]] = {}
    for arch in APT_ARCHITECTURES:
        combined = [new_stanzas[arch], *prior_by_arch[arch]]
        merged_by_arch[arch] = combined[:retain_versions]

    index_files: dict[str, bytes] = {}
    for arch in APT_ARCHITECTURES:
        plain = format_packages_index(merged_by_arch[arch])
        gz = compress_deterministic_gzip(plain)
        index_files[f"{APT_COMPONENT}/binary-{arch}/Packages"] = plain
        index_files[f"{APT_COMPONENT}/binary-{arch}/Packages.gz"] = gz

    release_body = render_release_body(published_at, index_files)
    inrelease_bytes, signed_subkey_fingerprint = _sign_inrelease_with_gpg(
        release_body,
        primary_fingerprint=primary_fingerprint,
        signing_subkey_fingerprints=signing_subkey_fingerprints,
        private_key_bytes=private_key_bytes,
        passphrase_stdin=passphrase_stdin,
        gpg_bin=gpg,
        gpgconf_bin=gpgconf,
        require_subkey_only=require_subkey_only,
    )
    redirects_bytes = render_apt_redirects(merged_by_arch)

    output_dir.mkdir(mode=0o700)
    try:
        stage_apt = output_dir / ".apt.partial"
        stage_apt.mkdir(mode=0o755)
        (stage_apt / APT_KEYRING_NAME).write_bytes(keyring_bytes)
        os.chmod(stage_apt / APT_KEYRING_NAME, 0o644)

        dist_dir = stage_apt / "dists" / APT_SUITE
        dist_dir.mkdir(mode=0o755, parents=True)
        inrelease_file = dist_dir / "InRelease"
        inrelease_file.write_bytes(inrelease_bytes)
        os.chmod(inrelease_file, 0o644)

        file_inventory: dict[str, dict[str, object]] = {
            APT_KEYRING_NAME: {"bytes": len(keyring_bytes), "sha256": actual_key_sha},
            f"dists/{APT_SUITE}/InRelease": {
                "bytes": len(inrelease_bytes),
                "sha256": hashlib.sha256(inrelease_bytes).hexdigest(),
            },
        }
        for arch in APT_ARCHITECTURES:
            bin_dir = dist_dir / APT_COMPONENT / f"binary-{arch}"
            by_hash_256_dir = bin_dir / "by-hash" / "SHA256"
            by_hash_512_dir = bin_dir / "by-hash" / "SHA512"
            by_hash_256_dir.mkdir(mode=0o755, parents=True)
            by_hash_512_dir.mkdir(mode=0o755, parents=True)
            for leaf in ("Packages", "Packages.gz"):
                rel_key = f"{APT_COMPONENT}/binary-{arch}/{leaf}"
                data = index_files[rel_key]
                digest_256 = hashlib.sha256(data).hexdigest()
                digest_512 = hashlib.sha512(data).hexdigest()
                out_file = bin_dir / leaf
                out_file.write_bytes(data)
                os.chmod(out_file, 0o644)
                bh256_file = by_hash_256_dir / digest_256
                bh256_file.write_bytes(data)
                os.chmod(bh256_file, 0o644)
                bh512_file = by_hash_512_dir / digest_512
                bh512_file.write_bytes(data)
                os.chmod(bh512_file, 0o644)
                file_inventory[f"dists/{APT_SUITE}/{rel_key}"] = {"bytes": len(data), "sha256": digest_256}
                file_inventory[f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash/SHA256/{digest_256}"] = {
                    "bytes": len(data),
                    "sha256": digest_256,
                }
                file_inventory[f"dists/{APT_SUITE}/{APT_COMPONENT}/binary-{arch}/by-hash/SHA512/{digest_512}"] = {
                    "bytes": len(data),
                    "sha256": digest_256,
                }

        partial_redirects = output_dir / "._redirects.apt.partial"
        partial_redirects.write_bytes(redirects_bytes)
        os.chmod(partial_redirects, 0o644)

        # Mandatory independent public-key-only self-verification BEFORE exposing outputs.
        verified = verify_apt_repo(
            stage_apt,
            primary_fingerprint=primary_fingerprint,
            signing_subkey_fingerprints=signing_subkey_fingerprints,
            expected_public_key_sha256=actual_key_sha,
            redirects_path=partial_redirects,
            deb_paths={"amd64": amd64_deb, "arm64": arm64_deb},
            expected_version=version,
            expected_commit=commit,
            retain_versions=retain_versions,
            gpgv_bin=gpgv,
            sqv_bin=sqv,
            dpkg_deb_bin=dpkg_deb_bin,
        )
        if verified["signature"]["signing_subkey_fingerprint"] != signed_subkey_fingerprint:
            raise AptRepoError("Verified signing subkey fingerprint mismatch")

        final_apt = output_dir / "apt"
        stage_apt.replace(final_apt)
        final_redirects = output_dir / "_redirects.apt"
        partial_redirects.replace(final_redirects)

        receipt = {
            "schema_version": 1,
            "application": APP_ID,
            "suite": APT_SUITE,
            "component": APT_COMPONENT,
            "version": version,
            "source_revision": commit,
            "published_at": published_at,
            "retained_versions": verified["versions"],
            "primary_fingerprint": primary_fingerprint,
            "signing_subkey_fingerprint": signed_subkey_fingerprint,
            "public_key_sha256": actual_key_sha,
            "inrelease": {
                "path": f"dists/{APT_SUITE}/InRelease",
                "bytes": len(inrelease_bytes),
                "sha256": hashlib.sha256(inrelease_bytes).hexdigest(),
            },
            "redirects": {
                "name": "_redirects.apt",
                "bytes": len(redirects_bytes),
                "sha256": hashlib.sha256(redirects_bytes).hexdigest(),
            },
            "packages": {
                arch: {
                    "archive": new_stanzas[arch].deb_name,
                    "filename": new_stanzas[arch].filename,
                    "bytes": new_stanzas[arch].size,
                    "sha256": new_stanzas[arch].sha256,
                    "sha512": new_stanzas[arch].sha512,
                }
                for arch in APT_ARCHITECTURES
            },
            "files": file_inventory,
            "self_verification": "passed",
            "key_workspace_cleanup": "passed",
        }
        partial_receipt = output_dir / ".apt-signing-result.json.partial"
        partial_receipt.write_bytes((json.dumps(receipt, indent=2, sort_keys=True) + "\n").encode("utf-8"))
        os.chmod(partial_receipt, 0o644)
        partial_receipt.replace(output_dir / "apt-signing-result.json")
        return receipt
    except BaseException:
        shutil.rmtree(output_dir, ignore_errors=True)
        raise


# ---------------------------------------------------------------------------
# CLI
# ---------------------------------------------------------------------------

def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    sub = parser.add_subparsers(dest="command", required=True)

    sa = sub.add_parser("sign-apt", help="Generate and clearsign static APT repo metadata for amd64 + arm64 .debs")
    sa.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    sa.add_argument("--version", required=True)
    sa.add_argument("--commit", required=True)
    sa.add_argument("--published-at", required=True, help="UTC RFC 3339 timestamp YYYY-MM-DDTHH:MM:SSZ")
    sa.add_argument("--amd64-deb", type=Path, required=True)
    sa.add_argument("--arm64-deb", type=Path, required=True)
    sa.add_argument("--expected-amd64-sha256")
    sa.add_argument("--expected-arm64-sha256")
    sa.add_argument("--keyring", type=Path, required=True, help="Armored public keyring (.asc)")
    sa.add_argument("--existing-repo", type=Path, help="Optional existing website/public/apt directory")
    sa.add_argument("--existing-redirects", type=Path, help="Optional existing website/public/_redirects file")
    sa.add_argument("--primary-fingerprint")
    sa.add_argument("--signing-subkey-fingerprint", action="append", default=[])
    sa.add_argument("--public-key-sha256")
    sa.add_argument("--previous-primary-fingerprint")
    sa.add_argument("--previous-signing-subkey-fingerprint", action="append", default=[])
    sa.add_argument("--retain-versions", type=int)
    sa.add_argument("--key-env", default="APT_GPG_PRIVATE_KEY")
    sa.add_argument("--passphrase-env", default="APT_GPG_KEY_PASSPHRASE")
    sa.add_argument("--gpg", type=Path)
    sa.add_argument("--gpgv", type=Path)
    sa.add_argument("--gpgconf", type=Path)
    sa.add_argument("--sqv", type=Path)
    sa.add_argument("--output-dir", type=Path, required=True)

    va = sub.add_parser("verify-apt", help="Independently verify static APT repository using public keyring only")
    va.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    va.add_argument("--repo-dir", type=Path, required=True)
    va.add_argument("--redirects", type=Path)
    va.add_argument("--amd64-deb", type=Path)
    va.add_argument("--arm64-deb", type=Path)
    va.add_argument("--primary-fingerprint")
    va.add_argument("--signing-subkey-fingerprint", action="append", default=[])
    va.add_argument("--public-key-sha256")
    va.add_argument("--expected-version")
    va.add_argument("--expected-commit")
    va.add_argument("--gpgv", type=Path)
    va.add_argument("--sqv", type=Path)

    ik = sub.add_parser("inspect-keyring", help="Inspect armored OpenPGP public keyring fingerprints and SHA-256")
    ik.add_argument("--keyring", type=Path, required=True)
    ik.add_argument("--gpg", type=Path)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    os.umask(0o077)
    try:
        with cancellation_handler():
            if args.command == "inspect-keyring":
                data = read_regular_file(Path(os.path.abspath(args.keyring)), MAX_KEYRING_BYTES, "keyring")
                info = _inspect_keyring_public(data, gpg_bin=args.gpg)
                print(json.dumps(info, indent=2, sort_keys=True))
            elif args.command == "sign-apt":
                cfg = load_apt_config(args.config, require_keys=(not args.primary_fingerprint))
                primary = args.primary_fingerprint or cfg["primary_fingerprint"]
                subkeys = args.signing_subkey_fingerprint or cfg["signing_subkey_fingerprints"]
                pub_sha = args.public_key_sha256 if args.public_key_sha256 is not None else (cfg["public_key_sha256"] or None)
                retain = args.retain_versions if args.retain_versions is not None else cfg["retain_versions"]
                receipt = sign_apt_repo(
                    version=args.version,
                    commit=args.commit,
                    published_at=args.published_at,
                    amd64_deb=Path(os.path.abspath(args.amd64_deb)),
                    arm64_deb=Path(os.path.abspath(args.arm64_deb)),
                    keyring_asc_path=Path(os.path.abspath(args.keyring)),
                    output_dir=Path(os.path.abspath(args.output_dir)),
                    primary_fingerprint=primary,
                    signing_subkey_fingerprints=subkeys,
                    private_key_env_value=os.environ.get(args.key_env, ""),
                    passphrase_env_value=os.environ.get(args.passphrase_env, ""),
                    expected_amd64_sha256=args.expected_amd64_sha256,
                    expected_arm64_sha256=args.expected_arm64_sha256,
                    expected_public_key_sha256=pub_sha,
                    existing_repo_dir=Path(os.path.abspath(args.existing_repo)) if args.existing_repo else None,
                    existing_redirects_path=Path(os.path.abspath(args.existing_redirects)) if args.existing_redirects else None,
                    previous_primary_fingerprint=args.previous_primary_fingerprint,
                    previous_signing_subkey_fingerprints=args.previous_signing_subkey_fingerprint,
                    retain_versions=retain,
                    gpg_bin=args.gpg,
                    gpgv_bin=args.gpgv,
                    gpgconf_bin=args.gpgconf,
                    sqv_bin=args.sqv,
                )
                print(
                    f"Signed and self-verified APT repo ({len(receipt['retained_versions'])} version(s), "
                    f"InRelease sha256 {receipt['inrelease']['sha256']})"
                )
            elif args.command == "verify-apt":
                cfg = load_apt_config(args.config, require_keys=(not args.primary_fingerprint))
                primary = args.primary_fingerprint or cfg["primary_fingerprint"]
                subkeys = args.signing_subkey_fingerprint or cfg["signing_subkey_fingerprints"]
                pub_sha = args.public_key_sha256 if args.public_key_sha256 is not None else (cfg["public_key_sha256"] or None)
                if (args.amd64_deb is None) != (args.arm64_deb is None):
                    raise AptRepoError("Provide both --amd64-deb and --arm64-deb together")
                debs = (
                    {"amd64": Path(os.path.abspath(args.amd64_deb)), "arm64": Path(os.path.abspath(args.arm64_deb))}
                    if args.amd64_deb is not None
                    else None
                )
                result = verify_apt_repo(
                    Path(os.path.abspath(args.repo_dir)),
                    primary_fingerprint=primary,
                    signing_subkey_fingerprints=subkeys,
                    expected_public_key_sha256=pub_sha,
                    redirects_path=Path(os.path.abspath(args.redirects)) if args.redirects else None,
                    deb_paths=debs,
                    expected_version=args.expected_version,
                    expected_commit=args.expected_commit,
                    gpgv_bin=args.gpgv,
                    sqv_bin=args.sqv,
                )
                print(
                    f"Verified APT repo (latest {result['latest_version']}, "
                    f"subkey {result['signature']['signing_subkey_fingerprint']}, "
                    f"versions {', '.join(result['versions'])})"
                )
    except (AptRepoError, OSError, ValueError) as error:
        reason = str(error) if isinstance(error, AptRepoError) else "APT repository operation failed"
        print(f"APT repository refused: {reason}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
