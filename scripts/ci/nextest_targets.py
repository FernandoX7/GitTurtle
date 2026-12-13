#!/usr/bin/env python3
"""Fail-closed Cargo nextest target selection for CI archive builds (stdlib only).

Discovers every testable workspace `[lib]`, `[[bin]]`, and `[[test]]` target
via `cargo metadata --no-deps --offline --format-version 1`. On macOS, skips a
`crates/app/tests/*.rs` integration test target ONLY when its source file's
crate-level `#![cfg(...)]` attribute unambiguously restricts compilation to
`target_os = "linux"`. Any missing/symlinked/non-regular/oversized file,
malformed attribute, unknown syntax, or cross-platform `crates/app/tests/*.rs`
target fails closed and is automatically included.
"""

from __future__ import annotations

import argparse
from dataclasses import dataclass
import errno
import json
import os
from pathlib import Path
import re
import stat
import subprocess
import sys

MAX_METADATA_BYTES = 16 * 1024 * 1024
MAX_SOURCE_BYTES = 256 * 1024
MAX_CFG_DEPTH = 64
APP_PACKAGE_NAME = "gitturtle"
APP_TESTS_REL_DIR = ("crates", "app", "tests")
SUPPORTED_TARGET_OS = ("macos", "linux")
LIBRARY_KINDS = ("lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro")

TARGET_NAME_RE = re.compile(r"^[A-Za-z0-9][A-Za-z0-9_-]{0,127}\Z")
ALLOWED_ARG_RE = re.compile(r"^(?:--workspace|--lib|--bins|--tests|--test|[A-Za-z0-9][A-Za-z0-9_-]{0,127})\Z")
CFG_TOKEN_RE = re.compile(
    r"\s*(?:"
    r'(?P<lparen>\()'
    r"|(?P<rparen>\))"
    r"|(?P<comma>,)"
    r"|(?P<eq>=)"
    r'|(?P<str>"(?:\\.|[^"\\])*")'
    r"|(?P<ident>[A-Za-z_][A-Za-z0-9_]*)"
    r")"
)
CHAR_LITERAL_RE = re.compile(
    r"b?'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|[nrt\\'\"0])|[^'\\\n\r])'"
)
RAW_STRING_START_RE = re.compile(r'[bc]?r(#*)"')


class TargetSelectionError(ValueError):
    """Fail-closed error when Cargo metadata or arguments cannot be trusted."""


class _CfgParseError(ValueError):
    """Internal parse failure inside a `#![cfg(...)]` attribute (handled fail-closed)."""


@dataclass(frozen=True)
class TargetRecord:
    package: str
    name: str
    src_path: str
    rel_path: str | None
    required_features: tuple[str, ...] = ()


@dataclass(frozen=True)
class SelectionPlan:
    target_os: str
    libs: tuple[TargetRecord, ...]
    bins: tuple[TargetRecord, ...]
    included_tests: tuple[TargetRecord, ...]
    skipped_tests: tuple[TargetRecord, ...]
    name_collisions: tuple[str, ...]
    required_feature_tests: tuple[str, ...]
    cargo_args: tuple[str, ...]
    disabled_test_collisions: tuple[str, ...] = ()


def detect_target_os(platform: str | None = None) -> str:
    value = sys.platform if platform is None else platform
    if value == "darwin":
        return "macos"
    if value.startswith("linux"):
        return "linux"
    return "other"


def _is_ident_start(ch: str) -> bool:
    return ch == "_" or ch.isidentifier()


def _is_ident_continue(ch: str) -> bool:
    return ("a" + ch).isidentifier()


def _consume_ident_continue(text: str, pos: int) -> int:
    n = len(text)
    while pos < n and _is_ident_continue(text[pos]):
        pos += 1
    return pos


def _scan_quoted_string_end(text: str, quote_pos: int) -> int | None:
    """Scan a double-quoted Rust string at `quote_pos` plus any trailing literal suffix."""
    n = len(text)
    if quote_pos >= n or text[quote_pos] != '"':
        return None
    end = quote_pos + 1
    while end < n:
        if text[end] == "\\":
            end += 2
            continue
        if text[end] == '"':
            return _consume_ident_continue(text, end + 1)
        end += 1
    return None


