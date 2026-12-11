#!/usr/bin/env python3
"""Prepare the post-release repository update from verified release artifacts.

Designed to run in the secret-free post-publish job of `.github/workflows/release.yml`
(or locally after downloading `release-assembly-*` and `release-apt-*`) with zero
network calls and fail-closed verification:

1. Verifies `release-manifest.json` against `RELEASE_CONTEXT` (when provided via
   `--expected-manifest-sha256` / `RELEASE_CONTEXT` env) and cross-checks
   `SHA256SUMS` plus every signed update feed file (`appcast.xml`, macOS notes HTML,
   `linux.json`, `linux.json.minisig`) against `release-manifest.json["assets"]`.
2. Verifies `release-apt` `receipt.json`, `InRelease`, and every file under `apt/`
   and `_redirects.apt` against `release-manifest.json["update_feeds"]["apt"]`.
3. Updates:
   - `website/public/updates/` (`appcast.xml`, `macos/notes/<version>.html` with
     orphaned note pruning, `linux.json`, `linux.json.minisig`)
   - `website/public/apt/` and `website/public/_redirects`
   - `packaging/homebrew/gitturtle.rb` (via `update-homebrew-cask.py`)
   - `packaging/aur/gitturtle-bin/{PKGBUILD,.SRCINFO}` (via `update-aur-package.py`)
   - `README.md`, `docs/linux.md`, `docs/user-guide.md`, `website/public/index.html`,
     `website/guides/reference/**`, and generated `website/public/**`
     (via `sync-release-docs.py` + `website/build_guides.py`)
4. Optionally runs `check-docs-sync.py`, `check-agent-guidance.py`, `website/check.py`,
   and `website/build_guides.py --check` before returning success.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

REPO_ROOT = Path(__file__).resolve().parents[2]
MAX_INPUT_BYTES = 8 * 1024 * 1024
SPARKLE_NS = "{http://www.andymatuschak.org/xml-namespaces/sparkle}"
VERSION_RE = re.compile(r"^(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)$", re.ASCII)
COMMIT40_RE = re.compile(r"^[0-9a-f]{40}$", re.ASCII)
SHA256_RE = re.compile(r"^[0-9a-f]{64}$", re.ASCII)
NOTE_HTML_RE = re.compile(r"^((?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*))\.html$", re.ASCII)


class PostReleaseError(ValueError):
    """Fail-closed validation error during post-release preparation."""


def _read_regular_bytes(path: Path, label: str, max_bytes: int = MAX_INPUT_BYTES) -> bytes:
    if path.is_symlink():
        raise PostReleaseError(f"{label}: refusing symlink path {path}")
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0)
    try:
        fd = os.open(path, flags)
    except OSError as error:
        raise PostReleaseError(f"{label}: cannot open {path}: {error.strerror or error}") from error
    try:
        info = os.fstat(fd)
        if not stat.S_ISREG(info.st_mode):
            raise PostReleaseError(f"{label}: {path} is not a regular file")
        if info.st_size > max_bytes:
            raise PostReleaseError(f"{label}: {path} exceeds {max_bytes} byte limit")
        with os.fdopen(fd, "rb") as stream:
            fd = -1
            data = stream.read(max_bytes + 1)
    finally:
        if fd >= 0:
            os.close(fd)
    if len(data) > max_bytes:
        raise PostReleaseError(f"{label}: {path} exceeds {max_bytes} byte limit")
    return data


def _sha256_regular(path: Path, label: str) -> str:
    return hashlib.sha256(_read_regular_bytes(path, label)).hexdigest()


def _load_strict_json(path: Path, label: str) -> dict:
    raw = _read_regular_bytes(path, label)
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError as error:
        raise PostReleaseError(f"{label}: invalid UTF-8: {error}") from error

    def reject_duplicates(pairs: list[tuple[str, object]]) -> dict[str, object]:
        result: dict[str, object] = {}
        for key, value in pairs:
            if key in result:
                raise PostReleaseError(f"{label}: duplicate JSON key {key!r}")
            result[key] = value
        return result

    try:
        parsed = json.loads(text, object_pairs_hook=reject_duplicates)
    except json.JSONDecodeError as error:
        raise PostReleaseError(f"{label}: invalid JSON: {error}") from error
    if not isinstance(parsed, dict):
        raise PostReleaseError(f"{label}: top-level JSON must be an object")
    return parsed


def _atomic_write_bytes(path: Path, payload: bytes) -> None:
    if path.is_symlink():
        raise PostReleaseError(f"refusing to write symlink target {path}")
    parent = path.parent
    parent.mkdir(parents=True, exist_ok=True)
    if parent.is_symlink():
        raise PostReleaseError(f"refusing symlinked parent directory {parent}")
    fd, tmp_name = tempfile.mkstemp(prefix=f".{path.name}.", suffix=".tmp", dir=parent)
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "wb") as stream:
            fd = -1
            stream.write(payload)
            stream.flush()
            os.fsync(stream.fileno())
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, path)
    except BaseException:
        if fd >= 0:
            os.close(fd)
        try:
            tmp_path.unlink()
        except OSError:
            pass
        raise


def _appcast_note_versions(appcast_bytes: bytes) -> set[str]:
    try:
        text = appcast_bytes.decode("utf-8")
    except UnicodeDecodeError as error:
        raise PostReleaseError(f"appcast.xml: invalid UTF-8: {error}") from error
    if "<!DOCTYPE" in text.upper() or "<!ENTITY" in text.upper():
        raise PostReleaseError("appcast.xml: refusing DTD/ENTITY declaration")
    try:
        root = ET.fromstring(text)
    except ET.ParseError as error:
        raise PostReleaseError(f"appcast.xml: invalid XML: {error}") from error
    versions: set[str] = set()
    for item in root.findall("./channel/item"):
        ver = (item.findtext(f"{SPARKLE_NS}shortVersionString") or "").strip()
        if not VERSION_RE.fullmatch(ver):
            raise PostReleaseError(f"appcast.xml: invalid item shortVersionString {ver!r}")
        versions.add(ver)
    if not versions:
        raise PostReleaseError("appcast.xml: contains zero <item> entries")
    return versions


def _verify_assembly_asset(assembly_dir: Path, name: str, assets_by_name: dict[str, str]) -> bytes:
    expected_sha = assets_by_name.get(name)
    if not expected_sha:
        raise PostReleaseError(f"release-manifest.json: missing asset record for {name!r}")
    path = assembly_dir / name
    payload = _read_regular_bytes(path, f"assembly/{name}")
    actual_sha = hashlib.sha256(payload).hexdigest()
    if actual_sha != expected_sha:
        raise PostReleaseError(f"assembly/{name}: SHA-256 mismatch against release-manifest.json")
    return payload


def _verify_apt_artifact(apt_dir: Path, manifest: dict) -> dict[str, bytes]:
    update_feeds = manifest.get("update_feeds")
    if not isinstance(update_feeds, dict) or not isinstance(update_feeds.get("apt"), dict):
        raise PostReleaseError("release-manifest.json: missing update_feeds.apt metadata")
    apt_meta = update_feeds["apt"]

    expected_receipt_sha = apt_meta.get("receipt_sha256")
    if not isinstance(expected_receipt_sha, str) or not SHA256_RE.fullmatch(expected_receipt_sha):
        raise PostReleaseError("release-manifest.json: invalid update_feeds.apt.receipt_sha256")
    actual_receipt_sha = _sha256_regular(apt_dir / "receipt.json", "release-apt/receipt.json")
    if actual_receipt_sha != expected_receipt_sha:
        raise PostReleaseError("release-apt/receipt.json: SHA-256 mismatch against release-manifest.json")

    expected_files = apt_meta.get("files")
    if not isinstance(expected_files, dict) or not expected_files:
        raise PostReleaseError("release-manifest.json: missing update_feeds.apt.files inventory")

    # Walk the APT artifact cleanly without following symlinks and verify exact inventory parity.
    actual_paths: dict[str, Path] = {}
    for directory, folders, files in os.walk(apt_dir, followlinks=False):
        folders.sort()
        for folder in folders:
            fpath = Path(directory) / folder
            if fpath.is_symlink():
                raise PostReleaseError(f"release-apt: refusing symlink directory {fpath}")
        for filename in sorted(files):
            fpath = Path(directory) / filename
            rel = fpath.relative_to(apt_dir).as_posix()
            if rel == "receipt.json":
                continue
            if fpath.is_symlink() or not fpath.is_file():
                raise PostReleaseError(f"release-apt: non-regular entry {rel!r}")
            actual_paths[rel] = fpath

    if set(actual_paths) != set(expected_files):
        missing = sorted(set(expected_files) - set(actual_paths))
        extra = sorted(set(actual_paths) - set(expected_files))
        raise PostReleaseError(
            f"release-apt: file inventory mismatch (missing={missing}, extra={extra})"
        )

    verified_bytes: dict[str, bytes] = {}
    for rel, record in sorted(expected_files.items()):
        if not isinstance(record, dict):
            raise PostReleaseError(f"release-manifest.json: malformed apt file record {rel!r}")
        expected_sha = record.get("sha256")
        if not isinstance(expected_sha, str) or not SHA256_RE.fullmatch(expected_sha):
            raise PostReleaseError(f"release-manifest.json: invalid apt sha256 for {rel!r}")
        payload = _read_regular_bytes(actual_paths[rel], f"release-apt/{rel}")
        if hashlib.sha256(payload).hexdigest() != expected_sha:
            raise PostReleaseError(f"release-apt/{rel}: SHA-256 mismatch against release-manifest.json")
        verified_bytes[rel] = payload

    inrelease_sha = apt_meta.get("inrelease_sha256")
    inrelease_bytes = verified_bytes.get("apt/dists/stable/InRelease")
    if inrelease_bytes is None or hashlib.sha256(inrelease_bytes).hexdigest() != inrelease_sha:
        raise PostReleaseError("release-apt/apt/dists/stable/InRelease: disagrees with manifest inrelease_sha256")
    if "_redirects.apt" not in verified_bytes:
        raise PostReleaseError("release-apt: missing _redirects.apt")
    return verified_bytes


def _replace_directory_from_verified_map(target_dir: Path, files_under_prefix: dict[str, bytes]) -> None:
    if target_dir.is_symlink():
        raise PostReleaseError(f"refusing symlinked target directory {target_dir}")
    parent = target_dir.parent
    parent.mkdir(parents=True, exist_ok=True)
    if parent.is_symlink():
        raise PostReleaseError(f"refusing symlinked parent directory {parent}")

    stage = Path(tempfile.mkdtemp(prefix=f".{target_dir.name}-stage-", dir=parent))
    backup: Path | None = None
    try:
        for rel, payload in sorted(files_under_prefix.items()):
            rel_path = Path(rel)
            if rel_path.is_absolute() or ".." in rel_path.parts or not rel_path.parts:
                raise PostReleaseError(f"unsafe relative path in APT artifact: {rel!r}")
            dest = stage / rel_path
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(payload)
            os.chmod(dest, 0o644)
        for directory, _folders, _files in os.walk(stage):
            os.chmod(directory, 0o755)
        if target_dir.exists():
            backup = Path(tempfile.mkdtemp(prefix=f".{target_dir.name}-old-", dir=parent))
            backup.rmdir()
            os.replace(target_dir, backup)
        os.replace(stage, target_dir)
        stage = None  # type: ignore[assignment]
        if backup is not None and backup.exists():
            shutil.rmtree(backup)
    except BaseException:
        if backup is not None and backup.exists() and not target_dir.exists():
            os.replace(backup, target_dir)
        if stage is not None and stage.exists():
            shutil.rmtree(stage, ignore_errors=True)
        raise


def _run_checked(cmd: list[str], cwd: Path, label: str) -> None:
    completed = subprocess.run(
        cmd,
        cwd=cwd,
        capture_output=True,
        text=True,
        timeout=120,
        check=False,
    )
    if completed.returncode != 0:
        detail = (completed.stderr or completed.stdout).strip()
        raise PostReleaseError(f"{label} failed (exit {completed.returncode}): {detail}")


def prepare_post_release(
    *,
    repo_root: Path,
    assembly_dir: Path,
    apt_dir: Path,
    expected_manifest_sha256: str | None = None,
    expected_context_json: str | None = None,
    run_checks: bool = True,
) -> dict[str, object]:
    """Verify artifacts and update feeds, APT repo, cask, AUR recipe, README, docs, and website."""
    root = repo_root.resolve()
    assembly = assembly_dir.resolve()
    apt_artifact = apt_dir.resolve()

    manifest_path = assembly / "release-manifest.json"
    if expected_manifest_sha256 is not None:
        if not SHA256_RE.fullmatch(expected_manifest_sha256):
            raise PostReleaseError(f"invalid --expected-manifest-sha256 {expected_manifest_sha256!r}")
        if _sha256_regular(manifest_path, "release-manifest.json") != expected_manifest_sha256:
            raise PostReleaseError("release-manifest.json SHA-256 disagrees with --expected-manifest-sha256")

    manifest = _load_strict_json(manifest_path, "release-manifest.json")
    if manifest.get("format") != 1:
        raise PostReleaseError("release-manifest.json: expected format == 1")
    context = manifest.get("context")
    if not isinstance(context, dict):
        raise PostReleaseError("release-manifest.json: missing context")
    if expected_context_json is not None:
        try:
            expected_context = json.loads(expected_context_json)
        except json.JSONDecodeError as error:
            raise PostReleaseError(f"invalid expected context JSON: {error}") from error
        if context != expected_context:
            raise PostReleaseError("release-manifest.json context disagrees with RELEASE_CONTEXT")

    identity = context.get("identity")
    if not isinstance(identity, dict):
        raise PostReleaseError("release-manifest.json: missing context.identity")
    version = identity.get("version")
    commit = identity.get("commit")
    build = context.get("build_number")
    if not isinstance(version, str) or not VERSION_RE.fullmatch(version):
        raise PostReleaseError(f"release-manifest.json: invalid version {version!r}")
    if not isinstance(commit, str) or not COMMIT40_RE.fullmatch(commit):
        raise PostReleaseError(f"release-manifest.json: invalid commit {commit!r}")
    if isinstance(build, bool) or not isinstance(build, int) or build < 1:
        raise PostReleaseError(f"release-manifest.json: invalid build_number {build!r}")
    if context.get("macos_signing") != "notarized" or not context.get("sign_updates"):
        raise PostReleaseError("post-release automation requires notarized macOS + sign_updates=true")

    assets_list = manifest.get("assets")
    if not isinstance(assets_list, list):
        raise PostReleaseError("release-manifest.json: missing assets array")
    assets_by_name: dict[str, str] = {}
    for item in assets_list:
        if not isinstance(item, dict):
            raise PostReleaseError("release-manifest.json: malformed asset entry")
        name = item.get("name")
        sha = item.get("sha256")
        if not isinstance(name, str) or not isinstance(sha, str) or not SHA256_RE.fullmatch(sha) or name in assets_by_name:
            raise PostReleaseError(f"release-manifest.json: invalid or duplicate asset {name!r}")
        assets_by_name[name] = sha

    # 1. Verify required assembly artifacts against manifest.
    _verify_assembly_asset(assembly, "SHA256SUMS", assets_by_name)
    appcast_bytes = _verify_assembly_asset(assembly, "appcast.xml", assets_by_name)
    notes_asset_name = f"GitTurtle-{version}-macos-notes.html"
    notes_bytes = _verify_assembly_asset(assembly, notes_asset_name, assets_by_name)
    linux_json_bytes = _verify_assembly_asset(assembly, "linux.json", assets_by_name)
    linux_sig_bytes = _verify_assembly_asset(assembly, "linux.json.minisig", assets_by_name)
    appcast_versions = _appcast_note_versions(appcast_bytes)
    if version not in appcast_versions:
        raise PostReleaseError(f"appcast.xml does not list released version {version!r}")

    # 2. Verify APT artifact inventory against manifest.
    apt_verified = _verify_apt_artifact(apt_artifact, manifest)
    apt_tree_files = {
        rel[len("apt/"):]: payload
        for rel, payload in apt_verified.items()
        if rel.startswith("apt/")
    }
    if not apt_tree_files:
        raise PostReleaseError("release-apt: missing apt/ files")
    redirects_bytes = apt_verified["_redirects.apt"]

    # 3. Update website/public/updates/ (including pruning orphaned notes HTML files).
    updates_root = root / "website/public/updates"
    macos_updates_dir = updates_root / "macos"
    notes_dir = macos_updates_dir / "notes"
    for dir_path in (updates_root, macos_updates_dir, notes_dir):
        if dir_path.is_symlink():
            raise PostReleaseError(f"refusing symlinked updates directory {dir_path}")
    _atomic_write_bytes(macos_updates_dir / "appcast.xml", appcast_bytes)
    _atomic_write_bytes(notes_dir / f"{version}.html", notes_bytes)
    _atomic_write_bytes(updates_root / "linux.json", linux_json_bytes)
    _atomic_write_bytes(updates_root / "linux.json.minisig", linux_sig_bytes)
    for existing in sorted(notes_dir.iterdir()):
        match = NOTE_HTML_RE.fullmatch(existing.name)
        if existing.is_symlink():
            raise PostReleaseError(f"refusing symlinked note file {existing}")
        if match and match.group(1) not in appcast_versions:
            existing.unlink()
    missing_notes = sorted(
        ver for ver in appcast_versions if not (notes_dir / f"{ver}.html").is_file()
    )
    if missing_notes:
        raise PostReleaseError(
            f"updates/macos/notes missing release notes referenced by appcast.xml: {', '.join(missing_notes)}"
        )

    # 4. Update website/public/apt/ and website/public/_redirects.
    _replace_directory_from_verified_map(root / "website/public/apt", apt_tree_files)
    _atomic_write_bytes(root / "website/public/_redirects", redirects_bytes)

    # 5. Update packaging/homebrew/gitturtle.rb via deterministic helper.
    _run_checked(
        [
            sys.executable,
            "-B",
            str(root / "scripts/release/update-homebrew-cask.py"),
            "--manifest",
            str(manifest_path),
            "--sha256sums",
            str(assembly / "SHA256SUMS"),
            "--appcast",
            str(updates_root / "macos/appcast.xml"),
            "--updater-config",
            str(root / "scripts/release/updater-config.json"),
            "--output",
            str(root / "packaging/homebrew/gitturtle.rb"),
        ],
        cwd=root,
        label="update-homebrew-cask.py",
    )

    # 6. Update packaging/aur/gitturtle-bin/{PKGBUILD,.SRCINFO} via deterministic helper.
    _run_checked(
        [
            sys.executable,
            "-B",
            str(root / "scripts/release/update-aur-package.py"),
            "--checksums",
            str(assembly / "SHA256SUMS"),
            "--version",
            version,
            "--commit",
            commit,
            "--pkgbuild",
            str(root / "packaging/aur/gitturtle-bin/PKGBUILD"),
            "--srcinfo",
            str(root / "packaging/aur/gitturtle-bin/.SRCINFO"),
        ],
        cwd=root,
        label="update-aur-package.py",
    )

    # 7. Sync README, docs, website sources, and regenerate website/public/.
    _run_checked(
        [
            sys.executable,
            "-B",
            str(root / "scripts/release/sync-release-docs.py"),
            "--manifest",
            str(manifest_path),
            "--sha256sums",
            str(assembly / "SHA256SUMS"),
            "--repo-root",
            str(root),
        ],
        cwd=root,
        label="sync-release-docs.py",
    )

    # 8. Run repository doc/website/guidance verification gates.
    if run_checks:
        _run_checked([sys.executable, "-B", str(root / "scripts/check-docs-sync.py"), "--root", str(root)], root, "check-docs-sync.py")
        _run_checked([sys.executable, "-B", str(root / "scripts/check-agent-guidance.py")], root, "check-agent-guidance.py")
        _run_checked([sys.executable, "-B", str(root / "website/check.py")], root, "website/check.py")
        _run_checked([sys.executable, "-B", str(root / "website/build_guides.py"), "--check"], root, "website/build_guides.py --check")

    return {
        "version": version,
        "commit": commit,
        "commit12": commit[:12],
        "build": build,
        "branch": f"release/post-v{version}",
        "title": f"chore(release): publish v{version} feeds, APT repo, cask, and docs",
    }


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(
        description="Verify release artifacts and prepare the automated post-release PR working tree."
    )
    parser.add_argument("--assembly", type=Path, required=True, help="verified release-assembly artifact directory")
    parser.add_argument("--apt-artifact", type=Path, required=True, help="verified release-apt artifact directory")
    parser.add_argument("--repo-root", type=Path, default=REPO_ROOT, help="repository root")
    parser.add_argument("--expected-manifest-sha256", default=None, help="expected SHA-256 of release-manifest.json")
    parser.add_argument(
        "--check-env-context",
        action="store_true",
        help="require release-manifest.json context to equal the RELEASE_CONTEXT environment variable",
    )
    parser.add_argument(
        "--skip-checks",
        action="store_true",
        help="skip running check-docs-sync.py, check-agent-guidance.py, and website/check.py (for isolated tests)",
    )
    parser.add_argument(
        "--github-output",
        type=Path,
        default=None,
        help="optional GITHUB_OUTPUT file to write version, commit12, build, branch, and title",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    expected_ctx = os.environ.get("RELEASE_CONTEXT") if args.check_env_context else None
    if args.check_env_context and not expected_ctx:
        print("error: --check-env-context requires non-empty RELEASE_CONTEXT", file=sys.stderr)
        return 1
    try:
        summary = prepare_post_release(
            repo_root=args.repo_root,
            assembly_dir=args.assembly,
            apt_dir=args.apt_artifact,
            expected_manifest_sha256=args.expected_manifest_sha256,
            expected_context_json=expected_ctx,
            run_checks=not args.skip_checks,
        )
    except PostReleaseError as error:
        print(f"error: {error}", file=sys.stderr)
        return 1

    if args.github_output is not None:
        with args.github_output.open("a", encoding="utf-8") as out:
            for key in ("version", "commit", "commit12", "build", "branch", "title"):
                val = str(summary[key])
                if "\n" in val or "\r" in val:
                    print(f"error: unsafe newline in output {key}", file=sys.stderr)
                    return 1
                out.write(f"{key}={val}\n")

    print(
        f"Prepared post-release update for v{summary['version']} "
        f"(build {summary['build']}, {summary['commit12']}) on branch {summary['branch']}."
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
