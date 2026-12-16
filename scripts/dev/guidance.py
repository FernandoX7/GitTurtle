"""Check guidance links and discovery metadata using only the standard library.

This is a structural check, not an evaluation of an agent's instructions. It
does not infer paths from prose or execute commands found in documentation. It
does reject absolute home paths anywhere in the text files under docs/, and
home paths, personal email addresses and configured private strings in the
metadata of every tracked image.
"""

from __future__ import annotations

import argparse
import ast
from dataclasses import dataclass
import html
from html.parser import HTMLParser
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tomllib
import unicodedata
from urllib.parse import unquote, urlsplit
import zlib


@dataclass(frozen=True)
class Issue:
    path: Path
    line: int
    message: str

    def __str__(self) -> str:
        return f"{self.path}:{self.line}: {self.message}"


from . import sync_adapters

CONFLICT_MARKER = re.compile(r"^(?:<{7} |\|{7} |>{7} )")
ROOT_AGENTS_MAX_BYTES = 2048
STATE_MAX_LINES = 60
STATE_MAX_BYTES = 2048
DESIGN_MAX_BYTES = 25600
DESIGN_SPEC_MAX_BYTES = 25600
DESIGN_MAX_LINE_BYTES = 1200
TEST_REF = re.compile(r"::tests::")
PENDING_PLACEHOLDER = re.compile(r"\bpending\b", re.IGNORECASE)
FORBIDDEN_VENDOR_SHIM_NAMES = frozenset({"CLAUDE.md", "GEMINI.md", ".cursorrules", ".windsurfrules", ".clinerules"})
FORBIDDEN_VENDOR_SHIM_NAMES_LOWER = frozenset(name.lower() for name in FORBIDDEN_VENDOR_SHIM_NAMES)
FORBIDDEN_VENDOR_SHIM_PATHS = frozenset({
    ".github/copilot-instructions.md",
    ".cursor/rules",
    ".windsurf/rules",
})
FORBIDDEN_VENDOR_SHIM_PATHS_LOWER = frozenset(path.lower() for path in FORBIDDEN_VENDOR_SHIM_PATHS)
FORBIDDEN_VENDOR_SHIM_SUFFIXES_LOWER = ("/.cursor/rules", "/.windsurf/rules")
FORBIDDEN_VENDOR_SHIM_PARENT_NAMES_LOWER = frozenset({".cursor", ".windsurf"})
RUNTIME_CONFIG_PATHS_LOWER = frozenset({
    ".agents",
    ".agents/agents",
    ".agents/roles",
    ".agents/skills",
    ".agents/hooks.json",
    ".claude",
    ".claude/agents",
    ".claude/skills",
    ".claude/settings.json",
    ".codex",
    ".codex/agents",
    ".codex/hooks.json",
})
SKILL_NAME_MAX_CHARS = 64
SKILL_DESCRIPTION_MAX_CHARS = 1024
ANTIGRAVITY_GROUPED_EVENTS = frozenset({"PreToolUse", "PostToolUse"})
ANTIGRAVITY_FLAT_EVENTS = frozenset({"SessionStart", "PreInvocation", "PostInvocation", "Stop"})
ANTIGRAVITY_HOOK_EVENTS = ANTIGRAVITY_GROUPED_EVENTS | ANTIGRAVITY_FLAT_EVENTS
ANTIGRAVITY_VALID_TOOLS = frozenset({
    "read_file",
    "write_file",
    "edit_file",
    "run_command",
    "manage_task",
    "schedule",
    "search_web",
    "invoke_subagent",
    "define_subagent",
    "send_message",
    "manage_subagents",
    "ask_question",
    "call_mcp_tool",
    "list_resources",
    "read_resource",
    "generate_image",
    "update_focus",
    "update_steps",
})
DEPRECATED_GEMINI_EVENTS = frozenset({
    "BeforeTool",
    "AfterTool",
    "BeforeAgent",
    "AfterAgent",
    "BeforeModel",
    "AfterModel",
    "BeforeToolSelection",
    "PreCompress",
})


class _HtmlLinkExtractor(HTMLParser):
    """Extract local href/src/srcset destinations from HTML tags with line numbers."""

    def __init__(self) -> None:
        super().__init__(convert_charrefs=False)
        self.links: list[tuple[int, str]] = []

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        tag = tag.lower()
        line = self.getpos()[0]
        if tag == "a":
            for name, value in attrs:
                if name.lower() == "href" and value and value.strip():
                    self.links.append((line, value.strip()))
        elif tag == "img":
            for name, value in attrs:
                low = name.lower()
                if low == "src" and value and value.strip():
                    self.links.append((line, value.strip()))
                elif low == "srcset" and value:
                    self._add_srcset(line, value)
        elif tag == "source":
            for name, value in attrs:
                if name.lower() == "srcset" and value:
                    self._add_srcset(line, value)

    def handle_startendtag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        self.handle_starttag(tag, attrs)

    def _add_srcset(self, line: int, value: str) -> None:
        for candidate in value.split(","):
            part = candidate.strip().split()
            if part and part[0]:
                self.links.append((line, part[0]))


def _add_non_symlink_files(paths: set[Path], candidates) -> None:
    for path in candidates:
        if path.is_file() and not path.is_symlink():
            paths.add(path)


def guidance_files(root: Path) -> list[Path]:
    """Select maintained sources; prune generated trees when finding guides."""
    paths = {root / name for name in (
        "AGENTS.md", "CONTRIBUTING.md", "docs/agent-guidance.md"
    )}
    for optional in (
        "README.md", "SUPPORT.md", "SECURITY.md", "THIRD_PARTY_NOTICES.md",
        "DESIGN.md", "CODE_OF_CONDUCT.md",
        "crates/git-core/README.md", "scripts/native_qa/README.md",
        "website/guides/README.md", "docs/licenses/README.md",
        "packaging/aur/README.md", "packaging/homebrew/README.md", "assets/icons/README.md",
    ):
        candidate = root / optional
        if candidate.is_file() and not candidate.is_symlink():
            paths.add(candidate)
    for directory, children, files in os.walk(root, followlinks=False):
        children[:] = [name for name in children if name not in {
            ".git", ".local", "target", "node_modules", ".agent", "__pycache__"
        } and not (Path(directory) / name).is_symlink()]
        if "AGENTS.md" in files:
            candidate = Path(directory) / "AGENTS.md"
            if not candidate.is_symlink():
                paths.add(candidate)
    _add_non_symlink_files(paths, (root / "docs").glob("*.md"))
    _add_non_symlink_files(paths, (root / "docs/design").glob("**/*.md"))
    _add_non_symlink_files(paths, (root / "docs/decisions").glob("*.md"))
    _add_non_symlink_files(paths, (root / "docs/validation").glob("*.md"))
    _add_non_symlink_files(paths, (root / "docs/archive").glob("**/*.md"))
    _add_non_symlink_files(paths, (root / "docs/development").glob("**/*.md"))
    _add_non_symlink_files(paths, (root / "website").glob("*.md"))
    _add_non_symlink_files(paths, (root / "crates").glob("*/docs/*.md"))
    _add_non_symlink_files(paths, (root / ".agents/skills").glob("**/*.md"))
    _add_non_symlink_files(paths, (root / ".agents/roles").glob("*.md"))
    _add_non_symlink_files(paths, (root / ".agents/workflows").glob("*.md"))
    _add_non_symlink_files(paths, (root / "scripts/dev/hooks").glob("*.py"))
    paths.update(antigravity_files(root))
    paths.update(codex_files(root))
    paths.update(claude_files(root))
    return sorted(paths)


def antigravity_files(root: Path) -> set[Path]:
    """Optional Google Antigravity (`agy` CLI & App) workspace tree: agents and hooks."""
    paths: set[Path] = set()
    agents_root = root / ".agents"
    if not agents_root.is_dir() or agents_root.is_symlink():
        return paths
    custom_agents = agents_root / "agents"
    if custom_agents.is_dir() and not custom_agents.is_symlink():
        _add_non_symlink_files(paths, custom_agents.glob("*.md"))
    hooks = agents_root / "hooks.json"
    if hooks.is_file() and not hooks.is_symlink():
        paths.add(hooks)
    return paths


