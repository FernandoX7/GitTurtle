"""Regression fixtures for discovery metadata and maintained guidance links."""

import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock
import zlib

_SCRIPTS = str(Path(__file__).resolve().parents[1])
if _SCRIPTS not in sys.path:
    sys.path.insert(0, _SCRIPTS)

from dev import guidance, sync_adapters
from dev.guidance import markdown_anchors, validate


def chunk(kind: bytes, body: bytes) -> bytes:
    return len(body).to_bytes(4, "big") + kind + body + zlib.crc32(kind + body).to_bytes(4, "big")


def png(*chunks: bytes) -> bytes:
    header = chunk(b"IHDR", (1).to_bytes(4, "big") * 2 + bytes([8, 0, 0, 0, 0]))
    return guidance._PNG_SIGNATURE + header + b"".join(chunks) + chunk(b"IEND", b"")


def segment(marker: int, body: bytes) -> bytes:
    return bytes([0xFF, marker]) + (len(body) + 2).to_bytes(2, "big") + body


def jpeg(*segments: bytes, after_scan: bytes = b"") -> bytes:
    scan = segment(0xDA, bytes(8)) + b"\x12\xff\x00\x34\xff\xd0\x56"
    return b"\xff\xd8" + b"".join(segments) + scan + after_scan + b"\xff\xd9"


def exif(tag_text: bytes) -> bytes:
    """A little-endian TIFF block with one entry whose value is `tag_text`."""
    entry = (0x9C9D).to_bytes(2, "little") + (1).to_bytes(2, "little") + len(tag_text).to_bytes(4, "little")
    ifd = (1).to_bytes(2, "little") + entry + (26).to_bytes(4, "little") + bytes(4)
    return b"II*\x00" + (8).to_bytes(4, "little") + ifd + tag_text


