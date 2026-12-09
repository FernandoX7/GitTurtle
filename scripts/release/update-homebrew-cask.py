#!/usr/bin/env python3
"""Deterministically generate or verify packaging/homebrew/gitturtle.rb.

Reads strictly from verified local GitHub Release metadata (`release-manifest.json`
and/or `SHA256SUMS`, plus optional `appcast.xml` and `scripts/release/updater-config.json`).
Makes zero network calls and fails closed on any mismatch, symlink, or malformed input.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import difflib
import hashlib
import json
import os
from pathlib import Path
import re
import stat
import sys
import tempfile
import xml.etree.ElementTree as ET

REPO_ROOT = Path(__file__).resolve().parents[2]
DEFAULT_OUTPUT = REPO_ROOT / "packaging/homebrew/gitturtle.rb"
DEFAULT_UPDATER_CONFIG = REPO_ROOT / "scripts/release/updater-config.json"

MAX_INPUT_BYTES = 4 * 1024 * 1024
MAX_APPCAST_BYTES = 256 * 1024
MAC_TARGET = "aarch64-apple-darwin"
REPOSITORY_DOWNLOAD_BASE = "https://github.com/FernandoX7/GitTurtle/releases/download"
HOMEPAGE_URL = "https://gitturtle.com/"
APPCAST_URL = "https://gitturtle.com/updates/macos/appcast.xml"
CASK_DESC = "Native Git client for history inspection and everyday Git work"

# Exact Homebrew symbol mapping for supported macOS minimum deployment floors.
MACOS_VERSION_TO_SYMBOL = {
    "12.0": ":monterey",
    "13.0": ":ventura",
    "14.0": ":sonoma",
    "15.0": ":sequoia",
    "26.0": ":tahoe",
}

ZAP_TRASH_PATHS = (
    "~/Library/Application Support/GitTurtle",
    "~/Library/Caches/com.gitturtle.GitTurtle",
    "~/Library/HTTPStorages/com.gitturtle.GitTurtle",
    "~/Library/Preferences/com.gitturtle.GitTurtle.plist",
    "~/Library/Saved Application State/com.gitturtle.GitTurtle.savedState",
    "~/Library/WebKit/com.gitturtle.GitTurtle",
)

VERSION_RE = re.compile(r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$", re.ASCII)
COMMIT40_RE = re.compile(r"^[0-9a-f]{40}$", re.ASCII)
COMMIT12_RE = re.compile(r"^[0-9a-f]{12}$", re.ASCII)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$", re.ASCII)
SHA256SUMS_LINE_RE = re.compile(r"^([0-9a-f]{64})  ([A-Za-z0-9._-]+)$", re.ASCII)
DMG_NAME_RE = re.compile(
    r"^GitTurtle-((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))"
    r"-aarch64-apple-darwin-([0-9a-f]{12})-notarized\.dmg$",
    re.ASCII,
)
APPCAST_ENCLOSURE_URL_RE = re.compile(
    r"^https://github\.com/FernandoX7/GitTurtle/releases/download/"
    r"v((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))/"
    r"GitTurtle-\1-aarch64-apple-darwin-([0-9a-f]{12})-notarized\.zip$",
    re.ASCII,
)
SPARKLE_NS = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"


class CaskUpdateError(ValueError):
    """Fail-closed validation error while generating or verifying the cask."""


@dataclass(frozen=True)
class ReleaseCaskData:
    version: str
    commit12: str
    dmg_name: str
    dmg_sha256: str


def _read_regular_bytes(path: Path, label: str, max_bytes: int = MAX_INPUT_BYTES) -> bytes:
    if path.is_symlink():
        raise CaskUpdateError(f"{label}: refusing symlink path {path}")
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)
    try:
        fd = os.open(path, flags)
    except OSError as error:
        raise CaskUpdateError(f"{label}: cannot open {path}: {error.strerror or error}") from error
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise CaskUpdateError(f"{label}: {path} is not a regular file")
        if info.st_size > max_bytes:
            raise CaskUpdateError(f"{label}: {path} exceeds {max_bytes} byte limit")
        with os.fdopen(fd, "rb") as stream:
            fd = -1
            data = stream.read(max_bytes + 1)
    finally:
        if fd >= 0:
            os.close(fd)
    if len(data) > max_bytes:
        raise CaskUpdateError(f"{label}: {path} exceeds {max_bytes} byte limit")
    return data


def _load_strict_json(path: Path, label: str) -> dict:
    raw = _read_regular_bytes(path, label)
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise CaskUpdateError(f"{label}: invalid UTF-8: {error}") from error

    def reject_duplicate_keys(pairs: list[tuple[str, object]]) -> dict[str, object]:
        result: dict[str, object] = {}
        for key, value in pairs:
            if key in result:
                raise CaskUpdateError(f"{label}: duplicate JSON key {key!r}")
            result[key] = value
        return result

    try:
        parsed = json.loads(text, object_pairs_hook=reject_duplicate_keys)
    except json.JSONDecodeError as error:
        raise CaskUpdateError(f"{label}: invalid JSON: {error}") from error
    if not isinstance(parsed, dict):
        raise CaskUpdateError(f"{label}: top-level JSON value must be an object")
    return parsed


def load_updater_config(path: Path) -> tuple[str, str]:
    """Return (feed_url, min_macos_symbol) from scripts/release/updater-config.json."""
    cfg = _load_strict_json(path, "updater-config.json")
    if cfg.get("schema_version") != 1:
        raise CaskUpdateError("updater-config.json: expected schema_version == 1")
    macos = cfg.get("macos")
    if not isinstance(macos, dict):
        raise CaskUpdateError("updater-config.json: missing macos object")
    feed_url = macos.get("feed_url")
    if feed_url != APPCAST_URL:
        raise CaskUpdateError(f"updater-config.json: unexpected macOS feed_url {feed_url!r}")
    min_ver = macos.get("minimum_system_version")
    if not isinstance(min_ver, str) or min_ver not in MACOS_VERSION_TO_SYMBOL:
        raise CaskUpdateError(
            f"updater-config.json: unsupported macOS minimum_system_version {min_ver!r}"
        )
    return feed_url, MACOS_VERSION_TO_SYMBOL[min_ver]


def parse_sha256sums(path: Path) -> tuple[dict[str, str], str]:
    """Parse a release SHA256SUMS file and return ({filename: sha256}, file_sha256)."""
    raw = _read_regular_bytes(path, "SHA256SUMS")
    file_sha256 = hashlib.sha256(raw).hexdigest()
    try:
        text = raw.decode("ascii")
    except UnicodeDecodeError as error:
        raise CaskUpdateError(f"SHA256SUMS: non-ASCII content: {error}") from error
    entries: dict[str, str] = {}
    for lineno, line in enumerate(text.splitlines(), start=1):
        if not line:
            raise CaskUpdateError(f"SHA256SUMS:{lineno}: unexpected blank line")
        match = SHA256SUMS_LINE_RE.fullmatch(line)
        if not match:
            raise CaskUpdateError(f"SHA256SUMS:{lineno}: malformed checksum line")
        digest, filename = match.group(1), match.group(2)
        if filename.startswith(".") or ".." in filename:
            raise CaskUpdateError(f"SHA256SUMS:{lineno}: unsafe asset filename {filename!r}")
        if filename in entries:
            raise CaskUpdateError(f"SHA256SUMS:{lineno}: duplicate asset {filename!r}")
        entries[filename] = digest
    if not entries:
        raise CaskUpdateError("SHA256SUMS: empty checksum file")
    return entries, file_sha256


def extract_from_sha256sums(entries: dict[str, str]) -> ReleaseCaskData:
    """Extract the unique notarized Apple Silicon DMG entry from SHA256SUMS."""
    all_dmgs = [name for name in entries if name.endswith(".dmg")]
    notarized_matches: list[tuple[str, str, str]] = []
    for name in all_dmgs:
        match = DMG_NAME_RE.fullmatch(name)
        if not match:
            raise CaskUpdateError(f"SHA256SUMS: unexpected or non-notarized DMG asset {name!r}")
        notarized_matches.append((match.group(1), match.group(2), name))
    if len(notarized_matches) != 1:
        raise CaskUpdateError(
            f"SHA256SUMS: expected exactly 1 notarized Apple Silicon DMG, found {len(notarized_matches)}"
        )
    version, commit12, dmg_name = notarized_matches[0]
    return ReleaseCaskData(
        version=version,
        commit12=commit12,
        dmg_name=dmg_name,
        dmg_sha256=entries[dmg_name],
    )


def extract_from_manifest(path: Path) -> tuple[ReleaseCaskData, dict[str, str]]:
    """Extract and validate notarized Apple Silicon DMG metadata from release-manifest.json."""
    manifest = _load_strict_json(path, "release-manifest.json")
    if manifest.get("format") != 1:
        raise CaskUpdateError("release-manifest.json: expected format == 1")

    context = manifest.get("context")
    if not isinstance(context, dict):
        raise CaskUpdateError("release-manifest.json: missing context object")
    if context.get("macos_signing") != "notarized":
        raise CaskUpdateError(
            f"release-manifest.json: macos_signing must be 'notarized', got {context.get('macos_signing')!r}"
        )

    identity = context.get("identity")
    if not isinstance(identity, dict):
        raise CaskUpdateError("release-manifest.json: missing context.identity")
    version = identity.get("version")
    commit = identity.get("commit")
    tag = identity.get("tag")
    declared_platforms = identity.get("platforms")
    if not isinstance(version, str) or not VERSION_RE.fullmatch(version):
        raise CaskUpdateError(f"release-manifest.json: invalid semantic version {version!r}")
    if not isinstance(commit, str) or not COMMIT40_RE.fullmatch(commit):
        raise CaskUpdateError(f"release-manifest.json: invalid 40-hex commit {commit!r}")
    if tag != f"v{version}":
        raise CaskUpdateError(f"release-manifest.json: tag {tag!r} must equal 'v{version}'")
    if not isinstance(declared_platforms, list) or MAC_TARGET not in declared_platforms:
        raise CaskUpdateError(f"release-manifest.json: {MAC_TARGET} missing from context.identity.platforms")

    platforms = manifest.get("platforms")
    if not isinstance(platforms, list):
        raise CaskUpdateError("release-manifest.json: missing platforms array")
    mac_entries = [entry for entry in platforms if isinstance(entry, dict) and entry.get("target") == MAC_TARGET]
    if len(mac_entries) != 1:
        raise CaskUpdateError(
            f"release-manifest.json: expected exactly 1 {MAC_TARGET} platform entry, found {len(mac_entries)}"
        )
    mac_entry = mac_entries[0]
    if mac_entry.get("signing") != "developer-id-notarized":
        raise CaskUpdateError(
            f"release-manifest.json: expected signing == 'developer-id-notarized', got {mac_entry.get('signing')!r}"
        )
    expected = mac_entry.get("expected")
    if not isinstance(expected, dict):
        raise CaskUpdateError("release-manifest.json: missing macOS expected block")
    if expected.get("version") != version or expected.get("revision") != commit or expected.get("target") != MAC_TARGET:
        raise CaskUpdateError("release-manifest.json: macOS expected identity disagrees with context.identity")

    dmg = mac_entry.get("dmg")
    if not isinstance(dmg, dict):
        raise CaskUpdateError("release-manifest.json: missing notarized macOS dmg metadata")
    commit12 = commit[:12]
    expected_dmg_name = f"GitTurtle-{version}-{MAC_TARGET}-{commit12}-notarized.dmg"
    dmg_name = dmg.get("archive")
    dmg_sha256 = dmg.get("archive_sha256")
    dmg_bytes = dmg.get("bytes")
    if dmg_name != expected_dmg_name:
        raise CaskUpdateError(
            f"release-manifest.json: dmg.archive {dmg_name!r} != expected {expected_dmg_name!r}"
        )
    if not isinstance(dmg_sha256, str) or not SHA256_RE.fullmatch(dmg_sha256):
        raise CaskUpdateError(f"release-manifest.json: invalid dmg.archive_sha256 {dmg_sha256!r}")
    if type(dmg_bytes) is not int or dmg_bytes <= 0:
        raise CaskUpdateError(f"release-manifest.json: invalid dmg.bytes {dmg_bytes!r}")

    assets = manifest.get("assets")
    if not isinstance(assets, list) or not assets:
        raise CaskUpdateError("release-manifest.json: missing assets array")
    asset_hashes: dict[str, str] = {}
    asset_sizes: dict[str, int] = {}
    for entry in assets:
        if not isinstance(entry, dict):
            raise CaskUpdateError("release-manifest.json: malformed asset entry")
        name = entry.get("name")
        sha = entry.get("sha256")
        size = entry.get("bytes")
        if not isinstance(name, str) or not name or "/" in name or "\\" in name:
            raise CaskUpdateError(f"release-manifest.json: invalid asset name {name!r}")
        if not isinstance(sha, str) or not SHA256_RE.fullmatch(sha):
            raise CaskUpdateError(f"release-manifest.json: invalid asset sha256 for {name!r}")
        if type(size) is not int or size <= 0:
            raise CaskUpdateError(f"release-manifest.json: invalid asset bytes for {name!r}")
        if name in asset_hashes:
            raise CaskUpdateError(f"release-manifest.json: duplicate asset {name!r}")
        asset_hashes[name] = sha
        asset_sizes[name] = size

    if asset_hashes.get(dmg_name) != dmg_sha256 or asset_sizes.get(dmg_name) != dmg_bytes:
        raise CaskUpdateError("release-manifest.json: assets[] DMG record disagrees with platforms[].dmg")

    return (
        ReleaseCaskData(
            version=version,
            commit12=commit12,
            dmg_name=dmg_name,
            dmg_sha256=dmg_sha256,
        ),
        asset_hashes,
    )


def verify_appcast_matches(path: Path, data: ReleaseCaskData, expected_min_macos: str) -> None:
    """Verify Sparkle appcast.xml advertises the exact same version, commit12, and macOS floor."""
    raw = _read_regular_bytes(path, "appcast.xml", max_bytes=MAX_APPCAST_BYTES)
    if b"<!DOCTYPE" in raw.upper() or b"<!ENTITY" in raw.upper():
        raise CaskUpdateError("appcast.xml: DTD/ENTITY declarations are forbidden")
    try:
        root = ET.fromstring(raw)
    except ET.ParseError as error:
        raise CaskUpdateError(f"appcast.xml: XML parse error: {error}") from error
    if root.tag != "rss":
        raise CaskUpdateError(f"appcast.xml: expected <rss> root, got <{root.tag}>")
    channel = root.find("channel")
    if channel is None:
        raise CaskUpdateError("appcast.xml: missing <channel>")
    items = channel.findall("item")
    if not items:
        raise CaskUpdateError("appcast.xml: missing <item> entries")

    matched = False
    for item in items:
        short_ver = (item.findtext(f"{SPARKLE_NS}shortVersionString") or "").strip()
        min_sys = (item.findtext(f"{SPARKLE_NS}minimumSystemVersion") or "").strip()
        enclosure = item.find("enclosure")
        enclosure_url = (enclosure.attrib.get("url", "") if enclosure is not None else "").strip()
        if short_ver != data.version:
            continue
        match = APPCAST_ENCLOSURE_URL_RE.fullmatch(enclosure_url)
        if not match or match.group(1) != data.version or match.group(2) != data.commit12:
            raise CaskUpdateError(
                f"appcast.xml: enclosure URL {enclosure_url!r} does not match v{data.version} ({data.commit12})"
            )
        if min_sys != expected_min_macos:
            raise CaskUpdateError(
                f"appcast.xml: minimumSystemVersion {min_sys!r} != expected {expected_min_macos!r}"
            )
        matched = True
        break

    if not matched:
        raise CaskUpdateError(
            f"appcast.xml: no <item> matching shortVersionString {data.version!r}"
        )


def resolve_release_data(
    *,
    manifest_path: Path | None,
    sha256sums_path: Path | None,
    appcast_path: Path | None,
    expected_min_macos: str,
) -> ReleaseCaskData:
    if manifest_path is None and sha256sums_path is None:
        raise CaskUpdateError("provide at least one of --manifest or --sha256sums")

    manifest_data: ReleaseCaskData | None = None
    manifest_assets: dict[str, str] | None = None
    sums_data: ReleaseCaskData | None = None
    sums_entries: dict[str, str] | None = None
    sums_file_sha256: str | None = None

    if manifest_path is not None:
        manifest_data, manifest_assets = extract_from_manifest(manifest_path)

    if sha256sums_path is not None:
        sums_entries, sums_file_sha256 = parse_sha256sums(sha256sums_path)
        sums_data = extract_from_sha256sums(sums_entries)

    if manifest_data is not None and sums_data is not None:
        assert manifest_assets is not None
        assert sums_entries is not None
        assert sums_file_sha256 is not None
        if manifest_data != sums_data:
            raise CaskUpdateError(
                "release-manifest.json and SHA256SUMS disagree on notarized DMG identity or digest"
            )
        recorded_sums_sha = manifest_assets.get("SHA256SUMS")
        if recorded_sums_sha is not None and recorded_sums_sha != sums_file_sha256:
            raise CaskUpdateError(
                "SHA256SUMS file digest does not match SHA256SUMS hash recorded in release-manifest.json"
            )
        for name, digest in sums_entries.items():
            if name not in manifest_assets or manifest_assets[name] != digest:
                raise CaskUpdateError(
                    f"SHA256SUMS entry {name!r} disagrees with release-manifest.json assets"
                )
        resolved = manifest_data
    else:
        resolved = manifest_data if manifest_data is not None else sums_data
        assert resolved is not None

    if appcast_path is not None:
        verify_appcast_matches(appcast_path, resolved, expected_min_macos)

    return resolved


def render_cask(
    data: ReleaseCaskData,
    *,
    feed_url: str = APPCAST_URL,
    min_macos_symbol: str = ":monterey",
) -> str:
    """Render canonical Homebrew 7 style-compliant Casks/gitturtle.rb."""
    if not VERSION_RE.fullmatch(data.version):
        raise CaskUpdateError(f"invalid version {data.version!r}")
    if not COMMIT12_RE.fullmatch(data.commit12):
        raise CaskUpdateError(f"invalid commit12 {data.commit12!r}")
    if not SHA256_RE.fullmatch(data.dmg_sha256):
        raise CaskUpdateError(f"invalid sha256 {data.dmg_sha256!r}")
    expected_dmg = f"GitTurtle-{data.version}-{MAC_TARGET}-{data.commit12}-notarized.dmg"
    if data.dmg_name != expected_dmg:
        raise CaskUpdateError(f"unexpected dmg_name {data.dmg_name!r} (expected {expected_dmg!r})")
    if feed_url != APPCAST_URL:
        raise CaskUpdateError(f"unexpected feed_url {feed_url!r}")
    if min_macos_symbol not in MACOS_VERSION_TO_SYMBOL.values():
        raise CaskUpdateError(f"unsupported min_macos_symbol {min_macos_symbol!r}")

    zap_lines = "\n".join(f'    "{item}",' for item in sorted(ZAP_TRASH_PATHS, key=str.lower))
    return (
        'cask "gitturtle" do\n'
        f'  version "{data.version},{data.commit12}"\n'
        f'  sha256 "{data.dmg_sha256}"\n'
        "\n"
        f'  url "{REPOSITORY_DOWNLOAD_BASE}/v#{{version.csv.first}}/'
        'GitTurtle-#{version.csv.first}-aarch64-apple-darwin-#{version.csv.second}-notarized.dmg"\n'
        '  name "GitTurtle"\n'
        f'  desc "{CASK_DESC}"\n'
        f'  homepage "{HOMEPAGE_URL}"\n'
        "\n"
        "  livecheck do\n"
        f'    url "{feed_url}"\n'
        r"    regex(/GitTurtle-(\d+(?:\.\d+)+)-aarch64-apple-darwin-([0-9a-f]{12})-notarized\.zip/i)" + "\n"
        "    strategy :sparkle do |item, regex|\n"
        "      match = item.url&.match(regex)\n"
        "      next if match.blank?\n"
        "\n"
        '      "#{match[1]},#{match[2]}"\n'
        "    end\n"
        "  end\n"
        "\n"
        "  auto_updates true\n"
        "  depends_on arch: :arm64\n"
        f"  depends_on macos: {min_macos_symbol}\n"
        "\n"
        '  app "GitTurtle.app"\n'
        "\n"
        "  zap trash: [\n"
        f"{zap_lines}\n"
        "  ]\n"
        "end\n"
    )


def write_cask_atomic(path: Path, content: str) -> None:
    if path.is_symlink():
        raise CaskUpdateError(f"refusing symlinked output path {path}")
    if path.exists() and not path.is_file():
        raise CaskUpdateError(f"output path is not a regular file: {path}")
    parent = path.parent
    if parent.is_symlink() or not parent.is_dir():
        raise CaskUpdateError(f"output parent directory must be a regular directory: {parent}")

    tmp_path: Path | None = None
    try:
        with tempfile.NamedTemporaryFile(
            mode="wb",
            prefix=".gitturtle-cask-",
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
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "--manifest",
        type=Path,
        help="path to verified GitHub Release release-manifest.json",
    )
    parser.add_argument(
        "--sha256sums",
        type=Path,
        help="path to verified GitHub Release SHA256SUMS",
    )
    parser.add_argument(
        "--appcast",
        type=Path,
        help="optional path to verified Sparkle appcast.xml for cross-checking",
    )
    parser.add_argument(
        "--updater-config",
        type=Path,
        default=DEFAULT_UPDATER_CONFIG,
        help="path to scripts/release/updater-config.json (default: repo config)",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=DEFAULT_OUTPUT,
        help="target cask path to write or verify (default: packaging/homebrew/gitturtle.rb)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="verify --output matches generated cask byte-for-byte without writing",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    try:
        feed_url, min_macos_symbol = load_updater_config(args.updater_config)
        min_macos_version = next(
            version for version, symbol in MACOS_VERSION_TO_SYMBOL.items() if symbol == min_macos_symbol
        )
        data = resolve_release_data(
            manifest_path=args.manifest,
            sha256sums_path=args.sha256sums,
            appcast_path=args.appcast,
            expected_min_macos=min_macos_version,
        )
        rendered = render_cask(data, feed_url=feed_url, min_macos_symbol=min_macos_symbol)
        if args.check:
            existing = _read_regular_bytes(args.output, "cask").decode("utf-8")
            if existing != rendered:
                diff = "".join(
                    difflib.unified_diff(
                        existing.splitlines(keepends=True),
                        rendered.splitlines(keepends=True),
                        fromfile=str(args.output),
                        tofile="expected",
                    )
                )
                sys.stderr.write(diff)
                raise CaskUpdateError(f"{args.output} does not match verified release metadata")
            print(f"Homebrew cask matches v{data.version} ({data.commit12}): {args.output}")
            return 0
        write_cask_atomic(args.output, rendered)
        print(f"Updated Homebrew cask for v{data.version} ({data.commit12}): {args.output}")
        return 0
    except CaskUpdateError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
