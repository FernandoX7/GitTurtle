#!/usr/bin/env python3
"""Fast build-free architectural fitness linter for GitTurtle invariants.

Checks crate-level, Rust, CI, and tooling boundaries in <0.2 s without Cargo:
1. All 19 workspace crates declare required safety attributes (`forbid`/`deny`
   `unsafe_code`, `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`) and
   inherit `[workspace.package]` + `[lints] workspace = true`.
2. Root `Cargo.toml` preserves CI cache & panic-isolation profile invariants.
3. Production `Command::new("git")` calls live only in `crates/git-core`
   centralized passive (`lib.rs`) and write (`work.rs`) builders.
4. `crates/preview/src/` production code never touches `std::fs`, `std::net`,
   `gpui`, `File::open`/`create`, `OpenOptions`, or `Command::new`; keeps
   `unsafe` confined to explicit FFI allowlist files; and forbids `unsafe_code`
   in confined helper decoders.
5. Headless pure crates (`theme`, `diff-model`, `prefs`, `git-core`) enforce
   dependency and I/O purity; `crates/updater` keeps `UpdaterError: Copy` and
   confines `curl` to `transport.rs`.
6. Production UI `fn render(` bodies never perform blocking I/O, process spawns,
   or `std::thread::sleep`; UI crates guard macOS-specific copy behind
   `cfg(target_os = "macos")`; production code never uses `.partial_cmp().unwrap()`.
7. Zero `retries` attributes on `#[gpui::test]` / `#[gpui_kit::test]`, and no
   non-2.0 `set_scale_factor(...)` clobbered by a subsequent `simulate_resize(...)`
   (direct or inside a `for`/`while`/`loop` without re-applying scale afterward).
8. Third-party GitHub Actions are pinned to 40-hex commit SHAs.
9. Core automation Python scripts (`scripts/dev/`, `scripts/ci/`, `scripts/gate.py`,
   `scripts/check-*.py`) remain strictly Python stdlib-only.
"""
from __future__ import annotations

import argparse
import ast
from dataclasses import dataclass
from pathlib import Path
import re
import sys
import tomllib

_DEV_DIR = Path(__file__).resolve().parent
if str(_DEV_DIR) not in sys.path:
    sys.path.insert(0, str(_DEV_DIR))
import sync_adapters  # noqa: E402

WORKSPACE_CRATE_SAFETY: tuple[tuple[str, str, str | None], ...] = (
    ("crates/git-core", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/theme", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/diff-model", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/github", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/prefs", "src/lib.rs", '#![cfg_attr(not(any(test, feature = "test-support")), forbid(unsafe_code))]'),
    ("crates/updater", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/diff-ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/github-ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/history-ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/preview-ui", "src/lib.rs", "#![deny(unsafe_code)]"),
    ("crates/projects-ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/recovery-ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/settings-ui", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/updater-ui", "src/lib.rs", "#![deny(unsafe_code)]"),
    ("crates/worker", "src/lib.rs", "#![forbid(unsafe_code)]"),
    ("crates/preview", "src/lib.rs", None),
    ("crates/helper", "src/lib.rs", None),
    ("crates/app", "src/main.rs", None),
)
KNOWN_WORKSPACE_CRATES = frozenset(crate_rel for crate_rel, _, _ in WORKSPACE_CRATE_SAFETY)

ALLOWED_GIT_COMMAND_FILES = frozenset({
    "crates/git-core/src/lib.rs",
    "crates/git-core/src/work.rs",
})
UI_CRATES = frozenset({
    "ui",
    "diff-ui",
    "preview-ui",
    "github-ui",
    "settings-ui",
    "updater-ui",
    "projects-ui",
    "recovery-ui",
    "history-ui",
    "app",
})
PREVIEW_FORBID_UNSAFE_FILES = (
    "crates/preview/src/avif.rs",
    "crates/preview/src/image_helper.rs",
    "crates/preview/src/jpeg2000_hayro.rs",
    "crates/preview/src/mesh_helper.rs",
    "crates/preview/src/pdf_helper.rs",
)
PREVIEW_UNSAFE_ALLOWLIST = frozenset({
    "crates/preview/src/dav1d_dlopen.rs",
    "crates/preview/src/native.rs",
    "crates/preview/src/native/pdf_text.rs",
    "crates/preview/src/model3d/glb/compression.rs",
})
HEADLESS_PURE_CRATES = frozenset({"theme", "diff-model", "prefs"})

GIT_COMMAND_RE = re.compile(r'\b(?:std::process::)?Command::new\(\s*"git"\s*\)')
CURL_COMMAND_RE = re.compile(r'\b(?:std::process::)?Command::new\(\s*"curl"\s*\)')
HEADLESS_FORBIDDEN_RE = re.compile(r"\b(?:std::net\b|(?:std::process::)?Command::new\s*\()")
PARTIAL_CMP_START_RE = re.compile(r"\.partial_cmp\s*\(")
UNWRAP_OR_EXPECT_RE = re.compile(r"\s*\.\s*(?:unwrap|expect)\s*\(")
GPUI_TEST_RETRIES_RE = re.compile(r"#\s*\[\s*(?:::)?(?:gpui|gpui_kit)::test\s*\([^]]*\bretries\b[^]]*\)\s*\]")
SET_SCALE_FACTOR_RE = re.compile(r"\.set_scale_factor\s*\(")
SIMULATE_RESIZE_RE = re.compile(r"\.simulate_resize\s*\(")
SCALE_SPLIT_TOKEN_RE = re.compile(r"[()\[\]{};]")
LOOP_START_RE = re.compile(r"(?:'[A-Za-z_][A-Za-z0-9_]*\s*:\s*)?(?:for|while|loop)\b")
HEADER_EXPR_CONTROL_RE = re.compile(r"(?:'[A-Za-z_][A-Za-z0-9_]*\s*:\s*)?(?:for|while)\b|if\b|match\b")
HEADER_BLOCK_PREFIX_RE = re.compile(r"(?:\b(?:in|if|while|match)|[=(,+\-*/&|!<>])$")
SCALE_TWO_RE = re.compile(r"^\s*2(?:\.0*)?(?:_?f32)?\s*$")
PURE_SETUP_RE = re.compile(r"^\s*(?:let\b|const\b)")
APPLY_TEXT_OR_SETTINGS_RE = re.compile(
    r"\b(?:apply_text_sizes|sync_text_sizes|store_text_sizes|set_reduce_motion|set_more_contrast)\s*\("
)
STMT_ITEM_START_RE = re.compile(
    r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:const\s+)?"
    r"(?:fn|struct|enum|union|trait|impl|mod|type|macro_rules!|extern)\b"
)
STMT_CONTROL_START_RE = re.compile(
    r"^\s*(?:(?:'[A-Za-z_][A-Za-z0-9_]*\s*:\s*)?(?:for|while|loop)\b"
    r"|if\b|match\b|\{|unsafe\s*\{|async\s*(?:move\s*)?\{)"
)
SYNC_UPDATE_CALL_RE = re.compile(r"\.(?:update|update_window|update_in|update_entity)\s*\($")
UNSAFE_KW_RE = re.compile(r"\bunsafe\b")
MACOS_COPY_LITERAL_RE = re.compile(
    r'"(?:\\.|[^"\\])*(?:this Mac|Keychain|Finder|Cmd\+|Command\+|Command-)(?:\\.|[^"\\])*"'
)
IF_CFG_START_RE = re.compile(r"\bif\s+cfg!\s*\(")
ELSE_BLOCK_RE = re.compile(r"\s*else\s*\{")
GH_ACTION_USES_RE = re.compile(r"^\s*-?\s*uses:\s*([^\s#]+)")
GH_SHA_PIN_RE = re.compile(r"@[0-9a-f]{40}$")
UPDATER_COPY_DERIVE_RE = re.compile(
    r"#\s*\[\s*derive\s*\([^]]*\bCopy\b[^]]*\)\s*\](?:\s*#\[[^\]]*\])*\s*pub\s+enum\s+UpdaterError\b"
)
GIT_COMMAND_FN_RE = re.compile(r"\bfn\s+git_command\s*(?:<[^>]*>)?\s*\(")
PASSIVE_USER_CONFIG_FN_RE = re.compile(r"\bfn\s+passive_user_config_command\s*(?:<[^>]*>)?\s*\(")
REPORTED_FN_RE = re.compile(r"\bfn\s+reported\s*(?:<[^>]*>)?\s*\(")
REPORTED_REDACTED_FN_RE = re.compile(r"\bfn\s+reported_redacted\s*(?:<[^>]*>)?\s*\(")
GIT_NO_LAZY_FETCH_ENV_RE = re.compile(r'\.env\s*\(\s*"GIT_NO_LAZY_FETCH"\s*,\s*"1"\s*\)')
GIT_OPTIONAL_LOCKS_ENV_RE = re.compile(r'\.env\s*\(\s*"GIT_OPTIONAL_LOCKS"\s*,\s*"0"\s*\)')
DENY_UNKNOWN_FIELDS_RE = re.compile(r"#\s*\[\s*serde\s*\([^]]*\bdeny_unknown_fields\b[^]]*\)\s*\]")
STORED_CUSTOM_THEME_RE = re.compile(r"(?:pub(?:\([^)]*\))?\s+)?struct\s+StoredCustomTheme\b")
ROOT_AGENTS_STRICT_MAX_BYTES = 2048
AGENTS_TEST_REF_RE = re.compile(r"::tests::")
PREVIEW_FORBIDDEN_RE = re.compile(
    r"\b(?:std::fs\b|std::net\b|gpui(?:_kit|_base|_component|_pre)?::"
    r"|use\s+gpui(?:_kit|_base|_component|_pre)?\b"
    r"|File::(?:open|create|create_new)\s*\("
    r"|OpenOptions::new\s*\("
    r"|(?:std::process::)?Command::new\s*\()"
)
RENDER_FN_RE = re.compile(r"\bfn\s+render\s*(?:<[^>]*>)?\s*\(")
RENDER_BLOCKING_RE = re.compile(
    r"\b(?:std::fs::(?:write|read|read_to_string|create_dir|create_dir_all"
    r"|remove_file|remove_dir|remove_dir_all|rename|copy|metadata|symlink_metadata"
    r"|read_dir|OpenOptions|File)\b"
    r"|(?:std::process::)?Command::new\s*\("
    r"|std::thread::sleep\s*\()"
)
MODEL3D_UNCONFINED_RE = re.compile(
    r"\b(?:model3d::decode_geometry|decode_ufbx_triangles|decode_meshopt_job|decode_glb_geometry_with_meshopt)\s*\("
)
CFG_TEST_RE = re.compile(r"#\s*\[\s*cfg\s*\(([^]]*)\)\s*\]")
PATH_ATTR_RE = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]+)"\s*\]')
MOD_DECL_RE = re.compile(r"(?m)^[ \t]*(?:pub(?:\([^)]*\))?\s+)?mod\s+([A-Za-z_][A-Za-z0-9_]*)\s*;")
MOD_SEMI_FAST_RE = re.compile(r"\bmod\s+[A-Za-z_][A-Za-z0-9_]*\s*;")

