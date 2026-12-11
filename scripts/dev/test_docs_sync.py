"""Unit tests for scripts/check-docs-sync.py using isolated fixtures."""

from __future__ import annotations

import importlib.util
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

_SCRIPT = Path(__file__).resolve().parents[1] / "check-docs-sync.py"
_SPEC = importlib.util.spec_from_file_location("check_docs_sync", _SCRIPT)
assert _SPEC is not None and _SPEC.loader is not None
docs_sync = importlib.util.module_from_spec(_SPEC)
sys.modules[_SPEC.name] = docs_sync
_SPEC.loader.exec_module(docs_sync)


class DocsSyncTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.write("rust-toolchain.toml", '[toolchain]\nchannel = "1.100.0"\n')
        self.write("Cargo.toml", '[workspace.package]\nrust-version = "1.100"\n')
        self.write("Cargo.lock", '[[package]]\nname = "ufbx"\nversion = "0.11.5"\n')
        self.write(".github/workflows/quality.yml", "name: Quality\n")
        self.write(".github/workflows/release.yml", "name: Release\n")
        self.write("crates/app/src/appearance.rs", "impl ThemeChoice {\n    pub const ALL: [Self; 20] = [];\n}\n")
        self.write("crates/app/src/prefs.rs", "pub const MAX_CUSTOM: usize = 32;\nconst MAX_BYTES: usize = 64 * 1024 * 1024;\n")
        self.write("crates/app/src/included.txt", "ok\n")
        self.write("crates/app/src/lib.rs", 'const DATA: &str = include_str!("included.txt");\n')
        self.write("README.md", "Selects Rust **1.100.0**. Minimum Rust 1.100. Twenty built-in themes and up to 32 custom themes, 64 MiB max.\n")
        self.write("CONTRIBUTING.md", "Workflows: `quality.yml`, `release.yml`. Uses Rust 1.100.0.\n")
        self.write("docs/previews.md", "See https://docs.rs/ufbx/0.11.5/ufbx/ for details.\n")
        self.write(
            "docs/doc-manifest.json",
            json.dumps(
                {
                    "version": 1,
                    "rust_toolchain_docs": ["README.md", "CONTRIBUTING.md"],
                    "rust_version_docs": ["README.md"],
                    "lockfile_crate_mentions": [
                        {
                            "crate": "ufbx",
                            "doc": "docs/previews.md",
                            "pattern": r"docs\.rs/ufbx/([0-9]+\.[0-9]+\.[0-9]+)",
                        }
                    ],
                    "constants": [
                        {
                            "name": "built_in_themes",
                            "source": "crates/app/src/appearance.rs",
                            "kind": "regex_int",
                            "pattern": r"impl ThemeChoice\s*\{[\s\S]*?pub const ALL:\s*\[Self;\s*(\d+)\]",
                            "docs": [
                                {"path": "README.md", "pattern": r"\b{word_value} built-in themes\b", "ignore_case": True}
                            ],
                        },
                        {
                            "name": "max_custom",
                            "source": "crates/app/src/prefs.rs",
                            "kind": "rust_const_int",
                            "symbol": "MAX_CUSTOM",
                            "docs": [{"path": "README.md", "pattern": r"\b{value} custom themes\b"}],
                        },
                        {
                            "name": "max_mib",
                            "source": "crates/app/src/prefs.rs",
                            "kind": "rust_const_mib",
                            "symbol": "MAX_BYTES",
                            "docs": [{"path": "README.md", "pattern": r"\b{value} MiB\b"}],
                        },
                    ],
                    "workflows_listed_in": ["CONTRIBUTING.md"],
                    "include_str_roots": ["crates"],
                    "check_website_guides": False,
                    "surface_map": [
                        {"code_prefixes": ["crates/app/src/appearance.rs"], "docs": ["README.md"]},
                    ],
                },
                indent=2,
            ),
        )

    def write(self, rel: str, text: str) -> Path:
        path = self.root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text, encoding="utf-8")
        return path

    def messages(self) -> str:
        return "\n".join(str(issue) for issue in docs_sync.validate(self.root))

    def test_valid_fixture_passes(self):
        self.assertEqual(docs_sync.validate(self.root), [])

    def test_stale_rust_version_fails(self):
        self.write("README.md", "Selects Rust **1.99.0**. Twenty built-in themes and up to 32 custom themes, 64 MiB max.\n")
        msg = self.messages()
        self.assertIn("README.md: stale Rust version(s) 1.99.0 (rust-toolchain.toml pins 1.100.0)", msg)

    def test_stale_lockfile_crate_version_fails(self):
        self.write("docs/previews.md", "See https://docs.rs/ufbx/0.10.0/ufbx/ for details.\n")
        msg = self.messages()
        self.assertIn("docs/previews.md: stale ufbx version(s) 0.10.0 (Cargo.lock has 0.11.5)", msg)

    def test_drifted_constants_fail(self):
        self.write("crates/app/src/prefs.rs", "pub const MAX_CUSTOM: usize = 40;\nconst MAX_BYTES: usize = 128 * 1024 * 1024;\n")
        msg = self.messages()
        self.assertIn("constant max_custom=40", msg)
        self.assertIn("constant max_mib=128", msg)

    def test_missing_workflow_mention_fails(self):
        self.write(".github/workflows/nightly.yml", "name: Nightly\n")
        self.assertIn("workflow 'nightly.yml' exists in .github/workflows/ but is not mentioned", self.messages())

    def test_missing_and_escaping_include_str_fail(self):
        self.write(
            "crates/app/src/lib.rs",
            'const A: &str = include_str!("absent.txt");\n'
            'const B: &str = include_str!("../../../../etc/hosts");\n'
            'const C: &str = include_str!("/etc/passwd");\n',
        )
        msg = self.messages()
        self.assertIn("include_str! target missing: 'absent.txt'", msg)
        self.assertIn("include_str! escapes repo:", msg)
        self.assertIn("include_str! uses absolute path outside repo: '/etc/passwd'", msg)

    def test_msrv_and_stale_workflow_citation_and_number_words(self):
        self.write("README.md", "Selects Rust **1.100.0**. Minimum Rust 1.99. Twenty-one built-in themes and up to 32 custom themes, 64 MiB max.\n")
        self.write("crates/app/src/appearance.rs", "impl ThemeChoice {\n    pub const ALL: [Self; 21] = [];\n}\n")
        self.write("CONTRIBUTING.md", "Workflows: `quality.yml`, `release.yml`, `ghost.yml`. Uses Rust 1.100.0.\n")
        msg = self.messages()
        self.assertIn("stale Rust MSRV mention(s) 1.99 (Cargo.toml pins 1.100)", msg)
        self.assertIn("cited workflow 'ghost.yml' does not exist", msg)
        self.assertNotIn("built_in_themes", msg)

    def test_missing_website_script_fails_closed(self):
        manifest = json.loads((self.root / "docs/doc-manifest.json").read_text(encoding="utf-8"))
        manifest["check_website_guides"] = True
        self.write("docs/doc-manifest.json", json.dumps(manifest))
        self.assertIn("cannot verify website guides", self.messages())

    def test_website_guides_check_failure_is_reported(self):
        manifest = json.loads((self.root / "docs/doc-manifest.json").read_text(encoding="utf-8"))
        manifest["check_website_guides"] = True
        self.write("docs/doc-manifest.json", json.dumps(manifest))
        self.write("website/build_guides.py", "import sys\nprint('stale guide', file=sys.stderr)\nsys.exit(1)\n")
        self.assertIn("generated website guides/notices out of date: stale guide", self.messages())

    def test_changed_since_rejects_option_injection_and_invalid_ref(self):
        with self.assertRaises(ValueError):
            docs_sync.affected_surfaces(self.root, "--output=/tmp/evil")
        self.assertEqual(docs_sync.main(["--root", str(self.root), "--changed-since=--output=/tmp/evil"]), 1)
        self.assertEqual(docs_sync.main(["--root", str(self.root), "--changed-since", "nonexistent-ref"]), 1)

    def test_changed_since_reports_affected_surfaces(self):
        git = ["git", "-C", str(self.root), "-c", "core.hooksPath=/dev/null"]
        subprocess.run([*git, "init", "-q", "-b", "main"], check=True)
        subprocess.run([*git, "add", "."], check=True)
        subprocess.run([*git, "-c", "user.name=t", "-c", "user.email=t@example.invalid", "commit", "-q", "-m", "init"], check=True)
        self.write("crates/app/src/appearance.rs", "pub const ALL: [Self; 20] = [/* edit */];\n")
        surfaces = docs_sync.affected_surfaces(self.root, "HEAD")
        self.assertEqual(surfaces, [("crates/app/src/appearance.rs", ["README.md"])])

    def test_regex_str_and_known_gaps_sync(self):
        self.write("scripts/ci/packages.py", "KNOWN_GAPS = {'linux': set(), 'macos': set()}\n")
        self.write("docs/ci-artifacts.md", "All targets have empty `KNOWN_GAPS`.\nTool v1.2.3.\n")
        self.write(".github/workflows/quality.yml", "download/v1.2.3/tool\n")
        manifest = json.loads((self.root / "docs/doc-manifest.json").read_text(encoding="utf-8"))
        manifest["constants"].append({
            "name": "tool_ver",
            "source": ".github/workflows/quality.yml",
            "kind": "regex_str",
            "pattern": r"download/v([0-9]+\.[0-9]+\.[0-9]+)/tool",
            "docs": [{"path": "docs/ci-artifacts.md", "pattern": r"Tool v{value}\b"}],
        })
        manifest["known_gaps_sync"] = [{
            "source": "scripts/ci/packages.py",
            "docs": [{"path": "docs/ci-artifacts.md", "empty_pattern": r"empty `KNOWN_GAPS`"}],
        }]
        self.write("docs/doc-manifest.json", json.dumps(manifest))
        self.assertEqual(docs_sync.validate(self.root), [])
        self.write("docs/ci-artifacts.md", "Tool v0.9.0.\n")
        msgs = self.messages()
        self.assertIn("constant tool_ver=1.2.3", msgs)
        self.assertIn("KNOWN_GAPS doc out of sync", msgs)
        # Non-empty KNOWN_GAPS must reject docs that still claim empty KNOWN_GAPS.
        self.write("docs/ci-artifacts.md", "All targets have empty `KNOWN_GAPS`.\nTool v1.2.3.\n")
        self.write("scripts/ci/packages.py", "KNOWN_GAPS = {'linux': {'sample-gap'}, 'macos': set()}\n")
        self.assertIn("still claims", self.messages())
        self.write("docs/ci-artifacts.md", "Tracked gap: sample-gap.\nTool v1.2.3.\n")
        self.assertEqual(docs_sync.validate(self.root), [])

    def test_published_release_sync_detects_drift_and_feed_mismatch(self):
        rev = "abcdef0123456789abcdef0123456789abcdef01"
        c12 = rev[:12]
        self.write(
            "website/public/updates/linux.json",
            json.dumps({
                "version": "0.1.6",
                "build": 7,
                "source_revision": rev,
                "targets": {
                    "x86_64-unknown-linux-gnu": {"sha256": "5" * 64},
                    "aarch64-unknown-linux-gnu": {"sha256": "6" * 64},
                },
            }),
        )
        self.write(
            "website/public/updates/macos/appcast.xml",
            '<?xml version="1.0" encoding="utf-8"?>\n'
            '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">\n'
            '  <channel><item>'
            '<sparkle:shortVersionString>0.1.6</sparkle:shortVersionString>'
            '<sparkle:version>7</sparkle:version>'
            f'<enclosure url="https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.6/GitTurtle-0.1.6-aarch64-apple-darwin-{c12}-notarized.zip" />'
            '</item></channel></rss>\n',
        )
        self.write(
            "packaging/homebrew/gitturtle.rb",
            f'cask "gitturtle" do\n  version "0.1.6,{c12}"\n  sha256 "{"1" * 64}"\nend\n',
        )
        # Multi-stanza APT Packages (retaining older 0.1.5 beside current 0.1.6).
        self.write(
            "website/public/apt/dists/stable/main/binary-amd64/Packages",
            "Package: gitturtle\nVersion: 0.1.5\nArchitecture: amd64\n"
            "Filename: pool/main/g/gitturtle/GitTurtle-0.1.5-3e5c0be49198-linux-amd64.deb\n"
            f"SHA256: {'a' * 64}\n\n"
            "Package: gitturtle\nVersion: 0.1.6\nArchitecture: amd64\n"
            f"Filename: pool/main/g/gitturtle/GitTurtle-0.1.6-{c12}-linux-amd64.deb\n"
            f"SHA256: {'3' * 64}\n",
        )
        self.write(
            "website/public/apt/dists/stable/main/binary-arm64/Packages",
            "Package: gitturtle\nVersion: 0.1.6\nArchitecture: arm64\n"
            f"Filename: pool/main/g/gitturtle/GitTurtle-0.1.6-{c12}-linux-arm64.deb\n"
            f"SHA256: {'4' * 64}\n",
        )
        self.write(
            "README.md",
            "Selects Rust **1.100.0**. Minimum Rust 1.100. Twenty built-in themes and up to 32 custom themes, 64 MiB max.\n"
            f"Install **`v0.1.6`** https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.6/GitTurtle-0.1.6-{c12}-linux-amd64.deb\n"
            f"digests: {'1' * 64} {'3' * 64} {'4' * 64} {'5' * 64} {'6' * 64}\n",
        )
        manifest = json.loads((self.root / "docs/doc-manifest.json").read_text(encoding="utf-8"))
        manifest["published_release_sync"] = {
            "linux_feed": "website/public/updates/linux.json",
            "macos_appcast": "website/public/updates/macos/appcast.xml",
            "homebrew_cask": "packaging/homebrew/gitturtle.rb",
            "apt_packages": {
                "amd64": "website/public/apt/dists/stable/main/binary-amd64/Packages",
                "arm64": "website/public/apt/dists/stable/main/binary-arm64/Packages",
            },
            "docs": [
                {
                    "path": "README.md",
                    "check_release_urls": True,
                    "require_version_patterns": [
                        r"Install \*\*`v{version}`\*\*",
                        r"{dmg_sha256} {deb_amd64_sha256} {deb_arm64_sha256} {tar_x86_64_sha256} {tar_aarch64_sha256}",
                    ],
                }
            ],
        }
        self.write("docs/doc-manifest.json", json.dumps(manifest))
        self.assertEqual(docs_sync.validate(self.root), [])

        # Stale README release URL & commit12 must fail closed.
        self.write(
            "README.md",
            "Selects Rust **1.100.0**. Minimum Rust 1.100. Twenty built-in themes and up to 32 custom themes, 64 MiB max.\n"
            "Install **`v0.1.5`** https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/GitTurtle-0.1.5-3e5c0be49198-linux-amd64.deb\n"
            f"digests: {'1' * 64} {'3' * 64} {'4' * 64} {'5' * 64} {'6' * 64}\n",
        )
        msg = self.messages()
        self.assertIn("stale GitHub Release URL version(s) 0.1.5", msg)
        self.assertIn("stale release asset identity 0.1.5-3e5c0be49198", msg)
        self.assertIn("published release metadata out of sync for v0.1.6", msg)

        # Appcast DTD injection must be refused.
        self.write("website/public/updates/macos/appcast.xml", "<!DOCTYPE rss><rss/>")
        self.assertIn("refusing DTD/ENTITY in macOS appcast", self.messages())


if __name__ == "__main__":
    unittest.main()