class GuidanceTests(unittest.TestCase):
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

    def test_valid_skill_agent_and_script_links(self):
        self.write("scripts/check.py", "print('check')\n")
        self.write(".agents/skills/research/SKILL.md", """---
name: research
description: >-
  Research changing API decisions using official sources.
  Use before dependency decisions.
---
[Tool](../../../scripts/check.py)
""")
        self.write(".agents/roles/reviewer.md", """---
name: reviewer
description: Inspect implementation evidence.
access: read-only
---
Read [rules](../../AGENTS.md#project).
The word model and reasoning_effort in prose is harmless.
""")
        self.assertEqual(sync_adapters.sync(self.root, write=True), [])
        self.assertEqual(validate(self.root), [])

    def test_stale_adapters_and_skills_are_rejected_when_canonical_dirs_absent(self):
        self.write("scripts/dev/hooks/stop_gate.py", "import sys\nsys.exit(0)\n")
        self.write(
            ".agents/hooks.json",
            '{"gitturtle-stop": {"Stop": [{"type": "command", "command": "python3 ../scripts/dev/hooks/stop_gate.py"}]}}',
        )
        self.write(
            ".claude/settings.json",
            '{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "python3 \\"${CLAUDE_PROJECT_DIR}/scripts/dev/hooks/stop_gate.py\\""}]}]}}',
        )
        self.write(
            ".codex/hooks.json",
            '{"hooks": {"Stop": [{"hooks": [{"type": "command", "command": "python3 \\"$(git rev-parse --show-toplevel)/scripts/dev/hooks/stop_gate.py\\""}]}]}}',
        )
        # Hooks-only runtime configs with zero roles/skills pass cleanly.
        self.assertEqual(validate(self.root), [])

        # Stale generated adapters and extra skills are rejected even though .agents/roles/ is absent.
        self.write(".agents/agents/rogue.md", "---\nname: rogue\ndescription: Stale.\n---\nBody.\n")
        self.write(".claude/agents/rogue.md", "---\nname: rogue\ndescription: Stale.\n---\nBody.\n")
        self.write(".codex/agents/rogue.toml", 'name = "rogue"\ndescription = "Stale."\ndeveloper_instructions = "Body."\n')
        self.write(".claude/skills/rogue/SKILL.md", "---\nname: rogue\ndescription: Stale.\n---\nBody.\n")
        message = self.messages()
        self.assertIn("stale adapter file not in .agents/roles/: .agents/agents/rogue.md", message)
        self.assertIn("stale adapter file not in .agents/roles/: .claude/agents/rogue.md", message)
        self.assertIn("stale adapter file not in .agents/roles/: .codex/agents/rogue.toml", message)
        self.assertIn("extra skill under .claude/skills/ not in .agents/skills/: .claude/skills/rogue", message)

        # Also caught when .agents/ itself does not exist at all (only .claude/ or .codex/ exists),
        # and mixed-case runtime directories cannot bypass adapter-sync on case-sensitive filesystems.
        for rel, expected, expected_path_fragment in (
            (".claude/agents/orphan.md", "stale adapter file not in .agents/roles/: .claude/agents/orphan.md", ".claude/agents/orphan.md"),
            (".codex/agents/orphan.toml", "stale adapter file not in .agents/roles/: .codex/agents/orphan.toml", ".codex/agents/orphan.toml"),
            (".claude/skills/orphan/SKILL.md", "extra skill under .claude/skills/ not in .agents/skills/: .claude/skills/orphan", ".claude/skills/orphan"),
            (".Claude/agents/rogue.md", "runtime config path must be lowercase: .Claude", ".Claude"),
            (".claude/Skills/rogue/SKILL.md", "runtime config path must be lowercase: .claude/Skills", ".claude/Skills"),
            (".Codex/agents/rogue.toml", "runtime config path must be lowercase: .Codex", ".Codex"),
        ):
            with self.subTest(rel=rel), tempfile.TemporaryDirectory() as tmp:
                iso = Path(tmp)
                (iso / "AGENTS.md").write_text("# Project\n", encoding="utf-8")
                (iso / "CONTRIBUTING.md").write_text("[Rules](AGENTS.md#project)\n", encoding="utf-8")
                (iso / "docs").mkdir()
                (iso / "docs/agent-guidance.md").write_text("# Guidance\n", encoding="utf-8")
                target = iso / rel
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_text("stale\n", encoding="utf-8")
                iso_issues = validate(iso)
                matching = [issue for issue in iso_issues if expected in issue.message]
                self.assertTrue(matching, iso_issues)
                self.assertTrue(
                    any(issue.path.as_posix().endswith(expected_path_fragment) for issue in matching),
                    matching,
                )

    def test_missing_local_target_reports_source_line(self):
        self.write("docs/development/runbook.md", "# Runbook\n\n[Tool](../../scripts/missing.py)\n")
        message = self.messages()
        self.assertIn("runbook.md:3:", message)
        self.assertIn("missing local link target", message)

    def test_broken_anchor_and_nested_scoped_guide(self):
        self.write("crates/core/AGENTS.md", "[Rules](../../AGENTS.md#absent)\n")
        self.assertIn("missing Markdown anchor", self.messages())

    def test_scoped_contracts_and_product_architecture_links_are_checked(self):
        self.write("crates/app/docs/lifetime.md", "[Owner](../src/missing.rs)\n")
        self.write("docs/architecture.md", "[Contract](missing.md)\n")
        message = self.messages()
        self.assertIn("lifetime.md:1: missing local link target", message)
        self.assertIn("architecture.md:1: missing local link target", message)

    def test_generated_run_checkouts_do_not_become_source_guidance(self):
        self.write(".local/agent-loop/fixture/accepted/AGENTS.md", "[Old](absent.md)\n")
        self.write("target/fixture/AGENTS.md", "[Generated](missing.md)\n")
        self.assertEqual(validate(self.root), [])

    def test_fenced_and_inline_examples_and_external_urls_are_ignored(self):
        self.write("AGENTS.md", """# Project
```markdown
[example](missing.md)
```
~~~
[another](also-missing.md)
~~~
`[inline](not-a-file.md)`
[external](https://example.invalid/missing#anchor)
[mail](mailto:example@example.invalid)
Prose mentions scripts/not-a-command.py and maximum effort.
""")
        self.assertEqual(validate(self.root), [])

    def test_reference_angle_encoded_and_parenthesized_links(self):
        self.write("docs/a file.md", "# First\n# First\n")
        self.write("docs/file(test).md", "Title\n=====\n")
        self.write("AGENTS.md", """# Project
[one][guide]
[guide]: <docs/a file.md#first-1> "Title"
[two](docs/a%20file.md#first)
[three](docs/file(test).md#title)
""")
        self.assertEqual(validate(self.root), [])

    def test_reference_definition_checks_missing_target(self):
        self.write("AGENTS.md", "# Project\n[guide]: missing.md\n[read][guide]\n")
        self.assertIn("missing local link target: missing.md", self.messages())

    def test_skill_name_mismatch_and_nonstring_description(self):
        self.write(".agents/skills/research/SKILL.md", "---\nname: another\ndescription: false\n---\n")
        message = self.messages()
        self.assertIn("skill name must match its directory", message)
        self.assertIn("skill field must be a string: description", message)

    def test_missing_and_duplicate_skill_fields(self):
        self.write(".agents/skills/research/SKILL.md", "---\nname: research\nname: research\n---\n")
        message = self.messages()
        self.assertIn("duplicate skill field: name", message)
        self.assertIn("skill requires a nonempty description", message)

    def test_quoted_frontmatter_and_reference_document_are_checked(self):
        self.write(".agents/skills/research/SKILL.md", "---\nname: 'research'\ndescription: \"Research current APIs.\"\n---\n")
        self.write(".agents/skills/research/references/sources.md", "[Broken](missing.md)\n")
        self.assertIn("sources.md:1: missing local link target", self.messages())

    def test_agent_requires_strings_and_inherits_settings(self):
        self.write(".codex/agents/reviewer.toml", '''name = "reviewer"
description = "Review."
developer_instructions = 123
model = "a-model"
model_reasoning_effort = "high"
''')
        message = self.messages()
        self.assertIn("agent requires a nonempty string developer_instructions", message)
        self.assertIn("agent model must be omitted", message)
        self.assertIn("agent model_reasoning_effort must be omitted", message)

    def test_duplicate_agent_names_and_invalid_toml(self):
        agent = 'name = "reviewer"\ndescription = "Review."\ndeveloper_instructions = "Read."\n'
        self.write(".codex/agents/one.toml", agent)
        self.write(".codex/agents/two.toml", agent)
        self.write(".codex/agents/invalid.toml", "name = [")
        message = self.messages()
        self.assertIn("duplicate agent name", message)
        self.assertIn("invalid agent TOML", message)

    def test_agent_link_reports_toml_source_line(self):
        self.write(".codex/agents/reviewer.toml", '''name = "reviewer"
description = "Review."
developer_instructions = """
Read [rules](../../absent.md).
"""
''')
        self.assertIn("reviewer.toml:4: missing local link target", self.messages())

    def test_link_cannot_escape_the_repository(self):
        self.write("AGENTS.md", "# Project\n[Outside](../outside.md)\n")
        self.assertIn("local link escapes repository", self.messages())

    def test_home_paths_under_docs_are_rejected(self):
        self.write("docs/benchmarks/run.json", '{\n "HOME": "/home/alice/src/run/home",\n'
                   ' "cwd": "/Users/bob.smith/GitTurtle"\n}\n')
        message = self.messages()
        self.assertIn("run.json:2: absolute home path /home/alice", message)
        self.assertIn("run.json:3: absolute home path /Users/bob.smith", message)

    def test_redacted_relative_and_placeholder_home_paths_pass(self):
        self.write("docs/benchmarks/record.json", '{"log": "Compiling (/Users/REDACTED/GitTurtle)",'
                   ' "note": "referenced /Users/REDACTED.",'
                   ' "sanitized": "Checkout/home/icon-temporary paths replaced",'
                   ' "run": "<worktree>/.local/themes-evidence/run/home"}\n')
        self.write("docs/notes.md", "Paths such as `/home/<user>/…`, /home/<name>/ and /Users/<name>/ "
                   "are placeholders; files under /home/ belong to users.\n")
        # Pixel data is neither documentation text nor image metadata.
        self.write("docs/evidence/frame.png", "").write_bytes(png(chunk(b"IDAT", b"/home/alice/")))
        self.assertEqual(validate(self.root), [])

    def test_anchor_slug_formatting_unicode_and_duplicates(self):
        anchors = markdown_anchors("# A `code` & **thing**!\n# Café\n# Café\n"
                                   '<a id="custom"></a>\n`<a id="example"></a>`\n')
        self.assertEqual(anchors, {"a-code--thing", "café", "café-1", "custom"})

    def test_conflict_markers_and_budget_caps_are_enforced(self):
        self.write("docs/development/note.md", "# Note\n" + "|" * 7 + " parent\n")
        self.assertIn("merge conflict marker", self.messages())

        self.write("docs/development/note.md", "# Note\n```\n" + "|" * 7 + " parent\n```\n")
        self.assertNotIn("merge conflict marker", self.messages())

        self.write("docs/development/STATE.md", "\n".join(f"line {i}" for i in range(61)) + "\n")
        self.assertIn("STATE.md exceeds 60 lines", self.messages())

        self.write("docs/development/STATE.md", "# State\n" + ("x" * 2048) + "\n")
        self.assertIn("STATE.md exceeds 2048 bytes", self.messages())
        self.write("docs/development/STATE.md", "# State\nconcise\n")

        self.write("GEMINI.md", "@AGENTS.md\n")
        self.assertIn("vendor instruction shim GEMINI.md is forbidden", self.messages())
        (self.root / "GEMINI.md").unlink()

        self.write(".agents/skills/" + ("a" * 65) + "/SKILL.md", "---\nname: " + ("a" * 65) + "\ndescription: " + ("x" * 1025) + "\n---\n")
        skill_msgs = self.messages()
        self.assertIn("skill name exceeds 64 characters", skill_msgs)
        self.assertIn("skill description exceeds 1024 characters", skill_msgs)

        self.write("AGENTS.md", "# Project\n" + ("x" * 2100) + "\n")
        self.assertIn("root AGENTS.md exceeds 2048 bytes", self.messages())

    def test_html_links_and_public_docs_are_validated(self):
        self.write("assets/icon.png", "ok")
        self.write("docs/guide.md", "# Guide\n")
        self.write(
            "README.md",
            '<p><img src="assets/icon.png" alt="ok">'
            '<img alt="History -> Compare" src="assets/arrow-missing.png">'
            '<a data-href="not-checked.md" href="docs/missing-real.md">Real</a>'
            '<img alt="see src=\'fake.png\'" src="assets/icon.png">'
            '<source srcset="assets/missing-1x.png 1x, assets/icon.png 2x">'
            '<a href="docs/guide.md#guide">Guide</a>'
            '<img src="assets/missing.png" alt="bad">'
            '<a href="docs/guide.md#absent">Bad</a></p>\n'
            'Inline `<!--` does not hide [visible](docs/visible-missing.md) before `-->`.\n'
            '```html\n<img src="assets/ignored.png">\n```\n'
            '`<a href="docs/ignored.md">ignored</a>`\n',
        )
        self.write("docs/decisions/0001-choice.md", "[Missing](../missing.md)\n")
        self.write("website/README.md", "[Broken](../missing-site.md)\n")
        message = self.messages()
        self.assertIn("missing local link target: assets/arrow-missing.png", message)
        self.assertIn("missing local link target: docs/missing-real.md", message)
        self.assertNotIn("not-checked.md", message)
        self.assertNotIn("fake.png", message)
        self.assertIn("missing local link target: assets/missing-1x.png", message)
        self.assertIn("missing local link target: docs/visible-missing.md", message)
        self.assertIn("missing local link target: assets/missing.png", message)
        self.assertIn("missing Markdown anchor: docs/guide.md#absent", message)
        self.assertNotIn("assets/ignored.png", message)
        self.assertNotIn("docs/ignored.md", message)
        self.assertIn("0001-choice.md:1: missing local link target: ../missing.md", message)
        self.assertIn("website/README.md:1: missing local link target: ../missing-site.md", message)

    def test_design_spec_budgets_and_no_test_refs_are_enforced(self):
        self.write("DESIGN.md", "# Design\n" + ("a" * 1205) + "\n")
        self.write("docs/design/tokens.md", "# Tokens\nSee `views::tests::focus_ring`.\n")
        message = self.messages()
        self.assertIn("DESIGN.md:2: design spec line exceeds 1200 bytes", message)
        self.assertIn("tokens.md:2: living design spec must not cite ::tests:: function paths", message)

        self.write("DESIGN.md", "# Design\n" + ("line of text\n" * 2200))
        self.write("docs/design/tokens.md", "# Tokens\n" + ("line of text\n" * 2200))
        message = self.messages()
        self.assertIn("DESIGN.md exceeds 25600 bytes", message)
        self.assertIn("docs/design/tokens.md exceeds 25600 bytes", message)


