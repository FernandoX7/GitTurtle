#!/usr/bin/env python3
"""Deterministically generate or verify packaging/aur/gitturtle-bin PKGBUILD and .SRCINFO.

Reads strictly from a verified local GitHub Release SHA256SUMS file and explicit
release identity arguments (--version, --commit, optional --pkgrel). Makes zero
network calls and fails closed on any mismatch, placeholder, symlink, or malformed input.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import difflib
import os
from pathlib import Path
import re
import stat
import sys
import tempfile

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_PKGBUILD = REPO_ROOT / "packaging/aur/gitturtle-bin/PKGBUILD"
DEFAULT_SRCINFO = REPO_ROOT / "packaging/aur/gitturtle-bin/.SRCINFO"

MAX_INPUT_BYTES = 4 * 1024 * 1024
PKGNAME = "gitturtle-bin"
PKGDESC = "Fast native Git client for history inspection and everyday Git work"
REPOSITORY_URL = "https://github.com/FernandoX7/GitTurtle"
ARCHES = ("x86_64", "aarch64")
LICENSES = ("MIT",)
DEPENDS = (
    "glibc",
    "libgcc",
    "libxcb",
    "libxkbcommon",
    "libxkbcommon-x11",
    "wayland",
    "vulkan-icd-loader",
    "vulkan-driver",
    "libglvnd",
    "git",
    "hicolor-icon-theme",
)
OPTDEPENDS = (
    "curl: check for signed GitTurtle updates in-app",
    "dav1d: AVIF image preview decoding (loaded dynamically in the confined helper)",
    "git-lfs: download Git LFS files on request",
    "github-cli: connect a GitHub account and review pull requests",
    "org.freedesktop.secrets: a keyring that holds the GitHub authorization",
    "xdg-desktop-portal: the folder picker, Open in default app and desktop text settings",
    "xdg-desktop-portal-gtk: a file chooser where the desktop portal has none, as on Hyprland",
    "xdg-utils: open links, and files when no portal answers",
    "glib2: check a file type before Open in default app",
    "fontconfig: fonts for other scripts and the desktop monospace font",
    "openssh: SSH remotes",
    "xdg-terminal-exec: Open repository in terminal",
)
PROVIDES = ("gitturtle",)
CONFLICTS = ("gitturtle",)
OPTIONS = ("!strip", "!debug")

VERSION_RE = re.compile(r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$", re.ASCII)
COMMIT40_RE = re.compile(r"^[0-9a-f]{40}$", re.ASCII)
PKGREL_RE = re.compile(r"^[1-9][0-9]{0,9}$", re.ASCII)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$", re.ASCII)
SHA256SUMS_LINE_RE = re.compile(r"^([0-9a-f]{64})  ([A-Za-z0-9._-]+)$", re.ASCII)
LINUX_TARBALL_RE = re.compile(r"^GitTurtle-.*-linux-.*-release\.tar\.gz$", re.ASCII)
ZERO_COMMIT = "0" * 40

PKGBUILD_HEADER = """\
# Maintainer: FernandoX7 <https://github.com/FernandoX7>
#
# GitTurtle's release executable, repackaged from the GitHub Release's Linux
# archive for this architecture. Nothing is compiled, and package() reads only
# that archive's own files.

"""

PKGBUILD_METADATA_BLOCK = """\
pkgdesc='Fast native Git client for history inspection and everyday Git work'
arch=(x86_64 aarch64)
url='https://github.com/FernandoX7/GitTurtle'
license=(MIT)
depends=(
  # NEEDED by the release executable (readelf -d), by owning package.
  glibc             # libc.so.6, libm.so.6 and the loader
  libgcc            # libgcc_s.so.1
  libxcb            # libxcb.so.1
  libxkbcommon      # libxkbcommon.so.0
  libxkbcommon-x11  # libxkbcommon-x11.so.0
  # Loaded by name at run time, so not in NEEDED.
  wayland            # libwayland-client.so.0, libwayland-egl.so.1
  vulkan-icd-loader  # libvulkan.so.1
  vulkan-driver      # the loader draws nothing without a driver
  libglvnd           # libEGL.so.1, for OpenGL ES where Vulkan is unavailable
  # Run for every repository.
  git
  # Owns the icon theme the launcher finds the icon in, by application ID.
  hicolor-icon-theme
)
optdepends=(
  'curl: check for signed GitTurtle updates in-app'
  'dav1d: AVIF image preview decoding (loaded dynamically in the confined helper)'
  'git-lfs: download Git LFS files on request'
  'github-cli: connect a GitHub account and review pull requests'
  'org.freedesktop.secrets: a keyring that holds the GitHub authorization'
  'xdg-desktop-portal: the folder picker, Open in default app and desktop text settings'
  'xdg-desktop-portal-gtk: a file chooser where the desktop portal has none, as on Hyprland'
  'xdg-utils: open links, and files when no portal answers'
  'glib2: check a file type before Open in default app'
  'fontconfig: fonts for other scripts and the desktop monospace font'
  'openssh: SSH remotes'
  'xdg-terminal-exec: Open repository in terminal'
)
provides=(gitturtle)
conflicts=(gitturtle)
# The release executable is installed byte for byte: its packaging checks rely
# on the symbol table that strip would remove.
options=(!strip !debug)

