"""Exercise the shared shell PreToolUse hook that refuses unresolvable `rm` shapes."""

from __future__ import annotations

import json
from pathlib import Path
import subprocess
import sys
import unittest


HOOK = Path(__file__).resolve().parents[1] / "scripts/dev/hooks/rm_shapes.py"


class RmShapesTests(unittest.TestCase):
    def hook(self, command: str, tool: str = "Bash") -> subprocess.CompletedProcess:
        payload = {"tool_name": tool, "tool_input": {"command": command}, "cwd": "/repo"}
        return subprocess.run([sys.executable, str(HOOK)], input=json.dumps(payload),
                              capture_output=True, text=True)

    def test_relative_glob_after_a_directory_change_is_refused(self):
        for tool in ("Bash", "shell", "shell_command"):
            for command in (
                'cd /repo/.local/qa/qa133; ls cfg/; { echo "# removed $(date -u +%T)"; ls cfg/; } > removed.txt; rm -rf cfg/*; ls cfg/ | wc -l',
                "cd run && rm -rf -- build/*.o",
                "(cd run\nrm -r cfg/?)",
                "pushd run; if true; then rm -rf out/*; fi",
            ):
                with self.subTest(tool=tool, command=command):
                    result = self.hook(command, tool=tool)
                    self.assertEqual(result.returncode, 2)
                    self.assertIn("relative glob", result.stderr)
                    self.assertIn("literal absolute path", result.stderr)

    def test_expansion_that_can_become_a_top_level_path_is_refused(self):
        for tool in ("Bash", "shell"):
            for command in ("rm -f $E/*.png", 'rm -rf "$DIR"', "rm -rf ${OUT}/", "E=x; rm -rf $(pwd)/cfg", "sudo rm -r `pwd`"):
                with self.subTest(tool=tool, command=command):
                    result = self.hook(command, tool=tool)
                    self.assertEqual(result.returncode, 2)
                    self.assertIn("shell expansion", result.stderr)

    def test_resolvable_removals_pass(self):
        for command in (
            "rm -rf /repo/.local/qa/qa133/cfg/*",
            "ls cfg/; rm -rf cfg/*",
            "cd run && rm -rf cfg",
            "cd run && rm -f notes.txt && cargo fmt --all",
            "rm -rf $HOME/.cache/gitturtle/thumbs",
            "cd run; echo 'rm -rf cfg/*' >> notes.txt",
            "cd run && git rm -r --cached cfg/*",
            "cargo test --locked -p gitturtle confirm_rm",
        ):
            with self.subTest(command=command):
                result = self.hook(command)
                self.assertEqual(result.returncode, 0, result.stderr)
                self.assertEqual(result.stderr, "")

    def test_unreadable_commands_and_other_tools_pass_through(self):
        for command in ("cd run; cat <<EOF > clean.sh\nrm -rf cfg/*\nEOF", "cd run; rm -rf 'cfg/*"):
            with self.subTest(command=command):
                self.assertEqual(self.hook(command).returncode, 0)
        for non_shell_tool in ("Edit", "Write", "write_file", "replace"):
            self.assertEqual(self.hook("cd run; rm -rf cfg/*", tool=non_shell_tool).returncode, 0)
        empty = subprocess.run([sys.executable, str(HOOK)], input="", capture_output=True, text=True)
        self.assertEqual(empty.returncode, 0)

    def test_antigravity_run_command_emits_protojson_deny_and_allow(self):
        deny_payload = {
            "conversationId": "conv-rm-1",
            "cwd": "/repo",
            "hookEventName": "PreToolUse",
            "toolCall": {
                "id": "call-rm-1",
                "name": "run_command",
                "args": {"CommandLine": "cd run && rm -rf out/*"},
            },
        }
        res_deny = subprocess.run(
            [sys.executable, str(HOOK)],
            input=json.dumps(deny_payload),
            capture_output=True, text=True,
        )
        self.assertEqual(res_deny.returncode, 0, res_deny.stderr)
        out_deny = json.loads(res_deny.stdout)
        self.assertEqual(out_deny["decision"], "deny")
        self.assertIn("relative glob", out_deny["reason"])

        allow_payload = {
            "conversationId": "conv-rm-1",
            "cwd": "/repo",
            "hookEventName": "PreToolUse",
            "toolCall": {
                "id": "call-rm-2",
                "name": "run_command",
                "args": {"CommandLine": "rm -rf /tmp/safe-dir/*"},
            },
        }
        res_allow = subprocess.run(
            [sys.executable, str(HOOK)],
            input=json.dumps(allow_payload),
            capture_output=True, text=True,
        )
        self.assertEqual(res_allow.returncode, 0, res_allow.stderr)
        self.assertEqual(json.loads(res_allow.stdout), {})

    def test_exec_command_cmd_key_and_argv_list_payloads_are_validated(self):
        for tool, tool_input, expected in (
            ("exec_command", {"cmd": "cd run && rm -rf out/*"}, 2),
            ("shell", {"command": ["bash", "-lc", "cd run && rm -rf out/*"]}, 2),
            ("shell", {"command": ["rm", "-rf", "$DIR"]}, 2),
            ("shell", {"command": ["rm", "-rf", "/tmp/safe/*"]}, 0),
        ):
            with self.subTest(tool=tool, tool_input=tool_input):
                payload = {"tool_name": tool, "tool_input": tool_input, "cwd": "/repo"}
                result = subprocess.run(
                    [sys.executable, str(HOOK)],
                    input=json.dumps(payload),
                    capture_output=True, text=True,
                )
                self.assertEqual(result.returncode, expected, result.stderr)


if __name__ == "__main__":
    unittest.main()