class ImageMetadataTests(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name).resolve()
        patcher = mock.patch.dict(os.environ, {guidance.PRIVATE_STRINGS_ENV: ""})
        patcher.start()
        self.addCleanup(patcher.stop)

    def image(self, name, data):
        path = self.root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(data)
        return path

    def messages(self):
        return [f"{issue.path.relative_to(self.root)}: {issue.message}"
                for issue in guidance.image_metadata_issues(self.root)]

    def test_each_png_text_chunk_and_exif_is_parsed(self):
        cases = {
            "text.png": (png(chunk(b"tEXt", b"Source\0/home/alice/shot.png")), "PNG tEXt holds an absolute home path"),
            "ztxt.png": (png(chunk(b"zTXt", b"Author\0\0" + zlib.compress(b"alice@users.noreply.github.com"))),
                         "PNG zTXt holds an email address"),
            "itxt.png": (png(chunk(b"iTXt", b"Comment\0\0\0en\0\0C:\\Users\\alice\\shot.png")),
                         "PNG iTXt holds an absolute home path"),
            "xmp.png": (png(chunk(b"iTXt", guidance._XMP_KEYWORD + b"\0\1\0\0\0" +
                                  zlib.compress(b"<x:xmpmeta><dc:creator>alice@mail.example.co</dc:creator>"))),
                        "PNG iTXt XMP holds an email address"),
            "exif.png": (png(chunk(b"eXIf", exif("/Users/alice/Desktop".encode("utf-16-le")))),
                         "PNG eXIf holds an absolute home path"),
        }
        for name, (data, _) in cases.items():
            self.image(name, data)
        found = self.messages()
        for name, (_, expected) in cases.items():
            self.assertIn(f"{name}: image metadata {expected}; strip or rewrite that metadata", found)
        self.assertEqual(len(found), len(cases), found)

    def test_each_jpeg_segment_is_parsed_including_after_the_scan(self):
        self.image("exif.jpg", jpeg(segment(0xE1, b"Exif\0\0" + exif(b"/home/alice/"))))
        self.image("xmp.jpeg", jpeg(segment(0xE1, b"http://ns.adobe.com/xap/1.0/\0<rdf>bob@mail.example.co</rdf>")))
        self.image("comment.jpg", jpeg(segment(0xE0, b"JFIF\0"), after_scan=segment(0xFE, b"/Users/bob/pic")))
        # Some tracked .png files hold JPEG data; the parser follows the content.
        self.image("named.png", jpeg(segment(0xFE, b"carol@mail.example.co")))
        self.assertEqual(sorted(self.messages()), sorted([
            "comment.jpg: image metadata JPEG COM holds an absolute home path; strip or rewrite that metadata",
            "exif.jpg: image metadata JPEG APP1 EXIF holds an absolute home path; strip or rewrite that metadata",
            "named.png: image metadata JPEG COM holds an email address; strip or rewrite that metadata",
            "xmp.jpeg: image metadata JPEG APP1 XMP holds an email address; strip or rewrite that metadata",
        ]))

    def test_existing_tool_icc_photoshop_and_c2pa_metadata_pass(self):
        profile = b"acsp Display P3 /home/alice/profile.icc alice@mail.example.co"
        self.image("plot.png", png(chunk(b"tEXt", b"Software\0Matplotlib version3.8.0, https://matplotlib.org/"),
                                   chunk(b"iCCP", b"P3\0\0" + zlib.compress(profile)),
                                   chunk(b"caBX", b"jumb c2pa claim_generator alice@mail.example.co"),
                                   chunk(b"IDAT", b"pixels@ab.cd /home/alice/")))
        self.image("photo.jpg", jpeg(segment(0xE2, b"ICC_PROFILE\0\1\1" + profile),
                                     segment(0xED, b"Photoshop 3.0\08BIM /Users/alice/"),
                                     segment(0xE1, b"Exif\0\0" + exif(b"Adobe Photoshop 25.0 (Macintosh)"))))
        self.assertEqual(self.messages(), [])

    def test_reserved_example_domains_and_redacted_homes_pass(self):
        text = (b"qa@example.invalid a@example.com b@mail.example.org c@example.net d@host.example "
                b"/home/REDACTED/x /Users/<user>/ Checkout/home/icon")
        self.image("ok.png", png(chunk(b"tEXt", b"Comment\0" + text)))
        self.image("icon.svg", b'<svg xmlns="http://www.w3.org/2000/svg"><!-- qa@example.invalid --></svg>')
        self.assertEqual(self.messages(), [])

    def test_svg_source_and_other_formats_are_scanned(self):
        self.image("art.svg", b'<svg inkscape:export-filename="/home/alice/art.png"/>')
        self.image("clip.gif", b"GIF89a\0\0!\xfe\x10dave@mail.example.co\0;")
        self.image("broken.png", guidance._PNG_SIGNATURE + b"truncated /Users/erin/")
        self.assertEqual(sorted(self.messages()), [
            "art.svg: image metadata SVG source holds an absolute home path; strip or rewrite that metadata",
            "broken.png: image metadata embedded bytes holds an absolute home path; strip or rewrite that metadata",
            "clip.gif: image metadata embedded bytes holds an email address; strip or rewrite that metadata",
        ])

    def test_configured_private_strings_are_reported_but_never_echoed(self):
        strings = self.root.parent / f"{self.root.name}-private.txt"
        self.addCleanup(strings.unlink, missing_ok=True)
        strings.write_text("# comment\n\nQA-Private Name\nzz\n", encoding="utf-8")
        self.image("name.png", png(chunk(b"tEXt", "Author\0qa-private name".encode("latin-1"))))
        with mock.patch.dict(os.environ, {guidance.PRIVATE_STRINGS_ENV: str(strings)}):
            issues = guidance.image_metadata_issues(self.root)
        text = "\n".join(str(issue) for issue in issues)
        self.assertIn("name.png:1: image metadata PNG tEXt holds a configured private string", text)
        self.assertIn(f"{strings}:4: private strings shorter than 3 characters", text)
        self.assertNotIn("Private", text)
        # Both paths are random temporary names that can contain "zz" themselves.
        self.assertNotIn("zz", text.replace(str(strings), "").replace(str(self.root), ""))
        strings.unlink()
        with mock.patch.dict(os.environ, {guidance.PRIVATE_STRINGS_ENV: str(strings)}):
            self.assertIn("cannot read the private strings file", str(guidance.image_metadata_issues(self.root)[0]))

    def test_default_private_strings_file_is_read_from_the_local_directory(self):
        (self.root / guidance.PRIVATE_STRINGS_FILE).parent.mkdir(parents=True)
        (self.root / guidance.PRIVATE_STRINGS_FILE).write_text("QA-Private Name\n", encoding="utf-8")
        self.image("docs/name.jpg", jpeg(segment(0xFE, b"by QA-Private Name")))
        self.assertEqual(self.messages(), ["docs/name.jpg: image metadata JPEG COM holds a configured private "
                                           "string; strip or rewrite that metadata"])

    def test_only_tracked_images_count_in_a_work_tree_and_size_is_bounded(self):
        git = ["git", "-C", str(self.root), "-c", "core.hooksPath=/dev/null"]
        subprocess.run([*git, "init", "-q"], check=True)
        leak = png(chunk(b"tEXt", b"Source\0/home/alice/"))
        self.image("tracked.png", leak)
        self.image("big.jpg", b"\xff\xd8")
        subprocess.run([*git, "add", "tracked.png", "big.jpg"], check=True)
        self.image("untracked.png", leak)
        self.image(".local/private.png", leak)
        with mock.patch.object(guidance, "MAX_IMAGE_BYTES", 96):
            self.image("big.jpg", b"\xff\xd8" + bytes(100))
            self.assertEqual(self.messages(), [
                "big.jpg: image exceeds the 0 MiB metadata scan bound",
                "tracked.png: image metadata PNG tEXt holds an absolute home path; strip or rewrite that metadata",
            ])

    def test_decompressed_text_shares_one_budget_per_image_and_stops_the_parse(self):
        stream = zlib.compress(bytes(600))
        later = chunk(b"tEXt", b"Source\0/home/alice/")
        with mock.patch.object(guidance, "MAX_INFLATED_BYTES", 1024):
            self.image("many.png", png(*[chunk(b"zTXt", b"Comment\0\0" + stream)] * 3, later))
            self.image("corrupt.png", png(chunk(b"iTXt", b"Comment\0\1\0\0\0not zlib"), later))
            self.image("fits.png", png(chunk(b"zTXt", b"Comment\0\0" + stream), later))
            texts = guidance._image_texts(Path("many.png"), (self.root / "many.png").read_bytes())
            self.assertIs(iter(texts), texts)  # lazy: nothing is parsed before it is consumed
            found = sorted(self.messages())
        incomplete = ("image metadata {} exceeds the 1 KiB decompressed-text budget per image or does not "
                      "decompress; the image was not fully checked")
        self.assertEqual(found, [
            "corrupt.png: " + incomplete.format("PNG iTXt"),
            "fits.png: image metadata PNG tEXt holds an absolute home path; strip or rewrite that metadata",
            "many.png: " + incomplete.format("PNG zTXt"),
        ])