def codex_files(root: Path) -> set[Path]:
    """Optional Codex CLI runtime adapter tree: agents and hooks."""
    paths: set[Path] = set()
    codex = root / ".codex"
    if not codex.is_dir() or codex.is_symlink():
        return paths
    agents = codex / "agents"
    if agents.is_dir() and not agents.is_symlink():
        _add_non_symlink_files(paths, agents.glob("*.toml"))
    hooks = codex / "hooks.json"
    if hooks.is_file() and not hooks.is_symlink():
        paths.add(hooks)
    return paths


def claude_files(root: Path) -> set[Path]:
    """Optional Claude Code configuration: agents, skills, and settings."""
    paths: set[Path] = set()
    claude = root / ".claude"
    if not claude.is_dir() or claude.is_symlink():
        return paths
    _add_non_symlink_files(paths, claude.glob("agents/*.md"))
    settings = claude / "settings.json"
    if settings.is_file() and not settings.is_symlink():
        paths.add(settings)
    for skill in claude.glob("skills/*"):
        if (skill / "SKILL.md").is_file():
            # A symlinked skill is validated through its own discovery directory;
            # only its metadata is rechecked here to keep reports single.
            paths.update([skill / "SKILL.md"] if skill.is_symlink() else skill.glob("**/*.md"))
    return paths


def _blank(value: str) -> str:
    return "".join("\n" if char == "\n" else " " for char in value)


def _without_fences_only(text: str) -> str:
    lines = []
    fence = ""
    for line in text.splitlines(keepends=True):
        marker = re.match(r" {0,3}(`{3,}|~{3,})", line)
        if fence:
            lines.append(_blank(line))
            if re.match(r" {0,3}" + re.escape(fence[0]) +
                        "{" + str(len(fence)) + r",}\s*$", line):
                fence = ""
        elif marker:
            fence = marker.group(1)
            lines.append(_blank(line))
        else:
            lines.append(line)
    return "".join(lines)


def _without_comments(text: str) -> str:
    return re.sub(r"<!--.*?-->", lambda match: _blank(match[0]), text, flags=re.DOTALL)


def _without_fences(text: str) -> str:
    return _without_comments(_without_fences_only(text))


def _without_inline_code(text: str) -> str:
    return re.sub(r"(`+)(?!`)(.+?)(?<!`)\1(?!`)",
                  lambda match: _blank(match[0]), text, flags=re.DOTALL)


def _unescape(value: str) -> str:
    return re.sub(r"\\([!\"#$%&'()*+,\-./:;<=>?@\[\]\\^_`{|}~])", r"\1", value)


def _destination(text: str) -> str | None:
    """Read a Markdown destination, excluding an optional link title."""
    text = text.lstrip()
    if text.startswith("<"):
        end = text.find(">")
        return _unescape(text[1:end]) if end >= 0 else None
    depth = 0
    end = 0
    while end < len(text):
        char = text[end]
        if char == "\\" and end + 1 < len(text):
            end += 2
            continue
        if char.isspace() and depth == 0:
            break
        if char == "(":
            depth += 1
        elif char == ")":
            if depth == 0:
                break
            depth -= 1
        end += 1
    return _unescape(text[:end])


def markdown_links(text: str) -> list[tuple[int, str]]:
    """Extract inline, reference, and HTML a/img/source links, excluding code examples."""
    # Blank inline code before HTML comments so `<!--` ... `-->` spans do not swallow real links.
    visible = _without_comments(_without_inline_code(_without_fences_only(text)))
    links = []
    # Check definitions once. Shortcut/reference uses need no duplicate report.
    for match in re.finditer(r"(?m)^ {0,3}\[[^\]\n]+\]:\s*(.*)$", visible):
        destination = _destination(match[1])
        if destination is not None:
            links.append((visible.count("\n", 0, match.start()) + 1, destination))
    # Labels may contain nested brackets (for example, an image in a link).
    for match in re.finditer(r"(?<!\\)\]\(", visible):
        destination = _destination(visible[match.end():])
        if destination is not None:
            links.append((visible.count("\n", 0, match.start()) + 1, destination))
    parser = _HtmlLinkExtractor()
    parser.feed(visible)
    parser.close()
    links.extend(parser.links)
    links.sort(key=lambda item: item[0])
    return links


def markdown_anchors(text: str) -> set[str]:
    """GitHub-style heading slugs, duplicate suffixes, and explicit HTML IDs."""
    visible = _without_fences(text)
    anchors = set(re.findall(r"\b(?:id|name)=[\"']([^\"']+)[\"']",
                             _without_inline_code(visible)))
    counts: dict[str, int] = {}
    lines = visible.splitlines()
    for index, line in enumerate(lines):
        match = re.match(r" {0,3}#{1,6}\s+(.+?)\s*#*\s*$", line)
        heading = match[1] if match else None
        if (heading is None and index + 1 < len(lines) and line.strip()
                and re.fullmatch(r" {0,3}(?:=+|-+)\s*", lines[index + 1])):
            heading = line.strip()
        if heading is None:
            continue
        heading = re.sub(r"<[^>]*>", "", heading)
        heading = re.sub(r"!?\[([^\]]+)\]\([^)]*\)", r"\1", heading)
        heading = html.unescape(_unescape(heading)).lower()
        slug = "".join(char for char in heading if char in "-_ " or
                       not unicodedata.category(char).startswith(("P", "S", "C")))
        slug = slug.replace(" ", "-")
        suffix = counts.get(slug, 0)
        candidate = f"{slug}-{suffix}" if suffix else slug
        while candidate in anchors:
            suffix += 1
            candidate = f"{slug}-{suffix}"
        counts[slug] = suffix + 1
        anchors.add(candidate)
    return anchors


def _skip_worktree_paths(root: Path) -> set[str]:
    """Return repository-relative POSIX paths (and parent dirs) omitted by Git sparse-checkout."""
    env = {**os.environ, "GIT_OPTIONAL_LOCKS": "0", "GIT_NO_LAZY_FETCH": "1"}
    try:
        top = subprocess.run(
            ["git", "-C", str(root), "rev-parse", "--show-toplevel"],
            capture_output=True, check=False, env=env,
        )
        if top.returncode != 0 or Path(os.fsdecode(top.stdout.strip())).resolve() != root:
            return set()
        completed = subprocess.run(
            ["git", "-C", str(root), "-c", "core.fsmonitor=false", "ls-files", "-v", "-z"],
            capture_output=True, check=False, env=env,
        )
    except OSError:
        return set()
    if completed.returncode != 0:
        return set()
    omitted: set[str] = set()
    for raw in completed.stdout.split(b"\0"):
        if len(raw) > 2 and raw[:1] in (b"S", b"s") and raw[1:2] == b" ":
            rel = os.fsdecode(raw[2:])
            omitted.add(rel)
            parent = Path(rel).parent
            while parent != Path("."):
                omitted.add(parent.as_posix())
                parent = parent.parent
    return omitted


def _conflict_marker_issues(path: Path, text: str) -> list[Issue]:
    issues = []
    for index, line in enumerate(_without_fences(text).splitlines(), start=1):
        if CONFLICT_MARKER.match(line):
            issues.append(Issue(path, index, "merge conflict marker in maintained guidance"))
    return issues


