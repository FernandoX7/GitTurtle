#!/usr/bin/env python3
"""Turn-end hook: run the fast gate when Rust files changed.

Works across Google Antigravity (`agy` CLI & App `Stop`), Claude Code
(`Stop`/`SubagentStop`), and OpenAI Codex CLI (`Stop`/`SubagentStop`).
In Claude/Codex, exit 2 blocks the turn with the gate report on stderr; in
Antigravity, exit 0 with `{"decision": "continue", "reason": ...}` on stdout
re-enters the loop. Gives up after two consecutive failures per session and
resets the counter once the gate passes. A cold target directory, a missing
tool, active background tasks, abnormal termination, or a non-Rust change
never blocks and never starts a long build.
"""
from __future__ import annotations

import json
import os
from pathlib import Path
import re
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
    "terminationReason",
    "fullyIdle",
    "continuationActive",
})
MAX_ATTEMPTS = 2
GATE_TIMEOUT = 150
RUST_EXACT_ROOT_FILES = frozenset({"Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml"})
RUST_ROOTS = ("crates/", "vendor/")
SAFE_SESSION_RE = re.compile(r"[^A-Za-z0-9_.-]+")


def _is_antigravity_payload(data: dict) -> bool:
    return any(key in data for key in ANTIGRAVITY_KEYS)


def _is_rust_path(path: str) -> bool:
    if path in RUST_EXACT_ROOT_FILES:
        return True
    if not path.startswith(RUST_ROOTS):
        return False
    return path.endswith(".rs") or Path(path).name in ("Cargo.toml", "Cargo.lock")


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


