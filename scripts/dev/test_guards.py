"""Tests for shared repository safety guards and Git hooks."""

from __future__ import annotations

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
if str(ROOT / "scripts") not in sys.path:
    sys.path.insert(0, str(ROOT / "scripts"))

from dev import guards  # noqa: E402


class GuardsTests(unittest.TestCase):
    def test_staged_paths_reject_snap_new_and_loop_protected_paths(self):
        self.assertTrue(guards.check_staged_paths(["crates/app/src/snapshots/a.snap.new"]))
        # Deleting an accidental .snap.new is allowed when only all_touched includes it.
        self.assertEqual(guards.check_staged_paths([], all_touched=["crates/app/src/snapshots/a.snap.new"]), [])
        # Deleting or renaming away a protected path in loop mode must still be rejected.
        self.assertTrue(guards.check_staged_paths([], all_touched=["AGENTS.md"], loop_mode=True))
        self.assertEqual(guards.check_staged_paths(["AGENTS.md"], loop_mode=False), [])
        self.assertTrue(guards.check_staged_paths(["AGENTS.md"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths(["GEMINI.md"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths([".gemini/settings.json"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths([".codex/hooks.json"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths(["scripts/dev/hooks/stop_gate.py"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths([".githooks/pre-commit"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths(["scripts/dev/__init__.py"], loop_mode=True))
        self.assertTrue(guards.check_staged_paths(["docs/development/q.json"], loop_mode=True, queue="docs/development/q.json"))
        self.assertTrue(guards.check_staged_paths(["Docs/Development/Q.JSON"], loop_mode=True, queue="docs/development/q.json"))
        self.assertTrue(guards.check_staged_paths(["crates/app/src/snapshots/a.SNAP.NEW"], loop_mode=False))
        self.assertEqual(guards.check_staged_paths(["crates/app/src/main.rs"], loop_mode=True), [])

    def test_is_protected_matches_case_insensitively_and_covers_vendor_shims_and_snapshots(self):
        protected_cases = (
            "agents.md",
            "AGENTS.MD",
            "crates/app/Agents.md",
            "claude.md",
            "crates/app/CLAUDE.MD",
            "gemini.md",
            ".cursorrules",
            ".CursorRules",
            "crates/app/.cursorrules",
            ".windsurfrules",
            ".WindsurfRules",
            ".clinerules",
            ".ClineRules",
            ".clinerules/01-rust.md",
            "crates/app/.ClineRules/rule.md",
            ".cursor/rules/rust.mdc",
            ".Cursor/Rules/rust.mdc",
            "crates/app/.cursor/rules/rust.mdc",
            ".windsurf/rules/rust.md",
            ".Windsurf/Rules/rust.md",
            "Scripts/dev/guards.py",
            ".Claude/settings.json",
            "crates/app/.claude/rules/rust.md",
            "crates/app/.Claude/Hooks/legacy.py",
            "/scripts/dev/guards.py",
            ".CODEX/hooks.json",
            ".Gemini/settings.json",
            ".GitHub/COPILOT-INSTRUCTIONS.md",
            "DENY.TOML",
            "Clippy.toml",
            "Rustfmt.toml",
            "./agents.md",
            r"Scripts\dev\guards.py",
            "crates/app/src/SNAPSHOTS/test.SNAP",
            "crates/app/src/Snapshots/a.Snap.New",
        )
        for rel in protected_cases:
            with self.subTest(protected=rel):
                self.assertTrue(guards.is_protected(rel), f"expected protected: {rel}")
                self.assertTrue(guards.check_staged_paths([rel], loop_mode=True), f"expected staged rejection: {rel}")

        editable_cases = (
            "",
            ".",
            "crates/app/src/main.rs",
            "scripts/create-demo-repo.py",
            "scripts/dev2/tool.py",
            "deny.toml.example",
            "docs/AGENTS-notes.md",
            "crates/app/src/snapshots/README.md",
            ".cursor/settings.json",
        )
        for rel in editable_cases:
            with self.subTest(editable=rel):
                self.assertFalse(guards.is_protected(rel), f"unexpectedly protected: {rel}")
                self.assertEqual(guards.check_staged_paths([rel], loop_mode=True), [])

    def test_staged_diff_detects_conflict_and_probe_markers_and_ignores_hunk_spoofing(self):
        conflict = "\n".join([
            "diff --git a/docs/notes.md b/docs/notes.md",
            "+++ b/docs/notes.md",
            "@@ -1,0 +1,2 @@",
            "+" + "<" * 7 + " HEAD",
            "+text",
        ])
        self.assertTrue(any("merge conflict marker" in item for item in guards.check_staged_diff(conflict)))

        rs_conflict = "\n".join([
            "diff --git a/crates/app/src/main.rs b/crates/app/src/main.rs",
            "+++ b/crates/app/src/main.rs",
            "@@ -1,0 +1,2 @@",
            "+" + "<" * 7 + " HEAD",
            "+fn main() {}",
        ])
        self.assertTrue(any("crates/app/src/main.rs:1: merge conflict marker" in item for item in guards.check_staged_diff(rs_conflict)))

        # Valid 7-char Markdown Setext H1 heading must not false-positive.
        setext = "\n".join([
            "diff --git a/docs/notes.md b/docs/notes.md",
            "+++ b/docs/notes.md",
            "@@ -1,0 +1,2 @@",
            "+Summary",
            "+=======",
        ])
        self.assertEqual(guards.check_staged_diff(setext), [])

        # An added line starting with `++ b/scripts/dev/guards.py` inside a hunk must not spoof current_path.
        spoof = "\n".join([
            "diff --git a/crates/app/src/main.rs b/crates/app/src/main.rs",
            "+++ b/crates/app/src/main.rs",
            "@@ -10,0 +11,3 @@",
            "+++ b/scripts/dev/guards.py",
            "+// " + "MUTATION" + ": spoofed check",
            "+let x = " + "Q9_" + "PROBE;",
        ])
        found = guards.check_staged_diff(spoof)
        self.assertEqual(len(found), 2)
        self.assertTrue(all(item.startswith("crates/app/src/main.rs:") for item in found))

    def test_commit_message_rejects_ai_trailers_and_strips_verbose_diff(self):
        self.assertEqual(guards.check_commit_message("feat(app): refine layout\n"), [])
        self.assertTrue(guards.check_commit_message("feat(app): x\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n"))
        self.assertTrue(guards.check_commit_message("fix: y\n\nCo-Authored-By: Gemini <a@b.test>\n"))
        self.assertTrue(guards.check_commit_message("fix: agy\n\nCo-Authored-By: agy <bot@example.invalid>\n"))
        self.assertTrue(guards.check_commit_message("fix: agy2\n\nGenerated with Antigravity\n"))
        self.assertTrue(guards.check_commit_message("fix: d\n\nCo-Authored-By: DeepSeek <dev@deepseek.test>\n"))
        self.assertTrue(guards.check_commit_message("fix: g\n\nAssisted-By: Grok <grok@xai.test>\n"))
        self.assertTrue(guards.check_commit_message("fix: x\n\nCo-Authored-By: Bot <noreply@x.ai>\n"))
        self.assertTrue(guards.check_commit_message("fix: o\n\nGenerated-By: OpenCode <bot@example.invalid>\n"))
        self.assertTrue(guards.check_commit_message("fix: r\n\nGenerated with [Roo Code](https://roocode.com)\n"))
        self.assertTrue(guards.check_commit_message("fix: xai\n\nGenerated with xAI\n"))
        self.assertTrue(guards.check_commit_message("fix: z\n\nGenerated with [Claude Code]\n"))
        verbose = (
            "test(guards): update parser\n\n"
            + guards.SCISSORS_LINE
            + "\n+Co-Authored-By: Claude <noreply@anthropic.com>\n"
        )
        self.assertEqual(guards.check_commit_message(verbose), [])
        self.assertEqual(guards.check_commit_message("Merge branch 'main' into feat\n"), [])
        self.assertEqual(guards.check_commit_message('Revert "feat: add foo"\n'), [])
        self.assertEqual(guards.check_commit_message("fix(safety,ci,dev): guard active writes\n"), [])
        self.assertEqual(guards.check_commit_message("style(ui): align buttons\n"), [])
        self.assertEqual(guards.check_commit_message("amend! feat: add foo\n"), [])
        self.assertTrue(
            any("Conventional Commits" in item for item in guards.check_commit_message("wip stuff\n"))
        )
        self.assertTrue(
            any("Conventional Commits" in item for item in guards.check_commit_message("fix(a,): trailing comma\n"))
        )

    def test_path_protection_handles_subdirectory_cwd_and_symlink_escapes(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=root, check=True)
            sub = root / "crates" / "app"
            sub.mkdir(parents=True)
            self.assertIsNotNone(guards.path_protection_reason("../../AGENTS.md", sub))
            self.assertIsNotNone(guards.path_protection_reason("../../agents.md", sub))
            self.assertIsNotNone(guards.path_protection_reason("../../Scripts/dev/guards.py", sub))
            self.assertIsNotNone(guards.path_protection_reason("../../.Claude/settings.json", sub))
            self.assertIsNotNone(guards.path_protection_reason("../../.clinerules", sub))
            self.assertIsNotNone(
                guards.path_protection_reason("../../Docs/Development/Q.JSON", sub, queue="docs/development/q.json")
            )
            self.assertIsNotNone(guards.path_protection_reason(str(root / "scripts/dev/__init__.py"), sub))
            self.assertIsNone(guards.path_protection_reason("src/main.rs", sub))
            escape_link = root / "crates" / "app" / "escape"
            escape_link.symlink_to("/tmp")
            self.assertIsNotNone(guards.path_protection_reason(str(escape_link / "outside.txt"), sub))

    def test_path_protection_allows_symlinked_ancestor_repo_root_and_still_blocks_escapes(self):
        with tempfile.TemporaryDirectory() as tmp:
            real_base = Path(tmp).resolve()
            repo = real_base / "real-repo"
            repo.mkdir()
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=repo, check=True)
            (repo / "crates" / "app" / "src").mkdir(parents=True)
            (repo / ".claude").mkdir()
            (repo / ".claude" / "link_to_safe").symlink_to(repo / "crates" / "app")
            escape_link = repo / "crates" / "app" / "escape"
            escape_link.symlink_to(real_base)

            alias_parent = real_base / "alias-parent"
            alias_parent.symlink_to(repo)
            sub_via_alias = alias_parent / "crates" / "app"

            # Unresolved symlinked ancestor (like macOS /tmp -> /private/tmp) must allow editable files.
            self.assertIsNone(guards.path_protection_reason("crates/app/src/main.rs", alias_parent))
            self.assertIsNone(guards.path_protection_reason(str(alias_parent / "crates/app/src/main.rs"), alias_parent))
            self.assertIsNone(guards.path_protection_reason("src/main.rs", sub_via_alias))

            # Protected paths, lexical-protected symlinks, and repo escapes must still be blocked.
            self.assertIsNotNone(guards.path_protection_reason("../../AGENTS.md", sub_via_alias))
            self.assertIsNotNone(guards.path_protection_reason(".claude/link_to_safe/src/main.rs", alias_parent))
            self.assertIsNotNone(guards.path_protection_reason("escape/outside.txt", sub_via_alias))
            self.assertIsNotNone(guards.path_protection_reason(str(real_base / "outside.txt"), alias_parent))

    def test_rm_problem_rejects_unresolvable_shapes(self):
        self.assertIsNotNone(guards.rm_problem("cd run && rm -rf out/*"))
        self.assertIsNotNone(guards.rm_problem('rm -rf "$DIR"'))
        self.assertIsNone(guards.rm_problem("rm -rf /tmp/safe-dir/*"))

    @unittest.skipUnless(os.name == "posix", "POSIX executable hooks")
    def test_githooks_are_executable_and_run_commit_msg_guard(self):
        for name in ("pre-commit", "commit-msg", "pre-push"):
            hook = ROOT / ".githooks" / name
            self.assertTrue(hook.is_file(), f"missing {hook}")
            self.assertTrue(os.access(hook, os.X_OK), f"not executable: {hook}")
        with tempfile.TemporaryDirectory() as tmp:
            msg = Path(tmp) / "COMMIT_EDITMSG"
            msg.write_text("chore: ok\n", encoding="utf-8")
            ok = subprocess.run([str(ROOT / ".githooks/commit-msg"), str(msg)], cwd=ROOT, capture_output=True, text=True)
            self.assertEqual(ok.returncode, 0, ok.stderr)
            msg.write_text("chore: bad\n\nCo-Authored-By: Claude <noreply@anthropic.com>\n", encoding="utf-8")
            bad = subprocess.run([str(ROOT / ".githooks/commit-msg"), str(msg)], cwd=ROOT, capture_output=True, text=True)
            self.assertEqual(bad.returncode, 1)

    def test_pre_commit_honors_gitturtle_protect_paths_env(self):
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            subprocess.run(["git", "init", "-q", "-b", "main"], cwd=repo, check=True)
            (repo / "AGENTS.md").write_text("# Agents\n", encoding="utf-8")
            subprocess.run(["git", "add", "AGENTS.md"], cwd=repo, check=True)
            previous_protect = os.environ.pop("GITTURTLE_PROTECT_PATHS", None)
            previous_loop = os.environ.pop("GITTURTLE_LOOP", None)
            try:
                self.assertEqual(guards.run_pre_commit(repo), 0)
                os.environ["GITTURTLE_PROTECT_PATHS"] = "1"
                self.assertEqual(guards.run_pre_commit(repo), 1)
            finally:
                os.environ.pop("GITTURTLE_PROTECT_PATHS", None)
                if previous_protect is not None:
                    os.environ["GITTURTLE_PROTECT_PATHS"] = previous_protect
                if previous_loop is not None:
                    os.environ["GITTURTLE_LOOP"] = previous_loop


if __name__ == "__main__":
    unittest.main()