def _budget_issues(root: Path, path: Path, text: str) -> list[Issue]:
    issues = []
    try:
        rel = path.relative_to(root).as_posix()
    except ValueError:
        return issues
    if rel == "AGENTS.md":
        size = len(text.encode("utf-8"))
        if size > ROOT_AGENTS_MAX_BYTES:
            issues.append(Issue(path, 1, f"root AGENTS.md exceeds {ROOT_AGENTS_MAX_BYTES} bytes ({size} bytes)"))
    elif rel == "docs/development/STATE.md":
        lines = len(text.splitlines())
        if lines > STATE_MAX_LINES:
            issues.append(Issue(path, 1, f"STATE.md exceeds {STATE_MAX_LINES} lines ({lines} lines)"))
        size = len(text.encode("utf-8"))
        if size > STATE_MAX_BYTES:
            issues.append(Issue(path, 1, f"STATE.md exceeds {STATE_MAX_BYTES} bytes ({size} bytes)"))
    if rel == "DESIGN.md":
        size = len(text.encode("utf-8"))
        if size > DESIGN_MAX_BYTES:
            issues.append(Issue(path, 1, f"DESIGN.md exceeds {DESIGN_MAX_BYTES} bytes ({size} bytes)"))
    elif rel.startswith("docs/design/"):
        size = len(text.encode("utf-8"))
        if size > DESIGN_SPEC_MAX_BYTES:
            issues.append(Issue(path, 1, f"{rel} exceeds {DESIGN_SPEC_MAX_BYTES} bytes ({size} bytes)"))
    if rel == "DESIGN.md" or rel.startswith("docs/design/"):
        for index, line in enumerate(text.splitlines(), start=1):
            line_bytes = len(line.encode("utf-8"))
            if line_bytes > DESIGN_MAX_LINE_BYTES:
                issues.append(Issue(path, index, f"design spec line exceeds {DESIGN_MAX_LINE_BYTES} bytes ({line_bytes} bytes)"))
            if TEST_REF.search(line):
                issues.append(Issue(path, index, "living design spec must not cite ::tests:: function paths"))
    if rel == "docs/validation.md":
        for index, line in enumerate(_without_fences(text).splitlines(), start=1):
            if PENDING_PLACEHOLDER.search(line):
                issues.append(Issue(path, index, "docs/validation.md must not contain 'pending' placeholders"))
    return issues


def _link_issues(root: Path, source: Path, text: str,
                 anchors: dict[Path, set[str]],
                 skip_worktree: set[str] | None = None) -> list[Issue]:
    issues = []
    omitted = skip_worktree or set()
    for line, destination in markdown_links(text):
        try:
            url = urlsplit(html.unescape(destination))
        except ValueError as error:
            issues.append(Issue(source, line, f"invalid link {destination!r}: {error}"))
            continue
        if url.scheme or url.netloc:
            continue
        path = unquote(url.path)
        target = ((root / path.lstrip("/")) if path.startswith("/") else
                  (source.parent / path) if path else source).resolve()
        if not target.is_relative_to(root):
            issues.append(Issue(source, line, f"local link escapes repository: {destination}"))
        elif not target.exists():
            if target.relative_to(root).as_posix() in omitted:
                continue
            issues.append(Issue(source, line, f"missing local link target: {destination}"))
        elif url.fragment and target.suffix.lower() in {".md", ".markdown"}:
            if target not in anchors:
                try:
                    anchors[target] = markdown_anchors(target.read_text(encoding="utf-8"))
                except (OSError, UnicodeError) as error:
                    issues.append(Issue(source, line, f"cannot read link target: {error}"))
                    continue
            if unquote(url.fragment) not in anchors[target]:
                issues.append(Issue(source, line, f"missing Markdown anchor: {destination}"))
    return issues


# The lookbehind leaves relative text such as "Checkout/home/..." alone, and the
# name class leaves placeholders such as "/home/<user>/" alone.
_HOME_PATH = re.compile(r"(?<![\w.-])/(?:home|Users)/([\w.-]+)")
_REDACTED_HOMES = {"", "REDACTED"}


def home_path_issues(root: Path) -> list[Issue]:
    """Report absolute home paths in text files under docs/; binary evidence is skipped."""
    issues = []
    for directory, children, files in os.walk(root / "docs", followlinks=False):
        children.sort()
        for name in sorted(files):
            path = Path(directory) / name
            if path.is_symlink():
                continue
            try:
                text = path.read_bytes().decode("utf-8")
            except UnicodeError:
                continue
            except OSError as error:
                issues.append(Issue(path, 1, f"cannot read documentation: {error}"))
                continue
            for match in _HOME_PATH.finditer(text):
                if match.group(1).rstrip(".") in _REDACTED_HOMES:
                    continue
                line = text.count("\n", 0, match.start()) + 1
                issues.append(Issue(path, line, f"absolute home path {match.group(0)}: write "
                                    "<worktree>/ or a prefix the record defines once"))
    return issues


# Image metadata. Pixels need the template scan in scripts/native_qa; this
# covers the text a tool can embed: PNG tEXt, zTXt, iTXt (XMP included) and
# eXIf chunks, JPEG APP1 EXIF/XMP and COM segments, SVG source, and the
# printable runs of any other image format or of a PNG/JPEG that does not parse.
# ICC profiles, Photoshop resources and C2PA manifests are not text chunks.
IMAGE_SUFFIXES = {".png", ".jpg", ".jpeg", ".gif", ".webp", ".svg", ".avif", ".heic", ".heif",
                  ".icns", ".ico", ".bmp", ".tif", ".tiff"}
MAX_IMAGE_BYTES = 32 * 1024 * 1024
MAX_INFLATED_BYTES = 1024 * 1024  # decompressed text per image, all chunks together
PRIVATE_STRINGS_ENV = "GITTURTLE_PRIVATE_STRINGS_FILE"
PRIVATE_STRINGS_FILE = Path(".local/privacy/private-strings.txt")
_PNG_SIGNATURE = b"\x89PNG\r\n\x1a\n"
_XMP_KEYWORD = b"XML:com.adobe.xmp"
_WINDOWS_HOME = re.compile(r"(?i)(?<![\w.-])[a-z]:[\\/]+users[\\/]+([\w.-]+)")
_EMAIL = re.compile(r"(?<![\w.+-])[\w.+-]+@((?:[A-Za-z0-9-]+\.)+[A-Za-z]{2,})(?![\w-])", re.ASCII)
_EXAMPLE_DOMAINS = ("example.com", "example.org", "example.net")
_EXAMPLE_TLDS = ("invalid", "example")


def _inflate(data: bytes, budget: list[int]) -> tuple[bytes, bool]:
    """Decompressed text within the image's remaining budget, and whether the whole stream fit."""
    if budget[0] <= 0:
        return b"", False
    inflater = zlib.decompressobj()
    try:
        text = inflater.decompress(data, budget[0])
    except zlib.error:
        return b"", False
    budget[0] -= len(text)
    return text, inflater.eof and not inflater.unconsumed_tail


def _png_texts(data: bytes):
    """(segment, bytes, complete) for each PNG text and EXIF chunk; ValueError if the file does not parse.

    Compressed text shares one MAX_INFLATED_BYTES budget per image. The first
    chunk that does not fit or does not decompress is yielded incomplete and
    ends the parse, so the image is reported as not fully checked.
    """
    if not data.startswith(_PNG_SIGNATURE):
        raise ValueError("not a PNG")
    budget = [MAX_INFLATED_BYTES]
    offset = len(_PNG_SIGNATURE)
    while offset + 12 <= len(data):
        length = int.from_bytes(data[offset:offset + 4], "big")
        kind = data[offset + 4:offset + 8]
        body = data[offset + 8:offset + 8 + length]
        if len(body) != length:
            raise ValueError("truncated chunk")
        if kind == b"tEXt":
            yield "PNG tEXt", body, True
        elif kind == b"zTXt":
            keyword, _, rest = body.partition(b"\0")
            yield "PNG zTXt", keyword, True
            text, complete = _inflate(rest[1:], budget)
            yield "PNG zTXt", text, complete
            if not complete:
                return
        elif kind == b"iTXt":
            keyword, _, rest = body.partition(b"\0")
            compressed, rest = rest[:1] == b"\1", rest[2:]
            language, _, rest = rest.partition(b"\0")
            translated, _, text = rest.partition(b"\0")
            segment = "PNG iTXt XMP" if keyword == _XMP_KEYWORD else "PNG iTXt"
            yield segment, b"\0".join((keyword, language, translated)), True
            text, complete = _inflate(text, budget) if compressed else (text, True)
            yield segment, text, complete
            if not complete:
                return
        elif kind == b"eXIf":
            yield "PNG eXIf", body, True
        elif kind == b"IEND":
            return
        offset += 12 + length
    raise ValueError("no IEND chunk")


