#!/usr/bin/env python3
"""SessionStart hook: restore active workspace state on start, resume, or compaction.

Works across Google Antigravity (`agy` CLI & App `SessionStart`), Claude Code
(`SessionStart`), and OpenAI Codex CLI (`SessionStart`). If
`GITTURTLE_TASK_CONTEXT` points at an explicit contract file, inject it.
Otherwise inject `docs/development/STATE.md` together with `git status -sb`
and the active worktree's isolated `CARGO_TARGET_DIR` (if present).
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys

SCRIPTS_DIR = Path(__file__).resolve().parents[2]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from dev.guards import repo_root  # noqa: E402

ANTIGRAVITY_KEYS = frozenset({
    "conversationId",
    "rootConversationId",
    "workspacePaths",
    "artifactDirectoryPath",
    "transcriptPath",
})


def _is_antigravity_payload(data: dict) -> bool:
    return any(key in data for key in ANTIGRAVITY_KEYS)


def _first_workspace_path(data: dict) -> str | None:
    paths = data.get("workspacePaths")
    if isinstance(paths, list):
        for item in paths:
            if isinstance(item, str) and item.strip():
                return item.strip()
    return None


def _resolve_workspace(data: dict) -> Path:
    for candidate in (
        _first_workspace_path(data),
        data.get("workspace_cwd"),
        data.get("cwd"),
        os.environ.get("CLAUDE_PROJECT_DIR"),
    ):
        if isinstance(candidate, str) and candidate.strip():
            return repo_root(Path(candidate.strip()))
    return repo_root(Path(os.getcwd()))


def _git_status_summary(cwd: Path) -> str:
    try:
        completed = subprocess.run(
            ["git", "-c", "core.quotePath=false", "status", "-sb"],
            cwd=cwd,
            env={**os.environ, "GIT_OPTIONAL_LOCKS": "0"},
            capture_output=True,
            text=True,
            errors="replace",
            timeout=10,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        return ""
    if completed.returncode != 0:
        return ""
    lines = completed.stdout.splitlines()[:40]
    return "\n".join(lines).strip()


def _detect_target_dir(cwd: Path) -> str:
    configured = os.environ.get("CARGO_TARGET_DIR")
    if configured:
        return configured
    local_target = cwd / ".local" / "target"
    if local_target.is_dir():
        return str(local_target)
    return ""


def main() -> int:
    try:
        data = json.load(sys.stdin)
    except (json.JSONDecodeError, OSError):
        data = {}
    if not isinstance(data, dict):
        data = {}
    is_antigravity = _is_antigravity_payload(data)
    cwd = _resolve_workspace(data)

    parts: list[str] = []
    location = os.environ.get("GITTURTLE_TASK_CONTEXT")
    restored_contract = False
    if location:
        raw_path = Path(location)
        candidates = [raw_path] if raw_path.is_absolute() else [cwd / raw_path, raw_path]
        for path in candidates:
            if path.is_file():
                parts.append(
                    "Task contract restored:\n"
                    + path.read_text(encoding="utf-8", errors="replace")[:20000]
                )
                restored_contract = True
                break
    if not restored_contract:
        state_file = cwd / "docs" / "development" / "STATE.md"
        if state_file.is_file():
            parts.append("Active workspace STATE.md:\n" + state_file.read_text(encoding="utf-8", errors="replace")[:8000])

    status = _git_status_summary(cwd)
    if status:
        parts.append("Current git status -sb:\n" + status)

    target_dir = _detect_target_dir(cwd)
    if target_dir:
        parts.append(f"Isolated CARGO_TARGET_DIR: {target_dir}")

    if not parts:
        if is_antigravity:
            json.dump({}, sys.stdout)
        return 0

    context = "\n\n".join(parts)
    if is_antigravity:
        json.dump(
            {
                "injectSteps": [
                    {
                        "systemMessage": {
                            "systemMessage": context,
                        }
                    }
                ]
            },
            sys.stdout,
        )
    else:
        json.dump(
            {
                "hookSpecificOutput": {
                    "hookEventName": "SessionStart",
                    "additionalContext": context,
                }
            },
            sys.stdout,
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