class FrontmatterQuotingTests(unittest.TestCase):
    def test_skill_frontmatter_rejects_unquoted_hash_and_preserves_quoted_hash(self):
        fields, errors = guidance._frontmatter_strings(
            '---\nname: sample\ndescription: "Run #[gpui::test] \\"safely\\" \\\\ always"\n---\n'
        )
        self.assertEqual(errors, [])
        self.assertEqual(fields["description"], 'Run #[gpui::test] "safely" \\ always')

        _, bad_errors = guidance._frontmatter_strings(
            "---\nname: sample\ndescription: Run #[gpui::test] unquoted\n---\n"
        )
        self.assertTrue(any("unquoted '#'" in err for err in bad_errors), bad_errors)

    def test_agent_frontmatter_preserves_quoted_hash_and_unescapes(self):
        fields, errors = guidance._frontmatter_values(
            '---\nname: reviewer\ndescription: "Check #[gpui::test] \\"quoted\\" # note"\n---\n'
        )
        self.assertEqual(errors, [])
        self.assertEqual(fields["description"], 'Check #[gpui::test] "quoted" # note')

        _, bad_errors = guidance._frontmatter_values(
            "---\nname: reviewer\ndescription: Check #[gpui::test] unquoted\n---\n"
        )
        self.assertTrue(any("unquoted '#'" in err for err in bad_errors), bad_errors)