def _jpeg_texts(data: bytes):
    """(segment, bytes, complete) for JPEG APP1 EXIF/XMP and COM segments; ValueError if it does not parse."""
    if not data.startswith(b"\xff\xd8"):
        raise ValueError("not a JPEG")
    offset = 2
    while offset + 2 <= len(data):
        if data[offset] != 0xFF:
            raise ValueError("expected a marker")
        marker = data[offset + 1]
        if marker == 0xFF:
            offset += 1
            continue
        if marker == 0xD9:
            return
        if marker == 0x01 or 0xD0 <= marker <= 0xD7:
            offset += 2
            continue
        length = int.from_bytes(data[offset + 2:offset + 4], "big")
        body = data[offset + 4:offset + 2 + length]
        if length < 2 or len(body) != length - 2:
            raise ValueError("truncated segment")
        if marker == 0xE1 and body.startswith(b"Exif\0"):
            yield "JPEG APP1 EXIF", body[6:], True
        elif marker == 0xE1 and body.startswith(b"http://ns.adobe.com/"):
            yield "JPEG APP1 XMP", body.partition(b"\0")[2], True
        elif marker == 0xFE:
            yield "JPEG COM", body, True
        offset += 2 + length
        if marker == 0xDA:
            # Entropy-coded data: skip to the next marker that is not a stuffed byte or restart.
            while True:
                offset = data.find(b"\xff", offset)
                if offset < 0 or offset + 1 >= len(data):
                    return
                if data[offset + 1] != 0 and not 0xD0 <= data[offset + 1] <= 0xD7:
                    break
                offset += 2
    raise ValueError("no end of image")


def _image_texts(path: Path, data: bytes):
    """Yield (segment, bytes, complete) lazily, choosing the parser by content: some tracked .png
    files are JPEG data. A PNG or JPEG that stops parsing is then scanned whole."""
    if path.suffix.lower() == ".svg":
        yield "SVG source", data, True
        return
    parser = (_png_texts if data.startswith(_PNG_SIGNATURE) else
              _jpeg_texts if data.startswith(b"\xff\xd8") else None)
    if parser is not None:
        try:
            yield from parser(data)
            return
        except ValueError:
            pass
    yield "embedded bytes", data, True


def _decodings(data: bytes):
    """Text chunks are Latin-1 or UTF-8; EXIF also holds UTF-16 (the Windows XP* tags). One at a time."""
    yield data.decode("latin-1")
    yield data.decode("utf-8", "replace")
    yield data.decode("utf-16-le", "replace")
    yield data[1:].decode("utf-16-le", "replace")


def _personal_email(domain: str) -> bool:
    domain = domain.lower()
    return not (domain.rsplit(".", 1)[-1] in _EXAMPLE_TLDS or
                any(domain == name or domain.endswith("." + name) for name in _EXAMPLE_DOMAINS))


def metadata_findings(text: str, private: list[str]) -> list[str]:
    """Categories of personal data in decoded metadata; never the matched text itself."""
    found = []
    homes = [*_HOME_PATH.finditer(text), *_WINDOWS_HOME.finditer(text)]
    if any(match.group(1).rstrip(".") not in _REDACTED_HOMES for match in homes):
        found.append("an absolute home path")
    if any(_personal_email(match.group(1)) for match in _EMAIL.finditer(text)):
        found.append("an email address")
    folded = text.casefold()
    if any(value.casefold() in folded for value in private):
        found.append("a configured private string")
    return found


def _checkout_roots(root: Path) -> list[Path]:
    """This checkout, then the main checkout that owns its Git directory (for a linked worktree)."""
    roots = [root]
    common = subprocess.run(["git", "-C", str(root), "rev-parse", "--path-format=absolute", "--git-common-dir"],
                            capture_output=True, text=True, check=False)
    if common.returncode == 0 and common.stdout.strip():
        main = Path(common.stdout.strip()).parent
        if main != root and main.is_dir():
            roots.append(main)
    return roots


def private_strings(root: Path) -> tuple[list[str], list[Issue]]:
    """Strings from GITTURTLE_PRIVATE_STRINGS_FILE or the git-ignored .local/privacy/private-strings.txt.

    One string per line; blank lines and lines starting with # are ignored. The
    file is never tracked, and no report repeats a line from it.
    """
    override = os.environ.get(PRIVATE_STRINGS_ENV, "")
    candidates = [Path(override)] if override else [base / PRIVATE_STRINGS_FILE for base in _checkout_roots(root)]
    for path in candidates:
        if not override and not path.is_file():
            continue
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
        except (OSError, UnicodeError) as error:
            return [], [Issue(path, 1, f"cannot read the private strings file: {type(error).__name__}")]
        values, issues = [], []
        for number, line in enumerate(lines, 1):
            value = line.strip()
            if not value or value.startswith("#"):
                continue
            if len(value) < 3:
                issues.append(Issue(path, number, "private strings shorter than 3 characters would match "
                                    "almost any metadata; lengthen or remove this line"))
            else:
                values.append(value)
        return values, issues
    return [], []


def tracked_images(root: Path) -> list[Path]:
    """Every tracked image when root is a Git work tree's top level, otherwise every image beneath it."""
    top = subprocess.run(["git", "-C", str(root), "rev-parse", "--show-toplevel"],
                         capture_output=True, text=True, check=False)
    if top.returncode == 0 and Path(top.stdout.strip()).resolve() == root:
        listed = subprocess.run(["git", "-C", str(root), "ls-files", "-z", "--cached", "--full-name"],
                                capture_output=True, check=False, env={**os.environ, "GIT_OPTIONAL_LOCKS": "0"})
        if listed.returncode == 0:
            names = [os.fsdecode(name) for name in listed.stdout.split(b"\0") if name]
            return sorted(root / name for name in names if Path(name).suffix.lower() in IMAGE_SUFFIXES)
    images = []
    for directory, children, files in os.walk(root, followlinks=False):
        children[:] = sorted(name for name in children if name not in {".git", ".local", "target", "node_modules"})
        images += [Path(directory) / name for name in sorted(files) if Path(name).suffix.lower() in IMAGE_SUFFIXES]
    return images


def image_metadata_issues(root: Path) -> list[Issue]:
    """Report personal data in the metadata of every tracked image, naming only the segment and category."""
    private, issues = private_strings(root)
    for path in tracked_images(root):
        if path.is_symlink() or not path.is_file():
            continue
        try:
            with path.open("rb") as stream:
                data = stream.read(MAX_IMAGE_BYTES + 1)
        except OSError as error:
            issues.append(Issue(path, 1, f"cannot read image: {error.strerror}"))
            continue
        if len(data) > MAX_IMAGE_BYTES:
            issues.append(Issue(path, 1, f"image exceeds the {MAX_IMAGE_BYTES >> 20} MiB metadata scan bound"))
            continue
        reported = set()
        for segment, payload, complete in _image_texts(path, data):
            if not complete:
                issues.append(Issue(path, 1, f"image metadata {segment} exceeds the {MAX_INFLATED_BYTES >> 10} KiB "
                                    "decompressed-text budget per image or does not decompress; the image was "
                                    "not fully checked"))
            for category in dict.fromkeys(found for text in _decodings(payload)
                                          for found in metadata_findings(text, private)):
                if (segment, category) not in reported:
                    reported.add((segment, category))
                    issues.append(Issue(path, 1, f"image metadata {segment} holds {category}; "
                                        "strip or rewrite that metadata"))
    return issues


def _frontmatter_strings(text: str) -> tuple[dict[str, str], list[str]]:
    """Parse the scalar metadata subset used by skills, without a YAML package.

    Unrelated metadata is ignored. Required fields support plain/quoted strings
    and indented literal/folded block strings; structured values are rejected.
    """
    lines = text.splitlines()
    if not lines or lines[0] != "---":
        return {}, ["skill must begin with --- frontmatter"]
    try:
        end = lines.index("---", 1)
    except ValueError:
        return {}, ["skill frontmatter has no closing ---"]
    values = {}
    errors = []
    index = 1
    while index < end:
        match = re.match(r"^(name|description):\s*(.*)$", lines[index])
        index += 1
        if not match:
            continue
        key, value = match.groups()
        if key in values:
            errors.append(f"duplicate skill field: {key}")
        if value in {"|", "|-", "|+", ">", ">-", ">+"}:
            parts = []
            while index < end and (not lines[index] or lines[index][0].isspace()):
                parts.append(lines[index].strip())
                index += 1
            value = (" " if value.startswith(">") else "\n").join(parts)
        elif value.startswith("\""):
            try:
                value = tomllib.loads("value = " + value)["value"]
            except tomllib.TOMLDecodeError:
                errors.append(f"invalid quoted skill field: {key}")
                value = ""
        elif value.startswith("'"):
            match_quote = re.fullmatch(r"'((?:[^']|'')*)'\s*(?:#.*)?", value)
            if match_quote:
                value = match_quote[1].replace("''", "'")
            else:
                errors.append(f"invalid quoted skill field: {key}")
                value = ""
        else:
            if re.search(r"\s#", value):
                errors.append(
                    f"unquoted '#' in skill field {key}; quote the value so YAML does not truncate it"
                )
            value = re.split(r"\s+#", value, maxsplit=1)[0].strip()
            if (value.startswith(("[", "{", "&", "*", "!")) or
                    value.lower() in {"true", "false", "null", "~"} or
                    re.fullmatch(r"[-+]?\d+(?:\.\d+)?", value)):
                errors.append(f"skill field must be a string: {key}")
                value = ""
        values[key] = value
    return values, errors