def _skip_ws_and_comments(text: str, pos: int, *, allow_outer_doc: bool = True) -> int | None:
    """Advance past whitespace, `//` line comments, and nested `/* ... */` block comments.

    When `allow_outer_doc` is False, stops before Rust outer doc comments (`///`
    not followed by `/` and `/**` not followed by `*` or `/`), which begin an
    item and cannot precede crate-level inner attributes. Returns None on an
    unterminated block comment (fail closed).
    """
    n = len(text)
    while pos < n:
        ch = text[pos]
        if ch.isspace():
            pos += 1
            continue
        if ch == "/" and pos + 1 < n:
            nxt = text[pos + 1]
            if nxt == "/":
                if not allow_outer_doc and pos + 2 < n and text[pos + 2] == "/":
                    if pos + 3 >= n or text[pos + 3] != "/":
                        break
                nl = text.find("\n", pos + 2)
                pos = n if nl == -1 else nl + 1
                continue
            if nxt == "*":
                if not allow_outer_doc and pos + 2 < n and text[pos + 2] == "*":
                    if pos + 3 >= n or text[pos + 3] not in ("*", "/"):
                        break
                depth = 1
                pos += 2
                while pos < n and depth > 0:
                    if text.startswith("/*", pos):
                        depth += 1
                        pos += 2
                    elif text.startswith("*/", pos):
                        depth -= 1
                        pos += 2
                    else:
                        pos += 1
                if depth != 0:
                    return None
                continue
        break
    return pos


def _scan_bracketed_body(text: str, open_bracket: int) -> tuple[str, int] | None:
    """Scan `[` ... `]` forward token-by-token, skipping literals and comments.

    Consumes raw strings, byte/C/regular strings, char/byte literals (with any
    trailing literal suffixes), raw identifiers (`r#<ident>`), lifetimes
    (`'<ident>` / `'r#<ident>`), identifiers, and numbers as whole tokens so
    adjacent tokens (such as `r#r"..."`, `'r"..."`, or `"a"r"..."`) can never
    misparse a regular string as a raw string. Replaces comments with spaces so
    adjacent tokens never merge. Returns `(body, next_pos)` or None on
    unterminated/unbalanced/malformed syntax (fail closed).
    """
    n = len(text)
    if open_bracket >= n or text[open_bracket] != "[":
        return None
    pos = open_bracket + 1
    depth = 1
    parts: list[str] = []
    while pos < n and depth > 0:
        ch = text[pos]
        if ch == "/" and pos + 1 < n and text[pos + 1] in ("/", "*"):
            after = _skip_ws_and_comments(text, pos)
            if after is None:
                return None
            parts.append(" ")
            pos = after
            continue
        if ch in ("r", "b", "c"):
            raw_match = RAW_STRING_START_RE.match(text, pos)
            if raw_match:
                closing = '"' + raw_match.group(1)
                end = text.find(closing, raw_match.end())
                if end == -1:
                    return None
                end = _consume_ident_continue(text, end + len(closing))
                parts.append(text[pos:end])
                pos = end
                continue
            if ch in ("b", "c") and pos + 1 < n and text[pos + 1] == '"':
                end = _scan_quoted_string_end(text, pos + 1)
                if end is None:
                    return None
                parts.append(text[pos:end])
                pos = end
                continue
            if ch == "b" and pos + 1 < n and text[pos + 1] == "'":
                char_match = CHAR_LITERAL_RE.match(text, pos)
                if not char_match:
                    return None
                end = _consume_ident_continue(text, char_match.end())
                parts.append(text[pos:end])
                pos = end
                continue
            if ch == "r" and pos + 1 < n and text[pos + 1] == "#":
                if pos + 2 < n and _is_ident_start(text[pos + 2]):
                    end = _consume_ident_continue(text, pos + 3)
                    parts.append(text[pos:end])
                    pos = end
                    continue
                return None
        if ch == '"':
            end = _scan_quoted_string_end(text, pos)
            if end is None:
                return None
            parts.append(text[pos:end])
            pos = end
            continue
        if ch == "'":
            char_match = CHAR_LITERAL_RE.match(text, pos)
            if char_match:
                end = _consume_ident_continue(text, char_match.end())
                parts.append(text[pos:end])
                pos = end
                continue
            if (
                pos + 3 < n
                and text[pos + 1] == "r"
                and text[pos + 2] == "#"
                and _is_ident_start(text[pos + 3])
            ):
                end = _consume_ident_continue(text, pos + 4)
                parts.append(text[pos:end])
                pos = end
                continue
            if pos + 1 < n and _is_ident_start(text[pos + 1]):
                end = _consume_ident_continue(text, pos + 2)
                parts.append(text[pos:end])
                pos = end
                continue
            return None
        if _is_ident_start(ch):
            end = _consume_ident_continue(text, pos + 1)
            parts.append(text[pos:end])
            pos = end
            continue
        if ch.isascii() and ch.isdigit():
            end = _consume_ident_continue(text, pos + 1)
            parts.append(text[pos:end])
            pos = end
            continue
        if ch == "[":
            depth += 1
            parts.append(ch)
            pos += 1
            continue
        if ch == "]":
            depth -= 1
            if depth > 0:
                parts.append(ch)
            pos += 1
            continue
        parts.append(ch)
        pos += 1
    if depth != 0:
        return None
    return "".join(parts), pos