# C-speed Rust lexer for comments, raw strings, string literals, and char/byte literals.
RUST_TOKEN_RE = re.compile(
    r"(?P<line_comment>//[^\n]*)"
    r"|(?P<block_comment>/\*)"
    r'|(?P<raw_string>\bb?r(?P<hashes>#*)".*?"(?P=hashes))'
    r'|(?P<string>"(?:\\.|[^"\\])*")'
    r"|(?P<char>'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F_]+\}|.)|[^'\\\n])')",
    re.DOTALL,
)
BRACE_OR_SEMI_RE = re.compile(r"[{};]")
CFG_SPAN_TOKEN_RE = re.compile(r"->|=>|<=|>=|<<|[{}\[\]();,<>]")
PUB_VIS_RE = re.compile(r"pub(?:\s*\([^)]*\))?\s+")
IDENT_RE = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
ITEM_OR_STMT_KEYWORDS = frozenset({
    "fn",
    "struct",
    "enum",
    "union",
    "trait",
    "impl",
    "mod",
    "type",
    "const",
    "static",
    "use",
    "extern",
    "async",
    "unsafe",
    "default",
    "macro_rules",
    "let",
    "return",
    "break",
    "continue",
    "while",
    "for",
    "loop",
    "if",
    "match",
})
NEWLINE_PRESERVE_RE = re.compile(r"[^\n]")


@dataclass(frozen=True)
class Violation:
    path: str
    line: int
    rule: str
    message: str

    def format(self) -> str:
        return f"{self.path}:{self.line}: [{self.rule}] {self.message}"


CFG_TOKEN_RE = re.compile(r'\s*(?:(?P<lparen>\()|(?P<rparen>\))|(?P<comma>,)|(?P<eq>=)|(?P<str>"(?:\\.|[^"\\])*")|(?P<ident>[A-Za-z_][A-Za-z0-9_]*))')


def _eval_cfg_expr(expr: str, known: dict[tuple[str, str | None], str]) -> str:
    """Evaluate a Rust cfg(...) expression in 3-valued logic (T/F/U) given known predicates."""
    expr = expr.strip()
    tokens: list[tuple[str, str]] = []
    pos = 0
    while pos < len(expr):
        match = CFG_TOKEN_RE.match(expr, pos)
        if not match or match.end() == pos:
            return "U"
        kind = match.lastgroup
        if kind is not None:
            tokens.append((kind, match.group(kind)))
        pos = match.end()
    idx = 0

    def parse_expr() -> str:
        nonlocal idx
        if idx >= len(tokens):
            return "U"
        kind, val = tokens[idx]
        if kind != "ident":
            idx += 1
            return "U"
        idx += 1
        if idx < len(tokens) and tokens[idx][0] == "lparen":
            idx += 1
            args: list[str] = []
            while idx < len(tokens) and tokens[idx][0] != "rparen":
                args.append(parse_expr())
                if idx < len(tokens) and tokens[idx][0] == "comma":
                    idx += 1
            if idx < len(tokens) and tokens[idx][0] == "rparen":
                idx += 1
            if val == "not":
                inner = args[0] if args else "U"
                return {"T": "F", "F": "T", "U": "U"}[inner]
            if val == "all":
                if any(a == "F" for a in args):
                    return "F"
                return "T" if all(a == "T" for a in args) else "U"
            if val == "any":
                if any(a == "T" for a in args):
                    return "T"
                return "F" if args and all(a == "F" for a in args) else "U"
            return "U"
        if idx < len(tokens) and tokens[idx][0] == "eq":
            idx += 1
            rhs = ""
            if idx < len(tokens) and tokens[idx][0] in ("str", "ident"):
                rhs = tokens[idx][1].strip('"')
                idx += 1
            return known.get((val, rhs), "U")
        return known.get((val, None), "U")

    return parse_expr()


def _eval_cfg_without_test(expr: str) -> str:
    """Evaluate a Rust cfg(...) expression in 3-valued logic (T/F/U) assuming
    `test` and `feature = "test-support"` are both false and all other
    predicates are unknown.
    """
    return _eval_cfg_expr(expr, {("test", None): "F", ("feature", "test-support"): "F"})


def _is_test_cfg(expr: str) -> bool:
    """Return True only when a #[cfg(...)] expression cannot evaluate to true
    in production builds (where `test` and `feature = "test-support"` are false).
    """
    return _eval_cfg_without_test(expr) == "F"


def _is_macos_only_cfg(expr: str) -> bool:
    """Return True only when a cfg(...) expression requires target_os = "macos"."""
    return _eval_cfg_expr(expr, {("target_os", "macos"): "F"}) == "F"


def _is_macos_else_cfg(expr: str) -> bool:
    """Return True only when the `else` branch of `if cfg!(expr)` requires target_os = "macos"."""
    return _is_macos_only_cfg(f"not({expr})")


def _skip_outer_attrs(no_strings: str, cursor: int) -> int:
    """Advance past whitespace and chained outer `#[...]` attributes."""
    n = len(no_strings)
    while cursor < n:
        while cursor < n and no_strings[cursor].isspace():
            cursor += 1
        if cursor < n and no_strings[cursor] == "#":
            bracket = no_strings.find("[", cursor)
            if bracket == -1:
                break
            depth = 1
            cursor = bracket + 1
            while cursor < n and depth > 0:
                c = no_strings[cursor]
                if c == "[":
                    depth += 1
                elif c == "]":
                    depth -= 1
                cursor += 1
            continue
        break
    return cursor


