#!/usr/bin/env python3
"""Pre-tool hook: delegate protected-path checks to scripts/dev/guards.py.

Works across Google Antigravity (`agy` CLI & App `PreToolUse`), Claude Code
(`PreToolUse`), and OpenAI Codex CLI (`PreToolUse`, including `apply_patch`).
Active when `GITTURTLE_PROTECT_PATHS=1` (or legacy `GITTURTLE_LOOP=1`) is set
for unattended or bounded subagent sessions. Interactive sessions leave it off
so authorized policy updates work directly.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
import sys

SCRIPTS_DIR = Path(__file__).resolve().parents[2]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from dev.guards import active_queue, path_protection_reason  # noqa: E402

ANTIGRAVITY_KEYS = frozenset({
    "toolCall",
    "conversationId",
    "rootConversationId",
    "workspacePaths",
    "artifactDirectoryPath",
    "transcriptPath",
})
PATH_KEYS = ("Path", "file_path", "notebook_path", "path", "target_file", "old_path", "new_path", "destination")
PATH_LIST_KEYS = ("paths", "file_paths")
PATCH_KEYS = ("command", "cmd", "patch", "input", "raw_patch")
APPLY_PATCH_HEADER_RE = re.compile(
    r"(?m)^\*\*\* (?:Add File|Update File|Delete File|Move to):[ \t]+(.+?)\s*$"
)


def _is_antigravity_payload(data: dict) -> bool:
    return any(key in data for key in ANTIGRAVITY_KEYS)


def _first_nonempty_str(*candidates: object) -> str | None:
    for candidate in candidates:
        if isinstance(candidate, str) and candidate.strip():
            return candidate.strip()
    return None


def _first_workspace_path(data: dict) -> str | None:
    paths = data.get("workspacePaths")
    if isinstance(paths, list):
        for item in paths:
            if isinstance(item, str) and item.strip():
                return item.strip()
    return None


def _resolve_cwd_and_root(data: dict) -> tuple[Path, Path | None]:
    project_hint = _first_nonempty_str(
        _first_workspace_path(data),
        data.get("workspace_cwd"),
        os.environ.get("CLAUDE_PROJECT_DIR"),
    )
    raw_cwd = _first_nonempty_str(data.get("cwd"), project_hint) or os.getcwd()
    cwd = Path(raw_cwd)
    root = Path(project_hint) if project_hint else None
    return cwd, root


def _extract_patch_paths(value: object) -> list[str]:
    texts: list[str] = []
    if isinstance(value, str):
        texts.append(value)
    elif isinstance(value, list):
        texts.extend(item for item in value if isinstance(item, str))
    found: list[str] = []
    for text in texts:
        for match in APPLY_PATCH_HEADER_RE.finditer(text):
            target = match.group(1).strip()
            if target:
                found.append(target)
    return found


def _extract_target_paths(tool_input: object) -> list[str]:
    targets: list[str] = []
    if isinstance(tool_input, str):
        return _extract_patch_paths(tool_input)
    if not isinstance(tool_input, dict):
        return targets
    for key in PATH_KEYS:
        value = tool_input.get(key)
        if isinstance(value, str) and value.strip():
            targets.append(value)
    for key in PATH_LIST_KEYS:
        value = tool_input.get(key)
        if isinstance(value, list):
            for item in value:
                if isinstance(item, str) and item.strip():
                    targets.append(item)
    for key in PATCH_KEYS:
        value = tool_input.get(key)
        if value:
            targets.extend(_extract_patch_paths(value))
    return list(dict.fromkeys(targets))


def _allow(is_antigravity: bool) -> int:
    if is_antigravity:
        json.dump({}, sys.stdout)
    return 0


def main() -> int:
    try:
        data = json.load(sys.stdin)
    except (json.JSONDecodeError, OSError):
        return 0
    if not isinstance(data, dict):
        return 0
    is_antigravity = _is_antigravity_payload(data)
    if os.environ.get("GITTURTLE_PROTECT_PATHS") != "1" and os.environ.get("GITTURTLE_LOOP") != "1":
        return _allow(is_antigravity)

    tool_call = data.get("toolCall")
    tool_input = tool_call.get("args") if isinstance(tool_call, dict) else data.get("tool_input")
    targets = _extract_target_paths(tool_input)
    if not targets:
        return _allow(is_antigravity)

    cwd, root = _resolve_cwd_and_root(data)
    queue = active_queue()
    for raw in targets:
        reason = path_protection_reason(str(raw), cwd, queue=queue, root=root)
        if reason is not None:
            message = (
                f"protected path in a guarded session: {reason}. Guidance, agent, skill, "
                "guard, and gate-configuration files cannot change while path protection "
                "is enabled; report the proposed policy edit to the coordinator instead."
            )
            if is_antigravity:
                json.dump({"decision": "deny", "reason": message}, sys.stdout)
                return 0
            sys.stderr.write(message + "\n")
            return 2
    return _allow(is_antigravity)


if __name__ == "__main__":
    raise SystemExit(main())
