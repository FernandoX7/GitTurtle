#!/usr/bin/env python3
"""Sign one trusted GitTurtle app; no build, download, release or ad-hoc fallback.

Produces both notarized and independently stapled Apple Silicon distribution
artifacts using two sequential Apple notarytool submissions (so both the outer
`.dmg` AND the inner `GitTurtle.app` carry stapled tickets and remain byte-for-
byte identical between `.dmg` and `.zip`):
  1. `GitTurtle-<VERSION>-aarch64-apple-darwin-<SOURCE12>-notarized.dmg`
  2. `GitTurtle-<VERSION>-aarch64-apple-darwin-<SOURCE12>-notarized.zip`

The caller owns trusted archive verification, complete notices and release
authorization. This helper's detached result is not a package manifest or C4
acceptance. See docs/releases.md before providing credentials.
"""

from __future__ import annotations

import argparse
import base64
import binascii
from contextlib import contextmanager
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import re
import secrets
import selectors
import shlex
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
import uuid
import zipfile
import zlib


SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[1]
BUILD_DMG_SCRIPT = SCRIPT_DIR / "build-dmg.py"
DEFAULT_DMG_BACKGROUND = ROOT / "assets/dmg/background.tiff"


def _load_build_dmg():
    spec = importlib.util.spec_from_file_location("gitturtle_build_dmg", BUILD_DMG_SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


dmg_builder = _load_build_dmg()
macos_bundle = dmg_builder.macos_bundle

APP_ID = "com.gitturtle.GitTurtle"
MAX_OUTPUT = 2 * 1024 * 1024
MAX_CERT_BYTES = 64 * 1024
MAX_BUNDLE_ENTRIES = 30000
MAX_ARCHIVE_BYTES = 1024**3
MAX_EXPANDED_BYTES = 2 * 1024**3
DITTO_NO_METADATA = ("--norsrc", "--noextattr", "--noqtn", "--noacl")
TARGETS = {"aarch64-apple-darwin": "arm64"}
MACHO = {b"\xfe\xed\xfa\xce", b"\xce\xfa\xed\xfe", b"\xfe\xed\xfa\xcf",
         b"\xcf\xfa\xed\xfe", b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca",
         b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca"}
CREDENTIALS = ("GITTURTLE_SIGNING_P12_BASE64", "GITTURTLE_SIGNING_P12_PASSWORD",
               "GITTURTLE_NOTARY_KEY_BASE64", "GITTURTLE_NOTARY_KEY_ID",
               "GITTURTLE_NOTARY_ISSUER_ID")
# Labels whose child process manages a mounted staging DMG and should receive
# SIGTERM briefly before SIGKILL so its signal-guarded hdiutil detach can run.
GRACEFUL_TERMINATE_LABELS = frozenset({"build-dmg"})
# Steps that receive password arguments; never scan their output for diagnostic codes.
SECRET_ARG_LABELS = frozenset({
    "create-signing-keychain",
    "unlock-signing-keychain",
    "import-signing-identity",
    "authorize-signing-key",
})
# Closed allowlist of fixed, secret-free diagnostic codes matched against
# failed subprocess output (never emit raw Apple messages or private paths).
SANITIZED_ERROR_PATTERNS = (
    ("errsecinternalcomponent", "errSecInternalComponent"),
    ("-2147418111", "errSecInternalComponent"),
    ("errsecinteractionnotallowed", "errSecInteractionNotAllowed"),
    ("user interaction is not allowed", "errSecInteractionNotAllowed"),
    ("-25308", "errSecInteractionNotAllowed"),
    ("cssmerr_tp_not_trusted", "CSSMERR_TP_NOT_TRUSTED"),
    ("cssmerr_tp_cert_expired", "CSSMERR_TP_CERT_EXPIRED"),
    ("cssmerr_tp_cert_revoked", "CSSMERR_TP_CERT_REVOKED"),
    ("unable to build chain to self-signed root", "unable-to-build-chain"),
    ("no identity found", "no-identity-found"),
    ("ambiguous", "ambiguous-identity"),
    ("the timestamp service is not available", "timestamp-service-unavailable"),
    ("timestamp", "timestamp-error"),
    ("similar detritus not allowed", "xattr-detritus"),
    ("the specified item already exists in the keychain", "keychain-item-already-exists"),
    ("the specified item could not be found in the keychain", "keychain-item-not-found"),
    ("-25300", "keychain-item-not-found"),
    ("keychain cannot be found", "keychain-not-found"),
    ("errsecnosuchkeychain", "keychain-not-found"),
    ("operation not permitted", "operation-not-permitted"),
    ("permission denied", "permission-denied"),
    ("entitlements", "entitlements-error"),
    ("unsealed contents", "unsealed-contents"),
    ("code object is not signed", "unsigned-code-object"),
    ("a sealed resource is missing or invalid", "sealed-resource-invalid"),
    ("bundle format is ambiguous", "ambiguous-bundle-format"),
)


def _classify_failure_codes(label: str, stdout: bytes, stderr: bytes) -> list[str]:
    """Return fixed allowlisted diagnostic tokens for a failed non-secret step."""
    if label in SECRET_ARG_LABELS:
        return []
    haystack = (stderr + b"\n" + stdout).decode("utf-8", errors="replace").lower()
    codes = {code for needle, code in SANITIZED_ERROR_PATTERNS if needle in haystack}
    return sorted(codes)


class SigningError(Exception):
    """A safe, caller-facing failure; never interpolate subprocess output."""


class Cancelled(SigningError):
    pass


class CommandFailure(SigningError):
    """Captured output stays private; only validated fields may enter a report."""

    def __init__(self, label, code, stdout, diagnostic_codes=()):
        super().__init__(f"{label} failed (exit {code})")
        self.stdout = stdout
        self.diagnostic_codes = tuple(diagnostic_codes)


def digest(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def read_json(data: bytes, label: str) -> dict:
    try:
        def pairs(items):
            result = {}
            for key, value in items:
                if key in result:
                    raise ValueError("duplicate key")
                result[key] = value
            return result
        result = json.loads(data, object_pairs_hook=pairs)
        if not isinstance(result, dict):
            raise ValueError("not an object")
        return result
    except (ValueError, UnicodeError):
        raise SigningError(f"Invalid {label} JSON") from None


def regular_file(path: Path, limit: int | None = None) -> bytes:
    mode = path.lstat().st_mode
    if not stat.S_ISREG(mode) or (limit is not None and path.stat().st_size > limit):
        raise SigningError("Missing, non-regular or oversized package input")
    return path.read_bytes() if limit is not None else b""


def no_symlink_components(path: Path) -> None:
    for component in (path, *path.parents):
        if component.is_symlink():
            raise SigningError("Symlinked input/output path is unsupported")


def validate_options(args) -> None:
    for value, pattern, label in (
        (args.source, r"[0-9a-f]{40}", "source revision"),
        (args.version, r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)", "version"),
        (args.executable_sha256, r"[0-9a-f]{64}", "executable digest"),
        (args.identity, r"[0-9A-Fa-f]{40}", "certificate SHA-1 fingerprint"),
        (args.team_id, r"[A-Z0-9]{10}", "Team ID"),
    ):
        if not re.fullmatch(pattern, value):
            raise SigningError(f"Invalid expected {label}")
    if args.target not in TARGETS or not 60 <= args.notary_timeout_seconds <= 3600:
        raise SigningError("Unsupported target or notarization wait limit")
    if not args.app.is_absolute() or not args.output.is_absolute():
        raise SigningError("Input app and new output directory must use absolute paths")
    # Reject aliases before resolving so no symlink is hidden by normalization.
    no_symlink_components(args.app)
    no_symlink_components(args.output.parent)
    args.app = Path(os.path.abspath(args.app))
    args.output = Path(os.path.abspath(args.output))
    if args.app.suffix != ".app" or not args.app.is_dir():
        raise SigningError("Input must be an existing app directory")
    if os.path.lexists(args.output):
        raise SigningError("Output already exists; refusing to replace it")
    if args.output.is_relative_to(args.app):
        raise SigningError("Output cannot be inside the input app")
    build_number = getattr(args, "build_number", None)
    if build_number is None:
        build_number = macos_bundle.read_updater_config(ROOT, SigningError)["build_number"]
    args.build_number = macos_bundle.validate_build_number(build_number, SigningError)
    pub_key = getattr(args, "sparkle_public_key", None)
    if pub_key is None:
        pub_key = macos_bundle.read_updater_config(ROOT, SigningError).get("macos", {}).get("sparkle_public_ed_key", "")
    args.sparkle_public_key = macos_bundle.validate_public_ed_key(pub_key, SigningError)

    dmg_background = getattr(args, "dmg_background", None)
    if dmg_background is None:
        dmg_background = DEFAULT_DMG_BACKGROUND
    dmg_background = Path(dmg_background)
    if not dmg_background.is_absolute():
        raise SigningError("DMG background TIFF must use an absolute path")
    try:
        dmg_builder.validate_background_tiff(dmg_background)
    except (dmg_builder.DmgError, OSError):
        raise SigningError("DMG background TIFF is missing, symlinked, oversized, or invalid") from None
    args.dmg_background = Path(os.path.abspath(dmg_background))

    dmg_python = getattr(args, "dmg_python", None)
    if dmg_python is None:
        dmg_python = Path(sys.executable)
    dmg_python = Path(dmg_python)
    raw_python = str(dmg_python)
    if not dmg_python.is_absolute() or any(ch in raw_python for ch in ("\x00", "\r", "\n")):
        raise SigningError("DMG Python executable must use a clean absolute path")
    norm_python = Path(os.path.abspath(dmg_python))
    if norm_python.is_relative_to(args.app):
        raise SigningError("DMG Python executable cannot be inside the input app")
    # Python venv bin/python3 is commonly a symlink to the base interpreter;
    # ensure the parent hierarchy exists and the resolved target is an executable regular file.
    try:
        resolved_python = norm_python.resolve(strict=True)
        mode = resolved_python.lstat().st_mode
    except OSError:
        raise SigningError("DMG Python executable is missing or unreadable") from None
    if not stat.S_ISREG(mode) or not os.access(norm_python, os.X_OK):
        raise SigningError("DMG Python executable must be an executable regular file")
    if resolved_python.is_relative_to(args.app):
        raise SigningError("DMG Python executable cannot resolve inside the input app")

    intermediate_cert = getattr(args, "intermediate_cert", None)
    if intermediate_cert is not None:
        intermediate_cert = Path(intermediate_cert)
        if not intermediate_cert.is_absolute():
            raise SigningError("Intermediate certificate must use an absolute path")
        no_symlink_components(intermediate_cert)
        norm_cert = Path(os.path.abspath(intermediate_cert))
        if norm_cert.is_relative_to(args.app):
            raise SigningError("Intermediate certificate cannot be inside the input app")
        try:
            cert_bytes = regular_file(norm_cert, MAX_CERT_BYTES)
        except OSError:
            raise SigningError("Intermediate certificate is missing or unreadable") from None
        if not cert_bytes or cert_bytes[0] != 0x30:
            raise SigningError("Intermediate certificate must be a non-empty DER X.509 file")
        args.intermediate_cert = norm_cert
    else:
        args.intermediate_cert = None
    args.dmg_python = norm_python


def validate_bundle(app: Path, args) -> Path:
    """Enforce the exact closed Sparkle 2.10.1 layout, arm64 Mach-Os, symlinks, and Info.plist."""
    macos_bundle.validate_app_structure(
        app, SigningError, max_entries=MAX_BUNDLE_ENTRIES, require_sparkle=True,
    )
    executable = app / "Contents/MacOS/gitturtle"
    regular_file(executable)
    try:
        info = plistlib.loads(regular_file(app / "Contents/Info.plist", 256 * 1024))
    except (ValueError, plistlib.InvalidFileException):
        raise SigningError("Invalid app property list") from None
    macos_bundle.validate_info_plist(
        info,
        SigningError,
        version=args.version,
        build_number=args.build_number,
        expected_public_ed_key=args.sparkle_public_key,
        require_updater_keys=True,
    )
    for resource in ("AppIcon.icns", "Assets.car"):
        regular_file(app / "Contents/Resources" / resource)
    return executable


def _chmod_nofollow(path: Path, mode: int) -> None:
    macos_bundle.chmod_nofollow(path, mode)


def normalize_bundle_modes(app: Path) -> None:
    """Normalize staged .app modes to 0755/0644, skipping allowlisted Sparkle symlinks."""
    macos_bundle.normalize_app_modes(app, SigningError, max_entries=MAX_BUNDLE_ENTRIES, require_sparkle=True)


def verify_bundle_modes(app: Path) -> None:
    """Require strict 0755/0644 modes and exact allowlisted Sparkle symlinks."""
    macos_bundle.verify_app_modes(app, SigningError, max_entries=MAX_BUNDLE_ENTRIES, require_sparkle=True)


def verify_archive_hygiene(archive: Path) -> None:
    """Reject AppleDouble sidecars, unexpected roots, unsafe paths, bad symlinks, and wrong modes."""
    regular_file(archive)
    if archive.lstat().st_size > MAX_ARCHIVE_BYTES:
        raise SigningError("Archive exceeds size limit")
    try:
        macos_bundle.verify_zip_entries(
            archive,
            SigningError,
            roots=("GitTurtle.app",),
            max_entries=MAX_BUNDLE_ENTRIES,
            max_expanded=MAX_EXPANDED_BYTES,
            require_sparkle=True,
            require_build_info=False,
            check_crc=True,
        )
    except (zipfile.BadZipFile, zlib.error, RuntimeError, EOFError):
        raise SigningError("Archive is not a valid ZIP") from None


def content_snapshot(app: Path) -> dict:
    """Non-following lstat snapshot binding dirs, file SHA-256/modes, and exact symlink targets."""
    return macos_bundle.snapshot_app(app, SigningError, max_entries=MAX_BUNDLE_ENTRIES)


def load_credentials(environ) -> dict:
    if any(not environ.get(name) for name in CREDENTIALS):
        raise SigningError("Required signing/notarization credentials are missing")
    result = {name: environ[name] for name in CREDENTIALS}
    if not re.fullmatch(r"[A-Z0-9]{10}", result[CREDENTIALS[3]]):
        raise SigningError("Invalid notarization key ID")
    try:
        uuid.UUID(result[CREDENTIALS[4]])
        for name in (CREDENTIALS[0], CREDENTIALS[2]):
            if len(result[name]) > 2 * 1024 * 1024:
                raise ValueError("large credential")
            decoded = base64.b64decode(result[name], validate=True)
            if not decoded:
                raise ValueError("empty credential")
            result[name] = decoded
        if not result[CREDENTIALS[2]].startswith(b"-----BEGIN PRIVATE KEY-----"):
            raise ValueError("not a PKCS8 key")
        if "\x00" in result[CREDENTIALS[1]] or len(result[CREDENTIALS[1]]) > 4096:
            raise ValueError("invalid import password")
    except (ValueError, binascii.Error):
        raise SigningError("Malformed signing/notarization credentials") from None
    return result


class Commands:
    """Bounded subprocesses with no shell, secret environment or command logging."""

    def __init__(self, report: dict):
        self.report = report
        self.env = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "C", "LC_ALL": "C"}
        if os.environ.get("HOME"):
            self.env["HOME"] = os.environ["HOME"]
        dev_dir = dmg_builder._safe_developer_dir()
        if dev_dir is not None:
            self.env["DEVELOPER_DIR"] = dev_dir

    def __call__(self, label: str, argv: list[str], timeout: int = 60) -> tuple[bytes, bytes]:
        started = time.monotonic()
        event = {"step": label, "status": "failed"}
        self.report["commands"].append(event)
        process = None
        try:
            process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                       stderr=subprocess.PIPE, env=self.env, start_new_session=True)
            streams = {process.stdout: bytearray(), process.stderr: bytearray()}
            with selectors.DefaultSelector() as selector:
                for stream in streams:
                    selector.register(stream, selectors.EVENT_READ)
                total = 0
                while selector.get_map():
                    if time.monotonic() - started > timeout:
                        raise SigningError(f"{label} timed out; no automatic retry")
                    for key, _ in selector.select(timeout=0.1):
                        chunk = os.read(key.fileobj.fileno(), 65536)
                        if not chunk:
                            selector.unregister(key.fileobj)
                        else:
                            total += len(chunk)
                            if total > MAX_OUTPUT:
                                raise SigningError(f"{label} exceeded the output limit")
                            streams[key.fileobj].extend(chunk)
                remaining = max(0.1, timeout - (time.monotonic() - started))
                event["exit_code"] = process.wait(timeout=remaining)
            if process.returncode:
                codes = _classify_failure_codes(label, bytes(streams[process.stdout]), bytes(streams[process.stderr]))
                if codes:
                    event["diagnostic_codes"] = codes
                raise CommandFailure(label, process.returncode, bytes(streams[process.stdout]), codes)
            event["status"] = "passed"
            return bytes(streams[process.stdout]), bytes(streams[process.stderr])
        except (OSError, subprocess.TimeoutExpired):
            raise SigningError(f"{label} could not complete") from None
        finally:
            if process is not None:
                # Shield teardown (SIGTERM grace, SIGKILL, wait, and pipe closes) from a repeat signal.
                previous_handlers = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
                try:
                    if label in GRACEFUL_TERMINATE_LABELS and process.poll() is None:
                        # Give the DMG builder's signal-guarded finally block a brief chance to detach.
                        try:
                            os.killpg(process.pid, signal.SIGTERM)
                            process.wait(timeout=10)
                        except (ProcessLookupError, PermissionError, subprocess.TimeoutExpired):
                            pass
                    # Stop descendants on timeout/cancellation too; pipes may outlive their parent.
                    try:
                        os.killpg(process.pid, signal.SIGKILL)
                    except (ProcessLookupError, PermissionError):
                        pass
                    try:
                        process.wait(timeout=5)
                    except subprocess.TimeoutExpired:
                        raise SigningError(f"{label} could not be reaped after termination") from None
                    finally:
                        process.stdout.close()
                        process.stderr.close()
                finally:
                    for sig, handler in previous_handlers.items():
                        signal.signal(sig, handler)
            event["elapsed_seconds"] = round(time.monotonic() - started, 3)


@contextmanager
def cancellation_handler():
    def cancel(signum, _frame):
        raise Cancelled(f"Cancelled by signal {signum}; no automatic retry")
    previous = {sig: signal.signal(sig, cancel) for sig in (signal.SIGINT, signal.SIGTERM)}
    try:
        yield
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


def _write_all_fd(fd: int, data: bytes) -> None:
    view = memoryview(data)
    written = 0
    while written < len(view):
        step = os.write(fd, view[written:])
        if step <= 0:
            break
        written += step


def _shred_secret_file(path: Path) -> None:
    """Best-effort random + zero overwrite, fsync, truncate, and unlink without following symlinks."""
    try:
        fd = os.open(path, os.O_RDWR | os.O_NOFOLLOW)
        try:
            info = os.fstat(fd)
            if stat.S_ISREG(info.st_mode):
                size = info.st_size
                if size > 0:
                    remaining = size
                    while remaining > 0:
                        chunk = os.urandom(min(remaining, 65536))
                        _write_all_fd(fd, chunk)
                        remaining -= len(chunk)
                    os.fsync(fd)
                    os.lseek(fd, 0, os.SEEK_SET)
                    zeros = b"\x00" * 65536
                    remaining = size
                    while remaining > 0:
                        n = min(remaining, len(zeros))
                        _write_all_fd(fd, zeros[:n])
                        remaining -= n
                    os.fsync(fd)
                os.ftruncate(fd, 0)
                os.fsync(fd)
        finally:
            os.close(fd)
    except OSError:
        pass
    path.unlink(missing_ok=True)


@contextmanager
def notary_key_file(private: Path, key_bytes: bytes):
    """Materialize AuthKey.p8 only for active notarytool commands, then wipe and unlink."""
    key = private / "AuthKey.p8"
    try:
        key.write_bytes(key_bytes)
        key.chmod(0o600)
        yield key
    finally:
        _shred_secret_file(key)


@contextmanager
def signing_keychain(command, private: Path, credentials: dict, report: dict, intermediate_cert: Path | None = None):
    keychain = private / "signing.keychain-db"
    password = secrets.token_urlsafe(32)
    p12 = private / "identity.p12"
    p12.write_bytes(credentials[CREDENTIALS[0]])
    p12.chmod(0o600)
    previous, _ = command("read-keychain-search-list", ["/usr/bin/security", "list-keychains", "-d", "user"])
    try:
        search_list = shlex.split(previous.decode("utf-8"))
    except (ValueError, UnicodeError):
        raise SigningError("Invalid keychain search list") from None
    if any(not Path(path).is_absolute() for path in search_list):
        raise SigningError("Invalid keychain search list")
    previous_default: str | None = None
    try:
        default_out, _ = command("read-default-keychain", ["/usr/bin/security", "default-keychain", "-d", "user"])
    except CommandFailure:
        default_out = b""
    if default_out.strip():
        try:
            parsed_default = shlex.split(default_out.decode("utf-8"))
        except (ValueError, UnicodeError):
            raise SigningError("Invalid default keychain") from None
        if len(parsed_default) != 1 or not Path(parsed_default[0]).is_absolute():
            raise SigningError("Invalid default keychain")
        previous_default = parsed_default[0]
    attempted = False
    default_changed = False
    try:
        attempted = True  # Creation can mutate the list even if its reply is lost.
        command("create-signing-keychain", ["/usr/bin/security", "create-keychain", "-p", password, str(keychain)])
        command("configure-signing-keychain", ["/usr/bin/security", "set-keychain-settings", "-lut", "7200", str(keychain)])
        command("unlock-signing-keychain", ["/usr/bin/security", "unlock-keychain", "-p", password, str(keychain)])
        command("import-signing-identity", ["/usr/bin/security", "import", str(p12), "-k", str(keychain),
                "-P", credentials[CREDENTIALS[1]], "-f", "pkcs12",
                "-T", "/usr/bin/codesign", "-T", "/usr/bin/security"])
        _shred_secret_file(p12)
        if intermediate_cert is not None:
            try:
                command("import-intermediate-cert", ["/usr/bin/security", "import", str(intermediate_cert),
                        "-k", str(keychain), "-t", "cert", "-T", "/usr/bin/codesign"])
            except CommandFailure as error:
                if error.diagnostic_codes != ("keychain-item-already-exists",):
                    raise
        command("authorize-signing-key", ["/usr/bin/security", "set-key-partition-list",
                "-S", "apple-tool:,apple:,codesign:", "-s", "-k", password, str(keychain)])
        active_list = [str(keychain), *(path for path in search_list if path != str(keychain))]
        command("activate-signing-keychain", ["/usr/bin/security", "list-keychains", "-d", "user", "-s", *active_list])
        default_changed = True
        command("set-default-signing-keychain", ["/usr/bin/security", "default-keychain", "-d", "user", "-s", str(keychain)])
        yield keychain
    finally:
        # A second ordinary cancellation must not interrupt bounded cleanup.
        previous_handlers = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
        errors = []
        try:
            _shred_secret_file(p12)
            if attempted:
                if default_changed and previous_default is not None:
                    try:
                        command("restore-default-keychain", ["/usr/bin/security", "default-keychain", "-d", "user", "-s", previous_default], 20)
                    except SigningError:
                        errors.append("restore-default-keychain")
                try:
                    command("restore-keychain-search-list", ["/usr/bin/security", "list-keychains", "-d", "user", "-s", *search_list], 20)
                except SigningError:
                    errors.append("restore-keychain-search-list")
                try:
                    command("delete-signing-keychain", ["/usr/bin/security", "delete-keychain", str(keychain)], 20)
                except SigningError:
                    errors.append("delete-signing-keychain")
            report["keychain_cleanup"] = {"status": "failed" if errors else "passed", "failed_steps": errors}
        finally:
            for sig, handler in previous_handlers.items():
                signal.signal(sig, handler)
        if errors:
            raise SigningError("Keychain cleanup failed; release output withheld")


def verify_identity(command, executable: Path, args, app: Path | None = None) -> dict:
    output, _ = command("verify-compiled-identity", [str(executable), "--build-info"], 15)
    identity = read_json(output, "compiled identity")
    expected = {"application": "GitTurtle", "source_revision": args.source, "version": args.version,
                "build": args.build_number, "target": args.target, "source_tree": "clean", "profile": "release"}
    if any(type(identity.get(key)) is not type(value) or identity.get(key) != value for key, value in expected.items()):
        raise SigningError("Compiled identity does not match the clean release input")
    output, _ = command("verify-mach-o-architecture", ["/usr/bin/lipo", "-archs", str(executable)])
    if output.decode("ascii", errors="replace").split() != [TARGETS[args.target]]:
        raise SigningError("Mach-O architecture does not match the expected single target")
    rpath_out, _ = command("verify-mach-o-rpath", ["/usr/bin/otool", "-l", str(executable)])
    macos_bundle.verify_macho_rpaths(rpath_out.decode("utf-8", errors="replace"), SigningError)
    bundle_root = app if app is not None else executable.parents[2]
    for rel_exec in sorted(macos_bundle.SPARKLE_EXECUTABLES):
        helper = bundle_root / rel_exec
        helper_arch, _ = command("verify-sparkle-architecture", ["/usr/bin/lipo", "-archs", str(helper)])
        if helper_arch.decode("ascii", errors="replace").split() != [TARGETS[args.target]]:
            raise SigningError("Sparkle Mach-O architecture does not match the expected single target")
    return expected


def _parse_codesign_fields(output: bytes) -> tuple[list[str], dict[str, list[str]]]:
    lines = output.decode("utf-8", errors="replace").splitlines()
    fields: dict[str, list[str]] = {}
    for line in lines:
        key, separator, value = line.partition("=")
        if separator:
            fields.setdefault(key, []).append(value)
    return lines, fields


def _inspect_component_signature(command, target: Path, expected_identifier: str, args, *, is_root: bool) -> dict:
    if not is_root:
        command("verify-component-signature", ["/usr/bin/codesign", "--verify", "--strict", "--verbose=2", str(target)])
    inspect_label = "inspect-signature" if is_root else "inspect-component-signature"
    _, output = command(inspect_label, ["/usr/bin/codesign", "--display", "--verbose=4", str(target)])
    lines, fields = _parse_codesign_fields(output)
    if fields.get("TeamIdentifier") != [args.team_id] or fields.get("Identifier") != [expected_identifier]:
        raise SigningError("Signature identity mismatch")
    authority = fields.get("Authority", [""])[0]
    if not authority.startswith("Developer ID Application: ") or not authority.endswith(f"({args.team_id})"):
        raise SigningError("Signature is not the expected Developer ID Application")
    timestamp = fields.get("Timestamp", [])
    if len(timestamp) != 1 or not timestamp[0] or timestamp[0].lower() == "none":
        raise SigningError("Signature lacks a secure timestamp")
    if not any(re.search(r"flags=0x[0-9a-fA-F]+\([^)]*\bruntime\b", line) for line in lines):
        raise SigningError("Signature lacks hardened runtime")
    ent_label = "inspect-entitlements" if is_root else "inspect-component-entitlements"
    entitlements, _ = command(ent_label, ["/usr/bin/codesign", "--display", "--entitlements", "-", "--xml", str(target)])
    try:
        if entitlements.strip() and plistlib.loads(entitlements) != {}:
            raise SigningError("Unexpected entitlement; review before distributing")
    except (ValueError, plistlib.InvalidFileException):
        raise SigningError("Malformed signed entitlements") from None
    return {"identifier": expected_identifier, "team_id": args.team_id,
            "hardened_runtime": True, "entitlements": {}, "secure_timestamp": True}


def verify_signature(command, app: Path, args) -> dict:
    command("verify-strict-signature", ["/usr/bin/codesign", "--verify", "--deep", "--strict", "--verbose=2", str(app)])
    components = []
    for _step, rel, expected_id, _explicit_id in macos_bundle.INSIDE_OUT_SIGNING_PLAN:
        is_root = rel == "."
        target = app if is_root else app / rel
        summary = _inspect_component_signature(command, target, expected_id, args, is_root=is_root)
        components.append({"path": rel, **summary})
    return {"type": "Developer ID Application", "team_id": args.team_id,
            "certificate_sha1": args.identity.upper(), "hardened_runtime": True,
            "entitlements": {}, "secure_timestamp": True, "components": components}


def verify_dmg_signature(command, dmg: Path, args) -> dict:
    """Verify the outer Developer ID signature and secure timestamp on a disk image."""
    command("verify-dmg-signature", ["/usr/bin/codesign", "--verify", "--verbose=2", str(dmg)])
    _, output = command("inspect-dmg-signature", ["/usr/bin/codesign", "--display", "--verbose=4", str(dmg)])
    _lines, fields = _parse_codesign_fields(output)
    if fields.get("Format") != ["disk image"]:
        raise SigningError("DMG signature format mismatch")
    if fields.get("TeamIdentifier") != [args.team_id] or fields.get("Identifier") != [f"{APP_ID}.dmg"]:
        raise SigningError("DMG signature identity mismatch")
    authority = fields.get("Authority", [""])[0]
    if not authority.startswith("Developer ID Application: ") or not authority.endswith(f"({args.team_id})"):
        raise SigningError("DMG signature is not the expected Developer ID Application")
    timestamp = fields.get("Timestamp", [])
    if len(timestamp) != 1 or not timestamp[0] or timestamp[0].lower() == "none":
        raise SigningError("DMG signature lacks a secure timestamp")
    return {"type": "Developer ID Application", "team_id": args.team_id,
            "certificate_sha1": args.identity.upper(), "secure_timestamp": True}


def canonical_submission_id(value) -> str:
    try:
        return str(uuid.UUID(value))
    except (ValueError, TypeError, AttributeError):
        raise SigningError("Notary response has no valid submission ID; do not resubmit blindly") from None


def submission_id(response: dict) -> str:
    return canonical_submission_id(response.get("id"))


def notary_log_summary(data: dict, identifier: str, archive_digest: str) -> dict:
    identifier = canonical_submission_id(identifier)
    if canonical_submission_id(data.get("jobId")) != identifier or data.get("sha256") != archive_digest:
        raise SigningError("Notarization log does not identify the submitted archive")
    status = data.get("status")
    code = data.get("statusCode")
    if status not in {"Accepted", "Invalid", "Rejected"} or type(code) is not int:
        raise SigningError("Malformed notarization log status")
    issues = data.get("issues")
    if issues is None:
        issues = []
    if not isinstance(issues, list) or len(issues) > 10000:
        raise SigningError("Malformed notarization log issues")
    # Deliberately omit free-form messages/paths: service diagnostics can echo
    # private upload paths. The submission ID permits an authorized log lookup.
    counts = {"warning": 0, "error": 0}
    codes = set()
    for issue in issues:
        if not isinstance(issue, dict) or issue.get("severity") not in counts:
            raise SigningError("Malformed notarization issue")
        counts[issue["severity"]] += 1
        if type(issue.get("code")) is int:
            codes.add(issue["code"])
    return {"job_id": identifier, "sha256": archive_digest, "status": status,
            "status_code": code, "issue_counts": counts, "issue_codes": sorted(codes)}


def _notarize_once(
    command,
    artifact: Path,
    artifact_digest: str,
    authentication: list[str],
    private: Path,
    args,
    report: dict,
    *,
    report_key: str,
    submit_label: str,
    wait_label: str,
    log_label: str,
    log_filename: str,
) -> None:
    """Submit one artifact once to Apple notarytool, wait once, and verify its log."""
    try:
        response, _ = command(
            submit_label,
            ["/usr/bin/xcrun", "notarytool", "submit", str(artifact), *authentication, "--output-format", "json"],
            900,
        )
    except CommandFailure as error:
        # A failed upload can still have allocated a submission ID.
        # Preserve a valid ID without interpreting it as acceptance.
        try:
            identifier = submission_id(read_json(error.stdout, "notarization submission"))
            report[report_key] = {"id": identifier, "status": "submission-uncertain"}
            write_report(args.output, report)
        except SigningError:
            pass
        raise
    identifier = submission_id(read_json(response, "notarization submission"))
    report[report_key] = {"id": identifier, "status": "submitted"}
    write_report(args.output, report)
    wait_error = None
    try:
        response, _ = command(
            wait_label,
            ["/usr/bin/xcrun", "notarytool", "wait", identifier, *authentication,
             "--timeout", f"{args.notary_timeout_seconds}s", "--output-format", "json"],
            args.notary_timeout_seconds + 30,
        )
    except CommandFailure as error:
        # notarytool can return nonzero for a rejected submission.
        # Read only its verified result, then retrieve the diagnostic log.
        response = error.stdout
        wait_error = error
    result = read_json(response, "notarization result")
    if submission_id(result) != identifier or result.get("status") not in {"Accepted", "Invalid", "Rejected"}:
        raise SigningError("Notarization has no matching terminal result")
    report[report_key]["status"] = result["status"]
    log_path = private / log_filename
    command(log_label, ["/usr/bin/xcrun", "notarytool", "log", identifier, *authentication, str(log_path)], 120)
    report[report_key]["log"] = notary_log_summary(
        read_json(regular_file(log_path, MAX_OUTPUT), "notarization log"),
        identifier,
        artifact_digest,
    )
    log = report[report_key]["log"]
    if result["status"] != "Accepted" or log["status"] != "Accepted" or log["status_code"] != 0 or log["issue_counts"]["error"]:
        raise SigningError("Apple notarization did not accept the submitted archive")
    if wait_error is not None:
        raise SigningError("Notarization wait failed despite its reported status; release output withheld")


def _verify_mounted_dmg(
    command,
    dmg_path: Path,
    *,
    expected_app: dict[str, tuple[str, int]],
    expected_background_sha256: str,
    expected_volume_icon_sha256: str,
    expected_executable_sha256: str,
    report: dict,
) -> None:
    """Attach `dmg_path` read-only in its own isolated temp root, verify layout + stapled inner app, and always detach.

    Keeping the mountpoint outside the credential workspace ensures a stuck
    read-only kernel mount can never block deletion of temporary key files.
    """
    mount_root = Path(tempfile.mkdtemp(prefix="gitturtle-dmg-mnt-")).resolve(strict=True)
    mountpoint = mount_root / "mnt"
    mountpoint.mkdir(mode=0o700, exist_ok=False)
    attached = False
    target = str(mountpoint)
    try:
        stdout, _ = command(
            "attach-final-dmg",
            ["/usr/bin/hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen",
             "-plist", "-mountpoint", str(mountpoint), str(dmg_path)],
            120,
        )
        device = dmg_builder._parse_attach_plist(stdout)
        target = device or str(mountpoint)
        attached = True
        try:
            dmg_builder.verify_mounted_layout(
                mountpoint,
                expected_app=expected_app,
                expected_background_sha256=expected_background_sha256,
                expected_volume_icon_sha256=expected_volume_icon_sha256,
            )
        except (dmg_builder.DmgError, OSError):
            # Static message avoids echoing private $TMPDIR paths or raw mounted names into reports.
            raise SigningError("DMG layout verification failed") from None
        mounted_app = mountpoint / "GitTurtle.app"
        mounted_executable = mounted_app / "Contents/MacOS/gitturtle"
        if digest(mounted_executable) != expected_executable_sha256:
            raise SigningError("Mounted DMG executable differs from stapled app executable")
        command(
            "verify-mounted-app-signature",
            ["/usr/bin/codesign", "--verify", "--deep", "--strict", "--verbose=2", str(mounted_app)],
            120,
        )
        command(
            "validate-mounted-app-ticket",
            ["/usr/bin/xcrun", "stapler", "validate", str(mounted_app)],
            120,
        )
    finally:
        detached = True
        if attached or os.path.ismount(mountpoint):
            previous_handlers = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
            detached = False
            try:
                try:
                    command("detach-final-dmg", ["/usr/bin/hdiutil", "detach", target, "-quiet"], 20)
                    detached = True
                except SigningError:
                    try:
                        command("detach-final-dmg-force", ["/usr/bin/hdiutil", "detach", "-force", target, "-quiet"], 20)
                        detached = True
                    except SigningError:
                        detached = False
                report["dmg_detach_cleanup"] = "passed" if detached else "failed"
            finally:
                for sig, handler in previous_handlers.items():
                    signal.signal(sig, handler)
        if detached:
            shutil.rmtree(mount_root, ignore_errors=True)
        else:
            raise SigningError("DMG detach cleanup failed; release output withheld")


def write_report(output: Path, report: dict) -> None:
    temporary = output / ".signing-result.json.tmp"
    with temporary.open("x", encoding="utf-8") as stream:
        json.dump(report, stream, indent=2, sort_keys=True)
        stream.write("\n")
    temporary.replace(output / "signing-result.json")


def sign(args, command_factory=Commands, environ=None, platform=None) -> dict:
    if (platform or sys.platform) != "darwin":
        raise SigningError("Developer ID signing requires macOS")
    validate_options(args)
    credentials = load_credentials(os.environ if environ is None else environ)
    executable = validate_bundle(args.app, args)
    if digest(executable) != args.executable_sha256:
        raise SigningError("Pre-sign executable digest mismatch")
    source_contents = content_snapshot(args.app)
    expected_bg_sha = digest(args.dmg_background)
    args.output.mkdir(mode=0o700)
    report = {"schema_version": 1, "status": "failed", "commands": [],
              "source_revision": args.source, "version": args.version, "build_number": args.build_number,
              "target": args.target,
              "sparkle_version": macos_bundle.SPARKLE_VERSION,
              "sparkle_public_ed_key": args.sparkle_public_key,
              "pre_sign_executable_sha256": args.executable_sha256,
              "downloaded_package_gatekeeper_and_launch": "pending"}
    command = command_factory(report)
    stem = f"GitTurtle-{args.version}-{args.target}-{args.source[:12]}-notarized"
    submitted = args.output / "notarization-input.zip"
    submitted_dmg = args.output / "notarization-input.dmg"
    partial = args.output / ".final.zip.partial"
    # Preserve the `.dmg` suffix so Apple's `xcrun stapler` recognizes
    # `com.apple.disk-image-udif` instead of rejecting `.partial` with exit 66.
    partial_dmg = args.output / ".final.partial.dmg"
    private = None
    final_name = f"{stem}.zip"
    final_dmg_name = f"{stem}.dmg"
    final = args.output / final_name
    final_dmg = args.output / final_dmg_name
    try:
        with tempfile.TemporaryDirectory(prefix="gitturtle-sign-") as temporary:
            # Resolve macOS /var -> /private/var (or /tmp -> /private/tmp) on our own freshly
            # created temp directory while keeping caller-supplied paths strictly un-resolved.
            private = Path(temporary).resolve(strict=True)
            app = private / "GitTurtle.app"
            command("copy-trusted-app", ["/usr/bin/ditto", *DITTO_NO_METADATA, str(args.app), str(app)])
            staged_executable = validate_bundle(app, args)
            if digest(staged_executable) != args.executable_sha256:
                raise SigningError("Copied pre-sign executable digest mismatch")
            if content_snapshot(app) != source_contents or content_snapshot(args.app) != source_contents:
                raise SigningError("Input app or copied content changed during preparation")
            normalize_bundle_modes(app)
            report["compiled_identity"] = verify_identity(command, staged_executable, args)
            entitlements = private / "empty-entitlements.plist"
            entitlements.write_bytes(plistlib.dumps({}, fmt=plistlib.FMT_XML))
            entitlements.chmod(0o600)
            with signing_keychain(command, private, credentials, report, intermediate_cert=args.intermediate_cert) as keychain:
                identities, _ = command("verify-imported-identity", ["/usr/bin/security", "find-identity", "-v", "-p", "codesigning", str(keychain)])
                matches = re.findall(r'\b([0-9A-Fa-f]{40}) "([^"\r\n]+)"', identities.decode("utf-8", errors="replace"))
                if len(matches) != 1 or matches[0][0].upper() != args.identity.upper() or not (
                    matches[0][1].startswith("Developer ID Application: ") and matches[0][1].endswith(f"({args.team_id})")
                ):
                    raise SigningError("Imported identity does not match the expected certificate and team")
                # Explicit allowlisted inside-out signing plan for Sparkle 2.10.1 + GitTurtle.app.
                # NEVER pass `--deep` when signing (ADR 0005 / docs/updater.md Section 6.4).
                for step_label, rel, expected_id, explicit_id in macos_bundle.INSIDE_OUT_SIGNING_PLAN:
                    target_path = app if rel == "." else app / rel
                    argv = ["/usr/bin/codesign", "--force", "--sign", args.identity]
                    if explicit_id:
                        argv.extend(["--identifier", expected_id])
                    argv.extend([
                        "--keychain", str(keychain), "--timestamp", "--options", "runtime",
                        "--entitlements", str(entitlements), str(target_path),
                    ])
                    command(step_label, argv, 180)
                normalize_bundle_modes(app)
                report["signature"] = verify_signature(command, app, args)
                if verify_identity(command, staged_executable, args, app=app) != report["compiled_identity"]:
                    raise SigningError("Signed executable identity changed")
                report["signed_executable_sha256"] = digest(staged_executable)
                verify_bundle_modes(app)
                command("archive-notarization-input", ["/usr/bin/ditto", "-c", "-k", *DITTO_NO_METADATA, "--keepParent", str(app), str(submitted)], 300)
                regular_file(submitted)
                verify_archive_hygiene(submitted)
                report["submitted_archive_sha256"] = digest(submitted)
                # Submission 1: notarize GitTurtle.app so Contents/CodeResources is stapled
                # before packing BOTH the .zip and the .dmg (enabling independent offline
                # stapler validation of mounted GitTurtle.app after drag-to-Applications).
                with notary_key_file(private, credentials[CREDENTIALS[2]]) as key:
                    authentication = ["--key", str(key), "--key-id", credentials[CREDENTIALS[3]], "--issuer", credentials[CREDENTIALS[4]]]
                    _notarize_once(
                        command, submitted, report["submitted_archive_sha256"], authentication,
                        private, args, report,
                        report_key="notarization",
                        submit_label="submit-notarization",
                        wait_label="wait-for-notarization",
                        log_label="retrieve-notarization-log",
                        log_filename="notary-log.json",
                    )
                command("staple-ticket", ["/usr/bin/xcrun", "stapler", "staple", str(app)], 300)
                normalize_bundle_modes(app)
                command("validate-stapled-ticket", ["/usr/bin/xcrun", "stapler", "validate", str(app)], 120)
                verify_signature(command, app, args)
                validate_bundle(app, args)
                verify_bundle_modes(app)
                verify_identity(command, staged_executable, args, app=app)
                report["post_staple_executable_sha256"] = digest(staged_executable)
                report["sparkle_executable_bytes"] = (app / macos_bundle.SPARKLE_BIN).lstat().st_size
                report["staple_validation"] = "passed"
                command("archive-stapled-app", ["/usr/bin/ditto", "-c", "-k", *DITTO_NO_METADATA, "--keepParent", str(app), str(partial)], 300)
                regular_file(partial)
                verify_archive_hygiene(partial)
                report["final_archive"] = {"name": final_name, "sha256": digest(partial), "bytes": partial.stat().st_size}

                # Build custom-window ULFO .dmg containing the exact stapled GitTurtle.app
                # while AuthKey.p8 is wiped from disk, and verify layout before Submission 2.
                expected_dmg_app = dmg_builder.app_snapshot(app)
                expected_icon_sha = digest(app / "Contents/Resources/AppIcon.icns")
                command(
                    "build-dmg",
                    [str(args.dmg_python), "-E", "-s", str(BUILD_DMG_SCRIPT), "build",
                     "--app", str(app), "--output", str(submitted_dmg),
                     "--background", str(args.dmg_background),
                     "--volume-name", dmg_builder.VOLUME_NAME,
                     "--format", dmg_builder.DEFAULT_FORMAT],
                    300,
                )
                regular_file(submitted_dmg)
                if submitted_dmg.lstat().st_size == 0 or submitted_dmg.lstat().st_size > MAX_ARCHIVE_BYTES:
                    raise SigningError("Built DMG is empty or exceeds size limit")
                if dmg_builder.app_snapshot(app) != expected_dmg_app:
                    raise SigningError("Stapled app changed while building DMG")
                command(
                    "sign-dmg",
                    ["/usr/bin/codesign", "--force", "--sign", args.identity,
                     "--identifier", f"{APP_ID}.dmg",
                     "--keychain", str(keychain), "--timestamp", str(submitted_dmg)],
                    180,
                )
                report["dmg_signature"] = verify_dmg_signature(command, submitted_dmg, args)
                report["submitted_dmg_sha256"] = digest(submitted_dmg)
                # Submission 2: notarize the signed ULFO .dmg container so the .dmg itself
                # carries a stapled ticket alongside the already-stapled inner GitTurtle.app.
                with notary_key_file(private, credentials[CREDENTIALS[2]]) as key:
                    authentication = ["--key", str(key), "--key-id", credentials[CREDENTIALS[3]], "--issuer", credentials[CREDENTIALS[4]]]
                    _notarize_once(
                        command, submitted_dmg, report["submitted_dmg_sha256"], authentication,
                        private, args, report,
                        report_key="dmg_notarization",
                        submit_label="submit-dmg-notarization",
                        wait_label="wait-for-dmg-notarization",
                        log_label="retrieve-dmg-notarization-log",
                        log_filename="dmg-notary-log.json",
                    )
                shutil.copyfile(submitted_dmg, partial_dmg)
                partial_dmg.chmod(0o600)
                command("staple-dmg-ticket", ["/usr/bin/xcrun", "stapler", "staple", str(partial_dmg)], 300)
                command("validate-stapled-dmg-ticket", ["/usr/bin/xcrun", "stapler", "validate", str(partial_dmg)], 120)
                verify_dmg_signature(command, partial_dmg, args)
                _verify_mounted_dmg(
                    command,
                    partial_dmg,
                    expected_app=expected_dmg_app,
                    expected_background_sha256=expected_bg_sha,
                    expected_volume_icon_sha256=expected_icon_sha,
                    expected_executable_sha256=report["post_staple_executable_sha256"],
                    report=report,
                )
                regular_file(partial_dmg)
                if partial_dmg.lstat().st_size == 0 or partial_dmg.lstat().st_size > MAX_ARCHIVE_BYTES:
                    raise SigningError("Stapled DMG is empty or exceeds size limit")
                report["dmg_staple_validation"] = "passed"
                report["dmg_format"] = dmg_builder.DEFAULT_FORMAT
                report["dmg_background_sha256"] = expected_bg_sha
                report["dmg_app_matches_zip"] = True
                report["final_dmg"] = {"name": final_dmg_name, "sha256": digest(partial_dmg),
                                       "bytes": partial_dmg.stat().st_size}
        report["credential_workspace_cleanup"] = "passed"
        # Only completed cleanup can expose the final artifact filenames.
        partial.rename(final)
        partial_dmg.rename(final_dmg)
        checksum_entries = sorted((
            (final_dmg_name, report["final_dmg"]["sha256"]),
            (final_name, report["final_archive"]["sha256"]),
        ))
        (args.output / "SHA256SUMS").write_text(
            "".join(f"{sha}  {name}\n" for name, sha in checksum_entries),
            encoding="utf-8",
        )
        submitted.unlink()
        submitted_dmg.unlink()
        report["status"] = "signed-notarized-stapled"
        write_report(args.output, report)
        return report
    except BaseException as error:
        partial.unlink(missing_ok=True)
        partial_dmg.unlink(missing_ok=True)
        final.unlink(missing_ok=True)
        final_dmg.unlink(missing_ok=True)
        (args.output / "SHA256SUMS").unlink(missing_ok=True)
        report["status"] = "failed"
        if private is not None:
            report["credential_workspace_cleanup"] = "passed" if not private.exists() else "failed"
        report["failure"] = str(error) if isinstance(error, SigningError) else "Unexpected local failure; release output withheld"
        write_report(args.output, report)
        raise


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app", type=Path, required=True, help="Trusted extracted app; preserved unchanged")
    parser.add_argument("--output", type=Path, required=True, help="New private directory; never replaces outputs")
    parser.add_argument("--source", required=True, help="Expected full lowercase commit SHA")
    parser.add_argument("--version", required=True, help="Expected numeric major.minor.patch version")
    parser.add_argument("--build-number", type=int, default=None,
                        help="Expected monotonic positive integer CFBundleVersion (default: updater-config.json)")
    parser.add_argument("--sparkle-public-key", default=None,
                        help="Expected base64 32-byte SUPublicEDKey (default: updater-config.json)")
    parser.add_argument("--target", required=True, choices=sorted(TARGETS))
    parser.add_argument("--executable-sha256", required=True, help="Expected pre-sign executable SHA-256")
    parser.add_argument("--identity", required=True, help="Expected Developer ID Application certificate SHA-1 fingerprint")
    parser.add_argument("--team-id", required=True)
    parser.add_argument("--notary-timeout-seconds", type=int, default=1800)
    parser.add_argument("--dmg-python", type=Path, default=Path(sys.executable),
                        help="Absolute path to Python executable with pinned ds-store and mac-alias")
    parser.add_argument("--dmg-background", type=Path, default=DEFAULT_DMG_BACKGROUND,
                        help="Absolute path to combined 1x+2x Retina TIFF DMG background")
    parser.add_argument("--intermediate-cert", type=Path, default=None,
                        help="Optional absolute path to DER X.509 intermediate CA certificate (e.g. DeveloperIDG2CA.cer)")
    args = parser.parse_args()
    os.umask(0o077)
    try:
        with cancellation_handler():
            sign(args)
    except (SigningError, OSError, ValueError) as error:
        reason = str(error) if isinstance(error, SigningError) else "Unexpected local failure"
        print(f"Signing did not complete: {reason}. Inspect signing-result.json if the new output directory was created; do not automatically resubmit or publish.", file=sys.stderr)
        return 1
    print("Signed, notarized and stapled .dmg and .zip prepared. Downloaded-package Gatekeeper and native launch checks remain required.")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