def _cfg_item_end(no_strings: str, cursor: int) -> int:
    """Return the end offset of the Rust item, statement, field, variant, or expression at `cursor`.

    Tracks balanced `()`, `[]`, `{}`, and generic `<...>` delimiters so a `#[cfg(...)]`
    on a struct field, enum variant, match arm, or array element never crosses an enclosing
    `}`, `)`, or `]` into unrelated sibling code.
    """
    n = len(no_strings)
    cursor = _skip_outer_attrs(no_strings, cursor)
    if cursor >= n:
        return n

    probe = cursor
    pub_match = PUB_VIS_RE.match(no_strings, probe)
    if pub_match:
        probe = pub_match.end()
    ident_match = IDENT_RE.match(no_strings, probe)
    comma_terminates = not (ident_match and ident_match.group(0) in ITEM_OR_STMT_KEYWORDS)

    brace_depth = 0
    paren_depth = 0
    bracket_depth = 0
    angle_depth = 0
    saw_brace = False
    for sym in CFG_SPAN_TOKEN_RE.finditer(no_strings, cursor):
        tok = sym.group(0)
        if tok in ("->", "=>", "<=", ">=", "<<"):
            continue
        if tok == "{":
            brace_depth += 1
            saw_brace = True
        elif tok == "}":
            if brace_depth > 0:
                brace_depth -= 1
                if saw_brace and brace_depth == 0 and paren_depth == 0 and bracket_depth == 0:
                    tail = sym.end()
                    while tail < n and no_strings[tail].isspace():
                        tail += 1
                    if tail < n:
                        if comma_terminates and (
                            no_strings.startswith("=>", tail)
                            or (no_strings.startswith("if", tail) and (tail + 2 == n or not (no_strings[tail + 2].isalnum() or no_strings[tail + 2] == "_")))
                        ):
                            continue
                        if no_strings.startswith("else", tail) and (
                            tail + 4 == n or not (no_strings[tail + 4].isalnum() or no_strings[tail + 4] == "_")
                        ):
                            continue
                        if no_strings[tail] == ".":
                            continue
                    return sym.end()
            else:
                return sym.start()
        elif tok == "(":
            paren_depth += 1
        elif tok == ")":
            if paren_depth > 0:
                paren_depth -= 1
            else:
                return sym.start()
        elif tok == "[":
            bracket_depth += 1
        elif tok == "]":
            if bracket_depth > 0:
                bracket_depth -= 1
            else:
                return sym.start()
        elif tok == "<":
            if sym.start() > 0 and (no_strings[sym.start() - 1].isalnum() or no_strings[sym.start() - 1] in "_:"):
                angle_depth += 1
        elif tok == ">":
            if angle_depth > 0:
                angle_depth -= 1
        elif tok == ";" and brace_depth == 0 and paren_depth == 0 and bracket_depth == 0:
            return sym.end()
        elif tok == "," and comma_terminates and brace_depth == 0 and paren_depth == 0 and bracket_depth == 0 and angle_depth == 0:
            return sym.end()
    return n


def _match_balanced_block(no_strings: str, brace_start: int) -> int:
    """Return end offset right after the `}` matching the `{` at `brace_start`."""
    n = len(no_strings)
    depth = 0
    for sym in BRACE_OR_SEMI_RE.finditer(no_strings, brace_start):
        ch = sym.group(0)
        if ch == "{":
            depth += 1
        elif ch == "}":
            depth -= 1
            if depth == 0:
                return sym.end()
    return n


def _macos_guarded_spans(with_strings: str, no_strings: str) -> list[tuple[int, int]]:
    """Return spans guarded by #[cfg(...target_os = "macos"...)] or `if cfg!(...)` (then or else)."""
    spans: list[tuple[int, int]] = []
    n = len(no_strings)
    pos = 0
    while pos < n:
        match = CFG_TEST_RE.search(with_strings, pos)
        if not match:
            break
        if no_strings[match.start()] != "#" or not _is_macos_only_cfg(match.group(1)):
            pos = match.end()
            continue
        end = _cfg_item_end(no_strings, match.end())
        spans.append((match.start(), end))
        pos = max(end, match.end())

    for match in IF_CFG_START_RE.finditer(with_strings):
        if not no_strings.startswith("if", match.start()):
            continue
        paren_open = match.end() - 1
        depth = 1
        cursor = paren_open + 1
        while cursor < n and depth > 0:
            ch = no_strings[cursor]
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
            cursor += 1
        if depth != 0:
            continue
        expr = with_strings[paren_open + 1 : cursor - 1]
        while cursor < n and no_strings[cursor].isspace():
            cursor += 1
        if cursor >= n or no_strings[cursor] != "{":
            continue
        then_end = _match_balanced_block(no_strings, cursor)
        if _is_macos_only_cfg(expr):
            spans.append((cursor, then_end))
        elif _is_macos_else_cfg(expr):
            else_match = ELSE_BLOCK_RE.match(no_strings, then_end)
            if else_match:
                else_start = else_match.end() - 1
                else_end = _match_balanced_block(no_strings, else_start)
                spans.append((else_start, else_end))
    return spans


def _find_partial_cmp_panics(no_strings: str) -> list[int]:
    """Return byte offsets of `.partial_cmp(...).unwrap(` or `.expect(` calls (handling nested parens)."""
    hits: list[int] = []
    n = len(no_strings)
    for match in PARTIAL_CMP_START_RE.finditer(no_strings):
        depth = 1
        cursor = match.end()
        while cursor < n and depth > 0:
            ch = no_strings[cursor]
            if ch == "(":
                depth += 1
            elif ch == ")":
                depth -= 1
            cursor += 1
        if depth == 0 and UNWRAP_OR_EXPECT_RE.match(no_strings, cursor):
            hits.append(match.start())
    return hits


def _extract_paren_arg(no_strings: str, open_paren_end: int) -> tuple[str, int] | None:
    depth = 1
    cursor = open_paren_end
    n = len(no_strings)
    while cursor < n and depth > 0:
        ch = no_strings[cursor]
        if ch == "(":
            depth += 1
        elif ch == ")":
            depth -= 1
        cursor += 1
    if depth != 0:
        return None
    return no_strings[open_paren_end : cursor - 1], cursor


def _mask_deferred_closures(stmt: str) -> str:
    """Blank closure bodies that are not direct arguments of synchronous `.update*(...)` calls."""
    chars = list(stmt)
    n = len(stmt)
    i = 0
    while i < n:
        if stmt[i] == "|":
            is_zero_arg = i + 1 < n and stmt[i + 1] == "|"
            if is_zero_arg and i > 0 and stmt[i - 1] == "|":
                i += 1
                continue
            prev = stmt[:i].rstrip()
            for kw in ("move", "async"):
                if prev.endswith(kw) and (
                    len(prev) == len(kw)
                    or not (prev[-len(kw) - 1].isalnum() or prev[-len(kw) - 1] == "_")
                ):
                    prev = prev[: -len(kw)].rstrip()
            starts_deferred = (
                prev.endswith("=")
                or prev.endswith("[")
                or prev.endswith(",")
                or (prev.endswith("(") and not SYNC_UPDATE_CALL_RE.search(prev))
            )
            if starts_deferred:
                end_params = i + 1 if is_zero_arg else stmt.find("|", i + 1)
                if end_params != -1 and "\n" not in stmt[i:end_params]:
                    body = end_params + 1
                    while body < n and stmt[body].isspace():
                        body += 1
                    if stmt.startswith("->", body):
                        brace = stmt.find("{", body)
                        if brace != -1:
                            body = brace
                    if body < n and stmt[body] == "{":
                        body_end = _match_balanced_block(stmt, body)
                    else:
                        p = b = c = 0
                        body_end = body
                        while body_end < n:
                            ch = stmt[body_end]
                            if ch == "(":
                                p += 1
                            elif ch == ")":
                                if p == 0:
                                    break
                                p -= 1
                            elif ch == "[":
                                b += 1
                            elif ch == "]":
                                if b == 0:
                                    break
                                b -= 1
                            elif ch == "{":
                                c += 1
                            elif ch == "}":
                                if c == 0:
                                    break
                                c -= 1
                            elif ch in ",;" and p == 0 and b == 0 and c == 0:
                                break
                            body_end += 1
                    for k in range(body, min(body_end, n)):
                        if chars[k] != "\n":
                            chars[k] = " "
                    i = max(body_end, i + 1)
                    continue
        i += 1
    return "".join(chars)


def _split_block_statements(no_strings: str, start: int, end: int) -> list[tuple[int, int]]:
    """Split a Rust block interior into lexical top-level statements without crossing `}`."""
    stmts: list[tuple[int, int]] = []
    i = start
    while i < end and no_strings[i].isspace():
        i += 1
    stmt_start = i
    paren = bracket = brace = 0
    block_open_stack: list[int] = []
    for sym in SCALE_SPLIT_TOKEN_RE.finditer(no_strings, stmt_start, end):
        pos = sym.start()
        if pos < stmt_start:
            continue
        ch = sym.group(0)
        if ch == "(":
            paren += 1
        elif ch == ")":
            paren = max(0, paren - 1)
        elif ch == "[":
            bracket += 1
        elif ch == "]":
            bracket = max(0, bracket - 1)
        elif ch == "{":
            if paren == 0 and bracket == 0:
                block_open_stack.append(pos)
            brace += 1
        elif ch == "}":
            if brace > 0:
                brace -= 1
                open_pos = (
                    block_open_stack.pop()
                    if (paren == 0 and bracket == 0 and block_open_stack)
                    else -1
                )
                if brace == 0 and paren == 0 and bracket == 0:
                    j = pos + 1
                    while j < end and no_strings[j].isspace():
                        j += 1
                    body_start = min(_skip_outer_attrs(no_strings, stmt_start), pos + 1)
                    stmt_prefix = no_strings[body_start : pos + 1]
                    is_block_stmt = bool(
                        STMT_CONTROL_START_RE.match(stmt_prefix) or STMT_ITEM_START_RE.match(stmt_prefix)
                    )
                    if is_block_stmt:
                        if j < end and no_strings.startswith("else", j) and (
                            j + 4 == end or not (no_strings[j + 4].isalnum() or no_strings[j + 4] == "_")
                        ):
                            continue
                        if j < end and no_strings[j] in ".;?,":
                            continue
                        if (
                            j < end
                            and no_strings[j] == "{"
                            and open_pos >= body_start
                            and HEADER_EXPR_CONTROL_RE.match(stmt_prefix)
                            and HEADER_BLOCK_PREFIX_RE.search(no_strings[body_start:open_pos].rstrip())
                        ):
                            continue
                        stmts.append((stmt_start, pos + 1))
                        stmt_start = j
        elif ch == ";" and paren == 0 and bracket == 0 and brace == 0:
            stmts.append((stmt_start, pos + 1))
            j = pos + 1
            while j < end and no_strings[j].isspace():
                j += 1
            stmt_start = j
    if stmt_start < end and no_strings[stmt_start:end].strip():
        stmts.append((stmt_start, end))
    return stmts


