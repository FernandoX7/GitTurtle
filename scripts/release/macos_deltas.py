#!/usr/bin/env python3
"""Fail-closed automated macOS Sparkle BinaryDelta generation with round-trip verification.

Implements ADR 0006 Section 4 for `.github/workflows/release.yml` (`sign-sparkle`
secret-free pre-step, strictly BEFORE `SPARKLE_EDDSA_PRIVATE_KEY` is exposed):
1. EdDSA-verifies committed `website/public/updates/macos/appcast.xml` against
   `scripts/release/updater-config.json`.
2. Selects up to 3 most recent prior stable macOS releases (`build < current` and
   `semver < current`) and downloads each prior notarized `.zip` over HTTPS with
   strict per-hop redirect host allowlisting (never blindly following arbitrary hosts).
3. Cryptographically verifies each downloaded `.zip` against its signed
   `enclosure.edSignature` and exact `enclosure.length` BEFORE extracting a single byte,
   then checks ZIP hygiene (`macos_bundle.verify_zip_entries`), bundle structure,
   `Info.plist`, `codesign --verify --deep --strict`, and `xcrun stapler validate`.
4. Measures the exact post-sign `Sparkle` Mach-O executable byte size and sorted
   `*.lproj` locale stems, invokes `BinaryDelta create --version=4`, enforces
   `0 < size <= 64 MiB` and `< 85%` of full `.zip` size, and runs a mandatory
   `BinaryDelta apply` round-trip check (`snapshot_app(patched) == snapshot_app(new)`
   plus `codesign` and `stapler validate`).
5. Fail-closed per-delta fallback: any download, verification, size, or round-trip
   failure discards that delta, records a sanitized warning, and continues with the
   remaining valid deltas or full-`.zip` fallback (never emitting an unverified patch
   or blocking a release).
"""
from __future__ import annotations

import argparse
from concurrent.futures import ThreadPoolExecutor
from dataclasses import dataclass
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import ssl
import stat
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.parse
import urllib.request

SCRIPT_DIR = Path(__file__).resolve().parent
ROOT = SCRIPT_DIR.parents[1]
DEFAULT_CONFIG = SCRIPT_DIR / "updater-config.json"