def _skill_issues(path: Path, text: str) -> list[Issue]:
    fields, errors = _frontmatter_strings(text)
    issues = [Issue(path, 1, error) for error in errors]
    for key in ("name", "description"):
        if not fields.get(key, "").strip():
            issues.append(Issue(path, 1, f"skill requires a nonempty {key}"))
    if fields.get("name"):
        if fields["name"] != path.parent.name:
            issues.append(Issue(path, 1, "skill name must match its directory"))
        if not re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", fields["name"]):
            issues.append(Issue(path, 1, "skill name must use lowercase letters, digits, and hyphens"))
        if len(fields["name"]) > SKILL_NAME_MAX_CHARS:
            issues.append(Issue(path, 1, f"skill name exceeds {SKILL_NAME_MAX_CHARS} characters"))
    if fields.get("description") and len(fields["description"]) > SKILL_DESCRIPTION_MAX_CHARS:
        issues.append(Issue(path, 1, f"skill description exceeds {SKILL_DESCRIPTION_MAX_CHARS} characters"))
    return issues


AGENT_PERMISSION_MODES = {"default", "acceptEdits", "auto", "dontAsk", "bypassPermissions", "plan", "manual"}
AGENT_LIST_FIELDS = ("tools", "disallowedTools", "skills")
BUILTIN_AGENT_NAMES = {"Explore"}  # the documented built-in override keeps its capitalized name
_PROJECT_DIR = re.compile(r"(?:\$\{CLAUDE_PROJECT_DIR\}|\$\(git rev-parse --show-toplevel\))/([^\s\"'`]+)")
_RELATIVE_SCRIPT = re.compile(r"(?:^|\s)[\"']?((?:\.\.?/)+[^\s\"'`]+)[\"']?")


def _frontmatter_values(text: str) -> tuple[dict[str, object], list[str]]:
    """Parse the scalar/list subset of YAML used by Claude agent frontmatter."""
    lines = text.splitlines()
    if not lines or lines[0] != "---":
        return {}, ["agent must begin with --- frontmatter"]
    try:
        end = lines.index("---", 1)
    except ValueError:
        return {}, ["agent frontmatter has no closing ---"]
    values: dict[str, object] = {}
    errors: list[str] = []
    index = 1
    while index < end:
        line = lines[index]
        index += 1
        match = re.match(r"^([A-Za-z][A-Za-z0-9_-]*):\s*(.*)$", line)
        if not match:
            if line.strip() and not line.startswith(" "):
                errors.append(f"unreadable frontmatter line: {line.strip()!r}")
            continue
        key, value = match.groups()
        if key in values:
            errors.append(f"duplicate agent field: {key}")
        value = value.strip()
        if value == "":
            items = []
            while index < end and re.match(r"^\s+-\s*", lines[index]):
                items.append(re.sub(r"^\s+-\s*", "", lines[index]).strip().strip("\"'"))
                index += 1
            values[key] = items
        elif value.startswith("\""):
            try:
                values[key] = tomllib.loads("value = " + value)["value"]
            except tomllib.TOMLDecodeError:
                errors.append(f"invalid quoted agent field: {key}")
                values[key] = ""
        elif value.startswith("'"):
            match_quote = re.fullmatch(r"'((?:[^']|'')*)'\s*(?:#.*)?", value)
            if match_quote:
                values[key] = match_quote[1].replace("''", "'")
            else:
                errors.append(f"invalid quoted agent field: {key}")
                values[key] = ""
        else:
            if re.search(r"\s#", value) and key == "description":
                errors.append(
                    f"unquoted '#' in agent field {key}; quote the value so YAML does not truncate it"
                )
            value = re.split(r"\s+#", value, maxsplit=1)[0].strip()
            if value.startswith("[") and value.endswith("]"):
                values[key] = [item.strip().strip("\"'") for item in value[1:-1].split(",") if item.strip()]
            elif value.startswith(("{", "&", "*", "!", "|", ">")):
                values[key] = None
                errors.append(f"unsupported agent field value: {key}")
            else:
                values[key] = value
    return values, errors


def _claude_agent_issues(path: Path, text: str, names: dict[str, Path]) -> list[Issue]:
    fields, errors = _frontmatter_values(text)
    issues = [Issue(path, 1, error) for error in errors]
    name = fields.get("name")
    if not isinstance(name, str) or not name.strip():
        issues.append(Issue(path, 1, "agent requires a nonempty name"))
    else:
        if name != path.stem:
            issues.append(Issue(path, 1, "agent name must match its file name"))
        if name not in BUILTIN_AGENT_NAMES and not re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", name):
            issues.append(Issue(path, 1, "agent name must use lowercase letters, digits, and hyphens"))
        if name in names:
            issues.append(Issue(path, 1, f"duplicate agent name {name!r}; also in {names[name]}"))
        names[name] = path
    description = fields.get("description")
    if not isinstance(description, str) or not description.strip():
        issues.append(Issue(path, 1, "agent requires a nonempty description"))
    model = fields.get("model")
    if model is not None and model != "inherit":
        issues.append(Issue(path, 1, "agent model must be omitted or inherit to inherit session settings"))
    for key in ("effort", "temperature"):
        if fields.get(key) is not None:
            issues.append(Issue(path, 1, f"agent {key} must be omitted to inherit session settings"))
    for key, allowed in (("permissionMode", AGENT_PERMISSION_MODES),
                         ("memory", {"user", "project", "local"}), ("isolation", {"worktree"})):
        value = fields.get(key)
        if value is not None and value not in allowed:
            issues.append(Issue(path, 1, f"agent {key} must be one of {', '.join(sorted(allowed))}"))
    for key in ("background", "omitClaudeMd"):
        value = fields.get(key)
        if value is not None and value not in {"true", "false"}:
            issues.append(Issue(path, 1, f"agent {key} must be true or false"))
    turns = fields.get("maxTurns")
    if turns is not None and not (isinstance(turns, str) and turns.isdecimal() and int(turns) > 0):
        issues.append(Issue(path, 1, "agent maxTurns must be a positive integer"))
    for key in AGENT_LIST_FIELDS:
        value = fields.get(key)
        if value is None:
            continue
        items = value if isinstance(value, list) else [item.strip() for item in value.split(",")]
        if not items or any(not item for item in items):
            issues.append(Issue(path, 1, f"agent {key} must be a nonempty list or comma-separated names"))
    body = text.split("---", 2)[-1] if text.startswith("---") else ""
    if not body.strip():
        issues.append(Issue(path, 1, "agent requires instructions after the frontmatter"))
    return issues