def _find_top_level_blocks(no_strings: str, start: int, end: int) -> list[tuple[int, int]]:
    blocks: list[tuple[int, int]] = []
    i = start
    while i < end:
        pos = no_strings.find("{", i, end)
        if pos == -1:
            break
        block_end = _match_balanced_block(no_strings, pos)
        blocks.append((pos + 1, min(block_end - 1, end)))
        i = block_end
    return blocks


def _last_scale_after_resize(body: str) -> bool:
    resizes = list(SIMULATE_RESIZE_RE.finditer(body))
    if not resizes:
        return True
    scales = list(SET_SCALE_FACTOR_RE.finditer(body))
    if not scales:
        return False
    return scales[-1].start() > resizes[-1].start()


def _find_scale_before_resize(no_strings: str) -> list[int]:
    """Return byte offsets where a non-`2.0` `.set_scale_factor(...)` is clobbered
    by a subsequent `.simulate_resize(...)` in the same lexical block (either directly
    or inside a following `for`/`while`/`loop` that never re-applies scale after resize).

    GPUI's `VisualTestContext::simulate_resize` resets the test display scale to
    `2.0`, so setting a custom scale before resizing silently tests `2.0` instead
    of the intended scale.
    """
    hits: list[int] = []

    def analyze(start: int, end: int) -> None:
        block_slice = no_strings[start:end]
        if "set_scale_factor" not in block_slice or "simulate_resize" not in block_slice:
            return
        stmts = _split_block_statements(no_strings, start, end)
        for st, en in stmts:
            stmt_slice = no_strings[st:en]
            if "set_scale_factor" in stmt_slice and "simulate_resize" in stmt_slice:
                for b_st, b_en in _find_top_level_blocks(no_strings, st, en):
                    analyze(b_st, b_en)

        for idx, (st, en) in enumerate(stmts):
            body_st = min(_skip_outer_attrs(no_strings, st), en)
            stmt_text = no_strings[body_st:en]
            if STMT_ITEM_START_RE.match(stmt_text) or STMT_CONTROL_START_RE.match(stmt_text):
                continue
            sync_text = _mask_deferred_closures(stmt_text)
            scale_matches = list(SET_SCALE_FACTOR_RE.finditer(sync_text))
            if not scale_matches:
                continue
            match = scale_matches[-1]
            extracted = _extract_paren_arg(sync_text, match.end())
            if extracted is None:
                continue
            arg, _ = extracted
            abs_offset = body_st + match.start()
            is_reset_to_two = bool(SCALE_TWO_RE.match(arg))

            if not is_reset_to_two and any(
                r.start() > match.start() for r in SIMULATE_RESIZE_RE.finditer(sync_text)
            ):
                hits.append(abs_offset)
                continue

            for next_st, next_en in stmts[idx + 1 :]:
                next_body_st = min(_skip_outer_attrs(no_strings, next_st), next_en)
                next_text = no_strings[next_body_st:next_en]
                next_sync = _mask_deferred_closures(next_text)
                if not (STMT_ITEM_START_RE.match(next_text) or STMT_CONTROL_START_RE.match(next_text)):
                    if SET_SCALE_FACTOR_RE.search(next_sync) and not SIMULATE_RESIZE_RE.search(next_sync):
                        break
                if LOOP_START_RE.match(next_text):
                    if (
                        not is_reset_to_two
                        and SIMULATE_RESIZE_RE.search(next_text)
                        and not _last_scale_after_resize(next_text)
                    ):
                        hits.append(abs_offset)
                    break
                if not (STMT_ITEM_START_RE.match(next_text) or STMT_CONTROL_START_RE.match(next_text)):
                    if SIMULATE_RESIZE_RE.search(next_sync):
                        if not is_reset_to_two and not _last_scale_after_resize(next_sync):
                            hits.append(abs_offset)
                        break
                if PURE_SETUP_RE.match(next_text) or APPLY_TEXT_OR_SETTINGS_RE.search(next_sync):
                    continue
                break

    analyze(0, len(no_strings))
    return sorted(set(hits))


def _offset_in_spans(offset: int, spans: list[tuple[int, int]]) -> bool:
    return any(start <= offset < end for start, end in spans)


def _blank_preserving_newlines(segment: str) -> str:
    if "\n" not in segment:
        return " " * len(segment)
    return NEWLINE_PRESERVE_RE.sub(" ", segment)


def sanitize_rust(text: str, *, need_with_strings: bool = True) -> tuple[str, str]:
    """Return (no_comments_with_strings, no_comments_no_strings) preserving exact offsets/newlines."""
    if "/*" not in text:
        no_strings = RUST_TOKEN_RE.sub(lambda m: _blank_preserving_newlines(m.group(0)), text)
        if not need_with_strings:
            return no_strings, no_strings
        with_strings = RUST_TOKEN_RE.sub(
            lambda m: _blank_preserving_newlines(m.group(0)) if m.lastgroup == "line_comment" else m.group(0),
            text,
        )
        return with_strings, no_strings
    with_strings_parts: list[str] = []
    no_strings_parts: list[str] = []
    n = len(text)
    pos = 0
    while pos < n:
        match = RUST_TOKEN_RE.search(text, pos)
        if not match:
            tail = text[pos:]
            with_strings_parts.append(tail)
            no_strings_parts.append(tail)
            break
        start, end = match.span()
        if start > pos:
            chunk = text[pos:start]
            with_strings_parts.append(chunk)
            no_strings_parts.append(chunk)
        kind = match.lastgroup
        if kind == "line_comment":
            blank = " " * (end - start)
            with_strings_parts.append(blank)
            no_strings_parts.append(blank)
            pos = end
        elif kind == "block_comment":
            depth = 1
            cursor = end
            while cursor < n and depth > 0:
                nxt_open = text.find("/*", cursor)
                nxt_close = text.find("*/", cursor)
                if nxt_close == -1:
                    cursor = n
                    break
                if nxt_open != -1 and nxt_open < nxt_close:
                    depth += 1
                    cursor = nxt_open + 2
                else:
                    depth -= 1
                    cursor = nxt_close + 2
            blank = _blank_preserving_newlines(text[start:cursor])
            with_strings_parts.append(blank)
            no_strings_parts.append(blank)
            pos = cursor
        else:
            token = match.group(0)
            with_strings_parts.append(token)
            no_strings_parts.append(_blank_preserving_newlines(token))
            pos = end
    return "".join(with_strings_parts), "".join(no_strings_parts)


def _cfg_test_spans(no_strings: str, with_strings: str | None = None) -> list[tuple[int, int]]:
    """Compute (start, end) byte spans for every #[cfg(...test...)] annotated item/field/stmt."""
    source = with_strings if with_strings is not None else no_strings
    spans: list[tuple[int, int]] = []
    n = len(no_strings)
    pos = 0
    while pos < n:
        match = CFG_TEST_RE.search(source, pos)
        if not match:
            break
        if no_strings[match.start()] != "#" or not _is_test_cfg(match.group(1)):
            pos = match.end()
            continue
        end = _cfg_item_end(no_strings, match.end())
        spans.append((match.start(), end))
        pos = max(end, match.end())
    return spans


def _apply_spans(text: str, spans: list[tuple[int, int]]) -> str:
    if not spans:
        return text
    parts: list[str] = []
    cursor = 0
    for start, end in spans:
        if start > cursor:
            parts.append(text[cursor:start])
        parts.append(_blank_preserving_newlines(text[start:end]))
        cursor = end
    if cursor < len(text):
        parts.append(text[cursor:])
    return "".join(parts)