def _load_sibling(name: str, filename: str):
    if name in sys.modules:
        return sys.modules[name]
    path = SCRIPT_DIR / filename
    spec = importlib.util.spec_from_file_location(name, path)
    if spec is None or spec.loader is None:
        raise RuntimeError(f"Unable to load release helper module: {path}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


update_feed = _load_sibling("gitturtle_release_update_feed", "update_feed.py")
ed25519 = update_feed.ed25519
macos_bundle = update_feed.macos_bundle

ALLOWED_REDIRECT_HOSTS = frozenset({
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
})
PRIOR_MACOS_ZIP_RE = re.compile(
    r"^GitTurtle-(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-aarch64-apple-darwin-([0-9a-f]{12})-notarized\.zip$"
)
MAX_REDIRECTS = 3
DOWNLOAD_TIMEOUT_SECS = 300
REQUEST_TIMEOUT_SECS = 30
TOOL_TIMEOUT_SECS = 300
DEFAULT_MAX_DELTAS = update_feed.MAX_DELTAS_PER_ITEM
DEFAULT_MAX_RATIO = 0.85
BINARY_DELTA_FORMAT_VERSION = "4"


class DeltaBuildError(ValueError):
    """Sanitized delta generation error."""


class _NoRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def expected_delta_name(new_version: str, old_version: str) -> str:
    update_feed.parse_semver(new_version)
    update_feed.parse_semver(old_version)
    name = f"GitTurtle-{new_version}-from-{old_version}-aarch64-apple-darwin.delta"
    if not update_feed.DELTA_NAME_RE.fullmatch(name):
        raise DeltaBuildError("Generated delta filename does not satisfy contract")
    return name


def _validate_redirect_url(url: str) -> str:
    if not isinstance(url, str) or not url or not url.isascii() or len(url) > update_feed.MAX_URL_BYTES:
        raise DeltaBuildError("Redirect URL is empty, non-ASCII, or exceeds 4096-byte cap")
    if any(ord(ch) <= 0x20 or ord(ch) == 0x7F for ch in url) or "\\" in url or "#" in url:
        raise DeltaBuildError("Redirect URL contains forbidden control, whitespace, backslash, or fragment")
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme != "https" or parsed.username or parsed.password or parsed.port not in (None, 443):
        raise DeltaBuildError("Redirect URL must use plain https:// on default port 443 without credentials")
    host = (parsed.hostname or "").lower()
    if host not in ALLOWED_REDIRECT_HOSTS or parsed.netloc.lower() != host:
        raise DeltaBuildError("Redirect host is not on GitHub Releases CDN allowlist")
    if not parsed.path.startswith("/") or "//" in parsed.path or "/../" in parsed.path or parsed.path.endswith("/.."):
        raise DeltaBuildError("Redirect URL path is invalid")
    return url


def download_verified_prior_zip(
    url: str,
    dest_path: Path,
    *,
    expected_length: int,
    timeout_secs: int = DOWNLOAD_TIMEOUT_SECS,
) -> None:
    """Download a prior macOS `.zip` over TLS 1.2+ with explicit per-hop host allowlisting."""
    update_feed.validate_strict_https_url(url, expected_host=update_feed.GITHUB_HOST, label="prior macOS ZIP")
    if type(expected_length) is not int or not 1 <= expected_length <= update_feed.MAX_ARCHIVE_BYTES:
        raise DeltaBuildError("Prior macOS ZIP declared length out of bounds")
    update_feed.no_symlink_components(dest_path.parent, "download parent directory", allow_root_alias_leaf=True)

    ctx = ssl.create_default_context()
    ctx.minimum_version = ssl.TLSVersion.TLSv1_2
    opener = urllib.request.build_opener(_NoRedirect(), urllib.request.HTTPSHandler(context=ctx))

    current_url = url
    deadline = time.monotonic() + timeout_secs
    response = None
    try:
        for hop in range(MAX_REDIRECTS + 1):
            remaining = deadline - time.monotonic()
            if remaining <= 0:
                raise DeltaBuildError("Prior macOS ZIP download timed out")
            req = urllib.request.Request(
                current_url,
                headers={"User-Agent": "GitTurtle-release"},
                method="GET",
            )
            try:
                response = opener.open(req, timeout=min(REQUEST_TIMEOUT_SECS, remaining))
                break
            except urllib.error.HTTPError as error:
                code = error.code
                location = error.headers.get("Location", "")
                error.close()
                if code in (301, 302, 303, 307, 308) and hop < MAX_REDIRECTS:
                    current_url = _validate_redirect_url(location)
                    continue
                raise DeltaBuildError(f"Prior macOS ZIP download returned HTTP {code}") from None
            except (OSError, urllib.error.URLError):
                raise DeltaBuildError("Prior macOS ZIP download failed") from None
        if response is None:
            raise DeltaBuildError("Prior macOS ZIP exceeded redirect limit")

        fd = os.open(dest_path, os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0), 0o600)
        received = 0
        try:
            with response, os.fdopen(fd, "wb") as out:
                while True:
                    if time.monotonic() > deadline:
                        raise DeltaBuildError("Prior macOS ZIP download exceeded deadline")
                    chunk = response.read(1024 * 1024)
                    if not chunk:
                        break
                    received += len(chunk)
                    if received > expected_length:
                        raise DeltaBuildError("Prior macOS ZIP download exceeded signed length")
                    out.write(chunk)
        except BaseException:
            dest_path.unlink(missing_ok=True)
            raise
        if received != expected_length:
            dest_path.unlink(missing_ok=True)
            raise DeltaBuildError("Prior macOS ZIP download was truncated")
    finally:
        if response is not None:
            try:
                response.close()
            except Exception:
                pass


def measure_sparkle_delta_metadata(app_path: Path) -> tuple[int, str]:
    """Measure post-sign `Sparkle` Mach-O byte size and sorted `*.lproj` locale stems."""
    sparkle_exec = app_path / macos_bundle.SPARKLE_BIN
    try:
        st = sparkle_exec.lstat()
    except OSError:
        raise DeltaBuildError("Extracted prior GitTurtle.app is missing Sparkle Mach-O binary") from None
    if not stat.S_ISREG(st.st_mode) or st.st_size < 1:
        raise DeltaBuildError("Prior Sparkle Mach-O binary is not a valid regular file")
    exec_size = int(st.st_size)

    resources_dir = app_path / macos_bundle.SPARKLE_ROOT / "Versions/B/Resources"
    if resources_dir.is_symlink() or not resources_dir.is_dir():
        raise DeltaBuildError("Extracted prior GitTurtle.app is missing Sparkle Resources directory")
    stems = sorted(
        entry.name[:-len(".lproj")]
        for entry in resources_dir.iterdir()
        if not entry.is_symlink() and entry.is_dir() and entry.name.endswith(".lproj")
    )
    if not stems:
        raise DeltaBuildError("Extracted prior Sparkle Resources directory has no .lproj locales")
    locales = ",".join(stems)
    if not update_feed.LOCALE_LIST_RE.fullmatch(locales) or len(locales) > 512:
        raise DeltaBuildError("Measured Sparkle locale list does not satisfy contract")
    return exec_size, locales


