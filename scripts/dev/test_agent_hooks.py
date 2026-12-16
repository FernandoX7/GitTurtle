"""Exercise shared agent lifecycle hooks (protect_paths, reinject_task, stop_gate)."""

from __future__ import annotations

import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest


HOOKS = Path(__file__).resolve().parent / "hooks"
PROTECT_HOOK = HOOKS / "protect_paths.py"
REINJECT_HOOK = HOOKS / "reinject_task.py"
STOP_GATE_HOOK = HOOKS / "stop_gate.py"
QUEUE = "docs/development/themes/tasks.json"


@unittest.skipUnless(os.name == "posix", "POSIX hook environment")
class ProtectPathsTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()

    def hook(
        self,
        relative: str,
        *,
        path_key: str = "file_path",
        tool_name: str = "Edit",
        include_cwd: bool = True,
        **environment: str,
    ) -> subprocess.CompletedProcess:
        """Run the hook on one edit; the target file need not exist."""
        payload: dict[str, object] = {
            "tool_name": tool_name,
            "tool_input": {path_key: str(self.root / relative)},
        }
        if include_cwd:
            payload["cwd"] = str(self.root)
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith(("GITTURTLE_", "CLAUDE_", "GEMINI_"))
        }
        env.update(environment)
        return subprocess.run([sys.executable, str(PROTECT_HOOK)], input=json.dumps(payload),
                              capture_output=True, text=True, env=env)

    def test_active_task_queue_is_protected_during_a_guarded_session(self):
        for flag in ("GITTURTLE_PROTECT_PATHS", "GITTURTLE_LOOP"):
            with self.subTest(flag=flag):
                result = self.hook(QUEUE, **{flag: "1", "GITTURTLE_TASKS_PATH": QUEUE})
                self.assertEqual(result.returncode, 2)
                self.assertIn(QUEUE, result.stderr)

    def test_task_scope_outside_the_policy_paths_stays_editable(self):
        result = self.hook("crates/app/src/main.rs", GITTURTLE_PROTECT_PATHS="1", GITTURTLE_TASKS_PATH=QUEUE)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(result.stderr, "")

    def test_policy_and_guidance_paths_remain_protected_across_runtime_payloads(self):
        cases = (
            ("scripts/dev/hooks/protect_paths.py", "file_path", "Edit", {}),
            ("AGENTS.md", "file_path", "Edit", {"CLAUDE_PROJECT_DIR": str(self.root)}),
            (".agents/hooks.json", "path", "Write", {}),
            (".codex/hooks.json", "path", "Write", {}),
            (".githooks/pre-commit", "file_path", "Edit", {}),
            ("scripts/dev/guards.py", "target_file", "Write", {}),
            ("scripts/gate.py", "file_path", "Edit", {}),
            ("deny.toml", "file_path", "Edit", {}),
        )
        for relative, key, tool, extra_env in cases:
            with self.subTest(relative=relative, key=key, tool=tool):
                result = self.hook(
                    relative,
                    path_key=key,
                    tool_name=tool,
                    include_cwd=not extra_env,
                    GITTURTLE_PROTECT_PATHS="1",
                    GITTURTLE_TASKS_PATH=QUEUE,
                    **extra_env,
                )
                self.assertEqual(result.returncode, 2)
                self.assertIn(relative, result.stderr)

    def test_antigravity_pre_tool_use_emits_protojson_deny_and_allow(self):
        subprocess.run(["git", "init", "-q", "-b", "main"], cwd=self.root, check=True)
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith(("GITTURTLE_", "CLAUDE_", "GEMINI_"))
        }
        env["GITTURTLE_PROTECT_PATHS"] = "1"

        deny_payload = {
            "conversationId": "conv-1",
            "workspacePaths": [str(self.root)],
            "cwd": str(self.root),
            "hookEventName": "PreToolUse",
            "toolCall": {
                "id": "call-1",
                "name": "edit_file",
                "args": {"Path": str(self.root / "AGENTS.md")},
            },
        }
        res_deny = subprocess.run(
            [sys.executable, str(PROTECT_HOOK)],
            input=json.dumps(deny_payload),
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(res_deny.returncode, 0, res_deny.stderr)
        out_deny = json.loads(res_deny.stdout)
        self.assertEqual(out_deny["decision"], "deny")
        self.assertIn("AGENTS.md", out_deny["reason"])

        allow_payload = {
            "conversationId": "conv-1",
            "workspacePaths": [str(self.root)],
            "cwd": str(self.root),
            "hookEventName": "PreToolUse",
            "toolCall": {
                "id": "call-2",
                "name": "write_file",
                "args": {"Path": str(self.root / "crates/app/src/main.rs")},
            },
        }
        res_allow = subprocess.run(
            [sys.executable, str(PROTECT_HOOK)],
            input=json.dumps(allow_payload),
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(res_allow.returncode, 0, res_allow.stderr)
        self.assertEqual(json.loads(res_allow.stdout), {})

    def test_interactive_sessions_are_unaffected(self):
        result = self.hook(QUEUE, GITTURTLE_TASKS_PATH=QUEUE)
        self.assertEqual(result.returncode, 0, result.stderr)
        result = self.hook("AGENTS.md")
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_case_insensitive_paths_and_vendor_shims_are_blocked(self):
        cases = (
            "agents.md",
            "claude.md",
            "Scripts/dev/guards.py",
            ".Claude/settings.json",
            ".cursorrules",
            ".windsurfrules",
            ".clinerules",
            ".clinerules/01-rust.md",
            ".Cursor/Rules/rust.mdc",
            ".Windsurf/Rules/rust.md",
            ".GitHub/COPILOT-INSTRUCTIONS.md",
            "crates/app/src/SNAPSHOTS/ui.SNAP",
            "Docs/Development/Themes/TASKS.JSON",
        )
        for relative in cases:
            with self.subTest(relative=relative):
                result = self.hook(
                    relative,
                    GITTURTLE_PROTECT_PATHS="1",
                    GITTURTLE_TASKS_PATH=QUEUE,
                )
                self.assertEqual(result.returncode, 2, f"expected block for {relative}: {result.stderr}")
                self.assertIn(relative, result.stderr)

        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith(("GITTURTLE_", "CLAUDE_", "GEMINI_"))
        }
        env["GITTURTLE_PROTECT_PATHS"] = "1"
        for patch_target in ("Scripts/dev/guards.py", ".clinerules", ".Claude/settings.json"):
            with self.subTest(apply_patch_target=patch_target):
                payload = {
                    "tool_name": "apply_patch",
                    "cwd": str(self.root),
                    "tool_input": {"command": f"*** Begin Patch\n*** Add File: {patch_target}\n+x\n*** End Patch"},
                }
                result = subprocess.run(
                    [sys.executable, str(PROTECT_HOOK)],
                    input=json.dumps(payload),
                    capture_output=True, text=True, env=env,
                )
                self.assertEqual(result.returncode, 2, result.stderr)

    def test_codex_apply_patch_multi_file_multi_key_and_workspace_escape_are_blocked(self):
        subprocess.run(["git", "init", "-q", "-b", "main"], cwd=self.root, check=True)
        env = {
            key: value
            for key, value in os.environ.items()
            if not key.startswith(("GITTURTLE_", "CLAUDE_", "GEMINI_"))
        }
        env["GITTURTLE_PROTECT_PATHS"] = "1"

        # 1. Codex apply_patch touching a protected file in a multi-file patch (string and list command).
        for cmd in (
            "*** Begin Patch\n*** Update File: crates/app/src/main.rs\n@@\n-a\n+b\n"
            "*** Update File: AGENTS.md\n@@\n-x\n+y\n*** End Patch",
            ["apply_patch", "*** Begin Patch\n*** Move to: .codex/hooks.json\n*** End Patch"],
            "*** Begin Patch\n*** Delete File: scripts/dev/guards.py\n*** End Patch",
            "*** Begin Patch\n*** Add File: .gemini/settings.json\n+{}\n*** End Patch",
        ):
            with self.subTest(cmd=cmd):
                payload = {"tool_name": "apply_patch", "cwd": str(self.root), "tool_input": {"command": cmd}}
                result = subprocess.run(
                    [sys.executable, str(PROTECT_HOOK)],
                    input=json.dumps(payload),
                    capture_output=True, text=True, env=env,
                )
                self.assertEqual(result.returncode, 2, result.stderr)

        # 2. Safe apply_patch and write_file whose content happens to mention patch headers must pass.
        safe_patch = {
            "tool_name": "apply_patch",
            "cwd": str(self.root),
            "tool_input": {"command": "*** Begin Patch\n*** Update File: crates/app/src/main.rs\n@@\n-a\n+b\n*** End Patch"},
        }
        res_safe = subprocess.run(
            [sys.executable, str(PROTECT_HOOK)],
            input=json.dumps(safe_patch),
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(res_safe.returncode, 0, res_safe.stderr)

        safe_write = {
            "tool_name": "write_file",
            "cwd": str(self.root),
            "tool_input": {
                "file_path": str(self.root / "crates/app/src/example.rs"),
                "content": "*** Update File: AGENTS.md\n",
            },
        }
        res_content = subprocess.run(
            [sys.executable, str(PROTECT_HOOK)],
            input=json.dumps(safe_write),
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(res_content.returncode, 0, res_content.stderr)

        # 3. Multi-key / list-key payloads where the second path is protected.
        for tool_input in (
            {"file_path": str(self.root / "crates/app/src/main.rs"), "target_file": str(self.root / "AGENTS.md")},
            {"paths": [str(self.root / "crates/app/src/main.rs"), str(self.root / "deny.toml")]},
        ):
            with self.subTest(tool_input=tool_input):
                result = subprocess.run(
                    [sys.executable, str(PROTECT_HOOK)],
                    input=json.dumps({"tool_name": "Edit", "cwd": str(self.root), "tool_input": tool_input}),
                    capture_output=True, text=True, env=env,
                )
                self.assertEqual(result.returncode, 2, result.stderr)

        # 4. External cwd with workspace_cwd pointing to repo must still catch repo-root escape.
        with tempfile.TemporaryDirectory() as outside_tmp:
            outside = Path(outside_tmp).resolve()
            escape_payload = {
                "tool_name": "Edit",
                "cwd": str(outside),
                "workspace_cwd": str(self.root),
                "tool_input": {"file_path": str(outside / "outside.txt")},
            }
            res_escape = subprocess.run(
                [sys.executable, str(PROTECT_HOOK)],
                input=json.dumps(escape_payload),
                capture_output=True, text=True, env=env,
            )
            self.assertEqual(res_escape.returncode, 2, res_escape.stderr)
            self.assertIn("outside the repository root", res_escape.stderr)

        # 5. Codex apply_patch using `cmd` key must also be inspected and blocked.
        cmd_patch = {
            "tool_name": "apply_patch",
            "cwd": str(self.root),
            "tool_input": {"cmd": "*** Begin Patch\n*** Update File: AGENTS.md\n@@\n-a\n+b\n*** End Patch"},
        }
        res_cmd_patch = subprocess.run(
            [sys.executable, str(PROTECT_HOOK)],
            input=json.dumps(cmd_patch),
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(res_cmd_patch.returncode, 2, res_cmd_patch.stderr)

        # 6. Whitespace-only or non-string workspace_cwd / cwd must not corrupt repo resolution.
        for bad_ws in ("   ", 123, ["x"]):
            with self.subTest(bad_ws=bad_ws):
                payload = {
                    "tool_name": "Edit",
                    "cwd": str(self.root),
                    "workspace_cwd": bad_ws,
                    "tool_input": {"file_path": str(self.root / "crates/app/src/main.rs")},
                }
                res_ok = subprocess.run(
                    [sys.executable, str(PROTECT_HOOK)],
                    input=json.dumps(payload),
                    capture_output=True, text=True, env=env,
                )
                self.assertEqual(res_ok.returncode, 0, res_ok.stderr)

        blank_cwd_payload = {
            "tool_name": "Edit",
            "cwd": "   ",
            "workspace_cwd": str(self.root),
            "tool_input": {"file_path": "crates/app/src/main.rs"},
        }
        res_blank_cwd = subprocess.run(
            [sys.executable, str(PROTECT_HOOK)],
            input=json.dumps(blank_cwd_payload),
            capture_output=True, text=True, env=env,
        )
        self.assertEqual(res_blank_cwd.returncode, 0, res_blank_cwd.stderr)

        # Non-string workspace_cwd still falls back to CLAUDE_PROJECT_DIR to enforce repo boundaries.
        with tempfile.TemporaryDirectory() as outside_tmp:
            outside = Path(outside_tmp).resolve()
            env_proj = {**env, "CLAUDE_PROJECT_DIR": str(self.root)}
            res_proj = subprocess.run(
                [sys.executable, str(PROTECT_HOOK)],
                input=json.dumps({
                    "tool_name": "Edit",
                    "cwd": str(outside),
                    "workspace_cwd": "   ",
                    "tool_input": {"file_path": str(outside / "outside.txt")},
                }),
                capture_output=True, text=True, env=env_proj,
            )
            self.assertEqual(res_proj.returncode, 2, res_proj.stderr)
            self.assertIn("outside the repository root", res_proj.stderr)


@unittest.skipUnless(os.name == "posix", "POSIX hook environment")
class ReinjectTaskTests(unittest.TestCase):
    def test_reinject_falls_back_to_state_md_git_status_and_local_target_from_subdir(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=root, check=True)
            (root / "docs" / "development").mkdir(parents=True)
            (root / "docs" / "development" / "STATE.md").write_text("# Active State\nPR 1 active\n", encoding="utf-8")
            (root / ".local" / "target").mkdir(parents=True)
            sub = root / "crates" / "app"
            sub.mkdir(parents=True)
            env = {
                k: v
                for k, v in os.environ.items()
                if k not in ("GITTURTLE_TASK_CONTEXT", "CARGO_TARGET_DIR", "CLAUDE_PROJECT_DIR", "GEMINI_PROJECT_DIR")
            }
            result = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({"cwd": str(sub)}),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            payload = json.loads(result.stdout)
            ctx = payload["hookSpecificOutput"]["additionalContext"]
            self.assertIn("PR 1 active", ctx)
            self.assertIn("Current git status -sb:", ctx)
            self.assertIn(str(root / ".local" / "target"), ctx)

            # Relative GITTURTLE_TASK_CONTEXT resolves against repo root even when invoked from a subdirectory.
            (root / ".local" / "task.md").write_text("Task contract XYZ\n", encoding="utf-8")
            env_rel = {**env, "GITTURTLE_TASK_CONTEXT": ".local/task.md"}
            result_rel = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({"cwd": str(sub)}),
                cwd=str(sub),
                capture_output=True, text=True, env=env_rel, check=False,
            )
            self.assertEqual(result_rel.returncode, 0, result_rel.stderr)
            ctx_rel = json.loads(result_rel.stdout)["hookSpecificOutput"]["additionalContext"]
            self.assertIn("Task contract XYZ", ctx_rel)

            # Missing GITTURTLE_TASK_CONTEXT falls back to STATE.md rather than dropping state.
            env_missing = {**env, "GITTURTLE_TASK_CONTEXT": ".local/nonexistent.md"}
            result_missing = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({"cwd": str(sub)}),
                cwd=str(sub),
                capture_output=True, text=True, env=env_missing, check=False,
            )
            self.assertEqual(result_missing.returncode, 0, result_missing.stderr)
            ctx_missing = json.loads(result_missing.stdout)["hookSpecificOutput"]["additionalContext"]
            self.assertIn("PR 1 active", ctx_missing)

    def test_reinject_prefers_workspace_cwd_over_external_cwd(self):
        with tempfile.TemporaryDirectory() as repo_tmp, tempfile.TemporaryDirectory() as outside_tmp:
            root = Path(repo_tmp).resolve()
            outside = Path(outside_tmp).resolve()
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=root, check=True)
            (root / "docs" / "development").mkdir(parents=True)
            (root / "docs" / "development" / "STATE.md").write_text("# Active State\nWorkspace CWD OK\n", encoding="utf-8")
            (root / ".local" / "target").mkdir(parents=True)
            (root / ".local" / "task.md").write_text("Contract via workspace_cwd\n", encoding="utf-8")
            sub = root / "crates" / "app"
            sub.mkdir(parents=True)
            env = {
                k: v
                for k, v in os.environ.items()
                if k not in ("GITTURTLE_TASK_CONTEXT", "CARGO_TARGET_DIR", "CLAUDE_PROJECT_DIR", "GEMINI_PROJECT_DIR")
            }

            result = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({"cwd": str(outside), "workspace_cwd": str(sub)}),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            ctx = json.loads(result.stdout)["hookSpecificOutput"]["additionalContext"]
            self.assertIn("Workspace CWD OK", ctx)
            self.assertIn("Current git status -sb:", ctx)
            self.assertIn(str(root / ".local" / "target"), ctx)

            # Relative GITTURTLE_TASK_CONTEXT also resolves against workspace_cwd repo root.
            result_rel = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({"cwd": str(outside), "workspace_cwd": str(sub)}),
                cwd=str(outside),
                capture_output=True, text=True,
                env={**env, "GITTURTLE_TASK_CONTEXT": ".local/task.md"},
                check=False,
            )
            self.assertEqual(result_rel.returncode, 0, result_rel.stderr)
            ctx_rel = json.loads(result_rel.stdout)["hookSpecificOutput"]["additionalContext"]
            self.assertIn("Contract via workspace_cwd", ctx_rel)

            # Blank workspace_cwd cleanly falls back to cwd.
            result_blank = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({"cwd": str(sub), "workspace_cwd": "   "}),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result_blank.returncode, 0, result_blank.stderr)
            ctx_blank = json.loads(result_blank.stdout)["hookSpecificOutput"]["additionalContext"]
            self.assertIn("Workspace CWD OK", ctx_blank)

            # Antigravity SessionStart payload emits strict injectSteps.systemMessage protojson.
            result_agy = subprocess.run(
                [sys.executable, str(REINJECT_HOOK)],
                input=json.dumps({
                    "conversationId": "conv-agy-1",
                    "workspacePaths": [str(root)],
                    "cwd": str(outside),
                    "hookEventName": "SessionStart",
                }),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result_agy.returncode, 0, result_agy.stderr)
            agy_out = json.loads(result_agy.stdout)
            self.assertNotIn("hookSpecificOutput", agy_out)
            sys_msg = agy_out["injectSteps"][0]["systemMessage"]["systemMessage"]
            self.assertIn("Workspace CWD OK", sys_msg)
            self.assertIn("Current git status -sb:", sys_msg)