def discover_test_only_modules(src_root: Path, contents: dict[Path, str] | None = None) -> set[Path]:
    """Find external .rs files included solely via #[cfg(...test...)] mod ...;."""
    files = sorted(contents) if contents is not None else sorted(src_root.rglob("*.rs"))
    edges: dict[Path, list[tuple[Path, bool]]] = {}
    all_test_targets: set[Path] = set()
    for rs in files:
        text = contents[rs] if contents is not None else rs.read_text(encoding="utf-8", errors="replace")
        if "mod " not in text or not MOD_SEMI_FAST_RE.search(text):
            continue
        with_strings, no_strings = sanitize_rust(text, need_with_strings=True)
        rs_resolved = rs.resolve()
        for mod_match in MOD_DECL_RE.finditer(no_strings):
            mod_name = mod_match.group(1)
            prefix = with_strings[max(0, mod_match.start() - 600) : mod_match.start()]
            # Walk backward across contiguous outer attributes (including multi-line
            # #[cfg(all(\n    test,\n    ...\n))] forms) and blank lines (comments are
            # already blanked by sanitize_rust).
            lines = prefix.splitlines()
            attr_lines: list[str] = []
            bracket_depth = 0
            for line in reversed(lines):
                stripped = line.strip()
                if not stripped:
                    if bracket_depth > 0:
                        attr_lines.append(stripped)
                    continue
                if bracket_depth > 0:
                    attr_lines.append(stripped)
                    bracket_depth += stripped.count("]") - stripped.count("[")
                    if bracket_depth < 0:
                        bracket_depth = 0
                    continue
                if stripped.startswith("#[") or stripped.endswith("]"):
                    attr_lines.append(stripped)
                    bracket_depth += stripped.count("]") - stripped.count("[")
                    if bracket_depth < 0:
                        bracket_depth = 0
                else:
                    break
            attrs = "\n".join(reversed(attr_lines))
            path_override = PATH_ATTR_RE.search(attrs)
            base_dir = rs.parent if rs.stem in ("lib", "main", "mod") else rs.parent / rs.stem
            candidates: list[Path] = []
            if path_override:
                candidates.append((rs.parent / path_override.group(1)).resolve())
                candidates.append((base_dir / path_override.group(1)).resolve())
            else:
                candidates.append((base_dir / f"{mod_name}.rs").resolve())
                candidates.append((base_dir / mod_name / "mod.rs").resolve())
            resolved = next((c for c in candidates if c.is_file()), None)
            if resolved is None:
                continue
            is_test = any(_is_test_cfg(m.group(1)) for m in CFG_TEST_RE.finditer(attrs))
            edges.setdefault(rs_resolved, []).append((resolved, is_test))
            if is_test:
                all_test_targets.add(resolved)
                if resolved.name == "mod.rs":
                    all_test_targets.update(p.resolve() for p in resolved.parent.rglob("*.rs"))

    if not all_test_targets:
        return set()
    # Transitively include submodules reachable from test-only targets (e.g., foo/tests.rs -> foo/tests/helpers.rs).
    test_reachable: set[Path] = set()
    test_stack = list(all_test_targets)
    while test_stack:
        current = test_stack.pop()
        if current in test_reachable:
            continue
        test_reachable.add(current)
        for target, _ in edges.get(current, ()):
            if target not in test_reachable:
                test_stack.append(target)

    # Mark every file transitively included via non-test `mod` edges from crate roots
    # (or from non-test files when roots are absent in synthetic fixtures).
    roots = [p.resolve() for p in (src_root / "lib.rs", src_root / "main.rs") if p.is_file()]
    if not roots:
        roots = [p.resolve() for p in files if p.resolve() not in test_reachable]
    prod_files: set[Path] = set()
    stack = list(roots)
    while stack:
        current = stack.pop()
        if current in prod_files:
            continue
        prod_files.add(current)
        for target, is_test in edges.get(current, ()):
            if not is_test and target not in prod_files:
                stack.append(target)
    return test_reachable - prod_files