def _extract_macos_zip(zip_path: Path, dest_dir: Path) -> Path:
    dest_dir.mkdir(mode=0o700)
    if sys.platform == "darwin":
        proc = subprocess.run(
            ["/usr/bin/ditto", "-x", "-k", str(zip_path), str(dest_dir)],
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=120,
            check=False,
        )
        if proc.returncode != 0:
            raise DeltaBuildError("ditto failed to extract verified macOS ZIP")
    else:
        raise DeltaBuildError("Native macOS ditto extraction requires macOS")
    app = dest_dir / "GitTurtle.app"
    if app.is_symlink() or not app.is_dir():
        raise DeltaBuildError("Extracted macOS ZIP is missing GitTurtle.app")
    return app


def _verify_native_codesign_and_staple(app_path: Path) -> None:
    if sys.platform != "darwin":
        return
    for cmd, label in (
        (["/usr/bin/codesign", "--verify", "--deep", "--strict", str(app_path)], "codesign"),
        (["/usr/bin/xcrun", "stapler", "validate", str(app_path)], "stapler"),
    ):
        proc = subprocess.run(
            cmd,
            stdin=subprocess.DEVNULL,
            capture_output=True,
            timeout=120,
            check=False,
        )
        if proc.returncode != 0:
            raise DeltaBuildError(f"Native {label} verification failed for {app_path.name}")


def _run_binary_delta(binary_delta: Path, argv: list[str], cwd: Path) -> None:
    proc = subprocess.run(
        [str(binary_delta), *argv],
        cwd=str(cwd),
        stdin=subprocess.DEVNULL,
        capture_output=True,
        timeout=TOOL_TIMEOUT_SECS,
        check=False,
        env={"PATH": "/usr/bin:/bin", "LC_ALL": "C", "TZ": "UTC", "TMPDIR": str(cwd)},
    )
    if proc.returncode != 0:
        raise DeltaBuildError(f"BinaryDelta {argv[0]} exited with status {proc.returncode}")


def _verify_extracted_app(
    app_path: Path,
    *,
    expected_version: str,
    expected_build: int,
    allowed_public_keys: set[str],
    verify_native_fn,
) -> dict[str, tuple[str, int | str]]:
    macos_bundle.validate_app_structure(app_path, DeltaBuildError, require_sparkle=True)
    plist_path = app_path / "Contents/Info.plist"
    try:
        info = plistlib.loads(plist_path.read_bytes())
    except (OSError, ValueError, plistlib.InvalidFileException):
        raise DeltaBuildError("Unable to parse extracted GitTurtle.app Info.plist") from None
    macos_bundle.validate_info_plist(
        info,
        DeltaBuildError,
        version=expected_version,
        build_number=expected_build,
        require_updater_keys=True,
    )
    if info.get("SUPublicEDKey") not in allowed_public_keys:
        raise DeltaBuildError("Extracted GitTurtle.app SUPublicEDKey is not in trusted public key set")
    verify_native_fn(app_path)
    return macos_bundle.snapshot_app(app_path, DeltaBuildError)