class CliSmokeAndAdrIndexTests(unittest.TestCase):
    def test_cli_command_smoke_flags_bad_subcommand_and_missing_script(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "scripts/dev").mkdir(parents=True)
            (root / "scripts/dev/demo.py").write_text(
                "import argparse\n"
                "p = argparse.ArgumentParser()\n"
                "sub = p.add_subparsers(dest='cmd')\n"
                "a = sub.add_parser('quiet-on')\n"
                "a.add_argument('--verbose', action='store_true')\n",
                encoding="utf-8",
            )
            (root / "AGENTS.md").write_text(
                "Run `python3 scripts/dev/demo.py quiet-on --verbose`.\n"
                "Bad subcommand: `python3 scripts/dev/demo.py quiet on`.\n"
                "Bad flag: `python3 scripts/dev/demo.py quiet-on --nope`.\n"
                "Missing: `python3 scripts/dev/missing.py run`.\n",
                encoding="utf-8",
            )
            issues = guidance._cli_command_issues(root, root / "AGENTS.md", (root / "AGENTS.md").read_text(), {})
            msgs = [i.message for i in issues]
            self.assertTrue(any("unknown subcommand 'quiet'" in m for m in msgs), msgs)
            self.assertTrue(any("unknown flag '--nope'" in m for m in msgs), msgs)
            self.assertTrue(any("does not exist: scripts/dev/missing.py" in m for m in msgs), msgs)

    def test_adr_index_checks_links_and_numbering(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            decisions = root / "docs" / "decisions"
            decisions.mkdir(parents=True)
            (decisions / "0001-first.md").write_text("# 0001\n", encoding="utf-8")
            (decisions / "0003-gap.md").write_text("# 0003\n", encoding="utf-8")
            (decisions / "README.md").write_text(
                "| [0001](0001-first.md) |\n| [0002](0002-missing.md) |\n",
                encoding="utf-8",
            )
            msgs = [i.message for i in guidance._adr_index_issues(root)]
            self.assertTrue(any("0003-gap.md is not indexed" in m for m in msgs), msgs)
            self.assertTrue(any("numbering gap" in m for m in msgs), msgs)
            self.assertTrue(any("0002-missing.md" in m for m in msgs), msgs)

    def test_validation_md_rejects_pending_placeholders(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp).resolve()
            (root / "docs").mkdir(parents=True)
            (root / "AGENTS.md").write_text("# Project\n", encoding="utf-8")
            (root / "CONTRIBUTING.md").write_text("[Rules](AGENTS.md#project)\n", encoding="utf-8")
            (root / "docs/agent-guidance.md").write_text("# Guidance\n", encoding="utf-8")
            (root / "docs/validation.md").write_text("# Validation\n\n| Check | Pending |\n", encoding="utf-8")
            msgs = "\n".join(str(issue) for issue in validate(root))
            self.assertIn("must not contain 'pending' placeholders", msgs)


if __name__ == "__main__":
    unittest.main()