def rust_changes(cwd: Path) -> bool:
    git_env = {**os.environ, "GIT_OPTIONAL_LOCKS": "0"}
    try:
        status = subprocess.run(
            ["git", "-c", "core.quotePath=false", "status", "--porcelain", "--untracked-files=all"],
            cwd=cwd,
            env=git_env,
            capture_output=True,
            text=True,
            timeout=20,
            check=False,
        ).stdout
    except (OSError, subprocess.SubprocessError):
        return False
    for line in status.splitlines():
        path = line[3:].strip().split(" -> ")[-1]
        if _is_rust_path(path):
            return True
    # Also detect committed Rust edits on a feature branch ahead of main/origin/main.
    for base in ("main", "origin/main"):
        try:
            diff = subprocess.run(
                ["git", "-c", "core.quotePath=false", "diff", "--name-only", f"{base}...HEAD"],
                cwd=cwd,
                env=git_env,
                capture_output=True,
                text=True,
                timeout=20,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            break
        if diff.returncode == 0:
            if any(_is_rust_path(line.strip()) for line in diff.stdout.splitlines() if line.strip()):
                return True
            break
    return False


def resolve_target_dir(cwd: Path) -> Path:
    configured = os.environ.get("CARGO_TARGET_DIR")
    if configured:
        return Path(configured)
    worktree_target = cwd / ".local" / "target"
    if worktree_target.is_dir():
        return worktree_target
    return cwd / "target"


def target_is_warm(cwd: Path) -> bool:
    target = resolve_target_dir(cwd)
    return (target / "debug" / "deps").is_dir() and (target / ".rustc_info.json").exists()


def attempt_counter(data: dict, cwd: Path) -> Path:
    raw_base = data.get("scratchpad_dir")
    base = raw_base.strip() if isinstance(raw_base, str) and raw_base.strip() else str(cwd / ".local" / "gate")
    directory = Path(base)
    directory.mkdir(parents=True, exist_ok=True)
    raw_session = str(data.get("conversationId") or data.get("session_id") or "session")
    safe_session = SAFE_SESSION_RE.sub("_", raw_session).strip("._") or "session"
    raw_agent = data.get("agent_id")
    if isinstance(raw_agent, str) and raw_agent.strip():
        safe_agent = SAFE_SESSION_RE.sub("_", raw_agent).strip("._")
        if safe_agent:
            return directory / f"stop-gate-attempts-{safe_session}-{safe_agent}"
    return directory / f"stop-gate-attempts-{safe_session}"


def _read_attempts(counter: Path) -> int:
    if not counter.exists():
        return 0
    try:
        value = int(counter.read_text(encoding="utf-8", errors="replace").strip() or 0)
    except (OSError, ValueError):
        return 0
    return max(0, value)


def _allow(is_antigravity: bool) -> int:
    if is_antigravity:
        json.dump({"decision": "allow"}, sys.stdout)
    return 0


def main() -> int:
    try:
        data = json.load(sys.stdin)
    except (json.JSONDecodeError, OSError):
        data = {}
    if not isinstance(data, dict):
        data = {}
    is_antigravity = _is_antigravity_payload(data)
    if os.environ.get("GITTURTLE_SKIP_STOP_GATE") == "1":
        return _allow(is_antigravity)
    if is_antigravity:
        if data.get("fullyIdle") is False:
            return _allow(True)
        termination = data.get("terminationReason")
        if isinstance(termination, str) and termination and termination != "NO_TOOL_CALL":
            return _allow(True)
    cwd = _resolve_workspace(data)
    gate = cwd / "scripts" / "gate.py"
    if not gate.exists() or not rust_changes(cwd):
        return _allow(is_antigravity)
    if not target_is_warm(cwd):
        sys.stderr.write(
            "stop gate: the Cargo target directory is cold, so the hook did not build. "
            "Run `python3 scripts/gate.py fast` yourself before calling the change done.\n"
        )
        return _allow(is_antigravity)
    stop_active = bool(data.get("stop_hook_active") or data.get("continuationActive"))
    try:
        counter = attempt_counter(data, cwd)
    except OSError:
        if stop_active:
            return _allow(is_antigravity)
        counter = None
    attempts = _read_attempts(counter) if counter is not None else 0
    if attempts >= MAX_ATTEMPTS:
        return _allow(is_antigravity)
    env = dict(os.environ)
    env.pop("RUSTUP_TOOLCHAIN", None)
    if not env.get("CARGO_TARGET_DIR"):
        env["CARGO_TARGET_DIR"] = str(resolve_target_dir(cwd))
    try:
        result = subprocess.run(
            [sys.executable, str(gate), "fast", "--quiet"],
            cwd=cwd,
            env=env,
            capture_output=True,
            text=True,
            timeout=GATE_TIMEOUT,
            check=False,
        )
    except subprocess.TimeoutExpired:
        if counter is not None:
            try:
                counter.write_text(str(attempts + 1), encoding="utf-8")
            except OSError:
                pass
        sys.stderr.write(
            "stop gate: the fast gate did not finish in time; run `python3 scripts/gate.py fast` "
            "yourself before finishing.\n"
        )
        return _allow(is_antigravity)
    except OSError as error:
        sys.stderr.write(f"stop gate: could not run the fast gate: {error}\n")
        return _allow(is_antigravity)
    if result.returncode == 0:
        if counter is not None:
            counter.unlink(missing_ok=True)
        return _allow(is_antigravity)
    if result.returncode != 1:
        sys.stderr.write((result.stdout or "")[-2000:] + (result.stderr or "")[-1000:])
        return _allow(is_antigravity)
    persisted = False
    if counter is not None:
        try:
            counter.write_text(str(attempts + 1), encoding="utf-8")
            persisted = True
        except OSError:
            persisted = False
    if not persisted and stop_active:
        return _allow(is_antigravity)
    report = (result.stdout or "").strip()
    message = (
        "The fast gate is red. Fix the failing stage, rerun `python3 scripts/gate.py fast`, "
        "and only then finish.\n\n" + report[-6000:]
    )
    if is_antigravity:
        json.dump({"decision": "continue", "reason": message}, sys.stdout)
        return 0
    sys.stderr.write(message + "\n")
    return 2


if __name__ == "__main__":
    raise SystemExit(main())