def extract_crate_inner_attributes(source: str) -> list[str] | None:
    """Return every crate-level `#![...]` inner attribute body before the first item.

    Stops immediately upon encountering any non-attribute token (including outer
    attributes `#[...]`, shebangs, `use`, `mod`, `fn`, etc.). Returns None on
    any lexical error so callers fail closed.
    """
    pos = 1 if source.startswith("\ufeff") else 0
    attrs: list[str] = []
    n = len(source)
    while pos < n:
        nxt = _skip_ws_and_comments(source, pos, allow_outer_doc=False)
        if nxt is None:
            return None
        pos = nxt
        if pos >= n or source[pos] != "#":
            break
        after_hash = _skip_ws_and_comments(source, pos + 1, allow_outer_doc=False)
        if after_hash is None:
            return None
        if after_hash >= n or source[after_hash] != "!":
            # Outer attribute `#[...]` or non-inner `#` starts an item.
            break
        after_bang = _skip_ws_and_comments(source, after_hash + 1, allow_outer_doc=False)
        if after_bang is None:
            return None
        if after_bang >= n or source[after_bang] != "[":
            # Shebang or malformed `#!`: stop conservatively.
            break
        scanned = _scan_bracketed_body(source, after_bang)
        if scanned is None:
            return None
        body, pos = scanned
        attrs.append(body)
    return attrs


def _tokenize_cfg(body: str) -> list[tuple[str, str]] | None:
    tokens: list[tuple[str, str]] = []
    pos = 0
    n = len(body)
    while pos < n:
        while pos < n and body[pos].isspace():
            pos += 1
        if pos >= n:
            break
        match = CFG_TOKEN_RE.match(body, pos)
        if not match or match.end() == pos or match.lastgroup is None:
            return None
        kind = match.lastgroup
        tokens.append((kind, match.group(kind)))
        pos = match.end()
    return tokens


