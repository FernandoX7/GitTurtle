#!/usr/bin/env python3
"""Pre-tool hook: delegate `rm` shape validation to scripts/dev/guards.py.

Works across Google Antigravity (`agy` CLI & App `run_command`), Claude Code
(`Bash`), and OpenAI Codex CLI (`Bash`, `shell`, `shell_command`, `exec_command`).
"""
from __future__ import annotations

import json
from pathlib import Path
import shlex
import sys

SCRIPTS_DIR = Path(__file__).resolve().parents[2]
if str(SCRIPTS_DIR) not in sys.path:
    sys.path.insert(0, str(SCRIPTS_DIR))

from dev.guards import rm_problem  # noqa: E402

ANTIGRAVITY_KEYS = frozenset({
    "toolCall",
    "conversationId",
    "rootConversationId",
    "workspacePaths",
    "artifactDirectoryPath",
    "transcriptPath",
})
SHELL_TOOLS = frozenset({"Bash", "run_command", "shell", "shell_command", "exec_command"})
SHELL_BASENAMES = frozenset({"sh", "bash", "zsh", "dash", "ksh", "ash", "fish"})


def _is_antigravity_payload(data: dict) -> bool:
    return any(key in data for key in ANTIGRAVITY_KEYS)


def _extract_command(tool_input: object) -> str | None:
    if not isinstance(tool_input, dict):
        return None
    raw = tool_input.get("CommandLine")
    if raw is None:
        raw = tool_input.get("command")
    if raw is None:
        raw = tool_input.get("cmd")
    if isinstance(raw, str):
        return raw
    if isinstance(raw, list) and raw and all(isinstance(part, str) for part in raw):
        prog = Path(raw[0]).name
        if prog in SHELL_BASENAMES:
            for index, token in enumerate(raw[1:], start=1):
                if token.startswith("-") and "c" in token[1:] and index + 1 < len(raw):
                    return raw[index + 1]
        return shlex.join(raw)
    return None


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
    tool_call = data.get("toolCall")
    if isinstance(tool_call, dict):
        tool_name = tool_call.get("name")
        tool_input = tool_call.get("args")
    else:
        tool_name = data.get("tool_name")
        tool_input = data.get("tool_input")
    if tool_name not in SHELL_TOOLS:
        return _allow(is_antigravity)
    command = _extract_command(tool_input)
    if not isinstance(command, str) or "rm" not in command:
        return _allow(is_antigravity)
    found = rm_problem(command)
    if found is None:
        return _allow(is_antigravity)
    message = (
        f"{found}. Shell tool guardrails cannot resolve that target statically, so an agent runtime "
        "may stop for manual approval or risk an unsafe deletion. Run the removal again with "
        "the literal absolute path written out (for example `rm -rf /abs/run/cfg/*`), in a command "
        "that does not `cd` first and names no variable at the start of the target. Nothing was "
        "removed."
    )
    if is_antigravity:
        json.dump({"decision": "deny", "reason": message}, sys.stdout)
        return 0
    sys.stderr.write(message + "\n")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
