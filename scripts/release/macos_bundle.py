#!/usr/bin/env python3
"""Shared closed macOS `.app` bundle, Sparkle 2.10.1, and symlink allowlist.

Imported by all five macOS packaging, signing, DMG, CI, and release scripts so
there is a single authoritative policy with zero drift:
- `scripts/package-macos.py`
- `scripts/release/sign-macos.py`
- `scripts/release/build-dmg.py`
- `scripts/ci/packages.py`
- `scripts/release/workflow.py`

Every symlink check uses `lstat()` + `os.readlink()` (on disk) or exact UTF-8
entry payload byte equality (`zipped.read(entry)`, inside ZIPs) and never
follows a symlink with `chmod` (normalizing symlink inode mode to `0o755` only
via `follow_symlinks=False` when supported, so `umask 077` builds on macOS do
not pack `0o120700` framework symlinks). All Sparkle `2.10.1` constants below
were audited directly against the SHA-256-verified `Sparkle-2.10.1.tar.xz`
release archive.
"""
from __future__ import annotations

import base64
import binascii
import hashlib
import http.client
import importlib.util
import io
import json
import os
from pathlib import Path, PurePosixPath
import plistlib
import re
import shutil
import stat
import subprocess
import tarfile
import urllib.error
import urllib.parse
import urllib.request
import zipfile

APP_ID = "com.gitturtle.GitTurtle"
TARGET = "aarch64-apple-darwin"
MIN_MACOS_VERSION = "12.0"
FEED_URL = "https://gitturtle.com/updates/macos/appcast.xml"
EXPECTED_RPATH = "@executable_path/../Frameworks"

# Pinned Sparkle 2.10.1 release archive (ADR 0005 / docs/updater.md Section 6.1).
SPARKLE_VERSION = "2.10.1"
SPARKLE_BUNDLE_VERSION = "2065"
SPARKLE_ARCHIVE_NAME = "Sparkle-2.10.1.tar.xz"
SPARKLE_ARCHIVE_URL = (
    "https://github.com/sparkle-project/Sparkle/releases/download/"
    "2.10.1/Sparkle-2.10.1.tar.xz"
)
SPARKLE_ARCHIVE_BYTES = 16_346_336
SPARKLE_ARCHIVE_SHA256 = "1a856d2a9edb8e628de88121d7be04cf0e2167f8641650b78fca00b14244cf27"
SPARKLE_LICENSE_SHA256 = "389a4e4e9a32f059775b13a06e25a591445ba229d2838d26dd3e7c0c45127cfe"
SPARKLE_THIN_ARCH = "arm64"
# Observed arm64 slice byte sizes from Sparkle-2.10.1.tar.xz via `lipo -thin arm64`.
SPARKLE_ARM64_SIZES = {
    "Sparkle": 468_336,
    "Autoupdate": 331_456,
    "Updater": 159_504,
}

# Unused sandbox XPC services and development headers stripped on bundling.
SPARKLE_STRIP_NAMES = frozenset({"XPCServices", "Headers", "Modules", "PrivateHeaders"})
ALLOWED_CONTENTS_TOP = frozenset({
    "Info.plist",
    "MacOS",
    "Resources",
    "Frameworks",
    "_CodeSignature",
    "CodeResources",
    "PkgInfo",
})

MAIN_EXECUTABLE = "Contents/MacOS/gitturtle"
SPARKLE_ROOT = "Contents/Frameworks/Sparkle.framework"
SPARKLE_BIN = f"{SPARKLE_ROOT}/Versions/B/Sparkle"
SPARKLE_AUTOUPDATE = f"{SPARKLE_ROOT}/Versions/B/Autoupdate"
SPARKLE_UPDATER_APP = f"{SPARKLE_ROOT}/Versions/B/Updater.app"
SPARKLE_UPDATER_BIN = f"{SPARKLE_UPDATER_APP}/Contents/MacOS/Updater"

SPARKLE_EXECUTABLES = frozenset({
    SPARKLE_BIN,
    SPARKLE_AUTOUPDATE,
    SPARKLE_UPDATER_BIN,
})
ALLOWED_EXECUTABLES = frozenset({MAIN_EXECUTABLE, *SPARKLE_EXECUTABLES})
ALLOWED_NESTED_BUNDLES = frozenset({SPARKLE_ROOT, SPARKLE_UPDATER_APP})
NESTED_BUNDLE_SUFFIXES = frozenset({".app", ".framework", ".appex", ".xpc", ".bundle"})
FORBIDDEN_BINARY_SUFFIXES = frozenset({".dylib", ".so", ".a"})

# Exact closed set of relative symlinks allowed inside `GitTurtle.app/`.
ALLOWED_SYMLINKS: dict[str, str] = {
    f"{SPARKLE_ROOT}/Versions/Current": "B",
    f"{SPARKLE_ROOT}/Sparkle": "Versions/Current/Sparkle",
    f"{SPARKLE_ROOT}/Resources": "Versions/Current/Resources",
    f"{SPARKLE_ROOT}/Autoupdate": "Versions/Current/Autoupdate",
    f"{SPARKLE_ROOT}/Updater.app": "Versions/Current/Updater.app",
}
ALLOWED_ZIP_SYMLINK_MODES = frozenset({0o755, 0o777})

# Explicit inside-out `codesign` plan (NEVER `codesign --deep` when signing!).
# Tuple: (step_label, rel_path_in_app, expected_identifier, explicit_identifier_arg)
INSIDE_OUT_SIGNING_PLAN: tuple[tuple[str, str, str, bool], ...] = (
    ("sign-sparkle-autoupdate", SPARKLE_AUTOUPDATE, "org.sparkle-project.Sparkle.Autoupdate", True),
    ("sign-sparkle-updater-bin", SPARKLE_UPDATER_BIN, "org.sparkle-project.Sparkle.Updater", False),
    ("sign-sparkle-updater-app", SPARKLE_UPDATER_APP, "org.sparkle-project.Sparkle.Updater", False),
    ("sign-sparkle-framework", SPARKLE_ROOT, "org.sparkle-project.Sparkle", False),
    ("sign-app", ".", APP_ID, False),
)

# Exact static Sparkle `Info.plist` contract (docs/updater.md Section 6.3).
REQUIRED_UPDATER_PLIST_VALUES: dict[str, object] = {
    "LSMinimumSystemVersion": MIN_MACOS_VERSION,
    "SUFeedURL": FEED_URL,
    "SUPromptUserOnFirstLaunch": False,
    "SUScheduledCheckInterval": 86400,
    "SUAutomaticallyUpdate": False,
    "SUAllowsAutomaticUpdates": True,
    "SUScheduledImpatientCheckInterval": 604800,
    "SUEnableSystemProfiling": False,
    "SUVerifyUpdateBeforeExtraction": True,
    "SURequireSignedFeed": True,
    "SUSignedFeedFailureExpirationInterval": 1728000,
    "SUShowReleaseNotes": True,
    "SUEnableJavaScript": False,
}
# `SUEnableAutomaticChecks` stays omitted so Sparkle prompts once on second launch.
# `SUEnableInstallerLauncherService` / `SUEnableDownloaderService` stay omitted in
# non-sandboxed Hardened Runtime builds (prevents SUSparkleErrorDomain 4005).
# `NSAppTransportSecurity` stays omitted to preserve strict default ATS.
FORBIDDEN_PLIST_KEYS = frozenset({
    "SUEnableAutomaticChecks",
    "SUEnableInstallerLauncherService",
    "SUEnableDownloaderService",
    "NSAppTransportSecurity",
})

