"""Structural checks for Antigravity (`agy` CLI & App), Claude Code, and Codex runtime adapters and hooks."""

from pathlib import Path
import sys
import tempfile
import unittest

_SCRIPTS = str(Path(__file__).resolve().parents[1])
if _SCRIPTS not in sys.path:
    sys.path.insert(0, _SCRIPTS)

from dev import guidance, sync_adapters
from dev.guidance import validate


class AdapterGuidanceTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.write("AGENTS.md", "# Project\n")
        self.write("CONTRIBUTING.md", "[Rules](AGENTS.md#project)\n")
        self.write("docs/agent-guidance.md", "# Guidance\n")

    def write(self, name, text):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def messages(self):
        return "\n".join(str(issue) for issue in validate(self.root))

    def valid_tree(self):
        self.write("scripts/dev/hooks/stop_gate.py", "import sys\nsys.exit(0)\n")
        self.write(
            ".agents/roles/verifier.md",
            "---\n"
            "name: verifier\n"
            "description: Verify one candidate.\n"
            "access: read-only\n"
            "max_turns: 120\n"
            "---\n"
            "Read [rules](../../AGENTS.md#project).\n",
        )
        self.write(
            ".claude/settings.json",
            '{"permissions": {"deny": ["Bash(git push *)"]}, '
            '"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "python3 \\"${CLAUDE_PROJECT_DIR}/scripts/dev/hooks/stop_gate.py\\""}]}]}}',
        )
        self.write(
            ".agents/hooks.json",
            '{"gitturtle-stop": {"Stop": [{"type": "command", "command": "python3 ../scripts/dev/hooks/stop_gate.py", "timeout": 180}]}, '
            '"gitturtle-pre": {"PreToolUse": [{"matcher": "run_command", "hooks": [{"type": "command", "command": "python3 ../scripts/dev/hooks/stop_gate.py", "timeout": 10}]}]}}',
        )
        self.write(
            ".codex/hooks.json",
            '{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "python3 \\"$(git rev-parse --show-toplevel)/scripts/dev/hooks/stop_gate.py\\""}]}]}}',
        )
        self.write(".agents/skills/research/SKILL.md", "---\nname: research\ndescription: Research.\n---\n[Guide](../../../docs/agent-guidance.md)\n")
        self.write(".agents/skills/gates/SKILL.md", "---\nname: gates\ndescription: Run gates.\n---\nRead [run](references/run.md).\n")
        self.write(".agents/skills/gates/references/run.md", "[Missing](absent.md)\n")
        self.assertEqual(sync_adapters.sync(self.root, write=True), [])

    def test_valid_adapter_trees_pass_except_real_broken_links(self):
        self.valid_tree()
        message = self.messages()
        self.assertIn("gates/references/run.md:1: missing local link target", message)
        self.assertEqual(len(validate(self.root)), 1)

    def test_claude_agent_frontmatter_accepts_list_fields_and_builtin_explore(self):
        names: dict[str, Path] = {}
        verifier_issues = guidance._claude_agent_issues(
            self.root / ".claude/agents/verifier.md",
            "---\n"
            "name: verifier\n"
            "description: Verify one candidate.\n"
            "tools: Read, Grep, Glob, Bash\n"
            "disallowedTools:\n"
            "  - Edit\n"
            "  - Write\n"
            "permissionMode: dontAsk\n"
            "maxTurns: 120\n"
            "memory: project\n"
            "---\n"
            "Read [rules](../../AGENTS.md#project).\n",
            names,
        )
        explore_issues = guidance._claude_agent_issues(
            self.root / ".claude/agents/Explore.md",
            "---\nname: Explore\ndescription: Cheap search.\nmodel: inherit\nomitClaudeMd: true\n---\nSearch.\n",
            names,
        )
        self.assertEqual(verifier_issues, [])
        self.assertEqual(explore_issues, [])

    def test_antigravity_claude_and_codex_agent_metadata_problems_are_reported(self):
        self.valid_tree()
        self.write(".claude/agents/verifier.md", "---\nname: reviewer\ndescription: Verify.\nmodel: gpt\neffort: ultra\ntemperature: 0.2\npermissionMode: yolo\nmaxTurns: many\ntools:\n---\n")
        self.write(".agents/agents/verifier.md", "---\nname: Bad-Name\ndescription: Verify.\nmodel: pro\ntemperature: 0.2\nsubagent: maybe\ncommandExecutionPolicy: yolo\ntools:\n  - view_file\n  - run_shell_command\n---\n")
        self.write(".codex/agents/verifier.toml", 'name = "verifier"\ndescription = "Verify."\ndeveloper_instructions = "Check."\neffort = "high"\ntemperature = 0.2\n')
        message = self.messages()
        for expected in (
            "agent name must match its file name",
            "agent model must be omitted or inherit",
            "agent effort must be omitted",
            "agent permissionMode must be one of",
            "agent maxTurns must be a positive integer",
            "agent tools must be a nonempty list",
            "agent requires instructions",
            "agent subagent must be true or false",
            "agent commandExecutionPolicy must be off, auto, eager, or sandbox",
            "unsupported Antigravity agent tool 'view_file'",
            "unsupported Antigravity agent tool 'run_shell_command'",
            "agent temperature must be omitted",
        ):
            self.assertIn(expected, message)
        self.assertEqual(message.count("agent temperature must be omitted"), 3)
        self.assertEqual(message.count("agent effort must be omitted"), 2)
        self.write(".claude/agents/Bad-Name.md", "---\nname: Bad-Name\ndescription: x\n---\nBody\n")
        self.assertIn("lowercase letters, digits, and hyphens", self.messages())

    def test_settings_and_shared_hook_problems_are_reported(self):
        self.valid_tree()
        self.write(".claude/settings.json", "{not json")
        self.assertIn("invalid settings JSON", self.messages())
        self.write(".claude/settings.json", '{"hooks": {"AfterAgent": [{"hooks": [{"type": "command", "command": "python3 ${GEMINI_PROJECT_DIR}/scripts/dev/hooks/missing.py", "timeout": 10000}]}]}, "permissions": {"deny": "Bash"}}')
        self.write(
            ".agents/hooks.json",
            '{"hooks": {}, "bad-agy": {"BeforeTool": [], "Stop": [{"hooks": [{"type": "command", "command": "python3 ../scripts/dev/hooks/missing-agy.py"}]}], '
            '"SessionStart": [{"type": "command", "command": "python3 ${CLAUDE_PROJECT_DIR}/scripts/dev/hooks/missing-agy.py", "timeout": 10000}], '
            '"PreToolUse": [{"matcher": "run_command", "hooks": [{"type": "command", "command": "python3 ../scripts/dev/hooks/missing-rel.py"}]}]}}',
        )
        self.write(".codex/hooks.json", '{"hooks": {"BeforeTool": [{"hooks": [{"type": "command", "command": "python3 ${CLAUDE_PROJECT_DIR}/scripts/dev/hooks/missing-codex.py", "timeout": 10000}]}]}}')
        message = self.messages()
        self.assertIn("hook command references a missing file: scripts/dev/hooks/missing-codex.py", message)
        self.assertIn("hook command references a missing file: ../scripts/dev/hooks/missing-rel.py", message)
        self.assertIn("Antigravity .agents/hooks.json uses top-level named hooks", message)
        self.assertIn("unsupported Antigravity hook event 'BeforeTool'", message)
        self.assertIn("uses a flat handler list, not a matcher/hooks group", message)
        self.assertIn("Antigravity command must not reference ${CLAUDE_PROJECT_DIR} or ${GEMINI_PROJECT_DIR}", message)
        self.assertIn("command must not reference deprecated ${GEMINI_PROJECT_DIR}", message)
        self.assertIn("Codex command must not reference ${CLAUDE_PROJECT_DIR}", message)
        self.assertIn("timeout must be in seconds", message)
        self.assertIn("deprecated Gemini CLI hook event", message)
        self.assertIn("permissions.deny must be a list", message)
        self.write("scripts/dev/hooks/stop_gate.py", "def broken(:\n")
        self.assertIn("hook does not parse", self.messages())

    def test_symlinked_runtime_configs_are_rejected(self):
        self.valid_tree()
        self.write("outside.json", "{}")
        for rel in (".agents/hooks.json", ".codex/hooks.json", ".claude/settings.json"):
            target = self.root / rel
            target.unlink()
            target.symlink_to(self.root / "outside.json")
        symlink_msg = self.messages()
        for rel in (".agents/hooks.json", ".codex/hooks.json", ".claude/settings.json"):
            self.assertIn(f"runtime config path must not be a symlink: {rel}", symlink_msg)

    def test_vendor_shims_deprecated_gemini_and_claude_rules_are_forbidden(self):
        self.valid_tree()
        for shim in (
            "CLAUDE.md",
            "crates/app/claude.md",
            "GEMINI.md",
            ".github/copilot-instructions.md",
            ".cursorrules",
            ".windsurfrules",
            ".clinerules",
        ):
            self.write(shim, "@AGENTS.md\n")
        self.write(".gemini/settings.json", "{}\n")
        self.write(".cursor/rules/rust.mdc", "Rules.\n")
        self.write(".windsurf/rules/rust.md", "Rules.\n")
        self.write(".claude/rules/commits.md", "Rules.\n")
        self.write(".claude/hooks/legacy.py", "pass\n")
        message = self.messages()
        for shim in (
            "CLAUDE.md",
            "crates/app/claude.md",
            "GEMINI.md",
            ".github/copilot-instructions.md",
            ".cursorrules",
            ".windsurfrules",
            ".clinerules",
            ".cursor/rules",
            ".windsurf/rules",
        ):
            self.assertIn(f"vendor instruction shim {shim} is forbidden", message)
        self.assertIn("deprecated Gemini CLI .gemini/ directory is forbidden", message)
        self.assertIn("Claude-only .claude/rules/ directory is forbidden", message)
        self.assertIn("Claude-only .claude/hooks/ directory is forbidden", message)

    def test_case_insensitive_forbidden_paths_and_shim_directories(self):
        cases = (
            (".github/COPILOT-INSTRUCTIONS.md", "vendor instruction shim .github/COPILOT-INSTRUCTIONS.md is forbidden"),
            (".GitHub/COPILOT-INSTRUCTIONS.MD", "vendor instruction shim .GitHub/COPILOT-INSTRUCTIONS.MD is forbidden"),
            (".Gemini/settings.json", "deprecated Gemini CLI .gemini/ directory is forbidden"),
            ("crates/app/.gemini/settings.json", "deprecated Gemini CLI .gemini/ directory is forbidden"),
            (".clinerules/01-rust.md", "vendor instruction shim .clinerules is forbidden"),
            ("crates/app/.ClineRules/rule.md", "vendor instruction shim crates/app/.ClineRules is forbidden"),
            (".Cursor/Rules/rust.mdc", "vendor instruction shim .Cursor/Rules is forbidden"),
            ("crates/app/.cursor/rules/rust.mdc", "vendor instruction shim crates/app/.cursor/rules is forbidden"),
            (".Windsurf/Rules/rust.md", "vendor instruction shim .Windsurf/Rules is forbidden"),
            (".Claude/Rules/commits.md", "Claude-only .claude/rules/ directory is forbidden"),
            (".Claude/Hooks/legacy.py", "Claude-only .claude/hooks/ directory is forbidden"),
            ("crates/app/.claude/rules/commits.md", "Claude-only .claude/rules/ directory is forbidden"),
            ("crates/app/.Claude/Hooks/legacy.py", "Claude-only .claude/hooks/ directory is forbidden"),
        )
        for rel, expected in cases:
            with self.subTest(rel=rel), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                (root / "AGENTS.md").write_text("# Project\n", encoding="utf-8")
                (root / "CONTRIBUTING.md").write_text("[Rules](AGENTS.md#project)\n", encoding="utf-8")
                (root / "docs").mkdir()
                (root / "docs/agent-guidance.md").write_text("# Guidance\n", encoding="utf-8")
                target = root / rel
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text("legacy\n", encoding="utf-8")
                message = "\n".join(str(issue) for issue in validate(root))
                self.assertIn(expected, message)

        # Symlinked forbidden vendor rule directories and .gemini must also be rejected.
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as ext:
            root = Path(tmp)
            ext_dir = Path(ext)
            (root / "AGENTS.md").write_text("# Project\n", encoding="utf-8")
            (root / "CONTRIBUTING.md").write_text("[Rules](AGENTS.md#project)\n", encoding="utf-8")
            (root / "docs").mkdir()
            (root / "docs/agent-guidance.md").write_text("# Guidance\n", encoding="utf-8")
            (root / ".gemini").symlink_to(ext_dir)
            (root / ".clinerules").symlink_to(ext_dir)
            (root / ".cursor").mkdir()
            (root / ".cursor/rules").symlink_to(ext_dir)
            (root / ".windsurf").mkdir()
            (root / ".windsurf/rules").symlink_to(ext_dir)
            message = "\n".join(str(issue) for issue in validate(root))
            for expected in (
                "deprecated Gemini CLI .gemini/ directory is forbidden",
                "vendor instruction shim .clinerules is forbidden",
                "vendor instruction shim .cursor/rules is forbidden",
                "vendor instruction shim .windsurf/rules is forbidden",
            ):
                self.assertIn(expected, message)

        # Symlinked forbidden shim parent directories and mixed-case runtime config symlinks must be rejected.
        with tempfile.TemporaryDirectory() as tmp, tempfile.TemporaryDirectory() as ext:
            root = Path(tmp)
            ext_dir = Path(ext)
            (ext_dir / "rules").mkdir()
            (ext_dir / "rules" / "rust.mdc").write_text("legacy\n", encoding="utf-8")
            (ext_dir / "copilot-instructions.md").write_text("legacy\n", encoding="utf-8")
            (root / "AGENTS.md").write_text("# Project\n", encoding="utf-8")
            (root / "CONTRIBUTING.md").write_text("[Rules](AGENTS.md#project)\n", encoding="utf-8")
            (root / "docs").mkdir()
            (root / "docs/agent-guidance.md").write_text("# Guidance\n", encoding="utf-8")
            (root / ".cursor").symlink_to(ext_dir)
            (root / ".windsurf").symlink_to(ext_dir)
            (root / ".github").symlink_to(ext_dir)
            (root / "crates" / "app").mkdir(parents=True)
            (root / "crates" / "app" / ".Cursor").symlink_to(ext_dir)
            (root / ".Agents").symlink_to(ext_dir)
            (root / ".Claude").symlink_to(ext_dir)
            (root / ".Codex").symlink_to(ext_dir)
            message = "\n".join(str(issue) for issue in validate(root))
            for expected in (
                "vendor shim parent path must not be a symlink: .cursor",
                "vendor shim parent path must not be a symlink: .windsurf",
                "vendor shim parent path must not be a symlink: .github",
                "vendor shim parent path must not be a symlink: crates/app/.Cursor",
                "runtime config path must not be a symlink: .Agents",
                "runtime config path must not be a symlink: .Claude",
                "runtime config path must not be a symlink: .Codex",
            ):
                self.assertIn(expected, message)

        # Broken symlink at .agents/roles must still trigger adapter-sync validation.
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root / "AGENTS.md").write_text("# Project\n", encoding="utf-8")
            (root / "CONTRIBUTING.md").write_text("[Rules](AGENTS.md#project)\n", encoding="utf-8")
            (root / "docs").mkdir()
            (root / "docs/agent-guidance.md").write_text("# Guidance\n", encoding="utf-8")
            (root / ".agents").mkdir()
            (root / ".agents" / "roles").symlink_to(root / "nonexistent-roles")
            message = "\n".join(str(issue) for issue in validate(root))
            self.assertIn("refusing symlink directory", message)

    def test_symlinked_skill_metadata_is_checked_once(self):
        self.valid_tree()
        self.write(".agents/skills/research/SKILL.md", "---\nname: other\ndescription: Research.\n---\n")
        message = self.messages()
        self.assertEqual(message.count("skill name must match its directory"), 2)  # both discovery paths report it
        self.assertEqual(message.count("missing local link target"), 1)


if __name__ == "__main__":
    unittest.main()