def generate_macos_deltas(
    *,
    version: str,
    build: int,
    commit: str,
    new_zip_path: Path,
    appcast_path: Path | None,
    output_dir: Path,
    binary_delta_bin: Path,
    public_keys: list[str] | tuple[str, ...],
    max_deltas: int = DEFAULT_MAX_DELTAS,
    max_ratio: float = DEFAULT_MAX_RATIO,
    downloader=download_verified_prior_zip,
    extractor=_extract_macos_zip,
    verify_native_fn=_verify_native_codesign_and_staple,
    run_binary_delta_fn=_run_binary_delta,
) -> dict[str, object]:
    """Generate and round-trip verify up to `max_deltas` Sparkle `.delta` patches with fail-closed fallback."""
    update_feed.parse_semver(version)
    build = update_feed.parse_build_number(build)
    update_feed.validate_commit(commit)
    if type(max_deltas) is not int or not 1 <= max_deltas <= update_feed.MAX_DELTAS_PER_ITEM:
        raise DeltaBuildError(f"max_deltas must be between 1 and {update_feed.MAX_DELTAS_PER_ITEM}")
    if not (0.0 < max_ratio <= 1.0):
        raise DeltaBuildError("max_ratio must be in (0, 1]")

    parsed_keys: list[tuple[str, bytes]] = []
    for b64 in public_keys:
        parsed_keys.append((b64, update_feed.parse_sparkle_public_key(b64)))
    if not parsed_keys:
        raise DeltaBuildError("At least one Sparkle Ed25519 public key is required")

    update_feed.no_symlink_components(new_zip_path, "new macOS ZIP")
    update_feed.no_symlink_components(output_dir.parent, "output parent directory", allow_root_alias_leaf=True)
    if os.path.lexists(output_dir):
        raise DeltaBuildError("Delta output directory already exists; refusing to overwrite")

    binary_delta = update_feed._validate_tool_binary(binary_delta_bin, "BinaryDelta")
    new_zip_size, new_zip_sha, _ = update_feed.stream_file_hashes(
        new_zip_path, max_bytes=update_feed.MAX_ARCHIVE_BYTES, label="new macOS ZIP",
    )

    warnings: list[str] = []
    emitted: list[dict[str, object]] = []
    output_dir.mkdir(mode=0o700)

    if appcast_path is None or not appcast_path.exists():
        warnings.append("No existing signed appcast.xml found; publishing full notarized .zip without deltas.")
        manifest = {
            "schema_version": 1,
            "version": version,
            "build": build,
            "source_revision": commit,
            "new_zip_sha256": new_zip_sha,
            "new_zip_bytes": new_zip_size,
            "deltas": [],
            "warnings": warnings,
        }
        _write_manifest(output_dir / "deltas-manifest.json", manifest)
        return manifest

    update_feed.no_symlink_components(appcast_path, "existing appcast.xml")
    verified_appcast = update_feed.verify_macos_feed(appcast_path, [b64 for b64, _ in parsed_keys])
    candidates = [
        item for item in verified_appcast["items"]
        if item.build < build and update_feed.parse_semver(item.version) < update_feed.parse_semver(version)
    ][:max_deltas]
    if not candidates:
        warnings.append("No eligible older releases in appcast.xml; publishing full notarized .zip without deltas.")
        manifest = {
            "schema_version": 1,
            "version": version,
            "build": build,
            "source_revision": commit,
            "new_zip_sha256": new_zip_sha,
            "new_zip_bytes": new_zip_size,
            "deltas": [],
            "warnings": warnings,
        }
        _write_manifest(output_dir / "deltas-manifest.json", manifest)
        return manifest

    with tempfile.TemporaryDirectory(prefix="gitturtle-macos-deltas-") as tmp_str:
        work = Path(tmp_str)
        os.chmod(work, 0o700)

        try:
            macos_bundle.verify_zip_entries(new_zip_path, DeltaBuildError, require_sparkle=True, require_build_info=True)
            new_app = extractor(new_zip_path, work / "new-app")
            new_snapshot = _verify_extracted_app(
                new_app,
                expected_version=version,
                expected_build=build,
                allowed_public_keys={b64 for b64, _ in parsed_keys},
                verify_native_fn=verify_native_fn,
            )
        except Exception as error:
            reason = str(error) if isinstance(error, (DeltaBuildError, update_feed.FeedError)) else type(error).__name__
            warnings.append(f"Skipped all deltas: failed to prepare current app bundle ({reason}); falling back to full .zip.")
            manifest = {
                "schema_version": 1,
                "version": version,
                "build": build,
                "source_revision": commit,
                "new_zip_sha256": new_zip_sha,
                "new_zip_bytes": new_zip_size,
                "deltas": [],
                "warnings": warnings,
            }
            _write_manifest(output_dir / "deltas-manifest.json", manifest)
            return manifest

        allowed_public_keys = {b64 for b64, _ in parsed_keys}

        def _process_candidate(item) -> tuple[dict[str, object] | None, str | None]:
            label = f"v{item.version} (build {item.build})"
            item_dir = work / f"from-{item.version}-b{item.build}"
            item_dir.mkdir(mode=0o700)
            partial_delta = item_dir / "candidate.delta"
            staged_final: Path | None = None
            try:
                old_zip_name = item.enclosure_url.rsplit("/", 1)[-1]
                zip_match = PRIOR_MACOS_ZIP_RE.fullmatch(old_zip_name)
                if zip_match is None:
                    raise DeltaBuildError("Prior enclosure filename does not match notarized macOS ZIP contract")
                expected_url = update_feed.canonical_github_download_url(item.version, old_zip_name)
                if item.enclosure_url != expected_url:
                    raise DeltaBuildError("Prior enclosure URL is not canonical GitHub Releases URL")

                old_zip = item_dir / old_zip_name
                downloader(item.enclosure_url, old_zip, expected_length=item.enclosure_length)

                sig_bytes = update_feed.decode_canonical_b64(item.enclosure_signature, 64, "prior enclosure edSignature")
                sig_ok = False
                for _b64, raw_key in parsed_keys:
                    valid, actual_len, _actual_sha = ed25519.verify_file(
                        raw_key, old_zip, sig_bytes,
                        expected_size=item.enclosure_length,
                        max_size=update_feed.MAX_ARCHIVE_BYTES,
                    )
                    if valid and actual_len == item.enclosure_length:
                        sig_ok = True
                        break
                if not sig_ok:
                    raise DeltaBuildError("Prior macOS ZIP failed EdDSA signature verification before extraction")

                macos_bundle.verify_zip_entries(old_zip, DeltaBuildError, require_sparkle=True, require_build_info=True)
                old_app = extractor(old_zip, item_dir / "old-extracted")
                _verify_extracted_app(
                    old_app,
                    expected_version=item.version,
                    expected_build=item.build,
                    allowed_public_keys=allowed_public_keys,
                    verify_native_fn=verify_native_fn,
                )
                exec_size, locales = measure_sparkle_delta_metadata(old_app)

                run_binary_delta_fn(
                    binary_delta,
                    ["create", f"--version={BINARY_DELTA_FORMAT_VERSION}", str(old_app), str(new_app), str(partial_delta)],
                    item_dir,
                )
                delta_size, delta_sha, _ = update_feed.stream_file_hashes(
                    partial_delta, max_bytes=update_feed.MAX_DELTA_BYTES, label="generated .delta",
                )
                ratio = delta_size / new_zip_size
                if delta_size >= int(new_zip_size * max_ratio):
                    raise DeltaBuildError(
                        f"Delta size ({delta_size} B, {ratio:.1%} of full .zip) is not meaningfully smaller than full .zip"
                    )

                # Mandatory round-trip apply + snapshot parity + native signature/staple verification.
                patched_app = item_dir / "patched" / "GitTurtle.app"
                patched_app.parent.mkdir(mode=0o700)
                run_binary_delta_fn(
                    binary_delta,
                    ["apply", str(old_app), str(patched_app), str(partial_delta)],
                    item_dir,
                )
                if macos_bundle.snapshot_app(patched_app, DeltaBuildError) != new_snapshot:
                    raise DeltaBuildError("BinaryDelta apply round-trip snapshot differs from notarized new GitTurtle.app")
                verify_native_fn(patched_app)

                delta_name = expected_delta_name(version, item.version)
                final_delta = output_dir / delta_name
                staged_final = output_dir / f".{delta_name}.partial"
                staged_fd = os.open(
                    staged_final,
                    os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0),
                    0o600,
                )
                with os.fdopen(staged_fd, "wb") as out_stream, partial_delta.open("rb") as in_stream:
                    shutil.copyfileobj(in_stream, out_stream)
                os.chmod(staged_final, 0o644)
                staged_final.replace(final_delta)
                staged_final = None
                return ({
                    "name": delta_name,
                    "path": str(final_delta),
                    "from_version": item.version,
                    "from_build": item.build,
                    "sparkle_executable_size": exec_size,
                    "sparkle_locales": locales,
                    "bytes": delta_size,
                    "sha256": delta_sha,
                    "ratio_of_zip": round(ratio, 4),
                    "cli_spec": f"{final_delta}|{item.build}|{exec_size}|{locales}",
                }, None)
            except Exception as error:
                partial_delta.unlink(missing_ok=True)
                if staged_final is not None:
                    staged_final.unlink(missing_ok=True)
                reason = str(error) if isinstance(error, (DeltaBuildError, update_feed.FeedError)) else type(error).__name__
                return (None, f"Skipped delta from {label}: {reason}; full .zip fallback preserved.")
            finally:
                shutil.rmtree(item_dir, ignore_errors=True)

        # Parallelize prior-release downloads and BinaryDelta create/apply across up to
        # 3 cores while collecting results in deterministic candidate order.
        if len(candidates) > 1:
            workers = min(len(candidates), 3)
            with ThreadPoolExecutor(max_workers=workers) as pool:
                outcomes = list(pool.map(_process_candidate, candidates))
        else:
            outcomes = [_process_candidate(candidates[0])]

        for entry, warning in outcomes:
            if entry is not None:
                emitted.append(entry)
            if warning is not None:
                warnings.append(warning)

    manifest = {
        "schema_version": 1,
        "version": version,
        "build": build,
        "source_revision": commit,
        "new_zip_sha256": new_zip_sha,
        "new_zip_bytes": new_zip_size,
        "deltas": emitted,
        "warnings": warnings,
    }
    _write_manifest(output_dir / "deltas-manifest.json", manifest)
    return manifest


