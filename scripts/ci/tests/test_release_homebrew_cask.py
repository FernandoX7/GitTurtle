"""Unit tests for packaging/homebrew/gitturtle.rb and scripts/release/update-homebrew-cask.py."""

from __future__ import annotations

import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import sys
import tempfile
import unittest
from contextlib import redirect_stderr, redirect_stdout

ROOT = Path(__file__).resolve().parents[3]
CASK_PATH = ROOT / "packaging/homebrew/gitturtle.rb"
SCRIPT_PATH = ROOT / "scripts/release/update-homebrew-cask.py"
UPDATER_CONFIG_PATH = ROOT / "scripts/release/updater-config.json"
APPCAST_PATH = ROOT / "website/public/updates/macos/appcast.xml"


def load_module(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


updater = load_module("gitturtle_update_homebrew_cask", SCRIPT_PATH)
macos_bundle = load_module("gitturtle_hb_macos_bundle", ROOT / "scripts/release/macos_bundle.py")


def make_fixture(
    root: Path,
    *,
    version: str = "0.2.0",
    commit: str = "a" * 40,
    dmg_sha256: str = "1" * 64,
    zip_sha256: str = "2" * 64,
    macos_signing: str = "notarized",
    platform_signing: str = "developer-id-notarized",
    min_os: str = "12.0",
) -> tuple[Path, Path, Path]:
    commit12 = commit[:12]
    dmg_name = f"GitTurtle-{version}-aarch64-apple-darwin-{commit12}-notarized.dmg"
    zip_name = f"GitTurtle-{version}-aarch64-apple-darwin-{commit12}-notarized.zip"
    sums_text = f"{dmg_sha256}  {dmg_name}\n{zip_sha256}  {zip_name}\n"
    sums_path = root / "SHA256SUMS"
    sums_path.write_text(sums_text, encoding="utf-8")
    sums_sha = hashlib.sha256(sums_text.encode("ascii")).hexdigest()

    manifest = {
        "format": 1,
        "context": {
            "macos_signing": macos_signing,
            "identity": {
                "version": version,
                "commit": commit,
                "tag": f"v{version}",
                "platforms": ["aarch64-apple-darwin"],
            },
        },
        "platforms": [
            {
                "target": "aarch64-apple-darwin",
                "signing": platform_signing,
                "expected": {
                    "version": version,
                    "revision": commit,
                    "target": "aarch64-apple-darwin",
                },
                "dmg": {
                    "archive": dmg_name,
                    "archive_sha256": dmg_sha256,
                    "bytes": 25_000_000,
                },
            }
        ],
        "assets": [
            {"name": dmg_name, "sha256": dmg_sha256, "bytes": 25_000_000},
            {"name": zip_name, "sha256": zip_sha256, "bytes": 27_000_000},
            {"name": "SHA256SUMS", "sha256": sums_sha, "bytes": len(sums_text)},
        ],
    }
    manifest_path = root / "release-manifest.json"
    manifest_path.write_text(json.dumps(manifest, sort_keys=True), encoding="utf-8")

    appcast_xml = (
        '<?xml version="1.0" encoding="utf-8"?>\n'
        '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">\n'
        "  <channel>\n"
        "    <title>GitTurtle Updates</title>\n"
        "    <item>\n"
        f"      <title>GitTurtle {version}</title>\n"
        "      <sparkle:version>6</sparkle:version>\n"
        f"      <sparkle:shortVersionString>{version}</sparkle:shortVersionString>\n"
        f"      <sparkle:minimumSystemVersion>{min_os}</sparkle:minimumSystemVersion>\n"
        "      <enclosure\n"
        f'        url="https://github.com/FernandoX7/GitTurtle/releases/download/v{version}/{zip_name}"\n'
        '        length="27000000"\n'
        '        type="application/octet-stream" />\n'
        "    </item>\n"
        "  </channel>\n"
        "</rss>\n"
    )
    appcast_path = root / "appcast.xml"
    appcast_path.write_text(appcast_xml, encoding="utf-8")
    return manifest_path, sums_path, appcast_path


class CheckedInCaskTests(unittest.TestCase):
    def test_checked_in_cask_invariants_and_feed_parity(self):
        text = CASK_PATH.read_text(encoding="utf-8")
        version_match = re.search(r'^  version "([^"]+)"$', text, re.M)
        sha_match = re.search(r'^  sha256 "([^"]+)"$', text, re.M)
        self.assertIsNotNone(version_match)
        self.assertIsNotNone(sha_match)
        assert version_match is not None and sha_match is not None

        version, commit12 = version_match.group(1).split(",", 1)
        sha256 = sha_match.group(1)
        self.assertRegex(version, updater.VERSION_RE)
        self.assertRegex(commit12, updater.COMMIT12_RE)
        self.assertRegex(sha256, updater.SHA256_RE)

        # Canonical rendering matches checked-in file byte-for-byte.
        feed_url, min_symbol = updater.load_updater_config(UPDATER_CONFIG_PATH)
        self.assertEqual(macos_bundle.MIN_MACOS_VERSION, "12.0")
        self.assertEqual(min_symbol, ":monterey")
        data = updater.ReleaseCaskData(
            version=version,
            commit12=commit12,
            dmg_name=f"GitTurtle-{version}-aarch64-apple-darwin-{commit12}-notarized.dmg",
            dmg_sha256=sha256,
        )
        self.assertEqual(text, updater.render_cask(data, feed_url=feed_url, min_macos_symbol=min_symbol))

        # Required stanzas: auto_updates, arm64 only, macos floor, Sparkle livecheck, no wildcards.
        self.assertIn("  auto_updates true\n", text)
        self.assertIn("  depends_on arch: :arm64\n", text)
        self.assertIn("  depends_on macos: :monterey\n", text)
        self.assertIn(f'    url "{feed_url}"\n', text)
        self.assertIn("    strategy :sparkle do |item, regex|\n", text)
        self.assertIn('  app "GitTurtle.app"\n', text)
        self.assertNotIn("x86_64", text)
        self.assertNotIn(":intel", text)
        self.assertNotIn("verified:", text)
        self.assertNotIn("*", text.split("zap trash:", 1)[1])

        # Release workflow names notarized DMG identically.
        workflow_src = (ROOT / "scripts/release/workflow.py").read_text(encoding="utf-8")
        self.assertIn("-notarized.dmg", workflow_src)

        # Checked-in Sparkle appcast agrees with checked-in cask version and commit12.
        if APPCAST_PATH.is_file():
            updater.verify_appcast_matches(APPCAST_PATH, data, macos_bundle.MIN_MACOS_VERSION)


class UpdateHomebrewCaskTests(unittest.TestCase):
    def test_generates_and_checks_from_manifest_sha256sums_and_appcast(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest, sums, appcast = make_fixture(
                root,
                version="0.2.3",
                commit="abcdef0123456789abcdef0123456789abcdef01",
                dmg_sha256="9" * 64,
            )
            out = root / "gitturtle.rb"
            stdout, stderr = io.StringIO(), io.StringIO()
            with redirect_stdout(stdout), redirect_stderr(stderr):
                code = updater.main(
                    [
                        "--manifest",
                        str(manifest),
                        "--sha256sums",
                        str(sums),
                        "--appcast",
                        str(appcast),
                        "--output",
                        str(out),
                    ]
                )
            self.assertEqual(code, 0, stderr.getvalue())
            content = out.read_text(encoding="utf-8")
            self.assertIn('  version "0.2.3,abcdef012345"\n', content)
            self.assertIn(f'  sha256 "{"9" * 64}"\n', content)
            self.assertEqual(out.stat().st_mode & 0o777, 0o644)

            # --check passes on exact match and fails on drift.
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(
                    updater.main(
                        [
                            "--manifest",
                            str(manifest),
                            "--sha256sums",
                            str(sums),
                            "--appcast",
                            str(appcast),
                            "--output",
                            str(out),
                            "--check",
                        ]
                    ),
                    0,
                )
            out.write_text(content.replace("0.2.3", "0.2.2"), encoding="utf-8")
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                self.assertEqual(
                    updater.main(["--manifest", str(manifest), "--output", str(out), "--check"]),
                    1,
                )
            self.assertIn("does not match verified release metadata", err.getvalue())

    def test_works_with_sha256sums_only(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            _, sums, _ = make_fixture(
                root,
                version="1.0.0",
                commit="deadbeefcafe0000000000000000000000000000",
                dmg_sha256="f" * 64,
            )
            out = root / "gitturtle.rb"
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                code = updater.main(["--sha256sums", str(sums), "--output", str(out)])
            self.assertEqual(code, 0)
            self.assertIn('  version "1.0.0,deadbeefcafe"\n', out.read_text(encoding="utf-8"))

    def test_refuses_manifest_and_sha256sums_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest, sums, _ = make_fixture(root)
            sums.write_text(sums.read_text(encoding="utf-8").replace("1" * 64, "3" * 64), encoding="utf-8")
            with self.assertRaisesRegex(updater.CaskUpdateError, "disagree"):
                updater.resolve_release_data(
                    manifest_path=manifest,
                    sha256sums_path=sums,
                    appcast_path=None,
                    expected_min_macos="12.0",
                )

    def test_refuses_adhoc_or_non_notarized_manifest(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest, _, _ = make_fixture(root, macos_signing="ad-hoc")
            with self.assertRaisesRegex(updater.CaskUpdateError, "macos_signing must be 'notarized'"):
                updater.extract_from_manifest(manifest)

    def test_refuses_non_notarized_dmg_in_sha256sums(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = root / "SHA256SUMS"
            sums.write_text(
                f"{'1' * 64}  GitTurtle-0.2.0-aaaaaaaaaaaa-macos-arm64-release.dmg\n",
                encoding="utf-8",
            )
            entries, _ = updater.parse_sha256sums(sums)
            with self.assertRaisesRegex(updater.CaskUpdateError, "non-notarized DMG"):
                updater.extract_from_sha256sums(entries)

    def test_refuses_duplicate_or_missing_dmg_in_sha256sums(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = root / "SHA256SUMS"
            sums.write_text(f"{'2' * 64}  GitTurtle-0.2.0-aarch64-apple-darwin-aaaaaaaaaaaa-notarized.zip\n", encoding="utf-8")
            entries, _ = updater.parse_sha256sums(sums)
            with self.assertRaisesRegex(updater.CaskUpdateError, "expected exactly 1"):
                updater.extract_from_sha256sums(entries)

            sums.write_text(
                f"{'1' * 64}  GitTurtle-0.2.0-aarch64-apple-darwin-aaaaaaaaaaaa-notarized.dmg\n"
                f"{'3' * 64}  GitTurtle-0.2.1-aarch64-apple-darwin-bbbbbbbbbbbb-notarized.dmg\n",
                encoding="utf-8",
            )
            entries, _ = updater.parse_sha256sums(sums)
            with self.assertRaisesRegex(updater.CaskUpdateError, "expected exactly 1"):
                updater.extract_from_sha256sums(entries)

    def test_refuses_appcast_commit_or_min_os_mismatch(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest, sums, appcast = make_fixture(root, version="0.2.0", commit="a" * 40, min_os="13.0")
            with self.assertRaisesRegex(updater.CaskUpdateError, "minimumSystemVersion"):
                updater.resolve_release_data(
                    manifest_path=manifest,
                    sha256sums_path=sums,
                    appcast_path=appcast,
                    expected_min_macos="12.0",
                )

            manifest2, sums2, appcast2 = make_fixture(root, version="0.2.0", commit="a" * 40, min_os="12.0")
            appcast2.write_text(
                appcast2.read_text(encoding="utf-8").replace("a" * 12, "b" * 12),
                encoding="utf-8",
            )
            with self.assertRaisesRegex(updater.CaskUpdateError, "enclosure URL"):
                updater.resolve_release_data(
                    manifest_path=manifest2,
                    sha256sums_path=sums2,
                    appcast_path=appcast2,
                    expected_min_macos="12.0",
                )

    def test_refuses_symlinks_and_duplicate_json_keys(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            manifest, _, _ = make_fixture(root)
            link = root / "link.json"
            os.symlink(manifest, link)
            with self.assertRaisesRegex(updater.CaskUpdateError, "symlink"):
                updater.extract_from_manifest(link)

            out_target = root / "real.rb"
            out_target.write_text("existing", encoding="utf-8")
            out_link = root / "out-link.rb"
            os.symlink(out_target, out_link)
            with self.assertRaisesRegex(updater.CaskUpdateError, "symlink"):
                updater.write_cask_atomic(out_link, "new")

            dup = root / "dup.json"
            dup.write_text('{"format": 1, "format": 1}', encoding="utf-8")
            with self.assertRaisesRegex(updater.CaskUpdateError, "duplicate JSON key"):
                updater.extract_from_manifest(dup)

    def test_refuses_missing_inputs(self):
        err = io.StringIO()
        with redirect_stdout(io.StringIO()), redirect_stderr(err):
            code = updater.main([])
        self.assertEqual(code, 1)
        self.assertIn("provide at least one", err.getvalue())


if __name__ == "__main__":
    unittest.main()