def _antigravity_agent_issues(path: Path, text: str, names: dict[str, Path]) -> list[Issue]:
    fields, errors = _frontmatter_values(text)
    issues = [Issue(path, 1, error) for error in errors]
    name = fields.get("name")
    if not isinstance(name, str) or not name.strip():
        issues.append(Issue(path, 1, "agent requires a nonempty name"))
    else:
        if name != path.stem:
            issues.append(Issue(path, 1, "agent name must match its file name"))
        if not re.fullmatch(r"[a-z0-9]+(?:-[a-z0-9]+)*", name):
            issues.append(Issue(path, 1, "agent name must use lowercase letters, digits, and hyphens"))
        if name in names:
            issues.append(Issue(path, 1, f"duplicate agent name {name!r}; also in {names[name]}"))
        names[name] = path
    description = fields.get("description")
    if not isinstance(description, str) or not description.strip():
        issues.append(Issue(path, 1, "agent requires a nonempty description"))
    for key in ("model", "effort", "temperature"):
        if fields.get(key) is not None:
            issues.append(Issue(path, 1, f"agent {key} must be omitted to inherit session settings"))
    for key in ("subagent", "mainAgent", "excludeDefaultComponents"):
        value = fields.get(key)
        if value is not None and value not in {"true", "false"}:
            issues.append(Issue(path, 1, f"agent {key} must be true or false"))
    policy = fields.get("commandExecutionPolicy")
    if policy is not None and policy not in {"off", "auto", "eager", "sandbox"}:
        issues.append(Issue(path, 1, "agent commandExecutionPolicy must be off, auto, eager, or sandbox"))
    tools = fields.get("tools")
    if tools is not None:
        items = tools if isinstance(tools, list) else [item.strip() for item in str(tools).split(",")]
        if not items or any(not item for item in items):
            issues.append(Issue(path, 1, "agent tools must be a nonempty list"))
        else:
            for tool in items:
                if tool not in ANTIGRAVITY_VALID_TOOLS:
                    issues.append(Issue(path, 1, f"unsupported Antigravity agent tool {tool!r}"))
    body = text.split("---", 2)[-1] if text.startswith("---") else ""
    if not body.strip():
        issues.append(Issue(path, 1, "agent requires instructions after the frontmatter"))
    return issues


def _antigravity_hook_handler_issues(
    root: Path,
    path: Path,
    label: str,
    entry: object,
) -> list[Issue]:
    issues: list[Issue] = []
    if not isinstance(entry, dict):
        return [Issue(path, 1, f"{label} handler must be a JSON object")]
    if "hooks" in entry and "command" not in entry:
        return [Issue(path, 1, f"{label} uses a flat handler list, not a matcher/hooks group")]
    hook_type = entry.get("type", "command")
    if not isinstance(hook_type, str) or hook_type != "command":
        issues.append(Issue(path, 1, f"{label} hook type must be 'command'"))
    if "timeout" in entry:
        timeout = entry["timeout"]
        if isinstance(timeout, bool) or not isinstance(timeout, int) or timeout <= 0:
            issues.append(Issue(path, 1, f"{label} timeout must be a positive integer"))
        elif timeout > 3600:
            issues.append(Issue(path, 1, f"{label} timeout must be in seconds (<= 3600, got {timeout})"))
    command = entry.get("command")
    if not isinstance(command, str) or not command.strip():
        issues.append(Issue(path, 1, f"{label} command hook needs a nonempty command string"))
        return issues
    if "${CLAUDE_PROJECT_DIR}" in command or "${GEMINI_PROJECT_DIR}" in command:
        issues.append(
            Issue(
                path,
                1,
                f"{label} Antigravity command must not reference ${{CLAUDE_PROJECT_DIR}} or ${{GEMINI_PROJECT_DIR}}",
            )
        )
    for relative in _PROJECT_DIR.findall(command):
        if not (root / relative).exists():
            issues.append(Issue(path, 1, f"hook command references a missing file: {relative}"))
    for relative in _RELATIVE_SCRIPT.findall(command):
        resolved = (path.parent / relative).resolve()
        if not resolved.exists():
            issues.append(Issue(path, 1, f"hook command references a missing file: {relative}"))
    return issues


def _antigravity_hooks_issues(root: Path, path: Path, text: str) -> list[Issue]:
    try:
        config = json.loads(text)
    except ValueError as error:
        return [Issue(path, 1, f"invalid Antigravity hooks JSON: {error}")]
    if not isinstance(config, dict):
        return [Issue(path, 1, "Antigravity hooks.json must be a JSON object keyed by hook name")]
    issues: list[Issue] = []
    for hook_name, spec in config.items():
        if hook_name == "hooks":
            issues.append(
                Issue(
                    path,
                    1,
                    "Antigravity .agents/hooks.json uses top-level named hooks, not a top-level 'hooks' wrapper",
                )
            )
            continue
        if not isinstance(hook_name, str) or not hook_name.strip():
            issues.append(Issue(path, 1, "Antigravity hook name must be a nonempty string"))
            continue
        if not isinstance(spec, dict):
            issues.append(Issue(path, 1, f"Antigravity hook {hook_name!r} must be a JSON object"))
            continue
        for key, value in spec.items():
            if key == "enabled":
                if not isinstance(value, bool):
                    issues.append(Issue(path, 1, f"Antigravity hook {hook_name!r} enabled must be a boolean"))
                continue
            if key not in ANTIGRAVITY_HOOK_EVENTS:
                issues.append(Issue(path, 1, f"unsupported Antigravity hook event {key!r} in {hook_name!r}"))
                continue
            if not isinstance(value, list):
                issues.append(Issue(path, 1, f"Antigravity hook {hook_name!r}.{key} must be a list"))
                continue
            if key in ANTIGRAVITY_GROUPED_EVENTS:
                for group in value:
                    if not isinstance(group, dict) or not isinstance(group.get("hooks"), list):
                        issues.append(Issue(path, 1, f"Antigravity hook {hook_name!r}.{key} entries need a hooks list"))
                        continue
                    matcher = group.get("matcher")
                    if matcher is not None and not isinstance(matcher, str):
                        issues.append(Issue(path, 1, f"Antigravity hook {hook_name!r}.{key} matcher must be a string"))
                    for entry in group["hooks"]:
                        issues.extend(_antigravity_hook_handler_issues(root, path, f"{hook_name}.{key}", entry))
            else:
                for entry in value:
                    issues.extend(_antigravity_hook_handler_issues(root, path, f"{hook_name}.{key}", entry))
    return issues


def _settings_issues(root: Path, path: Path, text: str) -> list[Issue]:
    rel = path.relative_to(root).as_posix()
    if rel == ".agents/hooks.json":
        return _antigravity_hooks_issues(root, path, text)
    try:
        settings = json.loads(text)
    except ValueError as error:
        return [Issue(path, 1, f"invalid settings JSON: {error}")]
    if not isinstance(settings, dict):
        return [Issue(path, 1, "settings must be a JSON object")]
    issues = []
    permissions = settings.get("permissions", {})
    if not isinstance(permissions, dict):
        issues.append(Issue(path, 1, "permissions must be an object"))
    else:
        for key in ("allow", "deny", "ask"):
            rules = permissions.get(key, [])
            if not isinstance(rules, list) or any(not isinstance(rule, str) or not rule for rule in rules):
                issues.append(Issue(path, 1, f"permissions.{key} must be a list of rule strings"))
    hooks = settings.get("hooks", {})
    if not isinstance(hooks, dict):
        return issues + [Issue(path, 1, "hooks must be an object keyed by event")]
    for event, groups in hooks.items():
        if event in DEPRECATED_GEMINI_EVENTS:
            issues.append(Issue(path, 1, f"hooks.{event} is a deprecated Gemini CLI hook event"))
        if not isinstance(groups, list):
            issues.append(Issue(path, 1, f"hooks.{event} must be a list"))
            continue
        for group in groups:
            entries = group.get("hooks") if isinstance(group, dict) else None
            if not isinstance(entries, list):
                issues.append(Issue(path, 1, f"hooks.{event} entries need a hooks list"))
                continue
            for entry in entries:
                if not isinstance(entry, dict) or not isinstance(entry.get("type"), str):
                    issues.append(Issue(path, 1, f"hooks.{event} hook needs a type"))
                    continue
                if "timeout" in entry:
                    timeout = entry["timeout"]
                    if isinstance(timeout, bool) or not isinstance(timeout, int) or timeout <= 0:
                        issues.append(Issue(path, 1, f"hooks.{event} timeout must be a positive integer"))
                    elif timeout > 3600:
                        issues.append(
                            Issue(path, 1, f"hooks.{event} timeout must be in seconds (<= 3600, got {timeout})")
                        )
                command = entry.get("command")
                if entry["type"] == "command" and not isinstance(command, str):
                    issues.append(Issue(path, 1, f"hooks.{event} command hook needs a command string"))
                    continue
                cmd_text = command or ""
                if "${GEMINI_PROJECT_DIR}" in cmd_text:
                    issues.append(Issue(path, 1, f"hooks.{event} command must not reference deprecated ${{GEMINI_PROJECT_DIR}}"))
                elif rel == ".codex/hooks.json" and "${CLAUDE_PROJECT_DIR}" in cmd_text:
                    issues.append(
                        Issue(
                            path,
                            1,
                            f"hooks.{event} Codex command must not reference ${{CLAUDE_PROJECT_DIR}}",
                        )
                    )
                for relative in _PROJECT_DIR.findall(cmd_text):
                    if not (root / relative).exists():
                        issues.append(Issue(path, 1, f"hook command references a missing file: {relative}"))
    return issues