def is_linux_only_cfg_attr(attr_body: str) -> bool:
    """Return True ONLY when `attr_body` is `cfg(...)` guaranteed false when target_os != linux.

    Uses sound 3-valued Kleene logic where `target_os = "linux"` is False (`F`),
    every other predicate is Unknown (`U`), empty `all()`/`any()` are
    conservatively `U`, and any syntax/token/depth anomaly fails closed to False
    (include the test).
    """
    tokens = _tokenize_cfg(attr_body)
    if not tokens or len(tokens) < 4:
        return False
    if tokens[0] != ("ident", "cfg") or tokens[1] != ("lparen", "(") or tokens[-1] != ("rparen", ")"):
        return False
    inner = tokens[2:-1]
    idx = 0

    def parse_predicate(depth: int = 0) -> str:
        nonlocal idx
        if depth > MAX_CFG_DEPTH:
            raise _CfgParseError("cfg predicate nesting depth exceeded")
        if idx >= len(inner):
            raise _CfgParseError("unexpected end of cfg predicate")
        kind, val = inner[idx]
        if kind != "ident":
            raise _CfgParseError("expected identifier in cfg predicate")
        idx += 1
        if idx < len(inner) and inner[idx][0] == "lparen":
            if val not in ("all", "any", "not"):
                raise _CfgParseError(f"unsupported cfg combinator {val!r}")
            idx += 1
            args: list[str] = []
            while idx < len(inner) and inner[idx][0] != "rparen":
                args.append(parse_predicate(depth + 1))
                if idx < len(inner) and inner[idx][0] == "comma":
                    idx += 1
                    continue
                break
            if idx >= len(inner) or inner[idx][0] != "rparen":
                raise _CfgParseError("unclosed cfg combinator")
            idx += 1
            if val == "not":
                if len(args) != 1:
                    raise _CfgParseError("not(...) requires exactly one predicate")
                return {"T": "F", "F": "T", "U": "U"}[args[0]]
            if val == "all":
                # Empty `all()` stays Unknown so `not(all())` is never treated as Linux-only.
                if not args:
                    return "U"
                if any(a == "F" for a in args):
                    return "F"
                return "T" if all(a == "T" for a in args) else "U"
            # `any(...)`: empty `any()` stays Unknown so we never treat it as Linux-only.
            if not args:
                return "U"
            if any(a == "T" for a in args):
                return "T"
            return "F" if all(a == "F" for a in args) else "U"
        if idx < len(inner) and inner[idx][0] == "eq":
            idx += 1
            if idx >= len(inner) or inner[idx][0] != "str":
                raise _CfgParseError("expected string literal after '=' in cfg predicate")
            raw_str = inner[idx][1]
            idx += 1
            if val == "target_os" and raw_str == '"linux"':
                return "F"
            return "U"
        return "U"

    try:
        result = parse_predicate()
    except _CfgParseError:
        return False
    if idx != len(inner):
        return False
    return result == "F"


def is_linux_only_source(source: str) -> bool:
    """Return True ONLY if crate-level `#![cfg(...)]` unambiguously restricts to Linux."""
    attrs = extract_crate_inner_attributes(source)
    if attrs is None:
        return False
    return any(is_linux_only_cfg_attr(attr) for attr in attrs)


def _relative_in_workspace(workspace_root: Path, src_path: Path) -> Path | None:
    for root in (workspace_root, workspace_root.resolve()):
        try:
            rel = src_path.relative_to(root)
        except ValueError:
            continue
        if ".." not in rel.parts:
            return rel
    return None


def _read_regular_app_test_source(workspace_root: Path, src_path: Path) -> tuple[str | None, str | None]:
    """Read a direct `crates/app/tests/*.rs` regular file without following any symlink.

    Returns `(source_text, posix_rel_path)` when eligible and readable, or
    `(None, rel_path_or_none)` on any refusal so callers fail closed.
    """
    rel = _relative_in_workspace(workspace_root, src_path)
    if rel is None:
        return None, None
    rel_posix = rel.as_posix()
    if rel.parts[:-1] != APP_TESTS_REL_DIR or rel.suffix != ".rs":
        return None, rel_posix
    # Refuse symlinks on every component below workspace_root.
    current = workspace_root
    for part in rel.parts[:-1]:
        current = current / part
        try:
            st = os.lstat(current)
        except OSError:
            return None, rel_posix
        if not stat.S_ISDIR(st.st_mode):
            return None, rel_posix
    target_file = current / rel.parts[-1]
    flags = os.O_RDONLY | getattr(os, "O_NOFOLLOW", 0) | getattr(os, "O_NONBLOCK", 0)
    try:
        fd = os.open(target_file, flags)
    except OSError:
        return None, rel_posix
    try:
        st = os.fstat(fd)
        if not stat.S_ISREG(st.st_mode) or st.st_size > MAX_SOURCE_BYTES:
            return None, rel_posix
        chunks: list[bytes] = []
        total = 0
        while True:
            chunk = os.read(fd, min(65536, MAX_SOURCE_BYTES + 1 - total))
            if not chunk:
                break
            chunks.append(chunk)
            total += len(chunk)
            if total > MAX_SOURCE_BYTES:
                return None, rel_posix
    except OSError:
        return None, rel_posix
    finally:
        os.close(fd)
    try:
        return b"".join(chunks).decode("utf-8"), rel_posix
    except UnicodeDecodeError:
        return None, rel_posix