@unittest.skipUnless(os.name == "posix", "POSIX hook environment")
class StopGateTests(unittest.TestCase):
    def test_stop_gate_detects_committed_rust_changes_uses_local_target_and_resets_counter_on_pass(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            git_env = {
                **os.environ,
                "GIT_CONFIG_NOSYSTEM": "1",
                "GIT_CONFIG_GLOBAL": "/dev/null",
                "GIT_AUTHOR_NAME": "Fixture",
                "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
                "GIT_COMMITTER_NAME": "Fixture",
                "GIT_COMMITTER_EMAIL": "fixture@example.invalid",
            }
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=root, env=git_env, check=True)
            (root / "crates" / "app" / "src").mkdir(parents=True)
            (root / "crates" / "app" / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
            subprocess.run(["git", "add", "."], cwd=root, env=git_env, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "init"], cwd=root, env=git_env, check=True)
            subprocess.run(["git", "checkout", "-q", "-b", "feat/test"], cwd=root, env=git_env, check=True)
            (root / "crates" / "app" / "src" / "main.rs").write_text("fn main() { /* edited */ }\n", encoding="utf-8")
            subprocess.run(["git", "add", "."], cwd=root, env=git_env, check=True)
            subprocess.run(["git", "commit", "-q", "-m", "edit rust"], cwd=root, env=git_env, check=True)

            # Warm .local/target (worktree layout) and install a fake gate script that records env.
            (root / ".local" / "target" / "debug" / "deps").mkdir(parents=True)
            (root / ".local" / "target" / ".rustc_info.json").write_text("{}", encoding="utf-8")
            record = root / "gate-env.json"
            (root / "scripts").mkdir(parents=True)
            (root / "scripts" / "gate.py").write_text(
                "import json, os, pathlib, sys\n"
                f"pathlib.Path({str(record)!r}).write_text(json.dumps({{'toolchain': os.environ.get('RUSTUP_TOOLCHAIN'), 'target': os.environ.get('CARGO_TARGET_DIR')}}))\n"
                "sys.exit(0)\n",
                encoding="utf-8",
            )
            scratch = root / ".local" / "gate"
            scratch.mkdir(parents=True)
            counter = scratch / "stop-gate-attempts-s1"
            counter.write_text("1", encoding="utf-8")

            env = {
                k: v
                for k, v in os.environ.items()
                if k not in ("CARGO_TARGET_DIR", "GITTURTLE_SKIP_STOP_GATE", "CLAUDE_PROJECT_DIR", "GEMINI_PROJECT_DIR")
            }
            env["RUSTUP_TOOLCHAIN"] = "stable"
            result = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({"cwd": str(root / "crates" / "app"), "session_id": "s1"}),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            seen = json.loads(record.read_text(encoding="utf-8"))
            self.assertIsNone(seen["toolchain"])
            self.assertEqual(seen["target"], str(root / ".local" / "target"))
            self.assertFalse(counter.exists(), "attempt counter must reset after a green gate")

            # Empty CARGO_TARGET_DIR="" must also resolve to .local/target instead of leaking "".
            record.unlink()
            env["CARGO_TARGET_DIR"] = ""
            result2 = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({"cwd": str(root), "session_id": "../escape/s2"}),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result2.returncode, 0, result2.stderr)
            seen2 = json.loads(record.read_text(encoding="utf-8"))
            self.assertEqual(seen2["target"], str(root / ".local" / "target"))

            # Corrupt attempt counter must not crash, and agent_id isolates SubagentStop counters.
            corrupt = scratch / "stop-gate-attempts-s1"
            corrupt.write_text("not-an-integer\n", encoding="utf-8")
            res_corrupt = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({"cwd": str(root), "session_id": "s1"}),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(res_corrupt.returncode, 0, res_corrupt.stderr)
            self.assertFalse(corrupt.exists())

            (root / "scripts" / "gate.py").write_text("import sys\nprint('FAIL')\nsys.exit(1)\n", encoding="utf-8")
            res_sub = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({"cwd": str(root), "session_id": "s1", "agent_id": "impl-1"}),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(res_sub.returncode, 2)
            self.assertTrue((scratch / "stop-gate-attempts-s1-impl-1").is_file())
            self.assertFalse((scratch / "stop-gate-attempts-s1").exists())

    def test_stop_gate_prefers_workspace_cwd_over_external_cwd(self):
        with tempfile.TemporaryDirectory() as repo_tmp, tempfile.TemporaryDirectory() as outside_tmp:
            root = Path(repo_tmp).resolve()
            outside = Path(outside_tmp).resolve()
            git_env = {
                **os.environ,
                "GIT_CONFIG_NOSYSTEM": "1",
                "GIT_CONFIG_GLOBAL": "/dev/null",
                "GIT_AUTHOR_NAME": "Fixture",
                "GIT_AUTHOR_EMAIL": "fixture@example.invalid",
                "GIT_COMMITTER_NAME": "Fixture",
                "GIT_COMMITTER_EMAIL": "fixture@example.invalid",
            }
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=root, env=git_env, check=True)
            (root / "crates" / "app" / "src").mkdir(parents=True)
            (root / "crates" / "app" / "src" / "main.rs").write_text("fn main() {}\n", encoding="utf-8")
            (root / ".local" / "target" / "debug" / "deps").mkdir(parents=True)
            (root / ".local" / "target" / ".rustc_info.json").write_text("{}", encoding="utf-8")
            record = root / "gate-ws-env.json"
            (root / "scripts").mkdir(parents=True)
            (root / "scripts" / "gate.py").write_text(
                "import json, os, pathlib, sys\n"
                f"pathlib.Path({str(record)!r}).write_text(json.dumps({{'cwd': os.getcwd(), 'target': os.environ.get('CARGO_TARGET_DIR')}}))\n"
                "sys.exit(0)\n",
                encoding="utf-8",
            )
            env = {
                k: v
                for k, v in os.environ.items()
                if k not in ("CARGO_TARGET_DIR", "GITTURTLE_SKIP_STOP_GATE", "CLAUDE_PROJECT_DIR", "GEMINI_PROJECT_DIR")
            }

            result = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({
                    "cwd": str(outside),
                    "workspace_cwd": str(root / "crates" / "app"),
                    "session_id": "s-ws",
                }),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            seen = json.loads(record.read_text(encoding="utf-8"))
            self.assertEqual(Path(seen["cwd"]).resolve(), root)
            self.assertEqual(seen["target"], str(root / ".local" / "target"))

            # Red gate must block even when cwd is external and workspace_cwd points into the repo.
            (root / "scripts" / "gate.py").write_text("import sys\nprint('FAIL_WS')\nsys.exit(1)\n", encoding="utf-8")
            res_fail = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({
                    "cwd": str(outside),
                    "workspace_cwd": str(root / "crates" / "app"),
                    "session_id": "s-ws",
                }),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(res_fail.returncode, 2, res_fail.stderr)
            self.assertIn("FAIL_WS", res_fail.stderr)

            # Blank workspace_cwd cleanly falls back to cwd.
            res_blank = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({
                    "cwd": str(root),
                    "workspace_cwd": "  ",
                    "session_id": "s-ws-blank",
                }),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(res_blank.returncode, 2, res_blank.stderr)

            # Non-string or blank scratchpad_dir must not crash stop_gate.
            for bad_scratch in (123, "   "):
                with self.subTest(bad_scratch=bad_scratch):
                    res_scratch = subprocess.run(
                        [sys.executable, str(STOP_GATE_HOOK)],
                        input=json.dumps({
                            "cwd": str(root),
                            "scratchpad_dir": bad_scratch,
                            "session_id": f"s-scratch-{type(bad_scratch).__name__}",
                        }),
                        cwd=str(outside),
                        capture_output=True, text=True, env=env, check=False,
                    )
                    self.assertEqual(res_scratch.returncode, 2, res_scratch.stderr)

            # Antigravity Stop protocol: continue on red gate, allow when not fullyIdle or canceled.
            res_agy_fail = subprocess.run(
                [sys.executable, str(STOP_GATE_HOOK)],
                input=json.dumps({
                    "conversationId": "agy-conv-fail",
                    "workspacePaths": [str(root)],
                    "cwd": str(outside),
                    "hookEventName": "Stop",
                    "terminationReason": "NO_TOOL_CALL",
                    "fullyIdle": True,
                    "continuationActive": False,
                }),
                cwd=str(outside),
                capture_output=True, text=True, env=env, check=False,
            )
            self.assertEqual(res_agy_fail.returncode, 0, res_agy_fail.stderr)
            agy_fail = json.loads(res_agy_fail.stdout)
            self.assertEqual(agy_fail["decision"], "continue")
            self.assertIn("FAIL_WS", agy_fail["reason"])

            for skip_payload in (
                {"conversationId": "agy-busy", "workspacePaths": [str(root)], "fullyIdle": False, "terminationReason": "NO_TOOL_CALL"},
                {"conversationId": "agy-cancel", "workspacePaths": [str(root)], "fullyIdle": True, "terminationReason": "USER_CANCELED"},
            ):
                res_agy_skip = subprocess.run(
                    [sys.executable, str(STOP_GATE_HOOK)],
                    input=json.dumps(skip_payload),
                    cwd=str(outside),
                    capture_output=True, text=True, env=env, check=False,
                )
                self.assertEqual(res_agy_skip.returncode, 0, res_agy_skip.stderr)
                self.assertEqual(json.loads(res_agy_skip.stdout), {"decision": "allow"})


if __name__ == "__main__":
    unittest.main()