def _is_forbidden_vendor_shim(name_lower: str, rel_lower: str) -> bool:
    return (
        name_lower in FORBIDDEN_VENDOR_SHIM_NAMES_LOWER
        or rel_lower in FORBIDDEN_VENDOR_SHIM_PATHS_LOWER
        or rel_lower.endswith(FORBIDDEN_VENDOR_SHIM_SUFFIXES_LOWER)
    )


def _forbidden_entry_issue(candidate: Path, rel: str, name_lower: str, rel_lower: str) -> Issue | None:
    if _is_forbidden_vendor_shim(name_lower, rel_lower):
        return Issue(candidate, 1, f"vendor instruction shim {rel} is forbidden; put instructions in AGENTS.md")
    if rel_lower == ".gemini" or rel_lower.endswith("/.gemini"):
        return Issue(
            candidate,
            1,
            "deprecated Gemini CLI .gemini/ directory is forbidden; use .agents/ (Antigravity agy CLI & App) and AGENTS.md",
        )
    if rel_lower == ".claude/rules" or rel_lower.endswith("/.claude/rules"):
        return Issue(
            candidate,
            1,
            "Claude-only .claude/rules/ directory is forbidden; put rules in root or subdirectory AGENTS.md",
        )
    if rel_lower == ".claude/hooks" or rel_lower.endswith("/.claude/hooks"):
        return Issue(
            candidate,
            1,
            "Claude-only .claude/hooks/ directory is forbidden; put shared hooks in scripts/dev/hooks/",
        )
    if candidate.is_symlink():
        if rel_lower in RUNTIME_CONFIG_PATHS_LOWER:
            return Issue(candidate, 1, f"runtime config path must not be a symlink: {rel}")
        if name_lower in FORBIDDEN_VENDOR_SHIM_PARENT_NAMES_LOWER or rel_lower == ".github":
            return Issue(candidate, 1, f"vendor shim parent path must not be a symlink: {rel}")
    elif rel_lower in RUNTIME_CONFIG_PATHS_LOWER and rel != rel_lower:
        return Issue(candidate, 1, f"runtime config path must be lowercase: {rel}")
    return None


def _vendor_shim_issues(root: Path) -> list[Issue]:
    """Reject vendor-specific instruction shims, retired Claude-only dirs, and symlinked runtime configs."""
    issues: list[Issue] = []
    skipped_dirs = {".git", ".local", "target", "node_modules", ".agent", "__pycache__"}
    for directory, children, files in os.walk(root, followlinks=False):
        dir_path = Path(directory)
        next_children: list[str] = []
        for name in sorted(children):
            if name in skipped_dirs:
                continue
            candidate = dir_path / name
            rel = candidate.relative_to(root).as_posix()
            rel_lower = rel.lower()
            issue = _forbidden_entry_issue(candidate, rel, name.lower(), rel_lower)
            if issue is not None:
                issues.append(issue)
                # Still inspect children of a wrong-case non-symlink runtime root
                # (for example `.Claude/Rules/` or `.Claude/Hooks/`).
                if not candidate.is_symlink() and rel_lower in RUNTIME_CONFIG_PATHS_LOWER and rel != rel_lower:
                    next_children.append(name)
                continue
            if not candidate.is_symlink():
                next_children.append(name)
        children[:] = next_children

        for name in sorted(files):
            candidate = dir_path / name
            rel = candidate.relative_to(root).as_posix()
            issue = _forbidden_entry_issue(candidate, rel, name.lower(), rel.lower())
            if issue is not None:
                issues.append(issue)
    return issues


def _hook_issues(path: Path, text: str) -> list[Issue]:
    try:
        ast.parse(text, filename=str(path))
    except SyntaxError as error:
        return [Issue(path, error.lineno or 1, f"hook does not parse: {error.msg}")]
    return []


def _agent_issues(path: Path, text: str, names: dict[str, Path]
                  ) -> tuple[list[Issue], str]:
    try:
        fields = tomllib.loads(text)
    except tomllib.TOMLDecodeError as error:
        return [Issue(path, 1, f"invalid agent TOML: {error}")], ""
    issues = []
    for key in ("name", "description", "developer_instructions"):
        if not isinstance(fields.get(key), str) or not fields[key].strip():
            issues.append(Issue(path, 1, f"agent requires a nonempty string {key}"))
    for key in ("model", "effort", "model_reasoning_effort", "reasoning_effort", "temperature"):
        if key in fields:
            issues.append(Issue(path, 1, f"agent {key} must be omitted to inherit session settings"))
    name = fields.get("name")
    if isinstance(name, str) and name.strip():
        if name in names:
            issues.append(Issue(path, 1, f"duplicate agent name {name!r}; also in {names[name]}"))
        names[name] = path
    instructions = fields.get("developer_instructions", "")
    return issues, instructions if isinstance(instructions, str) else ""


CLI_CODE_SPAN_RE = re.compile(r"`(python3\s+(?:-B\s+)?scripts/[^`]+)`")
CLI_FENCE_LINE_RE = re.compile(r"^\s*(?:\$\s+)?(python3\s+(?:-B\s+)?scripts/\S+.*)$")
ADR_FILE_RE = re.compile(r"^(\d{4})-[a-z0-9-]+\.md$")
ADR_LINK_RE = re.compile(r"\[[^\]]+\]\((\d{4}-[a-z0-9-]+\.md)\)")


def _inspect_script_cli(script: Path) -> tuple[set[str], set[str], bool]:
    """Statically inspect a Python script's AST for argparse subcommands and flags.

    Returns `(subcommands, flags, has_subparsers)`. Zero execution side effects.
    """
    try:
        tree = ast.parse(script.read_text(encoding="utf-8", errors="replace"), filename=str(script))
    except (OSError, SyntaxError):
        return set(), set(), False
    subcommands: set[str] = set()
    flags: set[str] = {"-h", "--help"}
    has_subparsers = False

    def _const_strings(node: ast.AST) -> list[str]:
        if isinstance(node, ast.Constant) and isinstance(node.value, str):
            return [node.value]
        if isinstance(node, (ast.Tuple, ast.List, ast.Set)):
            items: list[str] = []
            for elt in node.elts:
                items.extend(_const_strings(elt))
            return items
        return []

    for node in ast.walk(tree):
        if not isinstance(node, ast.Call):
            continue
        func = node.func
        attr = func.attr if isinstance(func, ast.Attribute) else None
        if attr == "add_subparsers":
            has_subparsers = True
        elif attr == "add_parser" and node.args:
            has_subparsers = True
            for name in _const_strings(node.args[0]):
                subcommands.add(name)
            for kw in node.keywords:
                if kw.arg == "aliases":
                    for alias in _const_strings(kw.value):
                        subcommands.add(alias)
        elif attr == "add_argument":
            for arg in node.args:
                for opt in _const_strings(arg):
                    if opt.startswith("-"):
                        flags.add(opt)
    return subcommands, flags, has_subparsers


