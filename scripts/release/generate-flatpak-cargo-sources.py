#!/usr/bin/env python3
"""Generate or verify Flatpak offline cargo-sources.json from Cargo.lock.

Stdlib-only and zero-network: reads Cargo.toml and Cargo.lock, verifies every
path dependency matches a repository-local workspace member or [patch.crates-io]
vendor crate (rejecting escapes, absolute paths, and symlinks), rejects
non-crates.io external sources or missing checksums, prevents vendor destination
collisions, and deterministically renders packaging/flatpak/cargo-sources.json
for offline `cargo build --locked --offline` inside flatpak-builder.
"""

from __future__ import annotations

import argparse
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import tomllib

CRATES_IO_SOURCE = "registry+https://github.com/rust-lang/crates.io-index"
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
CRATE_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]*$")
CRATE_VERSION_RE = re.compile(r"^[0-9][A-Za-z0-9._+-]*$")
ALLOWED_PATCH_KEYS = frozenset({"path", "package"})
CARGO_VENDOR_DEST = "cargo/vendor"
CARGO_CONFIG_DEST = "cargo"
CARGO_CONFIG_TOML = (
    "[source.crates-io]\n"
    'replace-with = "vendored-sources"\n'
    "\n"
    "[source.vendored-sources]\n"
    f'directory = "{CARGO_VENDOR_DEST}"\n'
)


def _read_toml(path: Path) -> dict:
    if path.is_symlink() or not path.is_file():
        raise ValueError(f"Expected regular TOML file: {path}")
    data = tomllib.loads(path.read_text(encoding="utf-8"))
    if not isinstance(data, dict):
        raise ValueError(f"Expected TOML table in {path}")
    return data


def _resolve_repo_relative_dir(repo_root: Path, raw_path: object, label: str) -> Path:
    if not isinstance(raw_path, str) or not raw_path or "\\" in raw_path:
        raise ValueError(f"{label} must be a non-empty relative POSIX path: {raw_path!r}")
    rel = Path(raw_path)
    if rel.is_absolute() or not rel.parts or any(part in ("", ".", "..") for part in rel.parts):
        raise ValueError(f"{label} must be a safe repository-relative path: {raw_path!r}")

    cur = repo_root
    for part in rel.parts:
        cur = cur / part
        if cur.is_symlink():
            raise ValueError(f"{label} traverses symlinked directory component: {cur}")
    if not cur.is_dir():
        raise ValueError(f"{label} directory does not exist: {raw_path!r}")
    resolved = cur.resolve()
    if not resolved.is_relative_to(repo_root):
        raise ValueError(f"{label} escapes repository: {raw_path!r}")
    return resolved


def _local_package_names(repo_root: Path, root_toml: dict) -> set[str]:
    names: set[str] = set()

    workspace = root_toml.get("workspace", {})
    if not isinstance(workspace, dict):
        raise ValueError("Cargo.toml [workspace] must be a table")
    members = workspace.get("members", [])
    if not isinstance(members, list):
        raise ValueError("Cargo.toml [workspace].members must be a list")
    for idx, member in enumerate(members):
        member_dir = _resolve_repo_relative_dir(
            repo_root, member, f"[workspace].members[{idx}]"
        )
        member_toml = _read_toml(member_dir / "Cargo.toml")
        pkg = member_toml.get("package")
        pkg_name = pkg.get("name") if isinstance(pkg, dict) else None
        if not isinstance(pkg_name, str) or not CRATE_NAME_RE.fullmatch(pkg_name):
            raise ValueError(f"Workspace member missing valid package.name: {member!r}")
        names.add(pkg_name)

    patch = root_toml.get("patch", {})
    if not isinstance(patch, dict):
        raise ValueError("Cargo.toml [patch] must be a table")
    patches = patch.get("crates-io", {})
    if not isinstance(patches, dict):
        raise ValueError("Cargo.toml [patch.crates-io] must be a table")
    for patch_key, spec in patches.items():
        if not isinstance(spec, dict) or not isinstance(spec.get("path"), str):
            raise ValueError(
                f"[patch.crates-io].{patch_key} must specify a local vendor path"
            )
        extra_keys = sorted(set(spec.keys()) - ALLOWED_PATCH_KEYS)
        if extra_keys:
            raise ValueError(
                f"[patch.crates-io].{patch_key} has unsupported keys: {', '.join(extra_keys)}"
            )
        patch_dir = _resolve_repo_relative_dir(
            repo_root, spec["path"], f"[patch.crates-io].{patch_key}"
        )
        patch_toml = _read_toml(patch_dir / "Cargo.toml")
        pkg = patch_toml.get("package")
        pkg_name = pkg.get("name") if isinstance(pkg, dict) else None
        if not isinstance(pkg_name, str) or not CRATE_NAME_RE.fullmatch(pkg_name):
            raise ValueError(
                f"[patch.crates-io].{patch_key} missing valid package.name at {spec['path']!r}"
            )
        names.add(pkg_name)

    return names