def load_metadata(manifest_path: Path | None = None, *, cwd: Path | None = None) -> dict:
    command = ["cargo", "metadata", "--no-deps", "--offline", "--format-version", "1"]
    if manifest_path is not None:
        command += ["--manifest-path", str(manifest_path)]
    try:
        proc = subprocess.run(command, cwd=cwd, capture_output=True, timeout=60, check=True)
    except (OSError, subprocess.SubprocessError) as error:
        raise TargetSelectionError(f"cargo metadata failed: {type(error).__name__}") from None
    if len(proc.stdout) > MAX_METADATA_BYTES:
        raise TargetSelectionError("cargo metadata output exceeded byte limit")
    try:
        data = json.loads(proc.stdout.decode("utf-8"))
    except (UnicodeDecodeError, ValueError):
        raise TargetSelectionError("cargo metadata returned invalid JSON") from None
    if not isinstance(data, dict) or not isinstance(data.get("packages"), list):
        raise TargetSelectionError("cargo metadata missing packages list")
    return data


def _validate_target_name(name: object) -> str:
    if not isinstance(name, str) or not TARGET_NAME_RE.fullmatch(name):
        raise TargetSelectionError(f"invalid Cargo target name: {name!r}")
    return name


def select_targets(metadata: dict, *, target_os: str) -> SelectionPlan:
    raw_root = metadata.get("workspace_root")
    if not isinstance(raw_root, str) or not raw_root:
        raise TargetSelectionError("cargo metadata missing workspace_root")
    workspace_root = Path(raw_root)
    raw_members = metadata.get("workspace_members")
    member_ids = set(raw_members) if isinstance(raw_members, list) else None
    libs: list[TargetRecord] = []
    bins: list[TargetRecord] = []
    included_tests: list[TargetRecord] = []
    skipped_tests: list[TargetRecord] = []
    disabled_tests: list[TargetRecord] = []

    for pkg in sorted(metadata["packages"], key=lambda item: (str(item.get("name", "")), str(item.get("id", "")))):
        if not isinstance(pkg, dict):
            raise TargetSelectionError("malformed package entry in cargo metadata")
        if member_ids is not None and pkg.get("id") not in member_ids:
            continue
        pkg_name = _validate_target_name(pkg.get("name"))
        targets = pkg.get("targets")
        if not isinstance(targets, list):
            raise TargetSelectionError(f"package {pkg_name} missing targets list")
        for target in sorted(targets, key=lambda item: (str(item.get("name", "")), str(item.get("src_path", "")))):
            if not isinstance(target, dict):
                raise TargetSelectionError(f"malformed target entry in {pkg_name}")
            kinds = target.get("kind")
            if not isinstance(kinds, list):
                continue
            src_path = target.get("src_path")
            if not isinstance(src_path, str) or not src_path:
                raise TargetSelectionError(f"target in {pkg_name} missing src_path")
            rel = _relative_in_workspace(workspace_root, Path(src_path))
            rel_posix = rel.as_posix() if rel is not None else None
            raw_test = target.get("test", True)
            if not isinstance(raw_test, bool):
                raise TargetSelectionError(f"malformed test flag in {pkg_name}")
            raw_req = target.get("required-features")
            if raw_req is None:
                req_features: tuple[str, ...] = ()
            elif isinstance(raw_req, list) and all(isinstance(item, str) for item in raw_req):
                req_features = tuple(raw_req)
            else:
                raise TargetSelectionError(f"malformed required-features in {pkg_name}")
            if any(kind in LIBRARY_KINDS for kind in kinds) and raw_test:
                name = _validate_target_name(target.get("name"))
                libs.append(TargetRecord(package=pkg_name, name=name, src_path=src_path, rel_path=rel_posix))
            elif "bin" in kinds and raw_test:
                name = _validate_target_name(target.get("name"))
                bins.append(TargetRecord(package=pkg_name, name=name, src_path=src_path, rel_path=rel_posix))
            elif "test" in kinds:
                name = _validate_target_name(target.get("name"))
                record = TargetRecord(
                    package=pkg_name,
                    name=name,
                    src_path=src_path,
                    rel_path=rel_posix,
                    required_features=req_features,
                )
                if not raw_test:
                    disabled_tests.append(record)
                    continue
                if target_os == "macos" and pkg_name == APP_PACKAGE_NAME:
                    source, checked_rel = _read_regular_app_test_source(workspace_root, Path(src_path))
                    if source is not None and is_linux_only_source(source):
                        skipped_tests.append(
                            TargetRecord(
                                package=pkg_name,
                                name=name,
                                src_path=src_path,
                                rel_path=checked_rel,
                                required_features=req_features,
                            )
                        )
                        continue
                included_tests.append(record)

    if not libs and not bins:
        raise TargetSelectionError("workspace metadata contained no testable [lib] or [[bin]] targets")

    included_names = sorted({item.name for item in included_tests})
    included_name_set = set(included_names)
    skipped_names = {item.name for item in skipped_tests}
    collisions = tuple(sorted(skipped_names.intersection(included_name_set)))
    # Cargo resolves `--workspace --test <name>` across every package, including
    # colliding skipped or `test = false` targets; fall back to `--tests` if any
    # selected name matches a target with `required-features` or `test = false`.
    required_feature_tests = tuple(
        f"{item.package}::{item.name}"
        for item in (
            *included_tests,
            *(t for t in skipped_tests if t.name in included_name_set),
            *(t for t in disabled_tests if t.name in included_name_set),
        )
        if item.required_features
    )
    disabled_test_collisions = tuple(
        f"{item.package}::{item.name}" for item in disabled_tests if item.name in included_name_set
    )

    args: list[str] = ["--workspace"]
    if libs:
        args.append("--lib")
    if bins:
        args.append("--bins")
    if skipped_tests and not required_feature_tests and not disabled_test_collisions:
        for name in included_names:
            args.extend(["--test", name])
    else:
        args.append("--tests")

    for arg in args:
        if not ALLOWED_ARG_RE.fullmatch(arg):
            raise TargetSelectionError(f"emitted disallowed Cargo argument: {arg!r}")

    return SelectionPlan(
        target_os=target_os,
        libs=tuple(libs),
        bins=tuple(bins),
        included_tests=tuple(included_tests),
        skipped_tests=tuple(skipped_tests),
        name_collisions=collisions,
        required_feature_tests=required_feature_tests,
        cargo_args=tuple(args),
        disabled_test_collisions=disabled_test_collisions,
    )


