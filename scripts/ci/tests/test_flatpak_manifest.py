"""Structural and generator validation for packaging/flatpak offline source-build files."""
from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
import json
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parents[3]
FLATPAK_DIR = ROOT / "packaging/flatpak"
MANIFEST = FLATPAK_DIR / "com.gitturtle.GitTurtle.yml"
METAINFO = FLATPAK_DIR / "com.gitturtle.GitTurtle.metainfo.xml"
CARGO_SOURCES = FLATPAK_DIR / "cargo-sources.json"
FLATHUB_JSON = FLATPAK_DIR / "flathub.json"
GENERATOR = ROOT / "scripts/release/generate-flatpak-cargo-sources.py"
APP_ID = "com.gitturtle.GitTurtle"
HEX_COLOR_RE = re.compile(r"^#[0-9a-fA-F]{6}$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
COMMIT40_RE = re.compile(r"^[0-9a-f]{40}$")
EXPECTED_FINISH_ARGS = [
    "--socket=wayland",
    "--socket=fallback-x11",
    "--share=ipc",
    "--device=dri",
    "--share=network",
    "--socket=ssh-auth",
    "--talk-name=org.freedesktop.secrets",
    "--filesystem=home",
]


def _load_generator():
    spec = importlib.util.spec_from_file_location("gitturtle_flatpak_cargo_sources", GENERATOR)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules["gitturtle_flatpak_cargo_sources"] = module
    spec.loader.exec_module(module)
    return module


def _parse_finish_args(manifest_text: str) -> list[str]:
    in_section = False
    args: list[str] = []
    for line in manifest_text.splitlines():
        if line == "finish-args:":
            in_section = True
            continue
        if in_section:
            if not line.strip() or line.lstrip().startswith("#"):
                continue
            if not line.startswith("  "):
                break
            stripped = line.strip()
            if not stripped.startswith("- "):
                raise AssertionError(f"Unexpected finish-args line: {line!r}")
            args.append(stripped[2:].strip().strip("'\""))
    return args


generator = _load_generator()


class FlatpakManifestTests(unittest.TestCase):
    def test_manifest_uses_2608_offline_source_build_and_closed_finish_args(self):
        text = MANIFEST.read_text(encoding="utf-8")
        self.assertEqual(
            _parse_finish_args(text),
            EXPECTED_FINISH_ARGS,
            "finish-args must match the exact reviewed least-privilege allowlist",
        )
        for expected in (
            f"app-id: {APP_ID}",
            "runtime: org.freedesktop.Platform",
            "runtime-version: '26.08'",
            "sdk: org.freedesktop.Sdk",
            "org.freedesktop.Sdk.Extension.rust-stable",
            "command: gitturtle",
            "name: git",
            "https://www.kernel.org/pub/software/scm/git/git-",
            'CFLAGS="${CFLAGS:- -g -O2 -Wall}"',
            'LDFLAGS="${LDFLAGS:-}"',
            "NO_TCLTK=1",
            "NO_PERL=1",
            "NO_PYTHON=1",
            "NO_RUST=1",
            "INSTALL_SYMLINKS=1",
            "prefix=/app",
            "/app/bin/git --version",
            "/app/libexec/git-core/git-remote-https",
            "append-path: /usr/lib/sdk/rust-stable/bin",
            "CARGO_HOME: /run/build/gitturtle/cargo",
            "CARGO_NET_OFFLINE: 'true'",
            "cargo build --release --locked --offline -p gitturtle",
            "ffmpeg -nostdin -v error -y -i assets/app-icon.png",
            "scripts/collect-third-party-licenses.py",
            "--require-complete",
            "SingleMainWindow=true",
            "Exec=gitturtle %f",
            "StartupWMClass=com.gitturtle.GitTurtle",
            "Keywords=Git;VersionControl;VCS;Repository;Commit;Diff;Branch;PR;Merge;",
            "- cargo-sources.json",
            "url: https://github.com/FernandoX7/GitTurtle.git",
        ):
            self.assertIn(expected, text, expected)

        for forbidden in (
            "runtime-version: '24.08'",
            "--talk-name=org.freedesktop.Secrets",
            "--talk-name=org.freedesktop.Flatpak",
            "--socket=x11",
            "--socket=session-bus",
            "--socket=system-bus",
            "--device=all",
            "--filesystem=host",
            "--allow=devel",
            "build-args:",
            "sha256: not-released",
            "name: dav1d",
            "name: libdav1d",
            "MimeType=x-scheme-handler/gitturtle",
        ):
            self.assertNotIn(forbidden, text, forbidden)

        git_sha_match = re.search(
            r"url: https://www\.kernel\.org/pub/software/scm/git/git-[0-9.]+\.tar\.xz\s+sha256: ([0-9a-f]+)",
            text,
        )
        self.assertIsNotNone(git_sha_match, "git module must pin a 64-hex SHA-256")
        self.assertRegex(git_sha_match.group(1), SHA256_RE)

        commit_match = re.search(r"commit: '([0-9a-f]+)'", text)
        self.assertIsNotNone(commit_match, "gitturtle git source must quote a 40-hex commit")
        self.assertRegex(commit_match.group(1), COMMIT40_RE)
        self.assertNotEqual(
            commit_match.group(1),
            "0" * 40,
            "gitturtle git source commit must be pinned to a real release commit",
        )

    def test_flathub_json_pins_supported_arches(self):
        cfg = json.loads(FLATHUB_JSON.read_text(encoding="utf-8"))
        self.assertEqual(cfg, {"only-arches": ["x86_64", "aarch64"]})

    def test_metainfo_xml_satisfies_flathub_metadata_requirements(self):
        tree = ET.parse(METAINFO)
        root = tree.getroot()
        self.assertEqual(root.tag, "component")
        self.assertEqual(root.attrib.get("type"), "desktop-application")
        self.assertEqual(root.findtext("id"), APP_ID)
        self.assertEqual(root.findtext("project_license"), "MIT")
        self.assertEqual(root.findtext("metadata_license"), "CC0-1.0")
        self.assertEqual(root.findtext("name"), "GitTurtle")

        developer = root.find("developer")
        self.assertIsNotNone(developer)
        self.assertEqual(developer.attrib.get("id"), "com.gitturtle")
        self.assertEqual(developer.findtext("name"), "FernandoX7")

        urls = {
            elem.attrib.get("type"): (elem.text or "").strip()
            for elem in root.findall("url")
        }
        self.assertEqual(urls.get("homepage"), "https://gitturtle.com")
        self.assertEqual(urls.get("vcs-browser"), "https://github.com/FernandoX7/GitTurtle")
        self.assertEqual(urls.get("bugtracker"), "https://github.com/FernandoX7/GitTurtle/issues")

        branding = root.find("branding")
        self.assertIsNotNone(branding)
        colors = {
            (elem.attrib.get("type"), elem.attrib.get("scheme_preference")): (elem.text or "").strip()
            for elem in branding.findall("color")
        }
        self.assertIn(("primary", "light"), colors)
        self.assertIn(("primary", "dark"), colors)
        self.assertRegex(colors[("primary", "light")], HEX_COLOR_RE)
        self.assertRegex(colors[("primary", "dark")], HEX_COLOR_RE)
        self.assertNotEqual(colors[("primary", "light")].lower(), colors[("primary", "dark")].lower())

        screenshots = root.findall("screenshots/screenshot")
        self.assertGreaterEqual(len(screenshots), 3)
        self.assertTrue(
            any(sc.attrib.get("type") == "default" for sc in screenshots),
            "at least one default screenshot is required",
        )
        for sc in screenshots:
            img = sc.find("image")
            self.assertIsNotNone(img)
            src = (img.text or "").strip()
            self.assertTrue(src.startswith("https://gitturtle.com/assets/"), src)
            self.assertTrue(src.endswith(".png"), src)
            self.assertTrue(img.attrib.get("width", "").isdigit())
            self.assertTrue(img.attrib.get("height", "").isdigit())
            caption = (sc.findtext("caption") or "").strip()
            self.assertTrue(caption, f"missing caption for {src}")

        launchable = root.find("launchable")
        self.assertIsNotNone(launchable)
        self.assertEqual(launchable.attrib.get("type"), "desktop-id")
        self.assertEqual(launchable.text, f"{APP_ID}.desktop")

        categories = {elem.text for elem in root.findall("categories/category")}
        self.assertEqual(categories, {"Development", "RevisionControl"})

        rating = root.find("content_rating")
        self.assertIsNotNone(rating)
        self.assertEqual(rating.attrib.get("type"), "oars-1.1")

        releases = root.findall("releases/release")
        self.assertGreaterEqual(len(releases), 1)
        for rel in releases:
            self.assertRegex(rel.attrib.get("version", ""), r"^\d+\.\d+\.\d+$")
            self.assertRegex(rel.attrib.get("date", ""), r"^\d{4}-\d{2}-\d{2}$")

        if shutil.which("appstreamcli"):
            proc = subprocess.run(
                ["appstreamcli", "validate", "--pedantic", "--no-net", str(METAINFO)],
                capture_output=True,
                text=True,
                check=False,
                timeout=30,
            )
            self.assertEqual(proc.returncode, 0, proc.stdout + proc.stderr)

    def test_cargo_sources_json_matches_cargo_lock_and_omits_patched_vendor_crates(self):
        stdout, stderr = io.StringIO(), io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            rc = generator.main(["--root", str(ROOT), "--output", str(CARGO_SOURCES), "--check"])
        self.assertEqual(rc, 0, stderr.getvalue())

        entries = json.loads(CARGO_SOURCES.read_text(encoding="utf-8"))
        self.assertIsInstance(entries, list)
        self.assertGreater(len(entries), 100)

        config_entry = entries[-1]
        self.assertEqual(config_entry["type"], "inline")
        self.assertEqual(config_entry["dest"], "cargo")
        self.assertEqual(config_entry["dest-filename"], "config.toml")
        self.assertIn('replace-with = "vendored-sources"', config_entry["contents"])
        self.assertIn('directory = "cargo/vendor"', config_entry["contents"])

        archive_urls = [e["url"] for e in entries if e["type"] == "archive"]
        for patched in (
            "gpui-pre-linux",
            "gpui-pre-macos",
            "gpui-pre-macros",
            "gpui-pre-wgpu",
            "gpui-base",
            "gpui-component",
            "accesskit_unix",
            "accesskit_macos",
            "accesskit_atspi_common",
            "mermaid-rs-renderer",
        ):
            self.assertFalse(
                any(f"/crates/{patched}/" in url for url in archive_urls),
                f"patched vendor crate {patched} must not be fetched from crates.io",
            )


class FlatpakCargoSourcesGeneratorTests(unittest.TestCase):
    def _make_fixture_repo(
        self,
        root: Path,
        *,
        lock_body: str,
        root_toml: str | None = None,
    ) -> None:
        (root / "crates/app").mkdir(parents=True, exist_ok=True)
        (root / "vendor/patched-crate").mkdir(parents=True, exist_ok=True)
        (root / "Cargo.toml").write_text(
            root_toml
            or (
                '[workspace]\nmembers = ["crates/app"]\n\n'
                '[patch.crates-io]\npatched-crate = { path = "vendor/patched-crate" }\n'
            ),
            encoding="utf-8",
        )
        (root / "crates/app/Cargo.toml").write_text(
            '[package]\nname = "demo-app"\nversion = "0.1.0"\n',
            encoding="utf-8",
        )
        (root / "vendor/patched-crate/Cargo.toml").write_text(
            '[package]\nname = "patched-crate"\nversion = "0.2.0"\n',
            encoding="utf-8",
        )
        (root / "Cargo.lock").write_text(lock_body, encoding="utf-8")

    def _valid_lock(self, sha: str = "a" * 64) -> str:
        return (
            'version = 4\n\n'
            '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
            '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
            '[[package]]\nname = "serde"\nversion = "1.0.230"\n'
            f'source = "{generator.CRATES_IO_SOURCE}"\n'
            f'checksum = "{sha}"\n'
        )

    def test_generator_roundtrip_and_drift_detection(self):
        with tempfile.TemporaryDirectory() as td:
            root = Path(td)
            self._make_fixture_repo(root, lock_body=self._valid_lock())
            out = root / "packaging/flatpak/cargo-sources.json"
            with redirect_stdout(io.StringIO()), redirect_stderr(io.StringIO()):
                self.assertEqual(generator.main(["--root", str(root), "--output", str(out)]), 0)
                self.assertEqual(
                    generator.main(["--root", str(root), "--output", str(out), "--check"]),
                    0,
                )

            out.write_text("[]\n", encoding="utf-8")
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                self.assertEqual(
                    generator.main(["--root", str(root), "--output", str(out), "--check"]),
                    1,
                )
            self.assertIn("out of date", err.getvalue())

    def test_generator_refuses_symlinks_on_write_check_and_intermediate_dirs(self):
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            root = base / "repo"
            outside = base / "outside"
            outside.mkdir()
            self._make_fixture_repo(root, lock_body=self._valid_lock())

            # 1. Existing symlink target must not be overwritten or accepted by --check.
            victim = outside / "victim.txt"
            victim.write_text("KEEP", encoding="utf-8")
            link_existing = base / "link-existing.json"
            link_existing.symlink_to(victim)
            for extra in ([], ["--check"]):
                err = io.StringIO()
                with redirect_stdout(io.StringIO()), redirect_stderr(err):
                    rc = generator.main(["--root", str(root), "--output", str(link_existing), *extra])
                self.assertEqual(rc, 1)
                self.assertIn("symlink", err.getvalue().lower())
            self.assertEqual(victim.read_text(encoding="utf-8"), "KEEP")

            # 2. Dangling symlink must not create target file.
            dangling_target = outside / "nonexistent.json"
            link_dangling = base / "link-dangling.json"
            link_dangling.symlink_to(dangling_target)
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                rc = generator.main(["--root", str(root), "--output", str(link_dangling)])
            self.assertEqual(rc, 1)
            self.assertFalse(dangling_target.exists())

            # 3. Symlinked intermediate directory packaging/flatpak -> outside must fail closed.
            (root / "packaging").mkdir()
            (root / "packaging/flatpak").symlink_to(outside)
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                rc = generator.main(["--root", str(root)])
            self.assertEqual(rc, 1)
            self.assertIn("symlink", err.getvalue().lower())
            self.assertFalse((outside / "cargo-sources.json").exists())

    def test_generator_rejects_workspace_and_patch_escapes_symlinks_and_bad_types(self):
        with tempfile.TemporaryDirectory() as td:
            base = Path(td)
            outside = base / "outside-crate"
            outside.mkdir()
            (outside / "Cargo.toml").write_text(
                '[package]\nname = "escaped"\nversion = "0.1.0"\n',
                encoding="utf-8",
            )

            # 1. workspace.members traversal outside repo
            r1 = base / "r1"
            self._make_fixture_repo(
                r1,
                root_toml=(
                    '[workspace]\nmembers = ["crates/app", "../outside-crate"]\n'
                    '[patch.crates-io]\npatched-crate = { path = "vendor/patched-crate" }\n'
                ),
                lock_body=self._valid_lock() + '\n[[package]]\nname = "escaped"\nversion = "0.1.0"\n',
            )
            with self.assertRaisesRegex(ValueError, "safe repository-relative path"):
                generator.build_cargo_sources(r1)

            # 2. workspace.members symlinked directory
            r2 = base / "r2"
            self._make_fixture_repo(r2, lock_body=self._valid_lock())
            shutil.rmtree(r2 / "crates/app")
            (r2 / "crates/app").symlink_to(outside)
            with self.assertRaisesRegex(ValueError, "symlinked directory"):
                generator.build_cargo_sources(r2)

            # 3. [patch.crates-io] absolute path even if inside repo
            r3 = base / "r3"
            abs_vendor = (r3 / "vendor/patched-crate").resolve()
            self._make_fixture_repo(
                r3,
                root_toml=(
                    '[workspace]\nmembers = ["crates/app"]\n'
                    f'[patch.crates-io]\npatched-crate = {{ path = "{abs_vendor}" }}\n'
                ),
                lock_body=self._valid_lock(),
            )
            with self.assertRaisesRegex(ValueError, "safe repository-relative path"):
                generator.build_cargo_sources(r3)

            # 4. [patch.crates-io] unsupported extra key
            r4 = base / "r4"
            self._make_fixture_repo(
                r4,
                root_toml=(
                    '[workspace]\nmembers = ["crates/app"]\n'
                    '[patch.crates-io]\npatched-crate = { path = "vendor/patched-crate", git = "https://example.invalid/x.git" }\n'
                ),
                lock_body=self._valid_lock(),
            )
            with self.assertRaisesRegex(ValueError, "unsupported keys"):
                generator.build_cargo_sources(r4)

            # 5. Non-string workspace.members entry fails cleanly via main() (no TypeError crash)
            r5 = base / "r5"
            self._make_fixture_repo(
                r5,
                root_toml=(
                    '[workspace]\nmembers = [123]\n'
                    '[patch.crates-io]\npatched-crate = { path = "vendor/patched-crate" }\n'
                ),
                lock_body=self._valid_lock(),
            )
            err = io.StringIO()
            with redirect_stdout(io.StringIO()), redirect_stderr(err):
                rc = generator.main(["--root", str(r5), "--output", str(r5 / "out.json")])
            self.assertEqual(rc, 1)
            self.assertIn("relative POSIX path", err.getvalue())

    def test_generator_rejects_bad_sources_checksums_duplicates_and_dest_collisions(self):
        sha = "a" * 64
        cases = [
            (
                "non-crates.io source",
                (
                    '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
                    '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
                    '[[package]]\nname = "evil"\nversion = "0.1.0"\n'
                    'source = "git+https://example.invalid/evil.git#deadbeef"\n'
                ),
                "Unsupported non-crates.io external source",
            ),
            (
                "missing checksum",
                (
                    '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
                    '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
                    '[[package]]\nname = "serde"\nversion = "1.0.230"\n'
                    f'source = "{generator.CRATES_IO_SOURCE}"\n'
                ),
                "Missing or malformed SHA-256 checksum",
            ),
            (
                "uppercase/short checksum",
                (
                    '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
                    '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
                    '[[package]]\nname = "serde"\nversion = "1.0.230"\n'
                    f'source = "{generator.CRATES_IO_SOURCE}"\n'
                    f'checksum = "{"A" * 64}"\n'
                ),
                "Missing or malformed SHA-256 checksum",
            ),
            (
                "unexpected local package",
                (
                    '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
                    '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
                    '[[package]]\nname = "mystery-local"\nversion = "0.1.0"\n'
                ),
                "Unexpected local Cargo.lock package",
            ),
            (
                "duplicate crates.io entry",
                (
                    self._valid_lock(sha)
                    + '\n[[package]]\nname = "serde"\nversion = "1.0.230"\n'
                    + f'source = "{generator.CRATES_IO_SOURCE}"\nchecksum = "{sha}"\n'
                ),
                "Duplicate crates.io package",
            ),
            (
                "invalid leading-dash crate name",
                (
                    '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
                    '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
                    '[[package]]\nname = "-bad"\nversion = "1.0.0"\n'
                    f'source = "{generator.CRATES_IO_SOURCE}"\nchecksum = "{sha}"\n'
                ),
                "Invalid package name",
            ),
            (
                "vendor dest collision",
                (
                    '[[package]]\nname = "demo-app"\nversion = "0.1.0"\n\n'
                    '[[package]]\nname = "patched-crate"\nversion = "0.2.0"\n\n'
                    '[[package]]\nname = "foo-1"\nversion = "0.0"\n'
                    f'source = "{generator.CRATES_IO_SOURCE}"\nchecksum = "{sha}"\n\n'
                    '[[package]]\nname = "foo"\nversion = "1-0.0"\n'
                    f'source = "{generator.CRATES_IO_SOURCE}"\nchecksum = "{sha}"\n'
                ),
                "Vendor destination collision",
            ),
        ]
        for label, lock_body, expected_error in cases:
            with self.subTest(label=label), tempfile.TemporaryDirectory() as td:
                root = Path(td)
                self._make_fixture_repo(root, lock_body=lock_body)
                with self.assertRaisesRegex(ValueError, expected_error):
                    generator.build_cargo_sources(root)


if __name__ == "__main__":
    unittest.main()