def _validate_pattern(value: object, pattern: re.Pattern[str], label: str) -> str:
    if not isinstance(value, str) or not pattern.fullmatch(value):
        raise ValueError(f"Invalid {label}: {value!r}")
    return value


def build_cargo_sources(repo_root: Path) -> list[dict[str, str]]:
    """Build deterministic flatpak-builder source entries from Cargo.toml + Cargo.lock."""
    repo_root = repo_root.resolve()
    root_toml = _read_toml(repo_root / "Cargo.toml")
    lock_toml = _read_toml(repo_root / "Cargo.lock")

    local_names = _local_package_names(repo_root, root_toml)
    packages = lock_toml.get("package")
    if not isinstance(packages, list) or not packages:
        raise ValueError("Cargo.lock has no [[package]] entries")

    crates_io_entries: list[tuple[str, str, str]] = []
    seen_crate_versions: set[tuple[str, str]] = set()
    seen_local_versions: set[tuple[str, str]] = set()
    seen_local_names: set[str] = set()
    seen_dests: set[str] = set()

    for pkg in packages:
        if not isinstance(pkg, dict):
            raise ValueError("Malformed [[package]] entry in Cargo.lock")
        name = _validate_pattern(pkg.get("name"), CRATE_NAME_RE, "package name")
        version = _validate_pattern(pkg.get("version"), CRATE_VERSION_RE, "package version")
        source = pkg.get("source")

        if source is None:
            if name not in local_names:
                raise ValueError(
                    f"Unexpected local Cargo.lock package not in workspace or "
                    f"[patch.crates-io]: {name} {version}"
                )
            local_key = (name, version)
            if local_key in seen_local_versions:
                raise ValueError(
                    f"Duplicate local package in Cargo.lock: {name} {version}"
                )
            seen_local_versions.add(local_key)
            seen_local_names.add(name)
            continue

        if source != CRATES_IO_SOURCE:
            raise ValueError(
                f"Unsupported non-crates.io external source for {name} {version}: {source!r}"
            )

        checksum = pkg.get("checksum")
        if not isinstance(checksum, str) or not SHA256_RE.fullmatch(checksum):
            raise ValueError(
                f"Missing or malformed SHA-256 checksum for {name} {version}"
            )

        key = (name, version)
        if key in seen_crate_versions:
            raise ValueError(f"Duplicate crates.io package in Cargo.lock: {name} {version}")
        dest = f"{CARGO_VENDOR_DEST}/{name}-{version}"
        if dest in seen_dests:
            raise ValueError(f"Vendor destination collision in Cargo.lock: {dest}")
        seen_crate_versions.add(key)
        seen_dests.add(dest)
        crates_io_entries.append((name, version, checksum))

    missing_local = sorted(local_names - seen_local_names)
    if missing_local:
        raise ValueError(
            "Workspace or [patch.crates-io] package(s) missing from Cargo.lock: "
            + ", ".join(missing_local)
        )

    crates_io_entries.sort(key=lambda item: (item[0], item[1]))
    sources: list[dict[str, str]] = []
    for name, version, checksum in crates_io_entries:
        dest = f"{CARGO_VENDOR_DEST}/{name}-{version}"
        sources.append(
            {
                "type": "archive",
                "archive-type": "tar-gzip",
                "url": f"https://static.crates.io/crates/{name}/{name}-{version}.crate",
                "sha256": checksum,
                "dest": dest,
            }
        )
        sources.append(
            {
                "type": "inline",
                "contents": json.dumps(
                    {"files": {}, "package": checksum},
                    separators=(",", ":"),
                    sort_keys=True,
                ),
                "dest": dest,
                "dest-filename": ".cargo-checksum.json",
            }
        )

    sources.append(
        {
            "type": "inline",
            "contents": CARGO_CONFIG_TOML,
            "dest": CARGO_CONFIG_DEST,
            "dest-filename": "config.toml",
        }
    )
    return sources