def write_args_file(path: Path, args: tuple[str, ...]) -> None:
    for arg in args:
        if not ALLOWED_ARG_RE.fullmatch(arg):
            raise TargetSelectionError(f"refusing to write disallowed Cargo argument: {arg!r}")
    parent = path.parent
    parent.mkdir(parents=True, exist_ok=True)
    parent_flags = os.O_RDONLY | os.O_DIRECTORY | getattr(os, "O_NOFOLLOW", 0)
    try:
        dir_fd = os.open(parent, parent_flags)
    except OSError as error:
        code = errno.errorcode.get(error.errno, str(error.errno))
        raise TargetSelectionError(f"args-file parent is not a safe directory: {code}") from None
    name = path.name
    if not name or name in (".", "..") or "/" in name or "\\" in name:
        os.close(dir_fd)
        raise TargetSelectionError("invalid args-file filename")
    temporary = f".{name}.{os.getpid()}.partial"
    payload = ("\n".join(args) + "\n").encode("ascii")
    try:
        try:
            existing = os.lstat(name, dir_fd=dir_fd)
            if stat.S_ISLNK(existing.st_mode) or stat.S_ISDIR(existing.st_mode):
                raise TargetSelectionError("refusing symlink or directory as args-file target")
        except FileNotFoundError:
            pass
        try:
            os.unlink(temporary, dir_fd=dir_fd)
        except FileNotFoundError:
            pass
        flags = os.O_WRONLY | os.O_CREAT | os.O_EXCL | getattr(os, "O_NOFOLLOW", 0)
        fd = os.open(temporary, flags, 0o644, dir_fd=dir_fd)
        try:
            with os.fdopen(fd, "wb") as stream:
                stream.write(payload)
        except BaseException:
            try:
                os.unlink(temporary, dir_fd=dir_fd)
            except OSError:
                pass
            raise
        os.replace(temporary, name, src_dir_fd=dir_fd, dst_dir_fd=dir_fd)
    finally:
        os.close(dir_fd)