def _line_number(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def _find_render_bodies(no_strings: str, with_strings: str) -> list[tuple[int, str]]:
    """Return (start_line, body_with_strings) for every `fn render(...) { ... }`."""
    bodies: list[tuple[int, str]] = []
    n = len(no_strings)
    for match in RENDER_FN_RE.finditer(no_strings):
        i = match.end() - 1
        paren = 0
        while i < n:
            c = no_strings[i]
            if c == "(":
                paren += 1
            elif c == ")":
                paren -= 1
                if paren == 0:
                    i += 1
                    break
            i += 1
        while i < n and no_strings[i] not in "{;":
            i += 1
        if i >= n or no_strings[i] != "{":
            continue
        body_start = i
        depth = 0
        body_end = n
        for sym in BRACE_OR_SEMI_RE.finditer(no_strings, body_start):
            ch = sym.group(0)
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    body_end = sym.end()
                    break
        bodies.append((_line_number(no_strings, body_start), with_strings[body_start:body_end]))
    return bodies


def _check_cargo_toml(
    root: Path,
    crate_rel: str,
    forbidden_exact: tuple[str, ...],
    forbidden_prefixes: tuple[str, ...] = ("gpui",),
) -> list[Violation]:
    path = root / crate_rel / "Cargo.toml"
    if not path.is_file():
        return []
    rel = path.relative_to(root).as_posix()
    try:
        data = tomllib.loads(path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [Violation(rel, 1, "cargo-toml", f"cannot parse Cargo.toml: {error}")]
    violations: list[Violation] = []
    dep_tables: list[dict] = []
    if isinstance(data.get("dependencies"), dict):
        dep_tables.append(data["dependencies"])
    for target in (data.get("target") or {}).values():
        if isinstance(target, dict) and isinstance(target.get("dependencies"), dict):
            dep_tables.append(target["dependencies"])
    for table in dep_tables:
        for dep, spec in sorted(table.items()):
            if dep in forbidden_exact or any(
                dep == prefix or dep.startswith(prefix + "-") or dep.startswith(prefix + "_")
                for prefix in forbidden_prefixes
            ):
                violations.append(
                    Violation(rel, 1, "crate-boundary", f"forbidden production dependency {dep!r} in {crate_rel}")
                )
            if isinstance(spec, dict):
                features = spec.get("features") or []
                if isinstance(features, list) and "test-support" in features:
                    violations.append(
                        Violation(
                            rel,
                            1,
                            "test-support-isolation",
                            f"production dependency {dep!r} enables `test-support` feature in {crate_rel}",
                        )
                    )
    return violations


def _check_root_cargo_invariants(root: Path) -> list[Violation]:
    manifest_path = root / "Cargo.toml"
    if not manifest_path.is_file():
        return []
    try:
        data = tomllib.loads(manifest_path.read_text(encoding="utf-8"))
    except (OSError, tomllib.TOMLDecodeError) as error:
        return [Violation("Cargo.toml", 1, "cargo-toml", f"cannot parse root Cargo.toml: {error}")]
    violations: list[Violation] = []

    members = (data.get("workspace") or {}).get("members") or []
    for member in members:
        if isinstance(member, str) and member.startswith("crates/") and member not in KNOWN_WORKSPACE_CRATES:
            violations.append(
                Violation(
                    "Cargo.toml",
                    1,
                    "workspace-manifest-inheritance",
                    f"workspace member {member!r} is not registered in check_invariants.py crate safety/boundary rules",
                )
            )
        member_toml = root / member / "Cargo.toml"
        if not member_toml.is_file():
            continue
        rel = member_toml.relative_to(root).as_posix()
        try:
            mdata = tomllib.loads(member_toml.read_text(encoding="utf-8"))
        except (OSError, tomllib.TOMLDecodeError) as error:
            violations.append(Violation(rel, 1, "cargo-toml", f"cannot parse Cargo.toml: {error}"))
            continue
        pkg = mdata.get("package") or {}
        for field in ("version", "edition", "rust-version", "license"):
            if pkg.get(field) != {"workspace": True}:
                violations.append(
                    Violation(
                        rel,
                        1,
                        "workspace-manifest-inheritance",
                        f"[package].{field} must inherit workspace (`{field}.workspace = true`)",
                    )
                )
        lints = mdata.get("lints") or {}
        if lints.get("workspace") is not True:
            violations.append(
                Violation(
                    rel,
                    1,
                    "workspace-manifest-inheritance",
                    "workspace member must inherit `[lints] workspace = true`",
                )
            )

    profile = data.get("profile") or {}
    dev_table = profile.get("dev")
    dev_pkgs = dev_table.get("package") if isinstance(dev_table, dict) else {}
    dev_pkgs = dev_pkgs if isinstance(dev_pkgs, dict) else {}
    require_dev_profiles = ("crates/app" in members) or isinstance(dev_table, dict)
    star_pkg = dev_pkgs.get("*")
    if (require_dev_profiles or isinstance(star_pkg, dict)) and (
        not isinstance(star_pkg, dict) or star_pkg.get("debug") is not False
    ):
        violations.append(
            Violation(
                "Cargo.toml",
                1,
                "cargo-profile-invariants",
                '[profile.dev.package."*"] must keep `debug = false` to stay within the 10 GB CI cache cap',
            )
        )
    app_dev = dev_pkgs.get("gitturtle")
    if require_dev_profiles or isinstance(app_dev, dict):
        opt = app_dev.get("opt-level") if isinstance(app_dev, dict) else None
        opt_ok = (isinstance(opt, int) and not isinstance(opt, bool) and opt >= 1) or opt in ("s", "z")
        if not opt_ok:
            violations.append(
                Violation(
                    "Cargo.toml",
                    1,
                    "cargo-profile-invariants",
                    "[profile.dev.package.gitturtle] must keep `opt-level >= 1` so Mach-O __eh_frame stays under 16 MiB",
                )
            )
    release = profile.get("release") or {}
    if release.get("panic") == "abort":
        violations.append(
            Violation(
                "Cargo.toml",
                1,
                "cargo-profile-invariants",
                '[profile.release] must not set `panic = "abort"` (breaks worker/operation catch_unwind isolation)',
            )
        )
    return violations


def _check_github_actions_sha_pinning(root: Path) -> list[Violation]:
    gh_dir = root / ".github"
    if not gh_dir.is_dir():
        return []
    violations: list[Violation] = []
    candidates: list[Path] = []
    workflows = gh_dir / "workflows"
    if workflows.is_dir():
        candidates.extend(sorted(p for p in workflows.iterdir() if p.is_file() and p.suffix in {".yml", ".yaml"}))
    actions = gh_dir / "actions"
    if actions.is_dir():
        candidates.extend(sorted(p for p in actions.rglob("action.y*ml") if p.is_file()))
    for path in candidates:
        rel = path.relative_to(root).as_posix()
        for line_no, line in enumerate(path.read_text(encoding="utf-8", errors="replace").splitlines(), start=1):
            match = GH_ACTION_USES_RE.match(line)
            if not match:
                continue
            ref = match.group(1).strip("'\"")
            if ref.startswith("./") or ref.startswith("docker://"):
                continue
            if not GH_SHA_PIN_RE.search(ref):
                violations.append(
                    Violation(
                        rel,
                        line_no,
                        "github-actions-sha-pinning",
                        f"third-party GitHub Action {ref!r} must be pinned to a 40-char commit SHA",
                    )
                )
    return violations


def _check_scripts_stdlib_only(root: Path) -> list[Violation]:
    scripts_dir = root / "scripts"
    if not scripts_dir.is_dir():
        return []
    stdlib = sys.stdlib_module_names | {"__future__"}
    local_mods = {p.stem for p in scripts_dir.rglob("*.py")} | {
        p.name for p in scripts_dir.rglob("*") if p.is_dir()
    }
    targets: list[Path] = []
    for pattern in ("dev/**/*.py", "ci/*.py", "gate.py", "check-*.py"):
        targets.extend(sorted(p for p in scripts_dir.glob(pattern) if p.is_file() and not p.is_symlink()))
    violations: list[Violation] = []
    for path in targets:
        rel = path.relative_to(root).as_posix()
        try:
            tree = ast.parse(path.read_text(encoding="utf-8"), filename=str(path))
        except (OSError, SyntaxError) as error:
            violations.append(Violation(rel, 1, "scripts-stdlib-only", f"cannot parse Python script: {error}"))
            continue
        for node in ast.walk(tree):
            if isinstance(node, ast.Import):
                for alias in node.names:
                    top = alias.name.split(".")[0]
                    if top not in stdlib and top not in local_mods:
                        violations.append(
                            Violation(
                                rel,
                                node.lineno,
                                "scripts-stdlib-only",
                                f"core tooling script imports non-stdlib module {top!r}",
                            )
                        )
            elif isinstance(node, ast.ImportFrom) and node.level == 0 and node.module:
                top = node.module.split(".")[0]
                if top not in stdlib and top not in local_mods:
                    violations.append(
                        Violation(
                            rel,
                            node.lineno,
                            "scripts-stdlib-only",
                            f"core tooling script imports non-stdlib module {top!r}",
                        )
                    )
    return violations


def _find_fn_bodies(pattern: re.Pattern[str], no_strings: str, with_strings: str) -> list[tuple[int, str]]:
    """Return (start_line, body_with_strings) for every function matching `pattern`."""
    bodies: list[tuple[int, str]] = []
    n = len(no_strings)
    for match in pattern.finditer(no_strings):
        i = match.end() - 1
        paren = 0
        while i < n:
            c = no_strings[i]
            if c == "(":
                paren += 1
            elif c == ")":
                paren -= 1
                if paren == 0:
                    i += 1
                    break
            i += 1
        while i < n and no_strings[i] not in "{;":
            i += 1
        if i >= n or no_strings[i] != "{":
            continue
        body_start = i
        depth = 0
        body_end = n
        for sym in BRACE_OR_SEMI_RE.finditer(no_strings, body_start):
            ch = sym.group(0)
            if ch == "{":
                depth += 1
            elif ch == "}":
                depth -= 1
                if depth == 0:
                    body_end = sym.end()
                    break
        bodies.append((_line_number(no_strings, body_start), with_strings[body_start:body_end]))
    return bodies


def _check_agents_md_concise(root: Path) -> list[Violation]:
    violations: list[Violation] = []
    root_agents = root / "AGENTS.md"
    if root_agents.is_file() and not root_agents.is_symlink():
        raw = root_agents.read_text(encoding="utf-8", errors="replace")
        size = len(raw.encode("utf-8"))
        if size > ROOT_AGENTS_STRICT_MAX_BYTES:
            violations.append(
                Violation(
                    "AGENTS.md",
                    1,
                    "agents-md-concise",
                    f"root AGENTS.md exceeds {ROOT_AGENTS_STRICT_MAX_BYTES} bytes ({size} bytes); enforce rules via code/lints/tests instead of prose",
                )
            )
        for line_no, line in enumerate(raw.splitlines(), start=1):
            if AGENTS_TEST_REF_RE.search(line):
                violations.append(
                    Violation(
                        "AGENTS.md",
                        line_no,
                        "agents-md-concise",
                        "AGENTS.md must not cite ::tests:: function paths",
                    )
                )
    return violations


def _check_git_core_function_policies(root: Path) -> list[Violation]:
    violations: list[Violation] = []
    lib_rs = root / "crates/git-core/src/lib.rs"
    if lib_rs.is_file():
        raw = lib_rs.read_text(encoding="utf-8", errors="replace")
        with_strings, no_strings = sanitize_rust(raw, need_with_strings=True)
        spans = _cfg_test_spans(no_strings, with_strings)
        no_strings = _apply_spans(no_strings, spans)
        with_strings = _apply_spans(with_strings, spans)

        git_bodies = _find_fn_bodies(GIT_COMMAND_FN_RE, no_strings, with_strings)
        if not git_bodies and GIT_COMMAND_RE.search(with_strings):
            violations.append(
                Violation(
                    "crates/git-core/src/lib.rs",
                    1,
                    "git-passive-command-policy",
                    'crates/git-core/src/lib.rs invokes Command::new("git") without a `fn git_command` passive builder',
                )
            )
        for line, body in git_bodies:
            if not (GIT_NO_LAZY_FETCH_ENV_RE.search(body) and GIT_OPTIONAL_LOCKS_ENV_RE.search(body)):
                violations.append(
                    Violation(
                        "crates/git-core/src/lib.rs",
                        line,
                        "git-passive-command-policy",
                        'passive `fn git_command` must set both `.env("GIT_NO_LAZY_FETCH", "1")` and `.env("GIT_OPTIONAL_LOCKS", "0")`',
                    )
                )

        reported_bodies = _find_fn_bodies(REPORTED_FN_RE, no_strings, with_strings)
        if not reported_bodies and REPORTED_REDACTED_FN_RE.search(no_strings):
            violations.append(
                Violation(
                    "crates/git-core/src/lib.rs",
                    1,
                    "git-diagnostic-redaction",
                    "crates/git-core/src/lib.rs defines `reported_redacted` without `fn reported` delegating to it",
                )
            )
        for line, body in reported_bodies:
            if "reported_redacted(" not in body:
                violations.append(
                    Violation(
                        "crates/git-core/src/lib.rs",
                        line,
                        "git-diagnostic-redaction",
                        "`fn reported` must delegate to `reported_redacted(...)` so credentials never leak into diagnostics",
                    )
                )

    work_rs = root / "crates/git-core/src/work.rs"
    if work_rs.is_file():
        raw = work_rs.read_text(encoding="utf-8", errors="replace")
        if "passive_user_config_command" in raw:
            with_strings, no_strings = sanitize_rust(raw, need_with_strings=True)
            spans = _cfg_test_spans(no_strings, with_strings)
            no_strings = _apply_spans(no_strings, spans)
            with_strings = _apply_spans(with_strings, spans)
            for line, body in _find_fn_bodies(PASSIVE_USER_CONFIG_FN_RE, no_strings, with_strings):
                if not (GIT_NO_LAZY_FETCH_ENV_RE.search(body) and GIT_OPTIONAL_LOCKS_ENV_RE.search(body)):
                    violations.append(
                        Violation(
                            "crates/git-core/src/work.rs",
                            line,
                            "git-passive-command-policy",
                            'passive `fn passive_user_config_command` must set both `.env("GIT_NO_LAZY_FETCH", "1")` and `.env("GIT_OPTIONAL_LOCKS", "0")`',
                        )
                    )
    return violations


def _check_prefs_forward_compat(root: Path) -> list[Violation]:
    prefs_src = root / "crates/prefs/src"
    if not prefs_src.is_dir():
        return []
    contents = {
        rs: rs.read_text(encoding="utf-8", errors="replace")
        for rs in sorted(prefs_src.rglob("*.rs"))
    }
    test_only = discover_test_only_modules(prefs_src, contents)
    violations: list[Violation] = []
    for rs, raw in contents.items():
        if rs.resolve() in test_only or "deny_unknown_fields" not in raw:
            continue
        rel = rs.relative_to(root).as_posix()
        with_strings, no_strings = sanitize_rust(raw, need_with_strings=True)
        spans = _cfg_test_spans(no_strings, with_strings)
        clean = _apply_spans(no_strings, spans)
        for match in DENY_UNKNOWN_FIELDS_RE.finditer(clean):
            after = _skip_outer_attrs(clean, match.end())
            if rel == "crates/prefs/src/preferences.rs" and STORED_CUSTOM_THEME_RE.match(clean, after):
                continue
            violations.append(
                Violation(
                    rel,
                    _line_number(clean, match.start()),
                    "prefs-forward-compat",
                    "avoid adding #[serde(deny_unknown_fields)] in versioned prefs stores (breaks forward compatibility for additive fields)",
                )
            )
    return violations


def _check_adapter_sync(root: Path) -> list[Violation]:
    if not sync_adapters.has_runtime_dirs(root):
        return []
    return [
        Violation(sync_adapters.issue_rel_path(root, problem), 1, "adapter-sync", problem)
        for problem in sync_adapters.check_sync(root)
    ]


def check_repo(root: Path) -> list[Violation]:
    """Run all architectural invariant checks against `root`."""
    root = root.resolve()
    violations: list[Violation] = []

    violations.extend(_check_root_cargo_invariants(root))
    violations.extend(_check_github_actions_sha_pinning(root))
    violations.extend(_check_scripts_stdlib_only(root))
    violations.extend(_check_agents_md_concise(root))
    violations.extend(_check_git_core_function_policies(root))
    violations.extend(_check_prefs_forward_compat(root))
    violations.extend(_check_adapter_sync(root))

    # 1. Workspace crate safety attributes and dependency boundaries.
    for crate_rel, entry_rel, forbid_attr in WORKSPACE_CRATE_SAFETY:
        entry_path = root / crate_rel / entry_rel
        if entry_path.is_file():
            rel_entry = f"{crate_rel}/{entry_rel}"
            entry_with_strings, _ = sanitize_rust(entry_path.read_text(encoding="utf-8"))
            if forbid_attr and forbid_attr not in entry_with_strings:
                violations.append(
                    Violation(rel_entry, 1, "crate-safety", f"missing `{forbid_attr}`")
                )
            if "#![cfg_attr(not(test), deny(clippy::unwrap_used))]" not in entry_with_strings:
                violations.append(
                    Violation(
                        rel_entry,
                        1,
                        "crate-safety",
                        "missing `#![cfg_attr(not(test), deny(clippy::unwrap_used))]`",
                    )
                )

    for rel_preview_safe in PREVIEW_FORBID_UNSAFE_FILES:
        safe_path = root / rel_preview_safe
        if safe_path.is_file():
            safe_with_strings, _ = sanitize_rust(safe_path.read_text(encoding="utf-8"))
            if "#![forbid(unsafe_code)]" not in safe_with_strings:
                violations.append(
                    Violation(rel_preview_safe, 1, "preview-unsafe-boundary", "missing `#![forbid(unsafe_code)]`")
                )

    updater_error = root / "crates/updater/src/error.rs"
    if updater_error.is_file():
        _, err_no_strings = sanitize_rust(updater_error.read_text(encoding="utf-8"), need_with_strings=False)
        if not UPDATER_COPY_DERIVE_RE.search(err_no_strings):
            violations.append(
                Violation(
                    "crates/updater/src/error.rs",
                    1,
                    "updater-error-sanitized",
                    "`UpdaterError` must derive `Copy` so no variant can hold heap-allocated untrusted strings",
                )
            )

    cold_forbidden_higher = (
        "gitturtle-github-ui",
        "gitturtle-history-ui",
        "gitturtle-preview-ui",
        "gitturtle-projects-ui",
        "gitturtle-recovery-ui",
        "gitturtle-settings-ui",
        "gitturtle-updater-ui",
        "gitturtle-worker",
        "gitturtle",
    )
    violations.extend(_check_cargo_toml(root, "crates/git-core", ("libc", "gitturtle-preview", "gitturtle-helper", "gitturtle-theme", "gitturtle-diff-model", "gitturtle-prefs", "gitturtle-github", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/preview", ("gitturtle-core", "gitturtle-helper", "gitturtle-theme", "gitturtle-diff-model", "gitturtle-prefs", "gitturtle-github", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/theme", ("libc", "gitturtle-core", "gitturtle-preview", "gitturtle-helper", "gitturtle-diff-model", "gitturtle-prefs", "gitturtle-github", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/diff-model", ("libc", "gitturtle-theme", "gitturtle-prefs", "gitturtle-github", "gitturtle-preview", "gitturtle-helper", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/prefs", ("gitturtle-github", "gitturtle-preview", "gitturtle-helper", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/github", ("gitturtle-preview", "gitturtle-helper", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/updater", ("gitturtle-core", "gitturtle-preview", "gitturtle-helper", "gitturtle-theme", "gitturtle-diff-model", "gitturtle-prefs", "gitturtle-github", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/helper", ("gitturtle-core", "gitturtle-theme", "gitturtle-diff-model", "gitturtle-prefs", "gitturtle-github", "gitturtle-updater", "gitturtle-ui", "gitturtle-diff-ui") + cold_forbidden_higher))
    violations.extend(_check_cargo_toml(root, "crates/ui", ("gitturtle-diff-ui", "gitturtle-github", "gitturtle-updater", "gitturtle-helper") + cold_forbidden_higher, forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/diff-ui", cold_forbidden_higher, forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/preview-ui", ("gitturtle-github-ui", "gitturtle-history-ui", "gitturtle-projects-ui", "gitturtle-recovery-ui", "gitturtle-settings-ui", "gitturtle-updater-ui", "gitturtle-worker", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/github-ui", ("gitturtle-history-ui", "gitturtle-preview-ui", "gitturtle-projects-ui", "gitturtle-recovery-ui", "gitturtle-settings-ui", "gitturtle-updater-ui", "gitturtle-worker", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/settings-ui", ("gitturtle-github-ui", "gitturtle-history-ui", "gitturtle-preview-ui", "gitturtle-projects-ui", "gitturtle-recovery-ui", "gitturtle-updater-ui", "gitturtle-worker", "gitturtle-diff-ui", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/updater-ui", ("gitturtle-github-ui", "gitturtle-history-ui", "gitturtle-preview-ui", "gitturtle-projects-ui", "gitturtle-recovery-ui", "gitturtle-settings-ui", "gitturtle-worker", "gitturtle-diff-ui", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/projects-ui", ("gitturtle-github-ui", "gitturtle-history-ui", "gitturtle-preview-ui", "gitturtle-recovery-ui", "gitturtle-settings-ui", "gitturtle-updater-ui", "gitturtle-worker", "gitturtle-diff-ui", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/recovery-ui", ("gitturtle-github-ui", "gitturtle-history-ui", "gitturtle-projects-ui", "gitturtle-settings-ui", "gitturtle-updater-ui", "gitturtle-worker", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/history-ui", ("gitturtle-github-ui", "gitturtle-projects-ui", "gitturtle-recovery-ui", "gitturtle-settings-ui", "gitturtle-updater-ui", "gitturtle-worker", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/worker", ("gitturtle-github-ui", "gitturtle-history-ui", "gitturtle-projects-ui", "gitturtle-recovery-ui", "gitturtle-settings-ui", "gitturtle-updater-ui", "gitturtle"), forbidden_prefixes=()))
    violations.extend(_check_cargo_toml(root, "crates/app", (), forbidden_prefixes=()))

    # 2–7. Source scans across all workspace crates (including tests/ for gpui retries).
    for crate_name in ("git-core", "preview", "theme", "diff-model", "prefs", "github", "updater", "helper", "ui", "diff-ui", "preview-ui", "github-ui", "settings-ui", "updater-ui", "projects-ui", "recovery-ui", "history-ui", "worker", "app"):
        tests_root = root / "crates" / crate_name / "tests"
        if tests_root.is_dir():
            for rs in sorted(tests_root.rglob("*.rs")):
                raw = rs.read_text(encoding="utf-8", errors="replace")
                need_retries = "retries" in raw and "::test" in raw
                need_scale_order = "set_scale_factor" in raw and "simulate_resize" in raw
                if need_retries or need_scale_order:
                    rel_test = rs.relative_to(root).as_posix()
                    _, no_strings = sanitize_rust(raw, need_with_strings=False)
                    if need_retries:
                        for match in GPUI_TEST_RETRIES_RE.finditer(no_strings):
                            violations.append(
                                Violation(
                                    rel_test,
                                    _line_number(no_strings, match.start()),
                                    "no-gpui-test-retries",
                                    "never commit `retries` on #[gpui::test]; fix the underlying race",
                                )
                            )
                    if need_scale_order:
                        for offset in _find_scale_before_resize(no_strings):
                            violations.append(
                                Violation(
                                    rel_test,
                                    _line_number(no_strings, offset),
                                    "gpui-test-scale-order",
                                    "call `set_scale_factor` after `simulate_resize` (or use `gitturtle_ui::test_support::resize_at_scale`); `simulate_resize` resets GPUI's test scale to 2.0",
                                )
                            )

        src_root = root / "crates" / crate_name / "src"
        if not src_root.is_dir():
            continue
        contents = {
            rs: rs.read_text(encoding="utf-8", errors="replace")
            for rs in sorted(src_root.rglob("*.rs"))
        }
        test_only = discover_test_only_modules(src_root, contents)
        for rs, raw in contents.items():
            rel = rs.relative_to(root).as_posix()
            need_retries = "retries" in raw and "::test" in raw
            need_scale_order = "set_scale_factor" in raw and "simulate_resize" in raw
            if need_retries or need_scale_order:
                _, test_clean = sanitize_rust(raw, need_with_strings=False)
                if need_retries:
                    for match in GPUI_TEST_RETRIES_RE.finditer(test_clean):
                        violations.append(
                            Violation(
                                rel,
                                _line_number(test_clean, match.start()),
                                "no-gpui-test-retries",
                                "never commit `retries` on #[gpui::test]; fix the underlying race",
                            )
                        )
                if need_scale_order:
                    for offset in _find_scale_before_resize(test_clean):
                        violations.append(
                            Violation(
                                rel,
                                _line_number(test_clean, offset),
                                "gpui-test-scale-order",
                                "call `set_scale_factor` after `simulate_resize` (or use `gitturtle_ui::test_support::resize_at_scale`); `simulate_resize` resets GPUI's test scale to 2.0",
                            )
                        )

            resolved = rs.resolve()
            if resolved in test_only:
                continue

            # Fast raw pre-filter so clean files skip full tokenization.
            need_git = rel not in ALLOWED_GIT_COMMAND_FILES and bool(GIT_COMMAND_RE.search(raw))
            need_curl = crate_name == "updater" and rel != "crates/updater/src/transport.rs" and bool(CURL_COMMAND_RE.search(raw))
            need_preview = crate_name == "preview" and bool(PREVIEW_FORBIDDEN_RE.search(raw))
            need_preview_unsafe = crate_name == "preview" and rel not in PREVIEW_UNSAFE_ALLOWLIST and bool(UNSAFE_KW_RE.search(raw))
            need_headless = crate_name in HEADLESS_PURE_CRATES and bool(HEADLESS_FORBIDDEN_RE.search(raw))
            need_partial_cmp = bool(PARTIAL_CMP_START_RE.search(raw)) and ("unwrap" in raw or "expect" in raw)
            need_platform_copy = crate_name in UI_CRATES and bool(MACOS_COPY_LITERAL_RE.search(raw))
            need_render = (
                crate_name in UI_CRATES
                and bool(RENDER_FN_RE.search(raw))
                and bool(RENDER_BLOCKING_RE.search(raw))
            )
            need_model3d = crate_name not in ("preview", "helper") and bool(
                MODEL3D_UNCONFINED_RE.search(raw)
            )
            if not (
                need_git
                or need_curl
                or need_preview
                or need_preview_unsafe
                or need_headless
                or need_partial_cmp
                or need_platform_copy
                or need_render
                or need_model3d
            ):
                continue

            need_strings = need_git or need_curl or need_platform_copy or ("test-support" in raw and "cfg" in raw)
            with_strings, no_strings = sanitize_rust(raw, need_with_strings=need_strings)
            spans = _cfg_test_spans(no_strings, with_strings if need_strings else None)
            no_strings = _apply_spans(no_strings, spans)
            with_strings = _apply_spans(with_strings, spans) if need_strings else no_strings

            if need_git:
                for match in GIT_COMMAND_RE.finditer(with_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(with_strings, match.start()),
                            "git-command-boundary",
                            'Command::new("git") is confined to crates/git-core centralized builders',
                        )
                    )

            if need_curl:
                for match in CURL_COMMAND_RE.finditer(with_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(with_strings, match.start()),
                            "updater-error-sanitized",
                            'Command::new("curl") is confined to crates/updater/src/transport.rs',
                        )
                    )

            if need_preview:
                for match in PREVIEW_FORBIDDEN_RE.finditer(no_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(no_strings, match.start()),
                            "preview-purity",
                            f"forbidden filesystem/network/UI/process call `{match.group(0).strip()}` in crates/preview/src/",
                        )
                    )

            if need_preview_unsafe:
                for match in UNSAFE_KW_RE.finditer(no_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(no_strings, match.start()),
                            "preview-unsafe-boundary",
                            f"`unsafe` in crates/preview/src/ is confined to the explicit FFI allowlist, not {rel}",
                        )
                    )

            if need_headless:
                for match in HEADLESS_FORBIDDEN_RE.finditer(no_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(no_strings, match.start()),
                            "headless-model-purity",
                            f"forbidden network/process call `{match.group(0).strip()}` in pure crate crates/{crate_name}/src/",
                        )
                    )

            if need_partial_cmp:
                for offset in _find_partial_cmp_panics(no_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(no_strings, offset),
                            "no-partial-cmp-unwrap",
                            "avoid `.partial_cmp(...).unwrap()`/`.expect()` in production code; use `f32::total_cmp`/`f64::total_cmp`",
                        )
                    )

            if need_platform_copy:
                mac_spans = _macos_guarded_spans(with_strings, no_strings)
                for match in MACOS_COPY_LITERAL_RE.finditer(with_strings):
                    if not _offset_in_spans(match.start(), mac_spans):
                        violations.append(
                            Violation(
                                rel,
                                _line_number(with_strings, match.start()),
                                "platform-copy-guard",
                                f"macOS-specific UI copy {match.group(0)} must be guarded by `cfg(target_os = \"macos\")`",
                            )
                        )

            if need_render:
                for body_line, body in _find_render_bodies(no_strings, no_strings):
                    for match in RENDER_BLOCKING_RE.finditer(body):
                        line = body_line + body.count("\n", 0, match.start())
                        violations.append(
                            Violation(
                                rel,
                                line,
                                "ui-render-nonblocking",
                                f"blocking I/O or process spawn `{match.group(0).strip()}` inside fn render()",
                            )
                        )

            if need_model3d:
                for match in MODEL3D_UNCONFINED_RE.finditer(no_strings):
                    violations.append(
                        Violation(
                            rel,
                            _line_number(no_strings, match.start()),
                            "model3d-confinement",
                            f"unconfined 3D decoder call `{match.group(0).strip()}` in {rel}; route via gitturtle_helper::mesh_helper::decode_geometry",
                        )
                    )

    return violations


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description="Architectural fitness linter for GitTurtle.")
    parser.add_argument(
        "--root",
        type=Path,
        default=Path(__file__).resolve().parents[2],
        help="Repository root (default: this script's repository)",
    )
    return parser


def main(argv: list[str] | None = None) -> int:
    args = build_parser().parse_args(argv)
    violations = check_repo(args.root)
    if violations:
        for violation in violations:
            print(violation.format(), file=sys.stderr)
        print(f"Architectural invariant check failed: {len(violations)} violation(s).", file=sys.stderr)
        return 1
    print(
        "Architectural invariants passed: crate safety & boundaries, workspace manifests/profiles, "
        'Command::new("git")/passive/redaction policies, preview/headless purity & 3D/unsafe confinement, '
        "updater sanitization, prefs forward-compat, UI render/copy/partial_cmp/test-retries/scale-order guards, "
        "CI SHA pinning, stdlib-only scripts, concise AGENTS.md, and adapter sync."
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