def _write_manifest(path: Path, payload: dict[str, object]) -> None:
    partial = path.with_name(f".{path.name}.partial")
    partial.write_bytes((json.dumps(payload, indent=2, sort_keys=True) + "\n").encode("utf-8"))
    os.chmod(partial, 0o644)
    partial.replace(path)


def format_summary_markdown(manifest: dict[str, object]) -> str:
    lines = ["### macOS Sparkle BinaryDelta summary", ""]
    deltas = manifest.get("deltas", [])
    warnings = manifest.get("warnings", [])
    if deltas:
        for entry in deltas:
            pct = float(entry["ratio_of_zip"]) * 100.0
            lines.append(
                f"- Verified `{entry['name']}` (from `v{entry['from_version']}` build `{entry['from_build']}`): "
                f"`{entry['bytes']}` B (`{pct:.1f}%` of full `.zip`), round-trip `BinaryDelta apply` passed."
            )
    else:
        lines.append("- No `.delta` patches emitted; full notarized `.zip` remains the sole signed enclosure.")
    for warning in warnings:
        safe_warn = " ".join(str(warning).splitlines())
        lines.append(f"- Warning: {safe_warn}")
    return "\n".join(lines) + "\n"


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--config", type=Path, default=DEFAULT_CONFIG)
    parser.add_argument("--version", required=True)
    parser.add_argument("--build", type=int, required=True)
    parser.add_argument("--commit", required=True)
    parser.add_argument("--new-zip", type=Path, required=True)
    parser.add_argument("--appcast", type=Path)
    parser.add_argument("--binary-delta", type=Path, required=True)
    parser.add_argument("--output-dir", type=Path, required=True)
    parser.add_argument("--public-key", action="append", default=[])
    parser.add_argument("--max-deltas", type=int, default=DEFAULT_MAX_DELTAS)
    parser.add_argument("--max-ratio", type=float, default=DEFAULT_MAX_RATIO)
    parser.add_argument("--summary-file", type=Path)
    return parser


