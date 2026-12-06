"""Unit tests for headless macOS DMG builder, layout verification, detach cleanup, and wheel pins."""
from __future__ import annotations

import hashlib
import importlib.util
import os
from pathlib import Path
import plistlib
import re
import stat
import tempfile
import unittest
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[3]
SCRIPT = ROOT / "scripts/release/build-dmg.py"
SPEC = importlib.util.spec_from_file_location("gitturtle_build_dmg_test", SCRIPT)
dmg = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(dmg)

SAMPLE_TIFF = b"II*\x00" + b"\x08\x00\x00\x00" + b"fixture-tiff-payload"


def _make_app(parent: Path, *, icon_bytes: bytes = b"fixture-icns") -> Path:
    app = parent / "GitTurtle.app"
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/Resources").mkdir(parents=True)
    exe = app / "Contents/MacOS/gitturtle"
    exe.write_bytes(b"\xcf\xfa\xed\xfefixture-bin")
    exe.chmod(0o755)
    (app / "Contents/Info.plist").write_bytes(b"<plist/>")
    (app / "Contents/Resources/AppIcon.icns").write_bytes(icon_bytes)
    (app / "Contents/CodeResources").write_bytes(b"fixture-ticket")
    dmg.normalize_app_modes(app)
    return app


def _make_valid_mount(mount: Path, *, bg_bytes: bytes = SAMPLE_TIFF, icon_bytes: bytes = b"fixture-icns") -> Path:
    mount.mkdir(parents=True, exist_ok=True)
    app = _make_app(mount, icon_bytes=icon_bytes)
    os.symlink("/Applications", mount / "Applications")
    bg_dir = mount / ".background"
    bg_dir.mkdir(mode=0o755)
    bg_dir.chmod(0o755)
    (bg_dir / "background.tiff").write_bytes(bg_bytes)
    (bg_dir / "background.tiff").chmod(0o644)
    (mount / ".DS_Store").write_bytes(b"\x00\x00\x00\x01Bud1fixture")
    (mount / ".DS_Store").chmod(0o644)
    (mount / ".VolumeIcon.icns").write_bytes(icon_bytes)
    (mount / ".VolumeIcon.icns").chmod(0o644)
    return app


class DmgLayoutAndPinTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="gt-build-dmg-test-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name).resolve()

    def test_valid_layout_and_snapshot_parity_pass(self):
        mount = self.root / "mnt"
        app = _make_valid_mount(mount)
        expected = dmg.app_snapshot(app)
        (mount / ".fseventsd").mkdir()
        actual = dmg.verify_mounted_layout(
            mount,
            expected_app=expected,
            expected_background_sha256=hashlib.sha256(SAMPLE_TIFF).hexdigest(),
            expected_volume_icon_sha256=hashlib.sha256(b"fixture-icns").hexdigest(),
        )
        self.assertEqual(actual, expected)

    def test_mounted_app_with_finderinfo_xattr_is_rejected(self):
        mount = self.root / "mnt-xattr"
        _make_valid_mount(mount)
        with patch.object(dmg, "_list_xattrs_nofollow", return_value={"com.apple.FinderInfo"}):
            with self.assertRaisesRegex(dmg.DmgError, "disallowed xattrs"):
                dmg.verify_mounted_layout(mount)
        with patch.object(dmg, "_list_xattrs_nofollow", return_value={"com.apple.provenance"}):
            dmg.verify_mounted_layout(mount)

    def test_disallowed_symlinks_and_unexpected_entries_fail_closed(self):
        cases = (
            ("wrong-symlink-target", lambda m: (
                (m / "Applications").unlink(),
                os.symlink("/tmp/evil", m / "Applications"),
            )),
            ("applications-directory-not-symlink", lambda m: (
                (m / "Applications").unlink(),
                (m / "Applications").mkdir(),
            )),
            ("extra-visible-file", lambda m: (m / "README.txt").write_text("clutter")),
            ("extra-visible-symlink", lambda m: os.symlink("/etc/passwd", m / "Leak")),
            ("extra-hidden-file", lambda m: (m / ".sneaky").write_text("x")),
            ("root-appledouble", lambda m: (m / "._GitTurtle.app").write_bytes(b"ad")),
            ("bundle-appledouble", lambda m: (m / "GitTurtle.app/Contents/._Info.plist").write_bytes(b"ad")),
            ("bundle-symlink", lambda m: os.symlink("/etc/hosts", m / "GitTurtle.app/Contents/Resources/link")),
            ("missing-ds-store", lambda m: (m / ".DS_Store").unlink()),
            ("missing-volume-icon", lambda m: (m / ".VolumeIcon.icns").unlink()),
            ("extra-background-file", lambda m: (m / ".background/extra.png").write_bytes(b"x")),
            ("background-symlink", lambda m: (
                (m / ".background/background.tiff").unlink(),
                os.symlink("/etc/hosts", m / ".background/background.tiff"),
            )),
            ("mismatched-volume-icon", lambda m: (m / ".VolumeIcon.icns").write_bytes(b"other-icon")),
            ("private-bundle-file-mode", lambda m: (m / "GitTurtle.app/Contents/Info.plist").chmod(0o600)),
            ("exec-bundle-resource-mode", lambda m: (m / "GitTurtle.app/Contents/Info.plist").chmod(0o755)),
            ("optional-hidden-symlink", lambda m: os.symlink("/tmp", m / ".fseventsd")),
            ("private-bg-dir", lambda m: (m / ".background").chmod(0o700)),
            ("private-bg-file", lambda m: (m / ".background/background.tiff").chmod(0o600)),
            ("bad-bg-magic", lambda m: (m / ".background/background.tiff").write_bytes(b"not-tiff")),
            ("private-ds-store", lambda m: (m / ".DS_Store").chmod(0o600)),
            ("private-vol-icon", lambda m: (m / ".VolumeIcon.icns").chmod(0o600)),
        )
        for label, mutate in cases:
            with self.subTest(case=label):
                mount = self.root / f"mnt-{label}"
                _make_valid_mount(mount)
                mutate(mount)
                with self.assertRaises(dmg.DmgError):
                    dmg.verify_mounted_layout(mount)

    def test_app_snapshot_and_background_digest_mismatch_fail(self):
        mount = self.root / "mnt"
        app = _make_valid_mount(mount)
        expected = dmg.app_snapshot(app)
        (app / "Contents/MacOS/gitturtle").write_bytes(b"\xcf\xfa\xed\xfetampered")
        (app / "Contents/MacOS/gitturtle").chmod(0o755)
        with self.assertRaisesRegex(dmg.DmgError, "differs"):
            dmg.verify_mounted_layout(mount, expected_app=expected)
        mount2 = self.root / "mnt2"
        _make_valid_mount(mount2)
        with self.assertRaisesRegex(dmg.DmgError, "background TIFF digest"):
            dmg.verify_mounted_layout(mount2, expected_background_sha256="0" * 64)

    def test_attached_dmg_always_detaches_on_error_and_falls_back_to_force(self):
        calls = []

        def fake_runner(argv, *, timeout=300):
            calls.append(list(argv))
            if argv[:2] == ["/usr/bin/hdiutil", "attach"]:
                payload = plistlib.dumps({"system-entities": [{"dev-entry": "/dev/disk42"}]})
                return 0, payload, b""
            if argv[:3] == ["/usr/bin/hdiutil", "detach", "/dev/disk42"]:
                return 16, b"", b"Resource busy"
            if argv[:4] == ["/usr/bin/hdiutil", "detach", "-force", "/dev/disk42"]:
                return 0, b"", b""
            return 0, b"", b""

        fake_image = self.root / "sample.dmg"
        fake_image.write_bytes(b"dmg")
        with patch.object(dmg.time, "sleep"), self.assertRaisesRegex(RuntimeError, "boom"):
            with dmg.attached_dmg(fake_image, self.root / "mnt-busy", readwrite=False, runner=fake_runner):
                raise RuntimeError("boom")
        self.assertIn(["/usr/bin/hdiutil", "detach", "/dev/disk42", "-quiet"], calls)
        self.assertEqual(calls[-1], ["/usr/bin/hdiutil", "detach", "-force", "/dev/disk42", "-quiet"])

    def test_attached_dmg_reports_error_when_force_detach_fails(self):
        def failing_detach(argv, *, timeout=300):
            if argv[:2] == ["/usr/bin/hdiutil", "attach"]:
                return 0, plistlib.dumps({"system-entities": [{"dev-entry": "/dev/disk99"}]}), b""
            if argv[:2] == ["/usr/bin/hdiutil", "detach"]:
                return 1, b"", b"stuck"
            return 0, b"", b""

        fake_image = self.root / "sample.dmg"
        fake_image.write_bytes(b"dmg")
        with patch.object(dmg.time, "sleep"), self.assertRaisesRegex(dmg.DmgError, "Unable to detach"):
            with dmg.attached_dmg(fake_image, self.root / "mnt-stuck", readwrite=False, runner=failing_detach):
                pass

    def test_build_dmg_simulated_runner_detaches_on_copy_failure(self):
        app = _make_app(self.root / "src")
        bg = self.root / "bg.tiff"
        bg.write_bytes(SAMPLE_TIFF)
        calls = []

        def fake_runner(argv, *, timeout=300):
            calls.append(list(argv))
            if argv[:2] == ["/usr/bin/hdiutil", "create"]:
                Path(argv[-1]).write_bytes(b"rw")
                return 0, b"", b""
            if argv[:2] == ["/usr/bin/hdiutil", "attach"]:
                return 0, plistlib.dumps({"system-entities": [{"dev-entry": "/dev/disk77"}]}), b""
            if argv[0] == "/usr/bin/ditto":
                return 1, b"", b"simulated copy failure"
            return 0, b"", b""

        out = self.root / "out.dmg"
        with self.assertRaisesRegex(dmg.DmgError, "ditto-copy-app failed"):
            dmg.build_dmg(app, out, background=bg, runner=fake_runner, ds_store_writer=lambda m, b: None)
        self.assertFalse(out.exists())
        self.assertIn(["/usr/bin/hdiutil", "detach", "/dev/disk77", "-quiet"], calls)

    def test_validate_background_tiff_and_committed_asset(self):
        dmg.validate_background_tiff(dmg.DEFAULT_BACKGROUND)
        bad = self.root / "bad.tiff"
        bad.write_bytes(b"\x89PNG\r\n\x1a\n")
        with self.assertRaisesRegex(dmg.DmgError, "TIFF"):
            dmg.validate_background_tiff(bad)
        empty = self.root / "empty.tiff"
        empty.write_bytes(b"")
        with self.assertRaisesRegex(dmg.DmgError, "non-empty"):
            dmg.validate_background_tiff(empty)
        good = self.root / "good.tiff"
        good.write_bytes(SAMPLE_TIFF)
        link = self.root / "link.tiff"
        link.symlink_to(good)
        with self.assertRaisesRegex(dmg.DmgError, "Symlinked"):
            dmg.validate_background_tiff(link)

    def test_requirements_dmg_is_strictly_version_and_sha256_pinned(self):
        req_path = ROOT / "scripts/release/requirements-dmg.txt"
        raw = req_path.read_text(encoding="utf-8")
        joined = re.sub(r"\\\n\s*", " ", raw)
        entries = [line.strip() for line in joined.splitlines() if line.strip() and not line.strip().startswith("#")]
        self.assertEqual(len(entries), 2)
        seen = set()
        for entry in entries:
            match = re.fullmatch(
                r"([a-z0-9-]+)==([0-9]+\.[0-9]+\.[0-9]+)\s+--hash=sha256:([0-9a-f]{64})",
                entry,
            )
            self.assertIsNotNone(match, f"Unpinned requirement line: {entry!r}")
            seen.add(match.group(1))
        self.assertEqual(seen, {"ds-store", "mac-alias"})
        # Verify release.yml installs with all strict supply-chain flags.
        workflow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        for flag in ("--isolated", "--require-hashes", "--only-binary=:all:", "--no-deps",
                     "scripts/release/requirements-dmg.txt"):
            self.assertIn(flag, workflow)

    def test_normalize_app_modes_rejects_stray_exec_and_special_bits(self):
        app = _make_app(self.root / "mode-src")
        stray = app / "Contents/Resources/stray"
        stray.write_bytes(b"x")
        stray.chmod(0o755)
        with self.assertRaisesRegex(dmg.DmgError, "Unexpected executable"):
            dmg.normalize_app_modes(app)
        stray.chmod(0o2644)
        with self.assertRaisesRegex(dmg.DmgError, "special mode bits"):
            dmg.normalize_app_modes(app)
        stray.chmod(0o644)
        dmg.normalize_app_modes(app)
        self.assertEqual(stat.S_IMODE(stray.lstat().st_mode), 0o644)

    def test_valid_sparkle_framework_in_dmg_passes_and_stray_nested_rejected(self):
        mount = self.root / "mnt-sparkle"
        app = _make_valid_mount(mount)
        fw = app / "Contents/Frameworks/Sparkle.framework"
        vb = fw / "Versions/B"
        (vb / "Resources").mkdir(parents=True)
        (vb / "Updater.app/Contents/MacOS").mkdir(parents=True)
        (vb / "Updater.app/Contents/Resources").mkdir(parents=True)
        for rel in ("Sparkle", "Autoupdate", "Updater.app/Contents/MacOS/Updater"):
            p = vb / rel
            p.write_bytes(b"\xcf\xfa\xed\xfefixture")
            p.chmod(0o755)
        (vb / "Resources/Info.plist").write_bytes(b"<plist/>")
        (vb / "Updater.app/Contents/Info.plist").write_bytes(b"<plist/>")
        os.symlink("B", fw / "Versions/Current")
        for name in ("Sparkle", "Resources", "Autoupdate", "Updater.app"):
            os.symlink(f"Versions/Current/{name}", fw / name)
        dmg.normalize_app_modes(app)
        expected = dmg.app_snapshot(app)
        actual = dmg.verify_mounted_layout(mount, expected_app=expected)
        self.assertEqual(actual, expected)
        # Re-introducing stripped sandbox XPCServices must fail closed.
        xpc = vb / "XPCServices/Downloader.xpc"
        xpc.mkdir(parents=True)
        with self.assertRaises(dmg.DmgError):
            dmg.verify_mounted_layout(mount)


if __name__ == "__main__":
    unittest.main()