def render_cargo_sources(repo_root: Path) -> str:
    sources = build_cargo_sources(repo_root)
    return json.dumps(sources, indent=2) + "\n"


def _validate_output_path(output: Path, repo_root: Path) -> Path:
    """Reject leaf symlinks, non-regular targets, and symlinked repo-internal parents."""
    lexical = Path(os.path.abspath(output))
    if lexical.is_symlink():
        raise ValueError(f"Refusing symlink output path: {lexical}")
    if lexical.exists() and not lexical.is_file():
        raise ValueError(f"Refusing non-regular output path: {lexical}")

    # For any path lexically beneath repo_root, walk every component from
    # repo_root down so symlinked intermediate directories (e.g. packaging/flatpak)
    # cannot redirect reads or writes outside the repository.
    if lexical.is_relative_to(repo_root):
        cur = repo_root
        for part in lexical.relative_to(repo_root).parts:
            cur = cur / part
            if cur.is_symlink():
                raise ValueError(f"Refusing symlinked output path component: {cur}")
    else:
        # Also refuse a direct symlinked parent directory for explicit external --output paths.
        if lexical.parent.is_symlink():
            raise ValueError(f"Refusing symlinked output parent directory: {lexical.parent}")

    return lexical


def _atomic_write(path: Path, content: str, repo_root: Path) -> None:
    target = _validate_output_path(path, repo_root)
    target.parent.mkdir(parents=True, exist_ok=True)
    # Re-validate after mkdir in case parent directories were created/checked.
    _validate_output_path(target, repo_root)
    fd, tmp_name = tempfile.mkstemp(prefix=f".{target.name}.", dir=target.parent)
    tmp_path = Path(tmp_name)
    try:
        with os.fdopen(fd, "w", encoding="utf-8", newline="\n") as handle:
            handle.write(content)
            handle.flush()
            os.fsync(handle.fileno())
        os.chmod(tmp_path, 0o644)
        os.replace(tmp_path, target)
    except BaseException:
        tmp_path.unlink(missing_ok=True)
        raise


def main(argv: list[str] | None = None) -> int:
    default_root = Path(__file__).resolve().parents[2]
    parser = argparse.ArgumentParser(
        description="Generate or verify packaging/flatpak/cargo-sources.json from Cargo.lock."
    )
    parser.add_argument(
        "--root",
        type=Path,
        default=default_root,
        help="Repository root containing Cargo.toml and Cargo.lock",
    )
    parser.add_argument(
        "--output",
        type=Path,
        default=None,
        help="Output JSON path (defaults to <root>/packaging/flatpak/cargo-sources.json)",
    )
    parser.add_argument(
        "--check",
        action="store_true",
        help="Verify existing output matches rendered JSON byte-for-byte without writing",
    )
    args = parser.parse_args(argv)

    repo_root = args.root.resolve()
    raw_output = (
        args.output
        if args.output is not None
        else repo_root / "packaging/flatpak/cargo-sources.json"
    )
    try:
        output = _validate_output_path(raw_output, repo_root)
        rendered = render_cargo_sources(repo_root)
    except (OSError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"generate-flatpak-cargo-sources: {error}", file=sys.stderr)
        return 1

    if args.check:
        if not output.is_file():
            print(
                f"generate-flatpak-cargo-sources: missing regular file {output}",
                file=sys.stderr,
            )
            return 1
        actual = output.read_text(encoding="utf-8")
        if actual != rendered:
            print(
                f"generate-flatpak-cargo-sources: {output} is out of date with Cargo.lock; "
                "rerun scripts/release/generate-flatpak-cargo-sources.py",
                file=sys.stderr,
            )
            return 1
        crate_count = (len(json.loads(rendered)) - 1) // 2
        print(f"cargo-sources.json is up to date ({crate_count} crates.io packages).")
        return 0

    try:
        _atomic_write(output, rendered, repo_root)
    except (OSError, ValueError) as error:
        print(f"generate-flatpak-cargo-sources: {error}", file=sys.stderr)
        return 1

    crate_count = (len(json.loads(rendered)) - 1) // 2
    print(f"Wrote {output} ({crate_count} crates.io packages).")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
