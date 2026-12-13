"""Tests for scripts/release/macos_deltas.py (automated Sparkle BinaryDelta + fail-closed fallback)."""
from __future__ import annotations

import importlib.util
import json
import os
from pathlib import Path
import plistlib
import shutil
import stat
import sys
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[3]
DELTAS_PATH = ROOT / "scripts/release/macos_deltas.py"
spec = importlib.util.spec_from_file_location("gitturtle_macos_deltas", DELTAS_PATH)
macos_deltas = importlib.util.module_from_spec(spec)
sys.modules["gitturtle_macos_deltas"] = macos_deltas
spec.loader.exec_module(macos_deltas)

UF_TEST_PATH = Path(__file__).with_name("test_update_feed.py")
uf_spec = importlib.util.spec_from_file_location("gt_delta_uf_helpers", UF_TEST_PATH)
uf_helpers = importlib.util.module_from_spec(uf_spec)
uf_spec.loader.exec_module(uf_helpers)

update_feed = macos_deltas.update_feed
macos_bundle = macos_deltas.macos_bundle


def _make_full_macos_zip(
    directory: Path,
    *,
    version: str,
    build: int,
    commit: str,
    public_key: str,
    sparkle_exec_extra: bytes = b"",
    locales: tuple[str, ...] = ("de", "en", "fr"),
    main_extra: bytes = b"",
) -> Path:
    name = update_feed.expected_macos_zip_name(version, commit)
    path = directory / name
    plist_bytes = plistlib.dumps({
        "CFBundleIdentifier": "com.gitturtle.GitTurtle",
        "CFBundleExecutable": "gitturtle",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": str(build),
        "SUPublicEDKey": public_key,
        **macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
    })
    arm64 = macos_bundle.ARM64_MACHO_PREFIX + b"\x00" * 4096
    fw = "GitTurtle.app/Contents/Frameworks/Sparkle.framework"
    vb = f"{fw}/Versions/B"
    res = f"{vb}/Resources"
    build_info = json.dumps({
        "format": 2,
        "application": "GitTurtle",
        "bundle_id": "com.gitturtle.GitTurtle",
        "target": "aarch64-apple-darwin",
        "version": version,
        "packaged_from_revision": commit,
        "signing": "developer-id-notarized",
        "distribution": "complete-notices",
        "compiled_identity": {
            "application": "GitTurtle",
            "version": version,
            "build": build,
            "source_revision": commit,
            "target": "aarch64-apple-darwin",
            "source_tree": "clean",
            "profile": "release",
        },
    }).encode("utf-8")

    with zipfile.ZipFile(path, "w", compression=zipfile.ZIP_STORED) as zf:
        dirs = [
            "GitTurtle.app/",
            "GitTurtle.app/Contents/",
            "GitTurtle.app/Contents/MacOS/",
            "GitTurtle.app/Contents/Resources/",
            "GitTurtle.app/Contents/Frameworks/",
            f"{fw}/", f"{fw}/Versions/", f"{vb}/", f"{res}/",
            *(f"{res}/{loc}.lproj/" for loc in locales),
            f"{vb}/Updater.app/", f"{vb}/Updater.app/Contents/", f"{vb}/Updater.app/Contents/MacOS/",
        ]
        for d in dirs:
            di = zipfile.ZipInfo(d)
            di.create_system = 3
            di.external_attr = (stat.S_IFDIR | 0o755) << 16
            zf.writestr(di, b"")

        files = [
            ("build-info.json", 0o644, build_info),
            ("GitTurtle.app/Contents/Info.plist", 0o644, plist_bytes),
            ("GitTurtle.app/Contents/CodeResources", 0o644, b"stapled-ticket"),
            ("GitTurtle.app/Contents/MacOS/gitturtle", 0o755, arm64 + main_extra),
            (f"{vb}/Sparkle", 0o755, arm64 + sparkle_exec_extra),
            (f"{vb}/Autoupdate", 0o755, arm64),
            (f"{vb}/Updater.app/Contents/MacOS/Updater", 0o755, arm64),
            (f"{res}/Info.plist", 0o644, plistlib.dumps({
                "CFBundleIdentifier": "org.sparkle-project.Sparkle",
                "CFBundleShortVersionString": macos_bundle.SPARKLE_VERSION,
                "CFBundleVersion": macos_bundle.SPARKLE_BUNDLE_VERSION,
                "LSMinimumSystemVersion": macos_bundle.MIN_MACOS_VERSION,
            })),
            (f"{vb}/Updater.app/Contents/Info.plist", 0o644, plistlib.dumps({
                "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
                "CFBundleShortVersionString": macos_bundle.SPARKLE_VERSION,
                "CFBundleVersion": macos_bundle.SPARKLE_BUNDLE_VERSION,
                "LSMinimumSystemVersion": macos_bundle.MIN_MACOS_VERSION,
            })),
        ]
        for fname, mode, data in files:
            fi = zipfile.ZipInfo(fname)
            fi.create_system = 3
            fi.external_attr = (stat.S_IFREG | mode) << 16
            zf.writestr(fi, data)
        for rel, tgt in sorted(macos_bundle.ALLOWED_SYMLINKS.items()):
            li = zipfile.ZipInfo(f"GitTurtle.app/{rel}")
            li.create_system = 3
            li.external_attr = (stat.S_IFLNK | 0o755) << 16
            zf.writestr(li, tgt.encode("ascii"))
    return path


