#!/usr/bin/env python3
"""Deterministically sync published-release links, commands, and checksums across docs and website.

Reads strictly from verified local release metadata (`release-manifest.json` and/or
`SHA256SUMS` with explicit release identity). Makes zero network calls, refuses
symlinks or malformed inputs, and fails closed if any expected documentation slot
is missing or ambiguous.

Synchronized files (plus generated website pages via `website/build_guides.py`):
- README.md
- docs/linux.md
- docs/user-guide.md
- website/public/index.html
- website/guides/reference/install.html
- website/guides/reference/install/macos.html
- website/guides/reference/install/ubuntu.html
- website/guides/reference/install/arch-omarchy.html
- website/guides/reference/releases.html
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import difflib
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys
import tempfile

REPO_ROOT = Path(__file__).resolve().parents[2]
MAX_INPUT_BYTES = 4 * 1024 * 1024

MAC_TARGET = "aarch64-apple-darwin"
LINUX_X64_TARGET = "x86_64-unknown-linux-gnu"
LINUX_ARM64_TARGET = "aarch64-unknown-linux-gnu"

REPO_BASE = "https://github.com/FernandoX7/GitTurtle"
DL_BASE = f"{REPO_BASE}/releases/download"
TAG_BASE = f"{REPO_BASE}/releases/tag"

VER_PAT = r"(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)"
COMMIT12_PAT = r"[0-9a-f]{12}"
BUILD_PAT = r"[1-9][0-9]*"
SHA256_PAT = r"[0-9a-f]{64}"

VERSION_RE = re.compile(rf"^{VER_PAT}$", re.ASCII)
COMMIT40_RE = re.compile(r"^[0-9a-f]{40}$", re.ASCII)
SHA256_RE = re.compile(rf"^{SHA256_PAT}$", re.ASCII)
SHA256SUMS_LINE_RE = re.compile(r"^([0-9a-f]{64})  ([A-Za-z0-9._-]+)$", re.ASCII)
ZERO_COMMIT = "0" * 40


class SyncDocsError(ValueError):
    """Fail-closed validation error while syncing release documentation."""


@dataclass(frozen=True)
class ReleaseDocsData:
    version: str
    commit: str
    build: int
    dmg_sha256: str
    zip_sha256: str
    deb_amd64_sha256: str
    deb_arm64_sha256: str
    tar_x86_64_sha256: str
    tar_aarch64_sha256: str

    @property
    def commit12(self) -> str:
        return self.commit[:12]

    @property
    def dmg_name(self) -> str:
        return f"GitTurtle-{self.version}-{MAC_TARGET}-{self.commit12}-notarized.dmg"

    @property
    def zip_name(self) -> str:
        return f"GitTurtle-{self.version}-{MAC_TARGET}-{self.commit12}-notarized.zip"

    @property
    def deb_amd64_name(self) -> str:
        return f"GitTurtle-{self.version}-{self.commit12}-linux-amd64.deb"

    @property
    def deb_arm64_name(self) -> str:
        return f"GitTurtle-{self.version}-{self.commit12}-linux-arm64.deb"

    @property
    def tar_x86_64_name(self) -> str:
        return f"GitTurtle-{self.version}-{self.commit12}-linux-x86_64-release.tar.gz"

    @property
    def tar_aarch64_name(self) -> str:
        return f"GitTurtle-{self.version}-{self.commit12}-linux-aarch64-release.tar.gz"

    def expected_assets(self) -> dict[str, str]:
        return {
            self.dmg_name: self.dmg_sha256,
            self.zip_name: self.zip_sha256,
            self.deb_amd64_name: self.deb_amd64_sha256,
            self.deb_arm64_name: self.deb_arm64_sha256,
            self.tar_x86_64_name: self.tar_x86_64_sha256,
            self.tar_aarch64_name: self.tar_aarch64_sha256,
        }


def _read_regular_bytes(path: Path, label: str, max_bytes: int = MAX_INPUT_BYTES) -> bytes:
    if path.is_symlink():
        raise SyncDocsError(f"{label}: refusing symlink path {path}")
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)
    try:
        fd = os.open(path, flags)
    except OSError as error:
        raise SyncDocsError(f"{label}: cannot open {path}: {error.strerror or error}") from error
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise SyncDocsError(f"{label}: {path} is not a regular file")
        if info.st_size > max_bytes:
            raise SyncDocsError(f"{label}: {path} exceeds {max_bytes} byte limit")
        with os.fdopen(fd, "rb") as stream:
            fd = -1
            data = stream.read(max_bytes + 1)
    finally:
        if fd >= 0:
            os.close(fd)
    if len(data) > max_bytes:
        raise SyncDocsError(f"{label}: {path} exceeds {max_bytes} byte limit")
    return data


def _read_regular_text(path: Path, label: str) -> str:
    raw = _read_regular_bytes(path, label)
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise SyncDocsError(f"{label}: invalid UTF-8: {error}") from error


def _load_strict_json(path: Path, label: str) -> dict:
    text = _read_regular_text(path, label)

    def reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
        result: dict[str, object] = {}
        for key, value in pairs:
            if key in result:
                raise SyncDocsError(f"{label}: duplicate JSON key {key!r}")
            result[key] = value
        return result

    try:
        parsed = json.loads(text, object_pairs_hook=reject_duplicate_keys)
    except json.JSONDecodeError as error:
        raise SyncDocsError(f"{label}: invalid JSON: {error}") from error
    if not isinstance(parsed, dict):
        raise SyncDocsError(f"{label}: top-level JSON value must be an object")
    return parsed


def _validate_identity(version: object, commit: object, build: object, label: str) -> tuple[str, str, int]:
    if not isinstance(version, str) or not VERSION_RE.fullmatch(version):
        raise SyncDocsError(f"{label}: invalid semantic version {version!r}")
    if not isinstance(commit, str) or not COMMIT40_RE.fullmatch(commit) or commit == ZERO_COMMIT:
        raise SyncDocsError(f"{label}: invalid 40-hex commit {commit!r}")
    if isinstance(build, bool) or not isinstance(build, int) or build < 1:
        raise SyncDocsError(f"{label}: invalid positive integer build number {build!r}")
    return version, commit, build


def _validate_sha256(digest: object, label: str) -> str:
    if not isinstance(digest, str) or not SHA256_RE.fullmatch(digest):
        raise SyncDocsError(f"{label}: invalid SHA-256 digest {digest!r}")
    return digest


def parse_sha256sums(path: Path) -> dict[str, str]:
    """Parse a GitHub Release SHA256SUMS file strictly into {filename: sha256}."""
    raw = _read_regular_bytes(path, "SHA256SUMS")
    try:
        text = raw.decode("ascii")
    except UnicodeDecodeError as error:
        raise SyncDocsError(f"SHA256SUMS: non-ASCII content: {error}") from error
    entries: dict[str, str] = {}
    for lineno, line in enumerate(text.splitlines(), start=1):
        if not line:
            raise SyncDocsError(f"SHA256SUMS:{lineno}: unexpected blank line")
        match = SHA256SUMS_LINE_RE.fullmatch(line)
        if not match:
            raise SyncDocsError(f"SHA256SUMS:{lineno}: malformed checksum line")
        digest, filename = match.group(1), match.group(2)
        if filename.startswith(".") or ".." in filename:
            raise SyncDocsError(f"SHA256SUMS:{lineno}: unsafe asset filename {filename!r}")
        if filename in entries:
            raise SyncDocsError(f"SHA256SUMS:{lineno}: duplicate asset {filename!r}")
        entries[filename] = digest
    if not entries:
        raise SyncDocsError("SHA256SUMS: empty checksum file")
    return entries


def extract_from_sha256sums(
    entries: dict[str, str],
    *,
    version: str,
    commit: str,
    build: int,
) -> ReleaseDocsData:
    """Resolve all 6 published macOS + Linux release assets from SHA256SUMS."""
    version, commit, build = _validate_identity(version, commit, build, "arguments")
    commit12 = commit[:12]
    required = {
        "dmg": f"GitTurtle-{version}-{MAC_TARGET}-{commit12}-notarized.dmg",
        "zip": f"GitTurtle-{version}-{MAC_TARGET}-{commit12}-notarized.zip",
        "deb_amd64": f"GitTurtle-{version}-{commit12}-linux-amd64.deb",
        "deb_arm64": f"GitTurtle-{version}-{commit12}-linux-arm64.deb",
        "tar_x86_64": f"GitTurtle-{version}-{commit12}-linux-x86_64-release.tar.gz",
        "tar_aarch64": f"GitTurtle-{version}-{commit12}-linux-aarch64-release.tar.gz",
    }
    missing = [name for name in required.values() if name not in entries]
    if missing:
        raise SyncDocsError(f"SHA256SUMS: missing required release asset(s): {', '.join(missing)}")
    return ReleaseDocsData(
        version=version,
        commit=commit,
        build=build,
        dmg_sha256=_validate_sha256(entries[required["dmg"]], required["dmg"]),
        zip_sha256=_validate_sha256(entries[required["zip"]], required["zip"]),
        deb_amd64_sha256=_validate_sha256(entries[required["deb_amd64"]], required["deb_amd64"]),
        deb_arm64_sha256=_validate_sha256(entries[required["deb_arm64"]], required["deb_arm64"]),
        tar_x86_64_sha256=_validate_sha256(entries[required["tar_x86_64"]], required["tar_x86_64"]),
        tar_aarch64_sha256=_validate_sha256(entries[required["tar_aarch64"]], required["tar_aarch64"]),
    )


def extract_from_manifest(path: Path) -> ReleaseDocsData:
    """Extract and cross-check all 6 unified macOS + Linux release assets from release-manifest.json."""
    manifest = _load_strict_json(path, "release-manifest.json")
    if manifest.get("format") != 1:
        raise SyncDocsError("release-manifest.json: expected format == 1")
    context = manifest.get("context")
    if not isinstance(context, dict):
        raise SyncDocsError("release-manifest.json: missing context object")
    if context.get("macos_signing") != "notarized":
        raise SyncDocsError(
            f"release-manifest.json: macos_signing must be 'notarized', got {context.get('macos_signing')!r}"
        )
    identity = context.get("identity")
    if not isinstance(identity, dict):
        raise SyncDocsError("release-manifest.json: missing context.identity")
    version, commit, build = _validate_identity(
        identity.get("version"),
        identity.get("commit"),
        context.get("build_number"),
        "release-manifest.json",
    )
    if identity.get("tag") != f"v{version}":
        raise SyncDocsError(
            f"release-manifest.json: context.identity.tag {identity.get('tag')!r} != 'v{version}'"
        )
    declared_platforms = identity.get("platforms")
    required_targets = {MAC_TARGET, LINUX_X64_TARGET, LINUX_ARM64_TARGET}
    if not isinstance(declared_platforms, list) or not required_targets <= set(declared_platforms):
        raise SyncDocsError(
            "release-manifest.json: unified release requires macOS and both Linux targets in context.identity.platforms"
        )

    assets_list = manifest.get("assets")
    if not isinstance(assets_list, list):
        raise SyncDocsError("release-manifest.json: missing assets array")
    asset_digests: dict[str, str] = {}
    for item in assets_list:
        if not isinstance(item, dict):
            raise SyncDocsError("release-manifest.json: malformed asset entry")
        name = item.get("name")
        sha = item.get("sha256")
        if not isinstance(name, str) or not name or name in asset_digests:
            raise SyncDocsError(f"release-manifest.json: invalid or duplicate asset name {name!r}")
        asset_digests[name] = _validate_sha256(sha, f"release-manifest.json assets[{name}]")

    data = extract_from_sha256sums(asset_digests, version=version, commit=commit, build=build)

    platforms = manifest.get("platforms")
    if not isinstance(platforms, list):
        raise SyncDocsError("release-manifest.json: missing platforms array")
    by_target: dict[str, dict] = {}
    for entry in platforms:
        if not isinstance(entry, dict):
            raise SyncDocsError("release-manifest.json: malformed platform entry")
        target = entry.get("target")
        if not isinstance(target, str) or target in by_target:
            raise SyncDocsError(f"release-manifest.json: invalid or duplicate platform target {target!r}")
        by_target[target] = entry
    if not required_targets <= set(by_target):
        raise SyncDocsError("release-manifest.json: missing required platform entries")

    mac = by_target[MAC_TARGET]
    if mac.get("signing") != "developer-id-notarized":
        raise SyncDocsError("release-manifest.json: macOS platform must be developer-id-notarized")
    _check_platform_ref(mac.get("dmg"), data.dmg_name, data.dmg_sha256, "macOS dmg")
    _check_platform_ref(mac.get("expected"), data.zip_name, data.zip_sha256, "macOS zip")

    lin_x64 = by_target[LINUX_X64_TARGET]
    _check_platform_ref(lin_x64.get("expected"), data.tar_x86_64_name, data.tar_x86_64_sha256, "Linux x86_64 tar")
    _check_platform_ref(lin_x64.get("deb"), data.deb_amd64_name, data.deb_amd64_sha256, "Linux amd64 deb")

    lin_arm = by_target[LINUX_ARM64_TARGET]
    _check_platform_ref(lin_arm.get("expected"), data.tar_aarch64_name, data.tar_aarch64_sha256, "Linux aarch64 tar")
    _check_platform_ref(lin_arm.get("deb"), data.deb_arm64_name, data.deb_arm64_sha256, "Linux arm64 deb")

    return data


def _check_platform_ref(block: object, expected_name: str, expected_sha: str, label: str) -> None:
    if not isinstance(block, dict):
        raise SyncDocsError(f"release-manifest.json: missing {label} metadata")
    if block.get("archive") != expected_name:
        raise SyncDocsError(
            f"release-manifest.json: {label} archive {block.get('archive')!r} != {expected_name!r}"
        )
    if block.get("archive_sha256") != expected_sha:
        raise SyncDocsError(
            f"release-manifest.json: {label} archive_sha256 disagrees with assets[{expected_name}]"
        )


def _replace_checked(
    text: str,
    pattern: str,
    replacement: str,
    *,
    rel: str,
    label: str,
    expected_count: int,
) -> str:
    compiled = re.compile(pattern)
    updated, count = compiled.subn(lambda _match: replacement, text)
    if count != expected_count:
        raise SyncDocsError(
            f"{rel}: rule {label!r} matched {count} time(s), expected exactly {expected_count}"
        )
    return updated


def _sync_readme(text: str, data: ReleaseDocsData) -> str:
    rel = "README.md"
    v, c = data.version, data.commit12
    rules: list[tuple[str, str, str, int]] = [
        (
            "quick-install-version",
            rf"Install \*\*`v{VER_PAT}`\*\* on Apple Silicon macOS or Linux",
            f"Install **`v{v}`** on Apple Silicon macOS or Linux",
            1,
        ),
        (
            "macos-dmg-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"{DL_BASE}/v{v}/{data.dmg_name}",
            1,
        ),
        (
            "macos-zip-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.zip",
            f"{DL_BASE}/v{v}/{data.zip_name}",
            1,
        ),
        (
            "deb-amd64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"{DL_BASE}/v{v}/{data.deb_amd64_name}",
            1,
        ),
        (
            "deb-arm64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-arm64\.deb",
            f"{DL_BASE}/v{v}/{data.deb_arm64_name}",
            1,
        ),
        (
            "tar-x86_64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_x86_64_name}",
            1,
        ),
        (
            "tar-aarch64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-aarch64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_aarch64_name}",
            1,
        ),
        (
            "sha256sums-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/SHA256SUMS",
            f"{DL_BASE}/v{v}/SHA256SUMS",
            3,
        ),
        (
            "tar-extract-cmd",
            rf'tar -xzf "GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\$\{{ARCH\}}-release\.tar\.gz"',
            f'tar -xzf "GitTurtle-{v}-{c}-linux-${{ARCH}}-release.tar.gz"',
            1,
        ),
        (
            "tar-install-cmd",
            rf'python3 "GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\$\{{ARCH\}}-release/install\.py"',
            f'python3 "GitTurtle-{v}-{c}-linux-${{ARCH}}-release/install.py"',
            1,
        ),
        (
            "platform-status-official-version",
            rf"Official `v{VER_PAT}`",
            f"Official `v{v}`",
            3,
        ),
        (
            "good-to-know-official-version",
            rf"official `v{VER_PAT}` public releases",
            f"official `v{v}` public releases",
            1,
        ),
        (
            "release-tag-links",
            rf"{re.escape(TAG_BASE)}/v{VER_PAT}",
            f"{TAG_BASE}/v{v}",
            4,
        ),
        (
            "verify-dmg-shasum",
            rf"shasum -a 256 GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"shasum -a 256 {data.dmg_name}",
            1,
        ),
        (
            "verify-dmg-attestation",
            rf"gh attestation verify GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"gh attestation verify {data.dmg_name}",
            1,
        ),
        (
            "verify-deb-attestation",
            rf"gh attestation verify GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"gh attestation verify {data.deb_amd64_name}",
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_docs_linux(text: str, data: ReleaseDocsData) -> str:
    rel = "docs/linux.md"
    v, c = data.version, data.commit12
    rules: list[tuple[str, str, str, int]] = [
        (
            "intro-heading-version",
            rf"Official \*\*GitTurtle `v{VER_PAT}`\*\* Linux releases",
            f"Official **GitTurtle `v{v}`** Linux releases",
            1,
        ),
        (
            "intro-release-tag-links",
            rf"\[GitHub Releases \(`v{VER_PAT}`\)\]\({re.escape(TAG_BASE)}/v{VER_PAT}\)",
            f"[GitHub Releases (`v{v}`)]({TAG_BASE}/v{v})",
            2,
        ),
        (
            "intro-deb-install",
            rf"sudo apt install \./GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"sudo apt install ./{data.deb_amd64_name}",
            1,
        ),
        (
            "tarball-pattern",
            rf"GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\{{x86_64,aarch64\}}-release\.tar\.gz",
            f"GitTurtle-{v}-{c}-linux-{{x86_64,aarch64}}-release.tar.gz",
            1,
        ),
        (
            "platform-limits-version",
            rf"\(official `v{VER_PAT}` releases publish OpenPGP-signed APT",
            f"(official `v{v}` releases publish OpenPGP-signed APT",
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_docs_user_guide(text: str, data: ReleaseDocsData) -> str:
    rel = "docs/user-guide.md"
    v = data.version
    return _replace_checked(
        text,
        rf"- Official `v{VER_PAT}` signed releases ship for Apple Silicon macOS",
        f"- Official `v{v}` signed releases ship for Apple Silicon macOS",
        rel=rel,
        label="current-limits-official-version",
        expected_count=1,
    )


def _sync_website_index(text: str, data: ReleaseDocsData) -> str:
    rel = "website/public/index.html"
    v, c = data.version, data.commit12
    rules: list[tuple[str, str, str, int]] = [
        (
            "jsonld-software-version",
            rf'"softwareVersion": "{VER_PAT}"',
            f'"softwareVersion": "{v}"',
            1,
        ),
        (
            "dmg-download-urls",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"{DL_BASE}/v{v}/{data.dmg_name}",
            2,
        ),
        (
            "deb-amd64-download-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"{DL_BASE}/v{v}/{data.deb_amd64_name}",
            1,
        ),
        (
            "tar-x86_64-download-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_x86_64_name}",
            1,
        ),
        (
            "arch-dock-tar-command",
            rf"(?<!/)GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release",
            f"GitTurtle-{v}-{c}-linux-x86_64-release",
            2,
        ),
        (
            "dock-release-notes-version",
            rf"v{VER_PAT} release notes",
            f"v{v} release notes",
            3,
        ),
        (
            "install-band-lead",
            rf"Download the signed v{VER_PAT} release for Apple Silicon macOS",
            f"Download the signed v{v} release for Apple Silicon macOS",
            1,
        ),
        (
            "install-card-macos",
            rf"· v{VER_PAT} Homebrew, notarized \.dmg &amp; built-in updates",
            f"· v{v} Homebrew, notarized .dmg &amp; built-in updates",
            1,
        ),
        (
            "install-card-ubuntu",
            rf"· v{VER_PAT} signed APT repo, \.deb &amp; \.tar\.gz",
            f"· v{v} signed APT repo, .deb &amp; .tar.gz",
            1,
        ),
        (
            "install-card-arch",
            rf"· v{VER_PAT} signed \.tar\.gz with in-app updates",
            f"· v{v} signed .tar.gz with in-app updates",
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_website_install_index(text: str, data: ReleaseDocsData) -> str:
    rel = "website/guides/reference/install.html"
    v, c, b = data.version, data.commit12, data.build
    rules: list[tuple[str, str, str, int]] = [
        (
            "meta-description",
            rf"<!-- description: Install GitTurtle {VER_PAT} on ",
            f"<!-- description: Install GitTurtle {v} on ",
            1,
        ),
        (
            "platform-cards-version",
            rf"<span>Install v{VER_PAT} ",
            f"<span>Install v{v} ",
            3,
        ),
        (
            "source-summary-release",
            rf"GitTurtle <strong>v{VER_PAT}</strong> \(build {BUILD_PAT}, commit <code>{COMMIT12_PAT}</code>\) ships on <a href=\"{re.escape(TAG_BASE)}/v{VER_PAT}\">",
            f'GitTurtle <strong>v{v}</strong> (build {b}, commit <code>{c}</code>) ships on <a href="{TAG_BASE}/v{v}">',
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_website_install_macos(text: str, data: ReleaseDocsData) -> str:
    rel = "website/guides/reference/install/macos.html"
    v, b = data.version, data.build
    rules: list[tuple[str, str, str, int]] = [
        (
            "meta-description",
            rf"<!-- description: Install GitTurtle {VER_PAT} on ",
            f"<!-- description: Install GitTurtle {v} on ",
            1,
        ),
        (
            "version-build-prose",
            rf"GitTurtle {VER_PAT} \(build {BUILD_PAT}\)",
            f"GitTurtle {v} (build {b})",
            2,
        ),
        (
            "dmg-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"{DL_BASE}/v{v}/{data.dmg_name}",
            1,
        ),
        (
            "zip-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.zip",
            f"{DL_BASE}/v{v}/{data.zip_name}",
            1,
        ),
        (
            "release-tag",
            rf"{re.escape(TAG_BASE)}/v{VER_PAT}",
            f"{TAG_BASE}/v{v}",
            1,
        ),
        (
            "expected-digests",
            rf"\(expected <code>\.dmg</code> digest: <code>{SHA256_PAT}</code>; <code>\.zip</code> digest: <code>{SHA256_PAT}</code>\)",
            f"(expected <code>.dmg</code> digest: <code>{data.dmg_sha256}</code>; <code>.zip</code> digest: <code>{data.zip_sha256}</code>)",
            1,
        ),
        (
            "verify-shasum",
            rf"shasum -a 256 GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"shasum -a 256 {data.dmg_name}",
            1,
        ),
        (
            "verify-attestation",
            rf"gh attestation verify GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg",
            f"gh attestation verify {data.dmg_name}",
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_website_install_ubuntu(text: str, data: ReleaseDocsData) -> str:
    rel = "website/guides/reference/install/ubuntu.html"
    v, c, b = data.version, data.commit12, data.build
    rules: list[tuple[str, str, str, int]] = [
        (
            "meta-description",
            rf"<!-- description: Install GitTurtle {VER_PAT} on ",
            f"<!-- description: Install GitTurtle {v} on ",
            1,
        ),
        (
            "deb-version-build",
            rf"GitTurtle {VER_PAT} \(build {BUILD_PAT}\) ships as direct Debian/Ubuntu",
            f"GitTurtle {v} (build {b}) ships as direct Debian/Ubuntu",
            1,
        ),
        (
            "deb-amd64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"{DL_BASE}/v{v}/{data.deb_amd64_name}",
            1,
        ),
        (
            "deb-arm64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-arm64\.deb",
            f"{DL_BASE}/v{v}/{data.deb_arm64_name}",
            1,
        ),
        (
            "release-tag",
            rf"{re.escape(TAG_BASE)}/v{VER_PAT}",
            f"{TAG_BASE}/v{v}",
            1,
        ),
        (
            "deb-expected-digests",
            rf"\(expected <code>amd64</code>: <code>{SHA256_PAT}</code>; <code>arm64</code>: <code>{SHA256_PAT}</code>\)",
            f"(expected <code>amd64</code>: <code>{data.deb_amd64_sha256}</code>; <code>arm64</code>: <code>{data.deb_arm64_sha256}</code>)",
            1,
        ),
        (
            "deb-verify-shasum",
            rf"sha256sum GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"sha256sum {data.deb_amd64_name}",
            1,
        ),
        (
            "deb-verify-attestation",
            rf"gh attestation verify GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"gh attestation verify {data.deb_amd64_name}",
            1,
        ),
        (
            "deb-install-cmd",
            rf"sudo apt install \./GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb",
            f"sudo apt install ./{data.deb_amd64_name}",
            1,
        ),
        (
            "tar-x86_64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_x86_64_name}",
            1,
        ),
        (
            "tar-aarch64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-aarch64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_aarch64_name}",
            1,
        ),
        (
            "tar-expected-digests",
            rf"\(expected <code>x86_64</code>: <code>{SHA256_PAT}</code>; <code>aarch64</code>: <code>{SHA256_PAT}</code>\)",
            f"(expected <code>x86_64</code>: <code>{data.tar_x86_64_sha256}</code>; <code>aarch64</code>: <code>{data.tar_aarch64_sha256}</code>)",
            1,
        ),
        (
            "tar-verify-shasum",
            rf"sha256sum GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"sha256sum {data.tar_x86_64_name}",
            1,
        ),
        (
            "tar-verify-attestation",
            rf"gh attestation verify GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"gh attestation verify {data.tar_x86_64_name}",
            1,
        ),
        (
            "tar-extract-cmd",
            rf"tar -xzf GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"tar -xzf {data.tar_x86_64_name}",
            1,
        ),
        (
            "tar-install-cmd",
            rf"python3 GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release/install\.py",
            f"python3 GitTurtle-{v}-{c}-linux-x86_64-release/install.py",
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_website_install_arch(text: str, data: ReleaseDocsData) -> str:
    rel = "website/guides/reference/install/arch-omarchy.html"
    v, c, b = data.version, data.commit12, data.build
    rules: list[tuple[str, str, str, int]] = [
        (
            "meta-description",
            rf"<!-- description: Install GitTurtle {VER_PAT} on ",
            f"<!-- description: Install GitTurtle {v} on ",
            1,
        ),
        (
            "version-build",
            rf"GitTurtle {VER_PAT} \(build {BUILD_PAT}\) ships as minisign-signed",
            f"GitTurtle {v} (build {b}) ships as minisign-signed",
            1,
        ),
        (
            "tar-x86_64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_x86_64_name}",
            1,
        ),
        (
            "tar-aarch64-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-aarch64-release\.tar\.gz",
            f"{DL_BASE}/v{v}/{data.tar_aarch64_name}",
            1,
        ),
        (
            "release-tag",
            rf"{re.escape(TAG_BASE)}/v{VER_PAT}",
            f"{TAG_BASE}/v{v}",
            1,
        ),
        (
            "tar-expected-digests",
            rf"\(expected <code>x86_64</code>: <code>{SHA256_PAT}</code>; <code>aarch64</code>: <code>{SHA256_PAT}</code>\)",
            f"(expected <code>x86_64</code>: <code>{data.tar_x86_64_sha256}</code>; <code>aarch64</code>: <code>{data.tar_aarch64_sha256}</code>)",
            1,
        ),
        (
            "tar-verify-shasum",
            rf'sha256sum "GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\$\{{ARCH\}}-release\.tar\.gz"',
            f'sha256sum "GitTurtle-{v}-{c}-linux-${{ARCH}}-release.tar.gz"',
            1,
        ),
        (
            "tar-verify-attestation",
            rf'gh attestation verify "GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\$\{{ARCH\}}-release\.tar\.gz"',
            f'gh attestation verify "GitTurtle-{v}-{c}-linux-${{ARCH}}-release.tar.gz"',
            1,
        ),
        (
            "tar-extract-cmd",
            rf'tar -xzf "GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\$\{{ARCH\}}-release\.tar\.gz"',
            f'tar -xzf "GitTurtle-{v}-{c}-linux-${{ARCH}}-release.tar.gz"',
            1,
        ),
        (
            "tar-install-cmd",
            rf'python3 "GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-\$\{{ARCH\}}-release/install\.py"',
            f'python3 "GitTurtle-{v}-{c}-linux-${{ARCH}}-release/install.py"',
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


def _sync_website_releases(text: str, data: ReleaseDocsData) -> str:
    rel = "website/guides/reference/releases.html"
    v, c, b = data.version, data.commit12, data.build
    rules: list[tuple[str, str, str, int]] = [
        (
            "meta-description",
            rf"<!-- description: Published GitTurtle {VER_PAT} macOS and Linux",
            f"<!-- description: Published GitTurtle {v} macOS and Linux",
            1,
        ),
        (
            "availability-lead",
            rf"<strong>GitTurtle {VER_PAT}</strong> \(build {BUILD_PAT}, commit <code>{COMMIT12_PAT}</code>\) is publicly available on <a href=\"{re.escape(TAG_BASE)}/v{VER_PAT}\">",
            f'<strong>GitTurtle {v}</strong> (build {b}, commit <code>{c}</code>) is publicly available on <a href="{TAG_BASE}/v{v}">',
            1,
        ),
        (
            "sha256sums-url",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/SHA256SUMS",
            f"{DL_BASE}/v{v}/SHA256SUMS",
            1,
        ),
        (
            "card-dmg",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{MAC_TARGET}-{COMMIT12_PAT}-notarized\.dmg\"><strong>macOS {VER_PAT} installer \(\.dmg\)</strong>",
            f'{DL_BASE}/v{v}/{data.dmg_name}"><strong>macOS {v} installer (.dmg)</strong>',
            1,
        ),
        (
            "card-deb",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-amd64\.deb\"><strong>Linux {VER_PAT} package \(\.deb · amd64\)</strong>",
            f'{DL_BASE}/v{v}/{data.deb_amd64_name}"><strong>Linux {v} package (.deb · amd64)</strong>',
            1,
        ),
        (
            "card-tar",
            rf"{re.escape(DL_BASE)}/v{VER_PAT}/GitTurtle-{VER_PAT}-{COMMIT12_PAT}-linux-x86_64-release\.tar\.gz\"><strong>Linux {VER_PAT} archive \(\.tar\.gz · x86-64\)</strong>",
            f'{DL_BASE}/v{v}/{data.tar_x86_64_name}"><strong>Linux {v} archive (.tar.gz · x86-64)</strong>',
            1,
        ),
        (
            "macos-coverage-release",
            rf"Public release <code>v{VER_PAT}</code> \(build {BUILD_PAT}\) is built on macOS 26 CI",
            f"Public release <code>v{v}</code> (build {b}) is built on macOS 26 CI",
            1,
        ),
    ]
    for label, pattern, replacement, count in rules:
        text = _replace_checked(text, pattern, replacement, rel=rel, label=label, expected_count=count)
    return text


SYNC_TARGETS = (
    ("README.md", _sync_readme),
    ("docs/linux.md", _sync_docs_linux),
    ("docs/user-guide.md", _sync_docs_user_guide),
    ("website/public/index.html", _sync_website_index),
    ("website/guides/reference/install.html", _sync_website_install_index),
    ("website/guides/reference/install/macos.html", _sync_website_install_macos),
    ("website/guides/reference/install/ubuntu.html", _sync_website_install_ubuntu),
    ("website/guides/reference/install/arch-omarchy.html", _sync_website_install_arch),
    ("website/guides/reference/releases.html", _sync_website_releases),
)


def _atomic_write_text(path: Path, content: str) -> None:
    if path.is_symlink():
        raise SyncDocsError(f"refusing to write symlink target {path}")
    parent = path.parent
    if not parent.is_dir() or parent.is_symlink():
        raise SyncDocsError(f"parent directory missing or symlinked: {parent}")
    mode = stat.S_IMODE(path.stat().st_mode) if path.exists() else 0o644
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=parent)
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as stream:
            fd = -1
            stream.write(content.encode("utf-8"))
            stream.flush()
            os.fsync(stream.fileno())
        os.chmod(tmp_path, mode)
        os.replace(tmp_path, path)
    except BaseException:
        if fd >= 0:
            os.close(fd)
        try:
            tmp_path.unlink()
        except OSError:
            pass
        raise


def sync_repository(
    repo_root: Path,
    data: ReleaseDocsData,
    *,
    check_only: bool = False,
    rebuild_website: bool = True,
) -> list[tuple[str, str]]:
    """Render all target files and either verify or atomically write them.

    Returns a list of `(relative_path, unified_diff)` for any files that differed.
    """
    root = repo_root.resolve()
    rendered: list[tuple[str, Path, str, str]] = []
    for rel, updater in SYNC_TARGETS:
        target = root / rel
        if target.is_symlink():
            raise SyncDocsError(f"refusing symlinked doc target {rel}")
        resolved = target.resolve()
        if not resolved.is_relative_to(root):
            raise SyncDocsError(f"doc target escapes repo root: {rel}")
        original = _read_regular_text(resolved, rel)
        updated = updater(original, data)
        rendered.append((rel, resolved, original, updated))

    diffs: list[tuple[str, str]] = []
    for rel, _path, original, updated in rendered:
        if original != updated:
            diff = "".join(
                difflib.unified_diff(
                    original.splitlines(keepends=True),
                    updated.splitlines(keepends=True),
                    fromfile=f"a/{rel}",
                    tofile=f"b/{rel}",
                )
            )
            diffs.append((rel, diff))

    if check_only:
        return diffs

    for _rel, path, original, updated in rendered:
        if original != updated:
            _atomic_write_text(path, updated)

    if rebuild_website:
        builder = root / "website/build_guides.py"
        if builder.is_symlink() or not builder.is_file():
            raise SyncDocsError(f"cannot run website/build_guides.py at {builder}")
        completed = subprocess.run(
            [sys.executable, "-B", str(builder)],
            cwd=root,
            capture_output=True,
            text=True,
            timeout=60,
            check=False,
        )
        if completed.returncode != 0:
            detail = (completed.stderr or completed.stdout).strip()
            raise SyncDocsError(f"website/build_guides.py failed: {detail}")

    return diffs


def resolve_release_data(args: argparse.Namespace) -> ReleaseDocsData:
    """Load and cross-check release metadata from explicit local inputs."""
    if args.manifest is None and args.sha256sums is None:
        raise SyncDocsError("provide --manifest <release-manifest.json> and/or --sha256sums <SHA256SUMS>")

    manifest_data: ReleaseDocsData | None = None
    if args.manifest is not None:
        manifest_data = extract_from_manifest(args.manifest)
        if args.version is not None and args.version != manifest_data.version:
            raise SyncDocsError(
                f"--version {args.version!r} disagrees with release-manifest.json {manifest_data.version!r}"
            )
        if args.commit is not None and args.commit != manifest_data.commit:
            raise SyncDocsError("--commit disagrees with release-manifest.json")
        if args.build is not None and args.build != manifest_data.build:
            raise SyncDocsError(
                f"--build {args.build} disagrees with release-manifest.json {manifest_data.build}"
            )

    if args.sha256sums is not None:
        entries = parse_sha256sums(args.sha256sums)
        if manifest_data is not None:
            for name, digest in manifest_data.expected_assets().items():
                if entries.get(name) != digest:
                    raise SyncDocsError(
                        f"SHA256SUMS digest for {name!r} disagrees with release-manifest.json"
                    )
            return manifest_data
        if args.version is None or args.commit is None or args.build is None:
            raise SyncDocsError(
                "--sha256sums without --manifest requires --version, --commit (40 hex), and --build"
            )
        return extract_from_sha256sums(
            entries,
            version=args.version,
            commit=args.commit,
            build=args.build,
        )

    assert manifest_data is not None
    return manifest_data


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Deterministically sync published-release links, commands, and checksums across README, docs, and website."
    )
    parser.add_argument(
        "--manifest",
        type=Path,
        default=None,
        help="path to verified local release-manifest.json",
    )
    parser.add_argument(
        "--sha256sums",
        type=Path,
        default=None,
        help="path to verified local GitHub Release SHA256SUMS",
    )
    parser.add_argument(
        "--version",
        default=None,
        help="semantic version X.Y.Z (required with --sha256sums alone; cross-checked with --manifest)",
    )
    parser.add_argument(
        "--commit",
        default=None,
        help="40-hex release commit SHA (required with --sha256sums alone; cross-checked with --manifest)",
    )
    parser.add_argument(
        "--build",
        type=int,
        default=None,
        help="positive integer build number (required with --sha256sums alone; cross-checked with --manifest)",
    )
    parser.add_argument(
        "--repo-root",
        type=Path,
        default=REPO_ROOT,
        help="repository root (defaults to this script's repository)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="verify synced files match expected release metadata without modifying disk",
    )
    parser.add_argument(
        "--no-rebuild-website",
        action="store_true",
        help="skip invoking website/build_guides.py after writing website guide sources",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    try:
        data = resolve_release_data(args)
        diffs = sync_repository(
            args.repo_root,
            data,
            check_only=args.check,
            rebuild_website=not args.no_rebuild_website,
        )
    except SyncDocsError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    if args.check:
        if diffs:
            for _rel, diff in diffs:
                sys.stderr.write(diff)
            print(
                f"Release docs drift detected in {len(diffs)} file(s) for v{data.version} "
                f"(build {data.build}, {data.commit12}).",
                file=sys.stderr,
            )
            return 1
        print(
            f"Release docs match v{data.version} (build {data.build}, {data.commit12}) "
            f"across {len(SYNC_TARGETS)} files."
        )
        return 0

    if diffs:
        changed = ", ".join(rel for rel, _ in diffs)
        print(f"Synced release docs to v{data.version} (build {data.build}, {data.commit12}): {changed}")
    else:
        print(f"Release docs already up to date for v{data.version} (build {data.build}, {data.commit12}).")
    return 0


if __name__ == "__main__":
    sys.exit(main())