def main(argv: list[str] | None = None) -> int:
    parser = build_parser()
    args = parser.parse_args(argv)
    os.umask(0o077)
    try:
        cfg = update_feed.load_config(args.config, require_keys=(not args.public_key))
        keys = args.public_key or [cfg["macos"]["sparkle_public_ed_key"]]
        manifest = generate_macos_deltas(
            version=args.version,
            build=args.build,
            commit=args.commit,
            new_zip_path=Path(os.path.abspath(args.new_zip)),
            appcast_path=Path(os.path.abspath(args.appcast)) if args.appcast else None,
            output_dir=Path(os.path.abspath(args.output_dir)),
            binary_delta_bin=args.binary_delta,
            public_keys=keys,
            max_deltas=args.max_deltas,
            max_ratio=args.max_ratio,
        )
        if args.summary_file is not None:
            with args.summary_file.open("a", encoding="utf-8") as stream:
                stream.write(format_summary_markdown(manifest))
        print(
            f"Prepared {len(manifest['deltas'])} verified macOS delta(s) "
            f"with {len(manifest['warnings'])} warning(s)."
        )
    except (DeltaBuildError, update_feed.FeedError, OSError, ValueError) as error:
        reason = str(error) if isinstance(error, (DeltaBuildError, update_feed.FeedError)) else "Delta build failed"
        print(f"macOS delta generation refused: {reason}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