def _portable_zip_extractor(zip_path: Path, dest_dir: Path) -> Path:
    dest_dir.mkdir(mode=0o700)
    with zipfile.ZipFile(zip_path) as zf:
        for entry in zf.infolist():
            target = dest_dir / entry.filename
            raw_mode = entry.external_attr >> 16
            kind = stat.S_IFMT(raw_mode)
            mode = stat.S_IMODE(raw_mode)
            if kind == stat.S_IFLNK:
                target.parent.mkdir(parents=True, exist_ok=True)
                os.symlink(zf.read(entry).decode("ascii"), target)
            elif entry.is_dir():
                target.mkdir(parents=True, exist_ok=True)
                os.chmod(target, mode)
            else:
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(zf.read(entry))
                os.chmod(target, mode)
    return dest_dir / "GitTurtle.app"


class MacosDeltaTests(unittest.TestCase):
    def setUp(self):
        td = tempfile.TemporaryDirectory(prefix="gt-delta-test-")
        self.addCleanup(td.cleanup)
        self.root = Path(td.name)
        seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        self.priv, self.pub = uf_helpers._make_sparkle_keypair(seed)
        self.fake_sign = uf_helpers._write_fake_sign_update(self.root)
        self.fake_bd = self.root / "BinaryDelta"
        self.fake_bd.write_text("#!/bin/sh\nexit 0\n")
        os.chmod(self.fake_bd, 0o755)

    def _build_signed_appcast(self, releases: list[tuple[str, int, str, Path]]) -> Path:
        existing = None
        for idx, (ver, build, commit, zpath) in enumerate(releases):
            sres = uf_helpers._make_signing_result(
                self.root, ver, commit, zpath, build=build, public_key=self.pub,
            )
            notes = self.root / f"notes-{idx}.html"
            notes.write_bytes(update_feed.render_release_notes_html(ver, f"Release {ver}.", []))
            out = self.root / f"feed-{idx}"
            update_feed.sign_macos(
                version=ver, build=build, commit=commit, published_at=f"2026-12-0{idx + 1}T18:00:00Z",
                zip_path=zpath, notes_html_path=notes, output_dir=out,
                sign_update_bin=self.fake_sign, public_key=self.pub,
                private_key_env_value=self.priv, signing_result_path=sres,
                existing_appcast_path=existing,
            )
            existing = out / "appcast.xml"
        assert existing is not None
        return existing

    def test_redirect_allowlist_rules(self):
        self.assertEqual(
            macos_deltas._validate_redirect_url("https://objects.githubusercontent.com/github-production-release-asset/foo?sig=1"),
            "https://objects.githubusercontent.com/github-production-release-asset/foo?sig=1",
        )
        self.assertEqual(
            macos_deltas._validate_redirect_url("https://release-assets.githubusercontent.com/bar"),
            "https://release-assets.githubusercontent.com/bar",
        )
        for bad in (
            "http://objects.githubusercontent.com/foo",
            "https://evil.example/foo",
            "https://objects.githubusercontent.com:8443/foo",
            "https://user@objects.githubusercontent.com/foo",
            "https://objects.githubusercontent.com/../escape",
            "https://objects.githubusercontent.com/foo#frag",
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(macos_deltas.DeltaBuildError):
                    macos_deltas._validate_redirect_url(bad)

    def test_generates_and_round_trip_verifies_up_to_3_deltas_and_falls_back_on_failures(self):
        c1, c2, c3, c4 = ("1" * 40, "2" * 40, "3" * 40, "4" * 40)
        z1 = _make_full_macos_zip(self.root, version="0.1.4", build=5, commit=c1, public_key=self.pub, sparkle_exec_extra=b"x" * 10, locales=("fr", "en"))
        z2 = _make_full_macos_zip(self.root, version="0.1.5", build=6, commit=c2, public_key=self.pub, sparkle_exec_extra=b"x" * 20, locales=("de", "en", "ja"))
        z3 = _make_full_macos_zip(self.root, version="0.1.6", build=7, commit=c3, public_key=self.pub, sparkle_exec_extra=b"x" * 30, locales=("en",))
        z4 = _make_full_macos_zip(self.root, version="0.1.7", build=8, commit=c4, public_key=self.pub, main_extra=b"M" * 65536)

        appcast = self._build_signed_appcast([
            ("0.1.4", 5, c1, z1),
            ("0.1.5", 6, c2, z2),
            ("0.1.6", 7, c3, z3),
        ])
        by_url = {
            update_feed.canonical_github_download_url("0.1.4", z1.name): z1,
            update_feed.canonical_github_download_url("0.1.5", z2.name): z2,
            update_feed.canonical_github_download_url("0.1.6", z3.name): z3,
        }

        def fake_download(url: str, dest: Path, *, expected_length: int) -> None:
            shutil.copyfile(by_url[url], dest)

        def fake_binary_delta(_bin: Path, argv: list[str], _cwd: Path) -> None:
            if argv[0] == "create":
                assert argv[1] == "--version=4"
                new_app = Path(argv[3])
                out_delta = Path(argv[4])
                # Encode the target path so apply copies exact new_app bytes.
                out_delta.write_bytes(b"DELTA4:" + str(new_app).encode("utf-8"))
            elif argv[0] == "apply":
                patched = Path(argv[2])
                patch_bytes = Path(argv[3]).read_bytes()
                assert patch_bytes.startswith(b"DELTA4:")
                src_new = Path(patch_bytes[len(b"DELTA4:"):].decode("utf-8"))
                shutil.copytree(src_new, patched, symlinks=True)

        out = self.root / "deltas-ok"
        manifest = macos_deltas.generate_macos_deltas(
            version="0.1.7", build=8, commit=c4,
            new_zip_path=z4, appcast_path=appcast, output_dir=out,
            binary_delta_bin=self.fake_bd, public_keys=[self.pub],
            downloader=fake_download, extractor=_portable_zip_extractor,
            verify_native_fn=lambda _app: None, run_binary_delta_fn=fake_binary_delta,
        )
        self.assertEqual(manifest["warnings"], [])
        self.assertEqual([d["from_version"] for d in manifest["deltas"]], ["0.1.6", "0.1.5", "0.1.4"])
        self.assertEqual(manifest["deltas"][0]["sparkle_locales"], "en")
        self.assertEqual(manifest["deltas"][1]["sparkle_locales"], "de,en,ja")
        self.assertEqual(manifest["deltas"][2]["sparkle_locales"], "en,fr")
        # Exact post-sign Sparkle executable sizes measured per prior bundle.
        base_size = len(macos_bundle.ARM64_MACHO_PREFIX) + 4096
        self.assertEqual(manifest["deltas"][0]["sparkle_executable_size"], base_size + 30)
        self.assertEqual(manifest["deltas"][1]["sparkle_executable_size"], base_size + 20)
        self.assertEqual(manifest["deltas"][2]["sparkle_executable_size"], base_size + 10)
        self.assertTrue((out / "GitTurtle-0.1.7-from-0.1.6-aarch64-apple-darwin.delta").is_file())

        # Verify generated deltas plug cleanly into update_feed.sign_macos!
        sres4 = uf_helpers._make_signing_result(self.root, "0.1.7", c4, z4, build=8, public_key=self.pub)
        notes4 = self.root / "notes4.html"
        notes4.write_bytes(update_feed.render_release_notes_html("0.1.7", "Release 0.1.7.", []))
        feed_out = self.root / "feed-017"
        receipt = update_feed.sign_macos(
            version="0.1.7", build=8, commit=c4, published_at="2026-12-10T18:00:00Z",
            zip_path=z4, notes_html_path=notes4, output_dir=feed_out,
            sign_update_bin=self.fake_sign, public_key=self.pub,
            private_key_env_value=self.priv, signing_result_path=sres4,
            existing_appcast_path=appcast,
            deltas=[update_feed._parse_delta_arg(d["cli_spec"]) for d in manifest["deltas"]],
        )
        self.assertEqual(len(receipt["deltas"]), 3)

    def test_tampered_prior_zip_rejected_before_extraction_and_falls_back(self):
        c1, c2 = ("1" * 40, "2" * 40)
        z1 = _make_full_macos_zip(self.root, version="0.1.5", build=6, commit=c1, public_key=self.pub)
        z2 = _make_full_macos_zip(self.root, version="0.1.6", build=7, commit=c2, public_key=self.pub, main_extra=b"M" * 65536)
        appcast = self._build_signed_appcast([("0.1.5", 6, c1, z1)])

        extracted_paths: list[Path] = []

        def tracking_extractor(zip_path: Path, dest_dir: Path) -> Path:
            extracted_paths.append(zip_path.name)
            return _portable_zip_extractor(zip_path, dest_dir)

        def tampered_download(_url: str, dest: Path, *, expected_length: int) -> None:
            raw = bytearray(z1.read_bytes())
            raw[100] ^= 0xFF
            dest.write_bytes(bytes(raw))

        out = self.root / "deltas-tampered"
        manifest = macos_deltas.generate_macos_deltas(
            version="0.1.6", build=7, commit=c2,
            new_zip_path=z2, appcast_path=appcast, output_dir=out,
            binary_delta_bin=self.fake_bd, public_keys=[self.pub],
            downloader=tampered_download, extractor=tracking_extractor,
            verify_native_fn=lambda _app: None,
        )
        self.assertEqual(manifest["deltas"], [])
        self.assertEqual(len(manifest["warnings"]), 1)
        self.assertIn("EdDSA signature verification", manifest["warnings"][0])
        # Only new_zip was extracted; tampered prior zip was NEVER extracted!
        self.assertEqual(extracted_paths, [z2.name])

    def test_round_trip_mismatch_and_oversized_delta_fall_back_fail_closed(self):
        c1, c2 = ("1" * 40, "2" * 40)
        z1 = _make_full_macos_zip(self.root, version="0.1.5", build=6, commit=c1, public_key=self.pub)
        z2 = _make_full_macos_zip(self.root, version="0.1.6", build=7, commit=c2, public_key=self.pub, main_extra=b"M" * 4096)
        appcast = self._build_signed_appcast([("0.1.5", 6, c1, z1)])

        def dl(_url: str, dest: Path, *, expected_length: int) -> None:
            shutil.copyfile(z1, dest)

        # Case 1: Round-trip apply produces corrupt bundle -> discarded cleanly.
        def bad_apply(_bin: Path, argv: list[str], _cwd: Path) -> None:
            if argv[0] == "create":
                Path(argv[4]).write_bytes(b"small-delta")
            elif argv[0] == "apply":
                # Copy old_app instead of new_app -> snapshot mismatch!
                shutil.copytree(Path(argv[1]), Path(argv[2]), symlinks=True)

        out1 = self.root / "deltas-bad-apply"
        m1 = macos_deltas.generate_macos_deltas(
            version="0.1.6", build=7, commit=c2,
            new_zip_path=z2, appcast_path=appcast, output_dir=out1,
            binary_delta_bin=self.fake_bd, public_keys=[self.pub],
            downloader=dl, extractor=_portable_zip_extractor,
            verify_native_fn=lambda _app: None, run_binary_delta_fn=bad_apply,
        )
        self.assertEqual(m1["deltas"], [])
        self.assertTrue(any("round-trip snapshot differs" in w for w in m1["warnings"]))
        self.assertEqual(list(out1.glob("*.delta")), [])

        # Case 2: Oversized delta (>= 85% of full zip) -> discarded cleanly.
        def huge_create(_bin: Path, argv: list[str], _cwd: Path) -> None:
            if argv[0] == "create":
                Path(argv[4]).write_bytes(b"Z" * z2.stat().st_size)

        out2 = self.root / "deltas-huge"
        m2 = macos_deltas.generate_macos_deltas(
            version="0.1.6", build=7, commit=c2,
            new_zip_path=z2, appcast_path=appcast, output_dir=out2,
            binary_delta_bin=self.fake_bd, public_keys=[self.pub],
            downloader=dl, extractor=_portable_zip_extractor,
            verify_native_fn=lambda _app: None, run_binary_delta_fn=huge_create,
        )
        self.assertEqual(m2["deltas"], [])
        self.assertTrue(any("not meaningfully smaller" in w for w in m2["warnings"]))
        self.assertEqual(list(out2.glob("*.delta")), [])

        # Case 3: Missing appcast -> clean 0-delta fallback.
        out3 = self.root / "deltas-no-appcast"
        m3 = macos_deltas.generate_macos_deltas(
            version="0.1.6", build=7, commit=c2,
            new_zip_path=z2, appcast_path=None, output_dir=out3,
            binary_delta_bin=self.fake_bd, public_keys=[self.pub],
        )
        self.assertEqual(m3["deltas"], [])
        self.assertEqual(len(m3["warnings"]), 1)

    def test_parallel_deltas_run_concurrently_with_deterministic_order_and_partial_failure(self):
        import threading
        import time

        c1, c2, c3, c4 = ("1" * 40, "2" * 40, "3" * 40, "4" * 40)
        z1 = _make_full_macos_zip(self.root, version="0.1.4", build=5, commit=c1, public_key=self.pub, sparkle_exec_extra=b"a" * 10, locales=("en", "fr"))
        z2 = _make_full_macos_zip(self.root, version="0.1.5", build=6, commit=c2, public_key=self.pub, sparkle_exec_extra=b"b" * 20, locales=("de", "en"))
        z3 = _make_full_macos_zip(self.root, version="0.1.6", build=7, commit=c3, public_key=self.pub, sparkle_exec_extra=b"c" * 30, locales=("en",))
        z4 = _make_full_macos_zip(self.root, version="0.1.7", build=8, commit=c4, public_key=self.pub, main_extra=b"M" * 65536)

        appcast = self._build_signed_appcast([
            ("0.1.4", 5, c1, z1),
            ("0.1.5", 6, c2, z2),
            ("0.1.6", 7, c3, z3),
        ])
        by_url = {
            update_feed.canonical_github_download_url("0.1.4", z1.name): z1,
            update_feed.canonical_github_download_url("0.1.5", z2.name): z2,
            update_feed.canonical_github_download_url("0.1.6", z3.name): z3,
        }
        # Barrier(3) only releases if all 3 candidates execute concurrently!
        barrier = threading.Barrier(3, timeout=5.0)

        def concurrent_download(url: str, dest: Path, *, expected_length: int) -> None:
            barrier.wait()
            if "0.1.6" in url:
                # Finish 0.1.6 slower than 0.1.4 to prove deterministic output ordering.
                time.sleep(0.05)
            if "0.1.5" in url:
                raw = bytearray(by_url[url].read_bytes())
                raw[64] ^= 0xFF
                dest.write_bytes(bytes(raw))
            else:
                shutil.copyfile(by_url[url], dest)

        def fake_binary_delta(_bin: Path, argv: list[str], _cwd: Path) -> None:
            if argv[0] == "create":
                Path(argv[4]).write_bytes(b"DELTA4:" + str(argv[3]).encode("utf-8"))
            elif argv[0] == "apply":
                src_new = Path(Path(argv[3]).read_bytes()[len(b"DELTA4:"):].decode("utf-8"))
                shutil.copytree(src_new, Path(argv[2]), symlinks=True)

        out = self.root / "deltas-parallel"
        manifest = macos_deltas.generate_macos_deltas(
            version="0.1.7", build=8, commit=c4,
            new_zip_path=z4, appcast_path=appcast, output_dir=out,
            binary_delta_bin=self.fake_bd, public_keys=[self.pub],
            downloader=concurrent_download, extractor=_portable_zip_extractor,
            verify_native_fn=lambda _app: None, run_binary_delta_fn=fake_binary_delta,
        )
        # Exact deterministic order [0.1.6, 0.1.4] despite 0.1.4 finishing first and 0.1.5 failing!
        self.assertEqual([d["from_version"] for d in manifest["deltas"]], ["0.1.6", "0.1.4"])
        self.assertEqual(len(manifest["warnings"]), 1)
        self.assertIn("v0.1.5", manifest["warnings"][0])
        self.assertIn("EdDSA signature verification", manifest["warnings"][0])
        # Zero leftover .partial files in output_dir.
        self.assertEqual(sorted(p.name for p in out.iterdir()), [
            "GitTurtle-0.1.7-from-0.1.4-aarch64-apple-darwin.delta",
            "GitTurtle-0.1.7-from-0.1.6-aarch64-apple-darwin.delta",
            "deltas-manifest.json",
        ])

    def test_run_binary_delta_isolates_tmpdir_inside_candidate_cwd(self):
        cwd = self.root / "candidate-dir"
        cwd.mkdir(mode=0o700)
        probe = self.root / "print-tmpdir.sh"
        record = cwd / "seen-tmpdir.txt"
        probe.write_text(f"#!/bin/sh\nprintf '%s' \"$TMPDIR\" > '{record}'\n", encoding="utf-8")
        probe.chmod(0o755)
        macos_deltas._run_binary_delta(probe, ["create"], cwd)
        self.assertEqual(record.read_text(encoding="utf-8"), str(cwd))


if __name__ == "__main__":
    unittest.main()