def format_audit_report(plan: SelectionPlan) -> str:
    lines = [
        f"nextest-targets: target_os={plan.target_os} libs={len(plan.libs)} bins={len(plan.bins)} "
        f"included_tests={len(plan.included_tests)} skipped_linux_only_tests={len(plan.skipped_tests)}",
        "nextest-targets: included [lib] targets: "
        + (", ".join(f"{item.package}::{item.name}" for item in plan.libs) or "(none)"),
        "nextest-targets: included [[bin]] targets: "
        + (", ".join(f"{item.package}::{item.name}" for item in plan.bins) or "(none)"),
        "nextest-targets: included [[test]] targets: "
        + (", ".join(f"{item.package}::{item.name}" for item in plan.included_tests) or "(none)"),
        "nextest-targets: skipped Linux-only [[test]] targets: "
        + (
            ", ".join(
                f"{item.package}::{item.name} ({item.rel_path or 'unknown'})" for item in plan.skipped_tests
            )
            or "(none)"
        ),
    ]
    if plan.required_feature_tests and plan.skipped_tests:
        lines.append(
            "nextest-targets: warning: selected [[test]] target(s) declare required-features; falling back to --tests "
            "(fail-closed): " + ", ".join(plan.required_feature_tests)
        )
    if plan.disabled_test_collisions and plan.skipped_tests:
        lines.append(
            "nextest-targets: warning: test = false [[test]] target(s) collide with included names; falling back to --tests "
            "(fail-closed): " + ", ".join(plan.disabled_test_collisions)
        )
    if plan.name_collisions:
        lines.append(
            "nextest-targets: warning: skipped test name(s) also exist in included crates and will still compile "
            "(fail-closed): " + ", ".join(plan.name_collisions)
        )
    lines.append("nextest-targets: cargo args: " + " ".join(plan.cargo_args))
    return "\n".join(lines)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--target-os",
        choices=SUPPORTED_TARGET_OS,
        default=None,
        help="target OS for archive build (default: auto-detect from host platform)",
    )
    parser.add_argument(
        "--manifest-path",
        type=Path,
        default=None,
        help="optional path to workspace Cargo.toml",
    )
    parser.add_argument(
        "--args-file",
        type=Path,
        default=None,
        help="write one validated Cargo target flag per line to this file",
    )
    args = parser.parse_args(argv)
    target_os = args.target_os or detect_target_os()
    try:
        metadata = load_metadata(args.manifest_path)
        plan = select_targets(metadata, target_os=target_os)
        if args.args_file is not None:
            write_args_file(args.args_file, plan.cargo_args)
    except (TargetSelectionError, OSError) as error:
        print(f"error: {error}", file=sys.stderr)
        return 1
    print(format_audit_report(plan))
    return 0


if __name__ == "__main__":
    sys.exit(main())