# The release's source commit, 40 hex digits. Asset names carry its first 12.
"""

PKGBUILD_SOURCE_TEMPLATES = """\
_asset="GitTurtle-$pkgver-${_commit:0:12}"
source_x86_64=("$url/releases/download/v$pkgver/$_asset-linux-x86_64-release.tar.gz")
source_aarch64=("$url/releases/download/v$pkgver/$_asset-linux-aarch64-release.tar.gz")
# Each archive's line in the release's SHA256SUMS. Never SKIP.
"""

PKGBUILD_PACKAGE_FN = """
package() {
  # The application ID: the Wayland app ID the executable sets, so the desktop
  # entry and the icons carry this name.
  local _id=com.gitturtle.GitTurtle
  local _size _notice

  # The archive holds one directory, named after the archive.
  cd "$srcdir/$_asset-linux-$CARCH-release"

  install -Dm755 bin/gitturtle "$pkgdir/usr/bin/gitturtle"
  install -Dm644 README.md "$pkgdir/usr/share/doc/$pkgname/README.md"

  for _size in 16 24 32 48 64 128 256 512; do
    install -Dm644 "icons/hicolor/${_size}x$_size/apps/$_id.png" \\
      "$pkgdir/usr/share/icons/hicolor/${_size}x$_size/apps/$_id.png"
  done

  # GitTurtle's own license, then every notice the archive carries with it.
  install -Dm644 licenses/LICENSE "$pkgdir/usr/share/licenses/$pkgname/LICENSE"
  while IFS= read -r -d '' _notice; do
    install -Dm644 "licenses/$_notice" "$pkgdir/usr/share/licenses/$pkgname/$_notice"
  done < <(find licenses -type f -printf '%P\\0')

  # The archive's installer writes this entry with per-user paths; here the
  # executable is on PATH and the icon is found by name.
  install -Dm644 /dev/stdin "$pkgdir/usr/share/applications/$_id.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=GitTurtle
Comment=Browse Git history and manage local repositories
Exec=gitturtle %f
Icon=$_id
Terminal=false
Categories=Development;RevisionControl;
Keywords=Git;VersionControl;VCS;Repository;Commit;Diff;Branch;PR;Merge;
SingleMainWindow=true
StartupWMClass=$_id
EOF
}
"""


class AurUpdateError(ValueError):
    """Fail-closed validation error while generating or verifying AUR packaging."""


@dataclass(frozen=True)
class AurPackageData:
    version: str
    pkgrel: str
    commit: str
    sha256_x86_64: str
    sha256_aarch64: str


def _read_regular_bytes(path: Path, label: str, max_bytes: int = MAX_INPUT_BYTES) -> bytes:
    if path.is_symlink():
        raise AurUpdateError(f"{label}: refusing symlink path {path}")
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)
    try:
        fd = os.open(path, flags)
    except OSError as error:
        raise AurUpdateError(f"{label}: cannot open {path}: {error.strerror or error}") from error
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise AurUpdateError(f"{label}: {path} is not a regular file")
        if info.st_size > max_bytes:
            raise AurUpdateError(f"{label}: {path} exceeds {max_bytes} byte limit")
        with os.fdopen(fd, "rb") as stream:
            fd = -1
            data = stream.read(max_bytes + 1)
    finally:
        if fd >= 0:
            os.close(fd)
    if len(data) > max_bytes:
        raise AurUpdateError(f"{label}: {path} exceeds {max_bytes} byte limit")
    return data


def _read_regular_utf8(path: Path, label: str) -> str:
    raw = _read_regular_bytes(path, label)
    try:
        return raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise AurUpdateError(f"{label}: invalid UTF-8: {error}") from error


def validate_release_identity(version: str, commit: str, pkgrel: str) -> None:
    if not VERSION_RE.fullmatch(version):
        raise AurUpdateError(f"invalid semantic version {version!r}; expected major.minor.patch")
    if not COMMIT40_RE.fullmatch(commit) or commit == ZERO_COMMIT:
        raise AurUpdateError(
            f"invalid commit {commit!r}; expected 40 lowercase hex digits and never all zeros"
        )
    if not PKGREL_RE.fullmatch(pkgrel):
        raise AurUpdateError(
            f"invalid pkgrel {pkgrel!r}; expected positive integer without leading zeros"
        )


def parse_sha256sums(path: Path) -> dict[str, str]:
    """Parse a release SHA256SUMS file and return {filename: sha256}."""
    raw = _read_regular_bytes(path, "SHA256SUMS")
    try:
        text = raw.decode("ascii")
    except UnicodeDecodeError as error:
        raise AurUpdateError(f"SHA256SUMS: non-ASCII content: {error}") from error
    if "\r" in text:
        raise AurUpdateError("SHA256SUMS: CR characters are not permitted")

    entries: dict[str, str] = {}
    for lineno, line in enumerate(text.splitlines(), start=1):
        if not line:
            raise AurUpdateError(f"SHA256SUMS:{lineno}: unexpected blank line")
        match = SHA256SUMS_LINE_RE.fullmatch(line)
        if not match:
            first_token = line.split(None, 1)[0]
            if first_token.upper() == "SKIP" or first_token == "not-released":
                raise AurUpdateError(
                    f"SHA256SUMS:{lineno}: placeholder checksum {first_token!r} is forbidden"
                )
            raise AurUpdateError(f"SHA256SUMS:{lineno}: malformed checksum line")
        digest, filename = match.group(1), match.group(2)
        if filename.startswith(".") or ".." in filename or "/" in filename or "\\" in filename:
            raise AurUpdateError(f"SHA256SUMS:{lineno}: unsafe asset filename {filename!r}")
        if filename in entries:
            raise AurUpdateError(f"SHA256SUMS:{lineno}: duplicate asset {filename!r}")
        entries[filename] = digest
    if not entries:
        raise AurUpdateError("SHA256SUMS: empty checksum file")
    return entries


def resolve_aur_data(
    *,
    version: str,
    commit: str,
    pkgrel: str,
    checksums_path: Path,
) -> AurPackageData:
    """Validate identity arguments and resolve exact x86_64/aarch64 SHA-256 digests."""
    validate_release_identity(version, commit, pkgrel)
    entries = parse_sha256sums(checksums_path)

    commit12 = commit[:12]
    expected_x86_64 = f"GitTurtle-{version}-{commit12}-linux-x86_64-release.tar.gz"
    expected_aarch64 = f"GitTurtle-{version}-{commit12}-linux-aarch64-release.tar.gz"
    expected_tarballs = {expected_x86_64, expected_aarch64}

    for filename in entries:
        if LINUX_TARBALL_RE.fullmatch(filename) and filename not in expected_tarballs:
            raise AurUpdateError(
                f"SHA256SUMS: unexpected Linux release tarball {filename!r} "
                f"(expected only {expected_x86_64!r} and {expected_aarch64!r})"
            )

    if expected_x86_64 not in entries:
        raise AurUpdateError(f"SHA256SUMS: missing expected archive {expected_x86_64!r}")
    if expected_aarch64 not in entries:
        raise AurUpdateError(f"SHA256SUMS: missing expected archive {expected_aarch64!r}")

    return AurPackageData(
        version=version,
        pkgrel=pkgrel,
        commit=commit,
        sha256_x86_64=entries[expected_x86_64],
        sha256_aarch64=entries[expected_aarch64],
    )


def _validate_data(data: AurPackageData) -> None:
    validate_release_identity(data.version, data.commit, data.pkgrel)
    if not SHA256_RE.fullmatch(data.sha256_x86_64):
        raise AurUpdateError(f"invalid x86_64 sha256 {data.sha256_x86_64!r}")
    if not SHA256_RE.fullmatch(data.sha256_aarch64):
        raise AurUpdateError(f"invalid aarch64 sha256 {data.sha256_aarch64!r}")


def render_pkgbuild(data: AurPackageData) -> str:
    """Render canonical packaging/aur/gitturtle-bin/PKGBUILD."""
    _validate_data(data)
    return (
        PKGBUILD_HEADER
        + f"pkgname={PKGNAME}\n"
        + f"pkgver={data.version}\n"
        + f"pkgrel={data.pkgrel}\n"
        + PKGBUILD_METADATA_BLOCK
        + f"_commit={data.commit}\n"
        + PKGBUILD_SOURCE_TEMPLATES
        + f"sha256sums_x86_64=('{data.sha256_x86_64}')\n"
        + f"sha256sums_aarch64=('{data.sha256_aarch64}')\n"
        + PKGBUILD_PACKAGE_FN
    )


def render_srcinfo(data: AurPackageData) -> str:
    """Render canonical .SRCINFO matching `makepkg --printsrcinfo` byte-for-byte."""
    _validate_data(data)
    commit12 = data.commit[:12]
    lines = [
        f"pkgbase = {PKGNAME}",
        f"\tpkgdesc = {PKGDESC}",
        f"\tpkgver = {data.version}",
        f"\tpkgrel = {data.pkgrel}",
        f"\turl = {REPOSITORY_URL}",
    ]
    lines.extend(f"\tarch = {arch}" for arch in ARCHES)
    lines.extend(f"\tlicense = {lic}" for lic in LICENSES)
    lines.extend(f"\tdepends = {dep}" for dep in DEPENDS)
    lines.extend(f"\toptdepends = {opt}" for opt in OPTDEPENDS)
    lines.extend(f"\tprovides = {item}" for item in PROVIDES)
    lines.extend(f"\tconflicts = {item}" for item in CONFLICTS)
    lines.extend(f"\toptions = {opt}" for opt in OPTIONS)
    lines.extend(
        [
            f"\tsource_x86_64 = {REPOSITORY_URL}/releases/download/v{data.version}/"
            f"GitTurtle-{data.version}-{commit12}-linux-x86_64-release.tar.gz",
            f"\tsha256sums_x86_64 = {data.sha256_x86_64}",
            f"\tsource_aarch64 = {REPOSITORY_URL}/releases/download/v{data.version}/"
            f"GitTurtle-{data.version}-{commit12}-linux-aarch64-release.tar.gz",
            f"\tsha256sums_aarch64 = {data.sha256_aarch64}",
            "",
            f"pkgname = {PKGNAME}",
        ]
    )
    return "\n".join(lines) + "\n"


def write_file_atomic(path: Path, content: str) -> None:
    if path.is_symlink():
        raise AurUpdateError(f"refusing symlinked output path {path}")
    if path.exists() and not path.is_file():
        raise AurUpdateError(f"output path is not a regular file: {path}")
    parent = path.parent
    if parent.is_symlink() or not parent.is_dir():
        raise AurUpdateError(f"output parent directory must be a regular directory: {parent}")

    tmp_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="wb",
            prefix=f".gitturtle-aur-{path.name}-",
            suffix=".tmp",
            dir=parent,
            delete=False,
        ) as handle:
            tmp_path = Path(handle.name)
            handle.write(content.encode("utf-8"))
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, path)
        tmp_path = None
    finally:
        if tmp_path is not None:
            try:
                tmp_path.unlink()
            except OSError:
                pass


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description=__doc__.split("\n\n")[0],
        allow_abbrev=False,
    )
    parser.add_argument(
        "--version",
        required=True,
        type=str,
        help="release semantic version (major.minor.patch)",
    )
    parser.add_argument(
        "--commit",
        required=True,
        type=str,
        help="40-character lowercase hex release commit hash",
    )
    parser.add_argument(
        "--checksums",
        required=True,
        type=Path,
        help="path to verified GitHub Release SHA256SUMS",
    )
    parser.add_argument(
        "--pkgrel",
        default="1",
        type=str,
        help="AUR pkgrel positive decimal integer (default: 1)",
    )
    parser.add_argument(
        "--pkgbuild",
        type=Path,
        default=DEFAULT_PKGBUILD,
        help="target PKGBUILD path to write or verify (default: packaging/aur/gitturtle-bin/PKGBUILD)",
    )
    parser.add_argument(
        "--srcinfo",
        type=Path,
        default=DEFAULT_SRCINFO,
        help="target .SRCINFO path to write or verify (default: packaging/aur/gitturtle-bin/.SRCINFO)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="verify --pkgbuild and --srcinfo match generated output byte-for-byte without writing",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        data = resolve_aur_data(
            version=args.version,
            commit=args.commit,
            pkgrel=args.pkgrel,
            checksums_path=args.checksums,
        )
        rendered_pkgbuild = render_pkgbuild(data)
        rendered_srcinfo = render_srcinfo(data)

        if args.check:
            mismatches: list[str] = []
            for label, path, rendered in (
                ("PKGBUILD", args.pkgbuild, rendered_pkgbuild),
                (".SRCINFO", args.srcinfo, rendered_srcinfo),
            ):
                existing = _read_regular_utf8(path, label)
                if existing != rendered:
                    diff = "".join(
                        difflib.unified_diff(
                            existing.splitlines(keepends=True),
                            rendered.splitlines(keepends=True),
                            fromfile=str(path),
                            tofile=f"expected-{label}",
                        )
                    )
                    sys.stderr.write(diff)
                    mismatches.append(str(path))
            if mismatches:
                raise AurUpdateError(
                    f"{', '.join(mismatches)} does not match verified release metadata"
                )
            print(
                f"AUR package matches v{data.version}-{data.pkgrel} ({data.commit[:12]}): "
                f"{args.pkgbuild}, {args.srcinfo}"
            )
            return 0

        write_file_atomic(args.pkgbuild, rendered_pkgbuild)
        write_file_atomic(args.srcinfo, rendered_srcinfo)
        print(
            f"Updated AUR package for v{data.version}-{data.pkgrel} ({data.commit[:12]}): "
            f"{args.pkgbuild}, {args.srcinfo}"
        )
        return 0
    except AurUpdateError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