def _cli_command_issues(
    root: Path,
    path: Path,
    text: str,
    cli_cache: dict[Path, tuple[set[str], set[str], bool]],
) -> list[Issue]:
    """Smoke-check documented `python3 scripts/...` commands against script paths and argparse."""
    rel_parts = path.relative_to(root).parts
    is_target = (
        path.name == "AGENTS.md"
        or (len(rel_parts) >= 2 and rel_parts[0] == ".agents" and rel_parts[1] in ("skills", "roles", "workflows"))
    )
    if not is_target:
        return []

    candidates: list[tuple[int, str]] = []
    in_fence = False
    for lineno, line in enumerate(text.splitlines(), start=1):
        stripped = line.strip()
        if stripped.startswith("```"):
            in_fence = not in_fence
            continue
        if in_fence:
            match = CLI_FENCE_LINE_RE.match(line)
            if match:
                candidates.append((lineno, match.group(1)))
        else:
            for match in CLI_CODE_SPAN_RE.finditer(line):
                candidates.append((lineno, match.group(1)))

    issues: list[Issue] = []
    for lineno, raw_cmd in candidates:
        # Stop at shell command separators (`&&`, `||`, `|`, `;`) when validating a single invocation.
        cmd_part = re.split(r"\s*(?:&&|\|\||\||;)\s*", raw_cmd, maxsplit=1)[0].strip()
        tokens = cmd_part.split()
        idx = 1
        while idx < len(tokens) and tokens[idx].startswith("-"):
            idx += 1
        if idx >= len(tokens):
            continue
        script_rel = tokens[idx].rstrip(",.)]:;")
        if "<" in script_rel or "*" in script_rel or "..." in script_rel or not script_rel.endswith(".py"):
            continue
        script_path = (root / script_rel).resolve()
        try:
            script_path.relative_to(root)
        except ValueError:
            continue
        if not script_path.is_file():
            issues.append(Issue(path, lineno, f"documented CLI script does not exist: {script_rel}"))
            continue
        if script_path not in cli_cache:
            cli_cache[script_path] = _inspect_script_cli(script_path)
        subcommands, flags, has_subparsers = cli_cache[script_path]
        rest = tokens[idx + 1 :]
        if has_subparsers and subcommands:
            # Find the first positional subcommand token before `--`.
            sub_token: str | None = None
            skip_next = False
            for tok in rest:
                if tok == "--":
                    break
                if skip_next:
                    skip_next = False
                    continue
                if tok.startswith("-"):
                    if "=" not in tok and tok in {"--root", "--slot-dir", "--slots", "--base", "--report", "--directory"}:
                        skip_next = True
                    continue
                sub_token = tok
                break
            if sub_token and not any(ch in sub_token for ch in "<>[]|*?{}()$"):
                if sub_token not in subcommands:
                    allowed = ", ".join(sorted(subcommands))
                    issues.append(
                        Issue(
                            path,
                            lineno,
                            f"unknown subcommand {sub_token!r} for {script_rel} (expected one of: {allowed})",
                        )
                    )
        # Validate concrete long flags when argparse flags were statically discovered.
        if len(flags) > 2:
            for tok in rest:
                if tok == "--":
                    break
                if tok.startswith("--") and not any(ch in tok for ch in "<>[]|*?{}()$"):
                    flag = tok.split("=", 1)[0].rstrip(",.)]:;")
                    if flag not in flags:
                        issues.append(
                            Issue(
                                path,
                                lineno,
                                f"unknown flag {flag!r} for {script_rel}",
                            )
                        )
    return issues


def _adr_index_issues(root: Path) -> list[Issue]:
    """Verify docs/decisions/README.md indexes every ADR with sequential numbering."""
    decisions_dir = root / "docs" / "decisions"
    readme = decisions_dir / "README.md"
    if not readme.is_file():
        return []
    issues: list[Issue] = []
    readme_text = readme.read_text(encoding="utf-8", errors="replace")
    linked = set(ADR_LINK_RE.findall(readme_text))
    adr_files: list[tuple[int, str]] = []
    for entry in sorted(decisions_dir.iterdir()):
        if not entry.is_file() or entry.name == "README.md" or entry.suffix != ".md":
            continue
        match = ADR_FILE_RE.match(entry.name)
        if not match:
            issues.append(Issue(entry, 1, f"ADR filename must match NNNN-slug.md: {entry.name}"))
            continue
        adr_files.append((int(match.group(1)), entry.name))
    seen_nums: dict[int, str] = {}
    for num, name in sorted(adr_files):
        if num in seen_nums:
            issues.append(Issue(decisions_dir / name, 1, f"duplicate ADR number {num:04d} (already used by {seen_nums[num]})"))
        seen_nums[num] = name
        if name not in linked:
            issues.append(Issue(readme, 1, f"ADR {name} is not indexed in docs/decisions/README.md"))
    if seen_nums:
        expected = list(range(1, max(seen_nums) + 1))
        missing_nums = [n for n in expected if n not in seen_nums]
        if missing_nums:
            issues.append(Issue(readme, 1, f"ADR numbering gap(s): {', '.join(f'{n:04d}' for n in missing_nums)}"))
    for name in sorted(linked):
        if not (decisions_dir / name).is_file():
            issues.append(Issue(readme, 1, f"ADR index links missing file docs/decisions/{name}"))
    return issues


def validate(root: Path) -> list[Issue]:
    """Return actionable structural problems in the selected repository."""
    root = root.resolve()
    issues = []
    anchors: dict[Path, set[str]] = {}
    names: dict[str, Path] = {}
    claude_names: dict[str, Path] = {}
    antigravity_names: dict[str, Path] = {}
    cli_cache: dict[Path, tuple[set[str], set[str], bool]] = {}
    skip_worktree = _skip_worktree_paths(root)
    agents_dir = root / ".agents"
    claude = root / ".claude"
    issues.extend(_vendor_shim_issues(root))
    for path in guidance_files(root):
        try:
            text = path.read_text(encoding="utf-8")
        except (OSError, UnicodeError) as error:
            issues.append(Issue(path, 1, f"cannot read guidance: {error}"))
            continue
        if path.suffix == ".json":
            issues.extend(_settings_issues(root, path, text))
        elif path.suffix == ".py":
            issues.extend(_hook_issues(path, text))
        elif path.parent == claude / "agents":
            issues.extend(_claude_agent_issues(path, text, claude_names))
            issues.extend(_conflict_marker_issues(path, text))
            issues.extend(_link_issues(root, path, text, anchors, skip_worktree))
        elif path.parent == agents_dir / "agents":
            issues.extend(_antigravity_agent_issues(path, text, antigravity_names))
            issues.extend(_conflict_marker_issues(path, text))
            issues.extend(_link_issues(root, path, text, anchors, skip_worktree))
        elif path.suffix == ".toml":
            metadata_issues, instructions = _agent_issues(path, text, names)
            issues.extend(metadata_issues)
            start = text.find(instructions) if instructions else -1
            declaration = re.search(r"(?m)^developer_instructions\s*=", text)
            for issue in _link_issues(root, path, instructions, anchors, skip_worktree):
                line = 1
                if start >= 0:
                    line = issue.line + text.count("\n", 0, start)
                elif declaration:
                    line = text.count("\n", 0, declaration.start()) + 1
                issues.append(Issue(path, line, issue.message))
        else:
            if path.name == "SKILL.md":
                issues.extend(_skill_issues(path, text))
            issues.extend(_budget_issues(root, path, text))
            issues.extend(_conflict_marker_issues(path, text))
            issues.extend(_link_issues(root, path, text, anchors, skip_worktree))
            issues.extend(_cli_command_issues(root, path, text, cli_cache))
    if sync_adapters.has_runtime_dirs(root):
        for problem in sync_adapters.check_sync(root):
            issue_path = root / sync_adapters.issue_rel_path(root, problem)
            issue = Issue(issue_path, 1, problem)
            if issue not in issues:
                issues.append(issue)
    issues.extend(_adr_index_issues(root))
    issues.extend(home_path_issues(root))
    issues.extend(image_metadata_issues(root))
    return issues


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=Path(__file__).resolve().parents[2],
                        help="repository root (defaults to this script's repository)")
    args = parser.parse_args(argv)
    issues = validate(args.root)
    if issues:
        for issue in issues:
            print(issue, file=sys.stderr)
        print(f"Guidance validation failed: {len(issues)} issue(s).", file=sys.stderr)
        return 1
    print(f"Guidance validation passed: {len(guidance_files(args.root.resolve()))} files; "
          "AGENTS.md hierarchy (zero vendor shims), local links, Markdown anchors, skill metadata, "
          "Antigravity/Claude/Codex runtime adapters & shared hooks, home paths under docs/, and personal data in tracked image metadata.")
    return 0
