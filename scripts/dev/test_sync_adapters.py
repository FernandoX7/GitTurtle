"""Tests for canonical `.agents/` adapter generation and verification."""

from __future__ import annotations

import os
from pathlib import Path
import sys
import tempfile
import tomllib
import unittest

ROOT = Path(__file__).resolve().parents[2]
if str(ROOT / "scripts") not in sys.path:
    sys.path.insert(0, str(ROOT / "scripts"))

from dev import sync_adapters  # noqa: E402


class SyncAdaptersTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        (self.root / ".claude").mkdir()
        (self.root / ".agents/roles").mkdir(parents=True)
        (self.root / ".agents/skills/sample-skill").mkdir(parents=True)
        (self.root / ".agents/skills/sample-skill/SKILL.md").write_text(
            "---\nname: sample-skill\ndescription: Sample.\n---\nBody.\n",
            encoding="utf-8",
        )
        (self.root / ".agents/roles/code-reviewer.md").write_text(
            "---\n"
            "name: code-reviewer\n"
            "description: Review diffs.\n"
            "access: read-only\n"
            "max_turns: 80\n"
            "---\n"
            "Read ../../AGENTS.md before reviewing.\n",
            encoding="utf-8",
        )
        (self.root / ".agents/roles/implementer.md").write_text(
            "---\n"
            "name: implementer\n"
            "description: Implement changes.\n"
            "access: workspace-write\n"
            "max_turns: 200\n"
            "---\n"
            "Edit code safely.\n",
            encoding="utf-8",
        )
        (self.root / ".agents/roles/native-qa.md").write_text(
            "---\n"
            "name: native-qa\n"
            "description: Drive the desktop app.\n"
            "access: shell-only\n"
            "---\n"
            "Run QA scenarios.\n",
            encoding="utf-8",
        )

    def test_write_and_check_round_trip_across_antigravity_claude_and_codex(self):
        self.assertEqual(sync_adapters.main(["--root", str(self.root), "--write"]), 0)
        self.assertEqual(sync_adapters.check_sync(self.root), [])

        claude_agent = (self.root / ".claude/agents/code-reviewer.md").read_text(encoding="utf-8")
        self.assertIn("name: code-reviewer", claude_agent)
        self.assertIn("disallowedTools: Edit, Write, NotebookEdit", claude_agent)
        self.assertIn("permissionMode: dontAsk", claude_agent)
        self.assertIn("maxTurns: 80", claude_agent)
        self.assertNotIn("model:", claude_agent)
        self.assertNotIn("effort:", claude_agent)

        codex_data = tomllib.loads((self.root / ".codex/agents/code-reviewer.toml").read_text(encoding="utf-8"))
        self.assertEqual(codex_data["name"], "code-reviewer")
        self.assertEqual(codex_data["sandbox_mode"], "read-only")
        self.assertNotIn("model", codex_data)
        self.assertIn("AGENTS.md", codex_data["developer_instructions"])

        agy_reviewer = (self.root / ".agents/agents/code-reviewer.md").read_text(encoding="utf-8")
        self.assertIn("name: code-reviewer", agy_reviewer)
        self.assertIn("subagent: true", agy_reviewer)
        self.assertIn("mainAgent: true", agy_reviewer)
        self.assertIn("  - read_file", agy_reviewer)
        self.assertIn("  - run_command", agy_reviewer)
        self.assertIn("  - send_message", agy_reviewer)
        self.assertNotIn("write_file", agy_reviewer)
        self.assertNotIn("edit_file", agy_reviewer)
        self.assertNotIn("model:", agy_reviewer)
        self.assertNotIn("temperature:", agy_reviewer)

        agy_impl = (self.root / ".agents/agents/implementer.md").read_text(encoding="utf-8")
        self.assertIn("  - write_file", agy_impl)
        self.assertIn("  - edit_file", agy_impl)
        self.assertIn("  - manage_task", agy_impl)

        self.assertFalse((self.root / ".gemini").exists())

        codex_qa = tomllib.loads((self.root / ".codex/agents/native-qa.toml").read_text(encoding="utf-8"))
        self.assertEqual(codex_qa["sandbox_mode"], "workspace-write")
        claude_qa = (self.root / ".claude/agents/native-qa.md").read_text(encoding="utf-8")
        self.assertIn("disallowedTools: Edit, Write, NotebookEdit", claude_qa)
        self.assertIn("permissionMode: default", claude_qa)

        link = self.root / ".claude/skills/sample-skill"
        self.assertTrue(link.is_symlink())
        self.assertEqual(os.readlink(link), "../../.agents/skills/sample-skill")

    def test_rejects_pinned_model_vendor_keys_or_drift(self):
        self.assertEqual(sync_adapters.main(["--root", str(self.root), "--write"]), 0)
        (self.root / ".claude/agents/stale.md").write_text("stale\n", encoding="utf-8")
        (self.root / ".agents/agents/stale.md").write_text("stale\n", encoding="utf-8")
        issues = sync_adapters.check_sync(self.root)
        self.assertTrue(any(".claude/agents/stale.md" in item for item in issues))
        self.assertTrue(any(".agents/agents/stale.md" in item for item in issues))

        for bad_line, expected in (
            ("model: opus", "omit 'model'"),
            ("temperature: 0.1", "omit 'temperature'"),
            ("claude_tools: Read", "vendor-specific key 'claude_tools'"),
            ("codex_sandbox: read-only", "vendor-specific key 'codex_sandbox'"),
            ("gemini_tools: read_file", "vendor-specific key 'gemini_tools'"),
            ("agy_tools: read_file", "vendor-specific key 'agy_tools'"),
            ("antigravity_tools: read_file", "vendor-specific key 'antigravity_tools'"),
            ("access: root", "access must be one of"),
        ):
            with self.subTest(bad_line=bad_line):
                (self.root / ".agents/roles/code-reviewer.md").write_text(
                    f"---\nname: code-reviewer\ndescription: x\n{bad_line}\n---\nBody.\n",
                    encoding="utf-8",
                )
                issues = sync_adapters.check_sync(self.root)
                self.assertTrue(any(expected in item for item in issues), issues)

    def test_rejects_symlink_targets_and_escapes_control_chars(self):
        self.assertEqual(sync_adapters.main(["--root", str(self.root), "--write"]), 0)
        outside = self.root / "outside.md"
        outside.write_text("original\n", encoding="utf-8")
        for target in (
            self.root / ".claude/agents/code-reviewer.md",
            self.root / ".agents/agents/code-reviewer.md",
        ):
            target.unlink()
            target.symlink_to(outside)
        issues = sync_adapters.check_sync(self.root)
        self.assertEqual(sum("must not be a symlink" in item for item in issues), 2)
        # --write unlinks the symlinks instead of overwriting the external target.
        self.assertEqual(sync_adapters.main(["--root", str(self.root), "--write"]), 0)
        self.assertFalse((self.root / ".claude/agents/code-reviewer.md").is_symlink())
        self.assertFalse((self.root / ".agents/agents/code-reviewer.md").is_symlink())
        self.assertEqual(outside.read_text(encoding="utf-8"), "original\n")
        # TOML escaping handles control characters and YAML scalar quoting handles `: `.
        role = sync_adapters.RoleSpec(
            name="demo",
            description="Review: safety # check",
            access="read-only",
            max_turns="",
            body="Line 1\x07\rLine 2",
        )
        self.assertIn('description: "Review: safety # check"', sync_adapters.render_claude_agent(role))
        self.assertIn('description: "Review: safety # check"', sync_adapters.render_antigravity_agent(role))
        parsed = tomllib.loads(sync_adapters.render_codex_agent(role))
        self.assertEqual(parsed["developer_instructions"], "Line 1\x07\rLine 2\n")

    def test_parse_role_preserves_quoted_hash_and_escapes_and_rejects_unquoted_hash(self):
        quoted = self.root / ".agents/roles/code-reviewer.md"
        quoted.write_text(
            '---\nname: code-reviewer\ndescription: "Check #[gpui::test] \\"quoted\\" \\\\ paths"\naccess: read-only\n---\nBody.\n',
            encoding="utf-8",
        )
        spec = sync_adapters.parse_role(quoted)
        self.assertEqual(spec.description, 'Check #[gpui::test] "quoted" \\ paths')
        unquoted = self.root / ".agents/roles/code-reviewer.md"
        unquoted.write_text(
            "---\nname: code-reviewer\ndescription: Check #[gpui::test] unquoted\naccess: read-only\n---\nBody.\n",
            encoding="utf-8",
        )
        with self.assertRaises(ValueError):
            sync_adapters.parse_role(unquoted)

    def test_detects_and_prunes_stale_adapters_when_canonical_dirs_absent(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / ".agents/agents").mkdir(parents=True)
            (root / ".agents/agents/rogue.md").write_text("stale\n", encoding="utf-8")
            (root / ".claude/agents").mkdir(parents=True)
            (root / ".claude/agents/rogue.md").write_text("stale\n", encoding="utf-8")
            (root / ".codex/agents").mkdir(parents=True)
            (root / ".codex/agents/rogue.toml").write_text("stale\n", encoding="utf-8")
            (root / ".claude/skills/rogue").mkdir(parents=True)
            issues = sync_adapters.check_sync(root)
            self.assertEqual(len(issues), 4, issues)
            self.assertTrue(any(".agents/agents/rogue.md" in item for item in issues))
            self.assertTrue(any(".claude/agents/rogue.md" in item for item in issues))
            self.assertTrue(any(".codex/agents/rogue.toml" in item for item in issues))
            self.assertTrue(any(".claude/skills/rogue" in item for item in issues))
            self.assertEqual(sync_adapters.main(["--root", str(root), "--write"]), 0)
            self.assertEqual(sync_adapters.check_sync(root), [])
            self.assertFalse((root / ".agents/agents").exists())
            self.assertFalse((root / ".claude/agents").exists())
            self.assertFalse((root / ".codex/agents").exists())
            self.assertFalse((root / ".claude/skills").exists())

    def test_rejects_mixed_case_runtime_roots_and_subdirs(self):
        for rel, expected in (
            (".Claude/agents/rogue.md", "runtime config path must be lowercase: .Claude"),
            (".Agents/agents/rogue.md", "runtime config path must be lowercase: .Agents"),
            (".Codex/agents/rogue.toml", "runtime config path must be lowercase: .Codex"),
            (".claude/Agents/rogue.md", "runtime config path must be lowercase: .claude/Agents"),
            (".claude/Skills/rogue/SKILL.md", "runtime config path must be lowercase: .claude/Skills"),
        ):
            with self.subTest(rel=rel), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp).resolve()
                target = root / rel
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text("stale\n", encoding="utf-8")
                self.assertTrue(sync_adapters.has_runtime_dirs(root))
                issues = sync_adapters.check_sync(root)
                self.assertTrue(any(expected in item for item in issues), issues)


if __name__ == "__main__":
    unittest.main()