MACHO_MAGICS = frozenset({
    b"\xfe\xed\xfa\xce",
    b"\xce\xfa\xed\xfe",
    b"\xfe\xed\xfa\xcf",
    b"\xcf\xfa\xed\xfe",
    b"\xca\xfe\xba\xbe",
    b"\xbe\xba\xfe\xca",
    b"\xca\xfe\xba\xbf",
    b"\xbf\xba\xfe\xca",
})
ARM64_MACHO_PREFIX = b"\xcf\xfa\xed\xfe" + (0x0100000C).to_bytes(4, "little")
BUILD_RE = re.compile(r"^[1-9][0-9]{0,18}$")
SEMVER_RE = re.compile(r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$")
HOSTNAME_RE = re.compile(r"^[A-Za-z0-9.-]{1,253}$")
MAX_BUNDLE_ENTRIES = 30_000
MAX_TREE_BYTES = 2 * 1024**3
MAX_SPARKLE_EXTRACT_ENTRIES = 2_000
MAX_SPARKLE_EXTRACT_BYTES = 64 * 1024 * 1024
MAX_SPARKLE_CLI_BYTES = 32 * 1024 * 1024
ALLOWED_SPARKLE_CLI_TOOLS = frozenset({"sign_update", "BinaryDelta", "generate_keys", "generate_appcast"})


def _file_sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def _unique_object(error_cls):
    def _hook(pairs):
        result = {}
        for key, value in pairs:
            if key in result:
                raise error_cls(f"Duplicate JSON field: {key}")
            result[key] = value
        return result
    return _hook


def read_updater_config(root: Path, error_cls=ValueError) -> dict:
    """Read and validate `scripts/release/updater-config.json` with duplicate-key rejection."""
    path = root / "scripts/release/updater-config.json"
    try:
        info = path.lstat()
    except OSError:
        raise error_cls("Missing scripts/release/updater-config.json") from None
    if not stat.S_ISREG(info.st_mode) or info.st_size > 64 * 1024:
        raise error_cls("Invalid scripts/release/updater-config.json")
    try:
        data = json.loads(path.read_bytes().decode("utf-8"), object_pairs_hook=_unique_object(error_cls))
    except (UnicodeDecodeError, ValueError) as error:
        if isinstance(error, error_cls):
            raise
        raise error_cls("Malformed scripts/release/updater-config.json") from None
    if not isinstance(data, dict) or data.get("schema_version") != 1:
        raise error_cls("Unsupported scripts/release/updater-config.json schema")
    build = data.get("build_number")
    if type(build) is not int or build < 1 or build > 9_999_999_999_999_999_999:
        raise error_cls("updater-config.json build_number must be a positive integer")
    return data


def _load_ed25519():
    path = Path(__file__).resolve().with_name("_ed25519.py")
    if not path.is_file():
        raise RuntimeError(f"Required Ed25519 verifier module is missing: {path}")
    spec = importlib.util.spec_from_file_location("gitturtle_release_ed25519", path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load Ed25519 verifier module: {path}")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


_ED25519 = _load_ed25519()


def validate_public_ed_key(value: object, error_cls=ValueError) -> str:
    """Require a canonical base64-encoded 32-byte prime-order Ed25519 public key."""
    if not isinstance(value, str) or not value or not value.isascii() or any(ch.isspace() for ch in value):
        raise error_cls("SUPublicEDKey must be a non-empty canonical base64 string")
    try:
        raw = base64.b64decode(value.encode("ascii"), validate=True)
    except (binascii.Error, ValueError):
        raise error_cls("SUPublicEDKey is not valid base64") from None
    if len(raw) != 32 or base64.b64encode(raw).decode("ascii") != value:
        raise error_cls("SUPublicEDKey must decode to exactly 32 bytes")
    if not _ED25519.is_valid_public_key(raw):
        raise error_cls("SUPublicEDKey is not a valid prime-order Ed25519 curve point")
    return value


def validate_build_number(value: object, error_cls=ValueError) -> int:
    if isinstance(value, bool):
        raise error_cls("Build number must be a positive integer")
    if isinstance(value, int):
        if 1 <= value <= 9_999_999_999_999_999_999:
            return value
        raise error_cls("Build number out of range")
    if isinstance(value, str) and BUILD_RE.fullmatch(value):
        return int(value)
    raise error_cls("Build number must be a positive decimal integer without leading zeros")


def chmod_nofollow(path: Path, mode: int) -> None:
    """Change POSIX mode on a regular file or directory; NEVER touch or follow symlinks."""
    info = path.lstat()
    if stat.S_ISLNK(info.st_mode):
        return
    if os.chmod in os.supports_follow_symlinks:
        os.chmod(path, mode, follow_symlinks=False)
    else:
        os.chmod(path, mode)


def normalize_symlink_mode(path: Path, mode: int = 0o755) -> None:
    """Normalize a symlink inode's own mode via `lchmod` without ever following the target."""
    info = path.lstat()
    if not stat.S_ISLNK(info.st_mode):
        return
    if os.chmod in os.supports_follow_symlinks:
        os.chmod(path, mode, follow_symlinks=False)


def has_sparkle(app: Path) -> bool:
    return os.path.lexists(app / "Contents/Frameworks")


_SPARKLE_STRIP_FOLDED = frozenset(name.casefold() for name in SPARKLE_STRIP_NAMES)
_ALLOWED_CONTENTS_TOP_FOLDED = frozenset(name.casefold() for name in ALLOWED_CONTENTS_TOP)


def _is_forbidden_sparkle_rel(rel: str) -> bool:
    parts = [part.casefold() for part in rel.split("/")]
    if len(parts) >= 4 and parts[0] == "contents" and parts[1] == "frameworks" and parts[2] == "sparkle.framework":
        if parts[3] in _SPARKLE_STRIP_FOLDED:
            return True
        if len(parts) >= 6 and parts[3] == "versions" and parts[4] == "b" and parts[5] in _SPARKLE_STRIP_FOLDED:
            return True
        if parts[3] == "versions" and len(parts) >= 5 and parts[4] not in ("b", "current"):
            return True
    return False


def _check_allowed_symlink(rel: str, target: str, error_cls) -> None:
    expected = ALLOWED_SYMLINKS.get(rel)
    if expected is None:
        raise error_cls(f"Bundle contains disallowed symlink: {rel}")
    if target.startswith("/") or "\\" in target or ".." in target.split("/") or target != expected:
        raise error_cls(f"Bundle symlink target mismatch: {rel}")


def _check_sparkle_completeness(
    *,
    present: bool,
    require_sparkle: bool,
    seen_execs: set[str],
    seen_symlinks: set[str],
    seen_bundles: set[str],
    error_cls,
) -> None:
    if require_sparkle and not present:
        raise error_cls("Bundle is missing required Contents/Frameworks/Sparkle.framework")
    if present:
        if not SPARKLE_EXECUTABLES <= seen_execs:
            raise error_cls("Sparkle.framework is missing required executable(s)")
        if set(seen_symlinks) != set(ALLOWED_SYMLINKS):
            raise error_cls("Sparkle.framework symlink set does not match the audited allowlist")
        if seen_bundles != ALLOWED_NESTED_BUNDLES:
            raise error_cls("Sparkle.framework nested bundle set does not match the audited allowlist")
    elif seen_symlinks or seen_bundles:
        raise error_cls("Unexpected symlink or nested bundle outside Sparkle.framework")


def normalize_app_modes(
    app: Path,
    error_cls=ValueError,
    *,
    max_entries: int = MAX_BUNDLE_ENTRIES,
    require_sparkle: bool = False,
) -> None:
    """Set `0755`/`0644` modes inside `GitTurtle.app` and normalize allowlisted symlink modes without following targets."""
    root_info = app.lstat()
    if not stat.S_ISDIR(root_info.st_mode):
        raise error_cls("Expected a regular app directory")
    chmod_nofollow(app, 0o755)
    sparkle_present = has_sparkle(app)
    allowed_execs = ALLOWED_EXECUTABLES if sparkle_present else frozenset({MAIN_EXECUTABLE})
    seen_execs: set[str] = set()
    seen_symlinks: set[str] = set()
    seen_bundles: set[str] = set()
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            if name.startswith("._") or name == "__MACOSX":
                raise error_cls(f"Bundle contains AppleDouble sidecar entry: {name}")
            path = Path(directory) / name
            rel = path.relative_to(app).as_posix()
            if _is_forbidden_sparkle_rel(rel):
                raise error_cls(f"Bundle contains forbidden stripped Sparkle entry: {rel}")
            info = path.lstat()
            count += 1
            if count > max_entries:
                raise error_cls("Bundle exceeds entry limit")
            if stat.S_ISLNK(info.st_mode):
                _check_allowed_symlink(rel, os.readlink(path), error_cls)
                normalize_symlink_mode(path, 0o755)
                seen_symlinks.add(rel)
            elif stat.S_ISDIR(info.st_mode):
                if path.suffix.lower() in NESTED_BUNDLE_SUFFIXES:
                    if rel not in ALLOWED_NESTED_BUNDLES:
                        raise error_cls(f"Disallowed nested bundle directory: {rel}")
                    seen_bundles.add(rel)
                chmod_nofollow(path, 0o755)
            elif stat.S_ISREG(info.st_mode):
                if info.st_mode & 0o7000:
                    raise error_cls(f"Unexpected special mode bits on bundle file: {rel}")
                if rel in allowed_execs:
                    if not (info.st_mode & 0o111):
                        raise error_cls(f"Allowlisted executable is not executable: {rel}")
                    chmod_nofollow(path, 0o755)
                    seen_execs.add(rel)
                else:
                    if info.st_mode & 0o111:
                        raise error_cls(f"Unexpected executable bundle file: {rel}")
                    chmod_nofollow(path, 0o644)
            else:
                raise error_cls(f"Bundle contains special file: {rel}")
    _check_sparkle_completeness(
        present=sparkle_present,
        require_sparkle=require_sparkle,
        seen_execs=seen_execs,
        seen_symlinks=seen_symlinks,
        seen_bundles=seen_bundles,
        error_cls=error_cls,
    )


def verify_app_modes(
    app: Path,
    error_cls=ValueError,
    *,
    max_entries: int = MAX_BUNDLE_ENTRIES,
    require_sparkle: bool = False,
) -> None:
    """Require strict `0755`/`0644` modes and exact allowlisted symlinks inside `GitTurtle.app`."""
    root_info = app.lstat()
    if not stat.S_ISDIR(root_info.st_mode) or stat.S_IMODE(root_info.st_mode) != 0o755:
        raise error_cls("Bundle root directory does not have mode 0755")
    sparkle_present = has_sparkle(app)
    allowed_execs = ALLOWED_EXECUTABLES if sparkle_present else frozenset({MAIN_EXECUTABLE})
    seen_execs: set[str] = set()
    seen_symlinks: set[str] = set()
    seen_bundles: set[str] = set()
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            if name.startswith("._") or name == "__MACOSX":
                raise error_cls(f"Bundle contains AppleDouble sidecar entry: {name}")
            path = Path(directory) / name
            rel = path.relative_to(app).as_posix()
            if _is_forbidden_sparkle_rel(rel):
                raise error_cls(f"Bundle contains forbidden stripped Sparkle entry: {rel}")
            info = path.lstat()
            count += 1
            if count > max_entries:
                raise error_cls("Bundle exceeds entry limit")
            mode = stat.S_IMODE(info.st_mode)
            if stat.S_ISLNK(info.st_mode):
                if info.st_mode & 0o7000:
                    raise error_cls(f"Unexpected special mode bits on symlink: {rel}")
                _check_allowed_symlink(rel, os.readlink(path), error_cls)
                seen_symlinks.add(rel)
            elif stat.S_ISDIR(info.st_mode):
                if path.suffix.lower() in NESTED_BUNDLE_SUFFIXES:
                    if rel not in ALLOWED_NESTED_BUNDLES:
                        raise error_cls(f"Disallowed nested bundle directory: {rel}")
                    seen_bundles.add(rel)
                if mode != 0o755:
                    raise error_cls(f"Bundle directory has unexpected mode {oct(mode)}: {rel}")
            elif stat.S_ISREG(info.st_mode):
                if info.st_mode & 0o7000:
                    raise error_cls(f"Unexpected special mode bits on bundle file: {rel}")
                expected = 0o755 if rel in allowed_execs else 0o644
                if mode != expected:
                    raise error_cls(f"Bundle file has unexpected mode {oct(mode)}: {rel}")
                if rel in allowed_execs:
                    seen_execs.add(rel)
            else:
                raise error_cls(f"Bundle contains special file: {rel}")
    _check_sparkle_completeness(
        present=sparkle_present,
        require_sparkle=require_sparkle,
        seen_execs=seen_execs,
        seen_symlinks=seen_symlinks,
        seen_bundles=seen_bundles,
        error_cls=error_cls,
    )


def validate_app_structure(
    app: Path,
    error_cls=ValueError,
    *,
    max_entries: int = MAX_BUNDLE_ENTRIES,
    require_sparkle: bool = True,
    check_sparkle_plists: bool = True,
) -> bool:
    """Enforce closed nested bundles, exact symlinks, arm64 Mach-Os, and zero hidden code.

    Returns True when `Sparkle.framework` is present and fully audited.
    """
    if app.is_symlink() or not app.is_dir():
        raise error_cls("Expected a regular app directory")
    if {p.name for p in app.iterdir()} != {"Contents"}:
        raise error_cls("Bundle root must contain only Contents")
    contents = app / "Contents"
    if contents.is_symlink() or not contents.is_dir():
        raise error_cls("Bundle Contents must be a real directory")
    top_names = {p.name for p in contents.iterdir()}
    if not top_names <= ALLOWED_CONTENTS_TOP:
        raise error_cls("Bundle contains unrecognized top-level Contents entries")
    macos_dir = contents / "MacOS"
    if macos_dir.is_symlink() or not macos_dir.is_dir() or {p.name for p in macos_dir.iterdir()} != {"gitturtle"}:
        raise error_cls("Bundle Contents/MacOS must contain only gitturtle")
    resources_dir = contents / "Resources"
    if resources_dir.is_symlink() or not resources_dir.is_dir():
        raise error_cls("Bundle Contents/Resources is missing")

    sparkle_present = "Frameworks" in top_names
    if sparkle_present:
        fw_dir = contents / "Frameworks"
        if fw_dir.is_symlink() or not fw_dir.is_dir():
            raise error_cls("Bundle Contents/Frameworks must be a real directory")
        if {p.name for p in fw_dir.iterdir()} != {"Sparkle.framework"}:
            raise error_cls("Bundle Contents/Frameworks may contain only Sparkle.framework")

    allowed_execs = ALLOWED_EXECUTABLES if sparkle_present else frozenset({MAIN_EXECUTABLE})
    seen_execs: set[str] = set()
    seen_symlinks: set[str] = set()
    seen_bundles: set[str] = set()
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            if name.startswith("._") or name == "__MACOSX":
                raise error_cls(f"Bundle contains AppleDouble sidecar entry: {name}")
            path = Path(directory) / name
            rel = path.relative_to(app).as_posix()
            if _is_forbidden_sparkle_rel(rel):
                raise error_cls(f"Bundle contains forbidden stripped Sparkle entry: {rel}")
            info = path.lstat()
            count += 1
            if count > max_entries:
                raise error_cls("Bundle exceeds entry limit")
            if stat.S_ISLNK(info.st_mode):
                _check_allowed_symlink(rel, os.readlink(path), error_cls)
                seen_symlinks.add(rel)
            elif stat.S_ISDIR(info.st_mode):
                if path.suffix.lower() in NESTED_BUNDLE_SUFFIXES:
                    if rel not in ALLOWED_NESTED_BUNDLES:
                        raise error_cls(f"Nested code bundle outside allowlist: {rel}")
                    seen_bundles.add(rel)
            elif stat.S_ISREG(info.st_mode):
                if info.st_mode & 0o7000:
                    raise error_cls(f"Unexpected special mode bits on bundle file: {rel}")
                if path.suffix.lower() in FORBIDDEN_BINARY_SUFFIXES:
                    raise error_cls(f"Unexpected binary library inside bundle: {rel}")
                with path.open("rb") as stream:
                    header = stream.read(8)
                magic = header[:4]
                if rel in allowed_execs:
                    if not (info.st_mode & 0o111):
                        raise error_cls(f"Executable is missing execute permission: {rel}")
                    if header != ARM64_MACHO_PREFIX:
                        raise error_cls(f"Executable is not a thin arm64 Mach-O binary: {rel}")
                    seen_execs.add(rel)
                else:
                    if (info.st_mode & 0o111) or magic in MACHO_MAGICS:
                        raise error_cls(f"Unexpected executable or Mach-O file: {rel}")
            else:
                raise error_cls(f"Bundle contains special file: {rel}")

    if MAIN_EXECUTABLE not in seen_execs:
        raise error_cls("Bundle is missing main executable")
    _check_sparkle_completeness(
        present=sparkle_present,
        require_sparkle=require_sparkle,
        seen_execs=seen_execs,
        seen_symlinks=seen_symlinks,
        seen_bundles=seen_bundles,
        error_cls=error_cls,
    )
    if sparkle_present and check_sparkle_plists:
        _verify_sparkle_component_plists(app, error_cls)
    return sparkle_present


def _verify_sparkle_component_plists(app: Path, error_cls) -> None:
    checks = (
        (f"{SPARKLE_ROOT}/Versions/B/Resources/Info.plist", "org.sparkle-project.Sparkle"),
        (f"{SPARKLE_UPDATER_APP}/Contents/Info.plist", "org.sparkle-project.Sparkle.Updater"),
    )
    for rel, expected_id in checks:
        plist_path = app / rel
        try:
            st = plist_path.lstat()
            if not stat.S_ISREG(st.st_mode) or st.st_size > 256 * 1024:
                raise error_cls(f"Missing or invalid Sparkle plist: {rel}")
            parsed = plistlib.loads(plist_path.read_bytes())
        except (OSError, ValueError, plistlib.InvalidFileException):
            raise error_cls(f"Unreadable Sparkle plist: {rel}") from None
        if (
            not isinstance(parsed, dict)
            or parsed.get("CFBundleIdentifier") != expected_id
            or parsed.get("CFBundleShortVersionString") != SPARKLE_VERSION
            or parsed.get("CFBundleVersion") != SPARKLE_BUNDLE_VERSION
            or parsed.get("LSMinimumSystemVersion") != MIN_MACOS_VERSION
        ):
            raise error_cls(f"Sparkle plist identity mismatch: {rel}")


def validate_info_plist(
    info: dict,
    error_cls=ValueError,
    *,
    version: str | None = None,
    build_number: int | None = None,
    expected_public_ed_key: str | None = None,
    require_updater_keys: bool = True,
) -> None:
    """Validate `GitTurtle.app/Contents/Info.plist` identity and Sparkle 2.10.1 security keys."""
    if not isinstance(info, dict):
        raise error_cls("Expected an Info.plist dictionary")
    for key, expected in (
        ("CFBundleIdentifier", APP_ID),
        ("CFBundleExecutable", "gitturtle"),
        ("CFBundlePackageType", "APPL"),
    ):
        if info.get(key) != expected:
            raise error_cls("App Info.plist does not match GitTurtle identity")
    for forbidden in FORBIDDEN_PLIST_KEYS:
        if forbidden in info:
            raise error_cls(f"Forbidden Info.plist key is set: {forbidden}")
    if version is not None:
        if not SEMVER_RE.fullmatch(version) or info.get("CFBundleShortVersionString") != version:
            raise error_cls("CFBundleShortVersionString does not match release version")
    if build_number is not None:
        expected_build = str(validate_build_number(build_number, error_cls))
        if info.get("CFBundleVersion") != expected_build:
            raise error_cls("CFBundleVersion does not match monotonic integer build number")
    elif version is not None:
        raw_build = info.get("CFBundleVersion")
        if not isinstance(raw_build, str) or not BUILD_RE.fullmatch(raw_build):
            raise error_cls("CFBundleVersion must be a positive decimal integer")
    if require_updater_keys:
        for key, expected in REQUIRED_UPDATER_PLIST_VALUES.items():
            actual = info.get(key)
            if type(actual) is not type(expected) or actual != expected:
                raise error_cls(f"Info.plist updater key {key} missing or unexpected")
        pub_key = info.get("SUPublicEDKey")
        validate_public_ed_key(pub_key, error_cls)
        if expected_public_ed_key is not None and pub_key != expected_public_ed_key:
            raise error_cls("Info.plist SUPublicEDKey does not match expected public key")


def snapshot_app(
    app: Path,
    error_cls=ValueError,
    *,
    max_entries: int = MAX_BUNDLE_ENTRIES,
) -> dict[str, tuple[str, int | str]]:
    """Non-following `lstat` snapshot: binds dirs, regular file SHA-256/modes, and exact symlink targets."""
    root_info = app.lstat()
    if not stat.S_ISDIR(root_info.st_mode):
        raise error_cls("Expected a regular GitTurtle.app directory")
    result: dict[str, tuple[str, int | str]] = {".": ("dir", stat.S_IMODE(root_info.st_mode))}
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            if name.startswith("._") or name == "__MACOSX":
                raise error_cls(f"Bundle contains AppleDouble entry: {name}")
            path = Path(directory) / name
            rel = path.relative_to(app).as_posix()
            info = path.lstat()
            count += 1
            if count > max_entries:
                raise error_cls("Bundle exceeds entry limit")
            if stat.S_ISLNK(info.st_mode):
                target = os.readlink(path)
                _check_allowed_symlink(rel, target, error_cls)
                # Do not compare symlink POSIX permission bits across APFS/HFS+/ZIP/Linux.
                result[rel] = ("symlink", target)
            elif stat.S_ISDIR(info.st_mode):
                result[rel] = ("dir", stat.S_IMODE(info.st_mode))
            elif stat.S_ISREG(info.st_mode):
                result[rel] = (_file_sha256(path), stat.S_IMODE(info.st_mode))
            else:
                raise error_cls(f"Bundle contains forbidden special file: {rel}")
    return result


def tree_digest(
    root: Path,
    error_cls=ValueError,
    *,
    max_entries: int = MAX_BUNDLE_ENTRIES,
    max_bytes: int = MAX_TREE_BYTES,
    allow_sparkle_symlinks: bool = False,
) -> str:
    """Hash a directory tree without following symlinks; allow symlinks ONLY from `ALLOWED_SYMLINKS`."""
    if root.is_symlink() or not root.is_dir():
        raise error_cls(f"Expected a real directory: {root}")
    digest = hashlib.sha256()
    size = count = 0
    for directory, directories, files in os.walk(root, followlinks=False):
        directories.sort()
        for name in sorted(directories + files):
            path = Path(directory) / name
            info = path.lstat()
            count += 1
            if count > max_entries:
                raise error_cls("Package tree has too many entries")
            rel_str = path.relative_to(root).as_posix()
            relative = rel_str.encode("utf-8")
            if stat.S_ISDIR(info.st_mode):
                digest.update(relative + b"\0d\0" + str(stat.S_IMODE(info.st_mode)).encode() + b"\0directory\0")
            elif stat.S_ISREG(info.st_mode):
                size += info.st_size
                if size > max_bytes:
                    raise error_cls("Package tree exceeds the size limit")
                digest.update(
                    relative + b"\0f\0" + str(stat.S_IMODE(info.st_mode)).encode()
                    + b"\0" + _file_sha256(path).encode() + b"\0"
                )
            elif stat.S_ISLNK(info.st_mode) and allow_sparkle_symlinks:
                target = os.readlink(path)
                _check_allowed_symlink(rel_str, target, error_cls)
                digest.update(relative + b"\0l\0" + target.encode("ascii") + b"\0")
            else:
                raise error_cls(f"Package contains a link or special file: {rel_str}")
    return digest.hexdigest()


def verify_zip_entries(
    archive: Path,
    error_cls=ValueError,
    *,
    roots: tuple[str, ...] = ("GitTurtle.app", "build-info.json"),
    max_entries: int = MAX_BUNDLE_ENTRIES,
    max_expanded: int = MAX_TREE_BYTES,
    require_sparkle: bool = False,
    require_build_info: bool = False,
    check_crc: bool = True,
) -> None:
    """Strictly verify macOS ZIP entry paths, modes, and exact symlink target payload bytes."""
    allowed_roots = set(roots)
    names: set[str] = set()
    folded: set[str] = set()
    seen_execs: set[str] = set()
    seen_symlinks: set[str] = set()
    seen_bundles: set[str] = set()
    sparkle_present = False
    total = 0
    with zipfile.ZipFile(archive) as zipped:
        entries = zipped.infolist()
        if len(entries) > max_entries:
            raise error_cls("Archive has too many entries")
        for entry in entries:
            name = entry.filename
            if (
                not isinstance(name, str)
                or len(name.encode("utf-8")) > 1024
                or name.startswith("/")
                or "\\" in name
                or any(ord(ch) < 32 or ord(ch) == 127 for ch in name)
            ):
                raise error_cls("Unsafe or unexpected ZIP entry")
            stripped = name.rstrip("/")
            pieces = stripped.split("/")
            key = stripped.casefold()
            if (
                name in names
                or key in folded
                or any(part in ("", ".", "..") or part.startswith("._") or part == "__MACOSX" for part in pieces)
                or pieces[0] not in allowed_roots
                or (pieces[0] == "build-info.json" and (len(pieces) != 1 or entry.is_dir()))
                or (entry.flag_bits & 1)
            ):
                raise error_cls("Unsafe or unexpected ZIP entry")
            if entry.create_system != 3:
                raise error_cls(f"ZIP entry lacks Unix mode metadata: {name}")
            raw_mode = entry.external_attr >> 16
            kind = stat.S_IFMT(raw_mode)
            mode = stat.S_IMODE(raw_mode)
            if raw_mode & 0o7000:
                raise error_cls(f"ZIP entry has unexpected special mode bits: {name}")
            rel_in_app = "/".join(pieces[1:]) if pieces[0] == "GitTurtle.app" and len(pieces) > 1 else ""
            if rel_in_app:
                if pieces[1] != "Contents":
                    raise error_cls(f"ZIP archive contains unrecognized bundle root entry: {name}")
                if len(pieces) >= 3 and pieces[2] not in ALLOWED_CONTENTS_TOP:
                    raise error_cls(f"ZIP archive contains unrecognized Contents entry: {name}")
                if _is_forbidden_sparkle_rel(rel_in_app):
                    raise error_cls(f"ZIP archive contains forbidden stripped Sparkle entry: {rel_in_app}")
                if len(pieces) >= 3 and pieces[2].casefold() == "frameworks":
                    if pieces[2] != "Frameworks":
                        raise error_cls(f"ZIP archive contains wrongly cased Frameworks entry: {name}")
                    sparkle_present = True
                    if len(pieces) >= 4 and pieces[3] != "Sparkle.framework":
                        raise error_cls("ZIP archive contains unexpected framework inside Contents/Frameworks")
                # Check all implicit ancestor directories against the closed nested-bundle allowlist.
                for idx in range(2, len(pieces) - (0 if entry.is_dir() else 1)):
                    ancestor_rel = "/".join(pieces[1:idx + 1])
                    if PurePosixPath(ancestor_rel).suffix.lower() in NESTED_BUNDLE_SUFFIXES:
                        if ancestor_rel not in ALLOWED_NESTED_BUNDLES:
                            raise error_cls(f"ZIP contains disallowed nested bundle: {name}")
                        seen_bundles.add(ancestor_rel)
            if kind == stat.S_IFLNK:
                if entry.is_dir() or name.endswith("/") or pieces[0] != "GitTurtle.app":
                    raise error_cls(f"Unsafe ZIP symlink entry: {name}")
                if mode not in ALLOWED_ZIP_SYMLINK_MODES:
                    raise error_cls(f"ZIP symlink has unexpected mode {oct(mode)}: {name}")
                expected_target = ALLOWED_SYMLINKS.get(rel_in_app)
                if expected_target is None:
                    raise error_cls(f"ZIP contains disallowed symlink: {name}")
                if entry.file_size < 0 or entry.file_size > 256:
                    raise error_cls(f"ZIP symlink payload size out of bounds: {name}")
                with zipped.open(entry) as link_stream:
                    payload = link_stream.read(257)
                if payload != expected_target.encode("ascii"):
                    raise error_cls(f"ZIP symlink target payload mismatch: {name}")
                seen_symlinks.add(rel_in_app)
            elif entry.is_dir():
                if kind != stat.S_IFDIR or mode != 0o755:
                    raise error_cls(f"ZIP directory has unexpected mode {oct(mode)}: {name}")
                if rel_in_app and PurePosixPath(rel_in_app).suffix.lower() in NESTED_BUNDLE_SUFFIXES:
                    if rel_in_app not in ALLOWED_NESTED_BUNDLES:
                        raise error_cls(f"ZIP contains disallowed nested bundle: {name}")
                    seen_bundles.add(rel_in_app)
            else:
                if rel_in_app and PurePosixPath(rel_in_app).suffix.lower() in FORBIDDEN_BINARY_SUFFIXES:
                    raise error_cls(f"ZIP contains disallowed binary library: {name}")
                expected_mode = 0o755 if rel_in_app in ALLOWED_EXECUTABLES else 0o644
                if kind != stat.S_IFREG or mode != expected_mode:
                    raise error_cls(f"ZIP file has unexpected mode {oct(mode)}: {name}")
                if rel_in_app in ALLOWED_EXECUTABLES:
                    seen_execs.add(rel_in_app)
            if entry.file_size < 0:
                raise error_cls("ZIP entry has negative size")
            total += entry.file_size
            if total > max_expanded:
                raise error_cls("Expanded archive exceeds the size limit")
            names.add(name)
            folded.add(key)
        if f"GitTurtle.app/{MAIN_EXECUTABLE}" not in names:
            raise error_cls("Archive is missing main executable")
        if require_build_info and "build-info.json" not in names:
            raise error_cls("Archive is missing detached build-info.json")
        _check_sparkle_completeness(
            present=sparkle_present,
            require_sparkle=require_sparkle,
            seen_execs=seen_execs,
            seen_symlinks=seen_symlinks,
            seen_bundles=seen_bundles,
            error_cls=error_cls,
        )
        if check_crc:
            actual_expanded = 0
            for entry in entries:
                with zipped.open(entry) as stream:
                    entry_read = 0
                    while chunk := stream.read(256 * 1024):
                        entry_read += len(chunk)
                        actual_expanded += len(chunk)
                        if entry_read > entry.file_size or actual_expanded > max_expanded:
                            raise error_cls("Archive decompressed stream exceeds declared or maximum size")
                    if entry_read != entry.file_size:
                        raise error_cls("Archive entry length does not match central directory size")


def verify_macho_rpaths(otool_output: str, error_cls=ValueError) -> list[str]:
    """Parse `otool -l` output and require `@executable_path/../Frameworks` with no host paths."""
    rpaths: list[str] = []
    lines = otool_output.splitlines()
    in_rpath = False
    for line in lines:
        stripped = line.strip()
        if stripped.startswith("cmd "):
            in_rpath = stripped == "cmd LC_RPATH"
        elif in_rpath and stripped.startswith("path "):
            value = stripped[len("path "):]
            if " (offset " in value:
                value = value.rsplit(" (offset ", 1)[0]
            rpaths.append(value)
            in_rpath = False
    if EXPECTED_RPATH not in rpaths:
        raise error_cls(f"macOS executable is missing required LC_RPATH {EXPECTED_RPATH}")
    for entry in rpaths:
        if entry != EXPECTED_RPATH:
            raise error_cls(f"macOS executable contains unexpected LC_RPATH: {entry}")
    return rpaths


# ---------------------------------------------------------------------------
# Pinned Sparkle 2.10.1 fetch, safe extraction, and arm64 slice thinning
# ---------------------------------------------------------------------------

def _safe_host(url: str) -> str:
    try:
        host = urllib.parse.urlsplit(url or "").hostname or ""
    except ValueError:
        host = ""
    return host if HOSTNAME_RE.fullmatch(host) else "an unnamed host"


class _HttpsHopTracker(urllib.request.HTTPRedirectHandler):
    def __init__(self, initial_url: str, error_cls) -> None:
        self.hosts = [_safe_host(initial_url)]
        self.error_cls = error_cls

    def redirect_request(self, req, fp, code, msg, headers, newurl):
        if not isinstance(newurl, str) or not newurl.startswith("https://"):
            raise self.error_cls("Sparkle download redirected away from HTTPS")
        request = super().redirect_request(req, fp, code, msg, headers, newurl)
        if request is not None:
            self.hosts.append(_safe_host(newurl))
        return request


def _is_darwin_root_alias(component: Path) -> bool:
    if os.uname().sysname != "Darwin":
        return False
    expected = {"/tmp": "private/tmp", "/var": "private/var"}.get(str(component))
    if expected is None:
        return False
    try:
        return os.readlink(component) == expected
    except OSError:
        return False


def _open_verified_sparkle_archive(
    archive_path: Path,
    error_cls=ValueError,
    *,
    expected_sha256: str = SPARKLE_ARCHIVE_SHA256,
    expected_bytes: int | None = SPARKLE_ARCHIVE_BYTES,
):
    """Open `archive_path` with `O_NOFOLLOW`, verify exact size & SHA-256, and return a rewound stream."""
    if archive_path.is_symlink():
        raise error_cls("Sparkle archive must not be a symlink")
    for part in archive_path.parents:
        if part.is_symlink() and not _is_darwin_root_alias(part):
            raise error_cls("Sparkle archive path contains a symlink component")
    try:
        fd = os.open(archive_path, os.O_RDONLY | os.O_NOFOLLOW)
    except OSError:
        raise error_cls("Sparkle archive is missing, symlinked, or unreadable") from None
    stream = None
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise error_cls("Sparkle archive must be a regular file")
        if expected_bytes is not None and info.st_size != expected_bytes:
            raise error_cls("Sparkle archive byte size does not match pinned release")
        if info.st_size == 0 or info.st_size > MAX_SPARKLE_EXTRACT_BYTES:
            raise error_cls("Sparkle archive size is out of bounds")
        stream = os.fdopen(fd, "rb")
        fd = -1
        actual = hashlib.file_digest(stream, "sha256").hexdigest()
        if actual != expected_sha256:
            raise error_cls("Sparkle archive SHA-256 does not match the pinned release")
        stream.seek(0)
        return stream
    except BaseException:
        if stream is not None:
            stream.close()
        elif fd >= 0:
            os.close(fd)
        raise


def verify_sparkle_archive_file(
    archive_path: Path,
    error_cls=ValueError,
    *,
    expected_sha256: str = SPARKLE_ARCHIVE_SHA256,
    expected_bytes: int | None = SPARKLE_ARCHIVE_BYTES,
) -> Path:
    """Confirm `archive_path` is a non-symlink regular file matching the pinned SHA-256."""
    with _open_verified_sparkle_archive(
        archive_path, error_cls, expected_sha256=expected_sha256, expected_bytes=expected_bytes,
    ):
        pass
    return archive_path


def fetch_or_load_sparkle_archive(
    cache_dir: Path,
    error_cls=ValueError,
    *,
    offline: bool = False,
    timeout: int = 300,
) -> Path:
    """Return verified `Sparkle-2.10.1.tar.xz` from `cache_dir`, fetching once over HTTPS if absent."""
    cache_dir = Path(os.path.abspath(cache_dir))
    archive_path = cache_dir / SPARKLE_ARCHIVE_NAME
    if os.path.lexists(archive_path):
        return verify_sparkle_archive_file(archive_path, error_cls)
    if offline:
        raise error_cls(f"Pinned {SPARKLE_ARCHIVE_NAME} is not cached and offline mode is active")
    cache_dir.mkdir(parents=True, exist_ok=True)
    cache_dir = cache_dir.resolve(strict=True)
    archive_path = cache_dir / SPARKLE_ARCHIVE_NAME
    if os.path.lexists(archive_path):
        return verify_sparkle_archive_file(archive_path, error_cls)

    hops = _HttpsHopTracker(SPARKLE_ARCHIVE_URL, error_cls)
    partial = cache_dir / f".{SPARKLE_ARCHIVE_NAME}.partial-{os.getpid()}"
    try:
        with urllib.request.build_opener(hops).open(SPARKLE_ARCHIVE_URL, timeout=timeout) as response:
            if not response.geturl().startswith("https://"):
                raise error_cls("Sparkle download left HTTPS")
            hasher = hashlib.sha256()
            received = 0
            fd = os.open(partial, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644)
            with os.fdopen(fd, "wb") as out:
                while chunk := response.read(256 * 1024):
                    received += len(chunk)
                    if received > SPARKLE_ARCHIVE_BYTES:
                        raise error_cls("Downloaded Sparkle archive exceeded pinned byte size")
                    hasher.update(chunk)
                    out.write(chunk)
        if received != SPARKLE_ARCHIVE_BYTES or hasher.hexdigest() != SPARKLE_ARCHIVE_SHA256:
            raise error_cls("Downloaded Sparkle archive SHA-256 or byte size mismatch")
        os.replace(partial, archive_path)
    except urllib.error.HTTPError as error:
        error.close()
        host = _safe_host(error.url) if error.url else hops.hosts[-1]
        raise error_cls(f"Sparkle download failed: HTTP {error.code} from {host}") from None
    except (urllib.error.URLError, http.client.HTTPException, TimeoutError, ConnectionError) as error:
        reason = getattr(error, "reason", None)
        kind = type(reason if isinstance(reason, BaseException) else error).__name__
        raise error_cls(f"Sparkle download failed: {kind} from {hops.hosts[-1]}") from None
    finally:
        if os.path.lexists(partial):
            partial.unlink(missing_ok=True)
    return verify_sparkle_archive_file(archive_path, error_cls)


def _default_lipo_runner(argv: list[str]) -> None:
    completed = subprocess.run(
        argv,
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=60,
        check=False,
    )
    if completed.returncode != 0:
        raise ValueError(f"lipo failed (exit {completed.returncode})")


def stage_sparkle_framework(
    archive_path: Path,
    dest_framework: Path,
    error_cls=ValueError,
    *,
    expected_sha256: str = SPARKLE_ARCHIVE_SHA256,
    expected_bytes: int | None = SPARKLE_ARCHIVE_BYTES,
    expected_license_sha256: str | None = SPARKLE_LICENSE_SHA256,
    lipo_runner=None,
) -> dict:
    """Verify pinned `Sparkle-2.10.1.tar.xz`, safely extract stripped `Sparkle.framework`, and thin to `arm64`."""
    if os.path.lexists(dest_framework):
        raise error_cls("Destination Sparkle.framework already exists")
    verified_stream = _open_verified_sparkle_archive(
        archive_path, error_cls, expected_sha256=expected_sha256, expected_bytes=expected_bytes,
    )
    dest_framework.parent.mkdir(parents=True, exist_ok=True)
    dest_framework.mkdir(mode=0o755)
    chmod_nofollow(dest_framework, 0o755)

    deferred_symlinks: dict[str, str] = {}
    seen_case: set[str] = set()
    entries = 0
    expanded = 0
    license_sha = None
    try:
        with tarfile.open(fileobj=verified_stream, mode="r:*") as tar:
            for member in tar:
                raw_name = member.name.removeprefix("./")
                if raw_name.startswith("./"):
                    raise error_cls("Sparkle archive contains unsafe member path")
                raw_name = raw_name.rstrip("/")
                if not raw_name or raw_name == ".":
                    continue
                parts = raw_name.split("/")
                if (
                    member.name.startswith("/")
                    or "\\" in member.name
                    or any(p in ("", ".", "..") or p.startswith("._") for p in parts)
                ):
                    raise error_cls("Sparkle archive contains unsafe member path")
                if raw_name == "LICENSE":
                    if not member.isfile() or member.size > 1024 * 1024:
                        raise error_cls("Sparkle archive LICENSE member is invalid")
                    stream = tar.extractfile(member)
                    if stream is None:
                        raise error_cls("Could not read Sparkle LICENSE from archive")
                    license_sha = hashlib.sha256(stream.read(1024 * 1024 + 1)).hexdigest()
                    continue
                if parts[0] != "Sparkle.framework":
                    continue
                if len(parts) == 1:
                    continue
                sub_parts = parts[1:]
                # Strip unused sandbox XPCServices and development headers/modules.
                if sub_parts[0] in SPARKLE_STRIP_NAMES:
                    continue
                if len(sub_parts) >= 3 and sub_parts[0] == "Versions" and sub_parts[1] == "B" and sub_parts[2] in SPARKLE_STRIP_NAMES:
                    continue
                # Upstream ad-hoc _CodeSignature will be regenerated by inside-out codesign.
                if "_CodeSignature" in sub_parts:
                    continue
                rel_in_app = f"{SPARKLE_ROOT}/{'/'.join(sub_parts)}"
                key = rel_in_app.casefold()
                if key in seen_case:
                    raise error_cls(f"Duplicate Sparkle archive entry: {rel_in_app}")
                seen_case.add(key)
                entries += 1
                if entries > MAX_SPARKLE_EXTRACT_ENTRIES:
                    raise error_cls("Sparkle.framework entry count exceeds bound")
                if member.issparse() or member.islnk():
                    raise error_cls("Sparkle archive contains forbidden hardlink or sparse entry")
                if member.issym():
                    _check_allowed_symlink(rel_in_app, member.linkname, error_cls)
                    deferred_symlinks[rel_in_app] = member.linkname
                    continue
                target = dest_framework.joinpath(*sub_parts)
                # Ensure no ancestor is a symlink before writing.
                cursor = dest_framework
                for seg in sub_parts[:-1]:
                    cursor = cursor / seg
                    if cursor.is_symlink():
                        raise error_cls("Refusing to extract through symlink inside Sparkle.framework")
                    cursor.mkdir(mode=0o755, exist_ok=True)
                    chmod_nofollow(cursor, 0o755)
                if member.isdir():
                    target.mkdir(mode=0o755, exist_ok=True)
                    chmod_nofollow(target, 0o755)
                elif member.isfile():
                    if member.size < 0 or member.size > MAX_SPARKLE_EXTRACT_BYTES:
                        raise error_cls("Sparkle archive member exceeds size bound")
                    expanded += member.size
                    if expanded > MAX_SPARKLE_EXTRACT_BYTES:
                        raise error_cls("Sparkle.framework expanded size exceeds bound")
                    stream = tar.extractfile(member)
                    if stream is None:
                        raise error_cls("Unreadable Sparkle archive file member")
                    fd = os.open(target, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o644)
                    written = 0
                    with os.fdopen(fd, "wb") as out:
                        while chunk := stream.read(256 * 1024):
                            written += len(chunk)
                            if written > member.size:
                                raise error_cls("Sparkle member stream exceeded declared size")
                            out.write(chunk)
                    if written != member.size:
                        raise error_cls("Truncated Sparkle archive file member")
                    chmod_nofollow(target, 0o755 if rel_in_app in SPARKLE_EXECUTABLES else 0o644)
                else:
                    raise error_cls("Sparkle archive contains forbidden special file")

        if expected_license_sha256 is not None and license_sha != expected_license_sha256:
            raise error_cls("Sparkle archive LICENSE SHA-256 differs from pinned notice")

        # Create allowlisted relative symlinks strictly AFTER all regular files and directories.
        if set(deferred_symlinks) != set(ALLOWED_SYMLINKS):
            raise error_cls("Sparkle archive did not contain the exact expected symlink set")
        for rel_in_app, link_target in sorted(deferred_symlinks.items()):
            sub = rel_in_app.removeprefix(f"{SPARKLE_ROOT}/")
            link_path = dest_framework / sub
            if os.path.lexists(link_path):
                raise error_cls(f"Sparkle symlink collides with extracted entry: {rel_in_app}")
            os.symlink(link_target, link_path)
            normalize_symlink_mode(link_path, 0o755)

        # Thin universal Mach-O binaries strictly to arm64 (Apple Silicon only).
        run_lipo = lipo_runner or _default_lipo_runner
        exec_sizes: dict[str, int] = {}
        for rel_exec in sorted(SPARKLE_EXECUTABLES):
            sub = rel_exec.removeprefix(f"{SPARKLE_ROOT}/")
            bin_path = dest_framework / sub
            if not bin_path.is_file() or bin_path.is_symlink():
                raise error_cls(f"Missing Sparkle executable: {rel_exec}")
            with bin_path.open("rb") as stream:
                header = stream.read(8)
            if header != ARM64_MACHO_PREFIX:
                if header[:4] not in {b"\xca\xfe\xba\xbe", b"\xbe\xba\xfe\xca", b"\xca\xfe\xba\xbf", b"\xbf\xba\xfe\xca"}:
                    raise error_cls(f"Sparkle executable is neither arm64 nor universal Mach-O: {rel_exec}")
                thinned = bin_path.with_name(bin_path.name + ".arm64.tmp")
                try:
                    run_lipo(["/usr/bin/lipo", "-thin", SPARKLE_THIN_ARCH, str(bin_path), "-output", str(thinned)])
                    with thinned.open("rb") as tstream:
                        if tstream.read(8) != ARM64_MACHO_PREFIX:
                            raise error_cls(f"Thinned Sparkle executable is not arm64: {rel_exec}")
                    chmod_nofollow(thinned, 0o755)
                    os.replace(thinned, bin_path)
                finally:
                    if os.path.lexists(thinned):
                        thinned.unlink(missing_ok=True)
            chmod_nofollow(bin_path, 0o755)
            exec_sizes[bin_path.name] = bin_path.lstat().st_size

        if expected_sha256 == SPARKLE_ARCHIVE_SHA256 and exec_sizes != SPARKLE_ARM64_SIZES:
            raise error_cls("Thinned Sparkle arm64 executable byte sizes differ from pinned release")

        res_dir = dest_framework / "Versions/B/Resources"
        locales = sorted(
            p.stem for p in res_dir.iterdir()
            if p.is_dir() and not p.is_symlink() and p.suffix == ".lproj" and p.name != "Base.lproj"
        ) if res_dir.is_dir() else []
        return {
            "version": SPARKLE_VERSION,
            "bundle_version": SPARKLE_BUNDLE_VERSION,
            "archive_sha256": expected_sha256,
            "arch": SPARKLE_THIN_ARCH,
            "stripped": sorted(SPARKLE_STRIP_NAMES),
            "executable_bytes": exec_sizes,
            "sparkle_executable_bytes": exec_sizes["Sparkle"],
            "locales": locales,
        }
    except BaseException:
        shutil.rmtree(dest_framework, ignore_errors=True)
        raise
    finally:
        verified_stream.close()


def extract_sparkle_cli_tool(
    archive_path: Path,
    tool_name: str,
    destination: Path,
    error_cls=ValueError,
    *,
    expected_sha256: str = SPARKLE_ARCHIVE_SHA256,
    expected_bytes: int | None = SPARKLE_ARCHIVE_BYTES,
) -> Path:
    """Safely extract one allowlisted CLI binary from verified `Sparkle-2.10.1.tar.xz`."""
    if tool_name not in ALLOWED_SPARKLE_CLI_TOOLS:
        raise error_cls(f"Unsupported Sparkle CLI tool: {tool_name}")
    wanted = f"bin/{tool_name}"
    with _open_verified_sparkle_archive(
        archive_path, error_cls, expected_sha256=expected_sha256, expected_bytes=expected_bytes,
    ) as verified_stream, tarfile.open(fileobj=verified_stream, mode="r:*") as tar:
        for member in tar:
            raw = member.name.removeprefix("./")
            if raw != wanted:
                continue
            if not member.isfile() or member.issparse() or not 1 <= member.size <= MAX_SPARKLE_CLI_BYTES:
                raise error_cls(f"Sparkle CLI member {wanted} is invalid")
            stream = tar.extractfile(member)
            if stream is None:
                raise error_cls(f"Could not read Sparkle CLI member {wanted}")
            data = stream.read(MAX_SPARKLE_CLI_BYTES + 1)
            if len(data) != member.size:
                raise error_cls(f"Sparkle CLI member {wanted} size mismatch")
            destination.parent.mkdir(parents=True, exist_ok=True)
            partial = destination.with_name(f".{destination.name}.partial-{os.getpid()}")
            fd = os.open(partial, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW, 0o755)
            try:
                with os.fdopen(fd, "wb") as out:
                    out.write(data)
                chmod_nofollow(partial, 0o755)
                os.replace(partial, destination)
            finally:
                if os.path.lexists(partial):
                    partial.unlink(missing_ok=True)
            return destination
    raise error_cls(f"Sparkle archive is missing {wanted}")


def _cli_main(argv: list[str] | None = None) -> int:
    import argparse
    import sys

    parser = argparse.ArgumentParser(description="Pinned Sparkle 2.10.1 archive helper")
    sub = parser.add_subparsers(dest="command", required=True)
    fetch = sub.add_parser("fetch-sparkle", help="Download or reuse SHA-256-verified Sparkle-2.10.1.tar.xz")
    fetch.add_argument("--cache-dir", type=Path, required=True)
    fetch.add_argument("--offline", action="store_true")
    fetch.add_argument("--github-env", type=Path, default=None)
    args = parser.parse_args(argv)
    os.umask(0o077)
    try:
        if args.command == "fetch-sparkle":
            archive = fetch_or_load_sparkle_archive(
                Path(os.path.abspath(args.cache_dir)),
                ValueError,
                offline=bool(args.offline),
            )
            if args.github_env is not None:
                raw = str(archive)
                if "\n" in raw or "\r" in raw or "\x00" in raw:
                    raise ValueError("Unsafe Sparkle archive path for GITHUB_ENV")
                with args.github_env.open("a", encoding="utf-8") as stream:
                    stream.write(f"GITTURTLE_SPARKLE_ARCHIVE={raw}\n")
            print(f"Verified {archive.name} ({SPARKLE_ARCHIVE_BYTES} bytes, sha256:{SPARKLE_ARCHIVE_SHA256})")
    except (ValueError, OSError) as error:
        print(f"::error::{error}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    raise SystemExit(_cli_main())
