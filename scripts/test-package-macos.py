#!/usr/bin/env python3
"""Disposable source fixtures with simulated Apple commands, never native evidence."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import plistlib
import shutil
import stat
import subprocess
import tempfile
import unittest
from unittest import mock
import zipfile

_spec = importlib.util.spec_from_file_location("package_macos", Path(__file__).with_name("package-macos.py"))
package = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(package)
TEST_PUB_KEY = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="
ARM64_MACHO = b"\xcf\xfa\xed\xfe" + (0x0100000C).to_bytes(4, "little") + b"\0" * 24


def _populate_fake_sparkle(dest: Path) -> dict:
    vb = dest / "Versions/B"
    (vb / "Resources/en.lproj").mkdir(parents=True)
    (vb / "Updater.app/Contents/MacOS").mkdir(parents=True)
    (vb / "Updater.app/Contents/Resources").mkdir(parents=True)
    for rel in ("Sparkle", "Autoupdate", "Updater.app/Contents/MacOS/Updater"):
        bin_path = vb / rel
        bin_path.write_bytes(ARM64_MACHO + rel.encode("ascii"))
        bin_path.chmod(0o755)
    (vb / "Resources/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.sparkle-project.Sparkle",
        "CFBundleShortVersionString": package.macos_bundle.SPARKLE_VERSION,
        "CFBundleVersion": package.macos_bundle.SPARKLE_BUNDLE_VERSION,
        "LSMinimumSystemVersion": package.macos_bundle.MIN_MACOS_VERSION,
    }))
    (vb / "Updater.app/Contents/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
        "CFBundleShortVersionString": package.macos_bundle.SPARKLE_VERSION,
        "CFBundleVersion": package.macos_bundle.SPARKLE_BUNDLE_VERSION,
        "LSMinimumSystemVersion": package.macos_bundle.MIN_MACOS_VERSION,
    }))
    os.symlink("B", dest / "Versions/Current")
    for name in ("Sparkle", "Resources", "Autoupdate", "Updater.app"):
        os.symlink(f"Versions/Current/{name}", dest / name)
    return {
        "version": package.macos_bundle.SPARKLE_VERSION,
        "bundle_version": package.macos_bundle.SPARKLE_BUNDLE_VERSION,
        "archive_sha256": package.macos_bundle.SPARKLE_ARCHIVE_SHA256,
        "arch": "arm64",
        "stripped": sorted(package.macos_bundle.SPARKLE_STRIP_NAMES),
        "executable_bytes": {"Autoupdate": 42, "Sparkle": 39, "Updater": 63},
        "sparkle_executable_bytes": 39,
        "locales": ["en"],
    }


def _zip_tree_with_symlinks(root: Path, output: Path) -> None:
    with zipfile.ZipFile(output, "x") as zipped:
        for directory, folders, files in os.walk(root, followlinks=False):
            folders.sort()
            for name in sorted(folders + files):
                path = Path(directory) / name
                rel = path.relative_to(root).as_posix()
                st = path.lstat()
                if stat.S_ISLNK(st.st_mode):
                    info = zipfile.ZipInfo(rel)
                    info.create_system = 3
                    info.external_attr = (stat.S_IFLNK | stat.S_IMODE(st.st_mode)) << 16
                    zipped.writestr(info, os.readlink(path).encode("utf-8"))
                elif stat.S_ISDIR(st.st_mode):
                    info = zipfile.ZipInfo(rel + "/")
                    info.create_system = 3
                    info.external_attr = (stat.S_IFDIR | stat.S_IMODE(st.st_mode)) << 16
                    zipped.writestr(info, b"")
                else:
                    info = zipfile.ZipInfo(rel)
                    info.create_system = 3
                    info.external_attr = (stat.S_IFREG | stat.S_IMODE(st.st_mode)) << 16
                    zipped.writestr(info, path.read_bytes())


def _unzip_tree_with_symlinks(zipped: Path, output: Path) -> None:
    deferred = []
    with zipfile.ZipFile(zipped) as archive:
        for entry in archive.infolist():
            mode_full = entry.external_attr >> 16
            dest = output / entry.filename
            if stat.S_ISLNK(mode_full):
                deferred.append((dest, archive.read(entry).decode("utf-8")))
            elif entry.is_dir():
                dest.mkdir(parents=True, exist_ok=True)
                dest.chmod(stat.S_IMODE(mode_full))
            else:
                dest.parent.mkdir(parents=True, exist_ok=True)
                dest.write_bytes(archive.read(entry))
                dest.chmod(stat.S_IMODE(mode_full))
    for dest, target in deferred:
        dest.parent.mkdir(parents=True, exist_ok=True)
        os.symlink(target, dest)


class PackageFixtures(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory(prefix="gitturtle-macos-source-")
        self.addCleanup(self.temporary.cleanup)
        # macOS temporary parents commonly use /var -> /private/var. Match the
        # packager's canonical output parent so race hooks compare real paths.
        self.root = Path(self.temporary.name).resolve()
        self.project = self.root / "project"
        self.project.mkdir()
        self.git_env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
        self.git_env.update(GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL=os.devnull)
        (self.project / "Cargo.toml").write_text('[workspace.package]\nversion = "0.1.0"\n')
        (self.project / "Cargo.lock").write_text("fixture lock\n")
        (self.project / ".gitignore").write_text("target/\n")
        icon = self.project / "assets/AppIcon.icon"
        icon.mkdir(parents=True)
        (icon / "icon.json").write_text('{"groups": []}')
        updater_cfg = self.project / "scripts/release/updater-config.json"
        updater_cfg.parent.mkdir(parents=True)
        updater_cfg.write_text(json.dumps({
            "schema_version": 1,
            "build_number": 1,
            "macos": {"sparkle_public_ed_key": TEST_PUB_KEY},
            "linux": {"minisign_public_keys": []},
        }))
        subprocess.run(["git", "init", "-q", str(self.project)], check=True, env=self.git_env)
        self.git("add", ".")
        self.git("-c", "user.name=Fixture", "-c", "user.email=fixture@example.invalid", "commit", "-qm", "fixture")
        self.revision = self.git("rev-parse", "HEAD").strip()
        self.binary = self.project / f"target/{package.TARGET}/release/gitturtle"
        self.binary.parent.mkdir(parents=True)
        self.binary.write_bytes(ARM64_MACHO + b"fixture executable")
        self.binary.chmod(0o755)
        self.compiled = dict(application="GitTurtle", version="0.1.0", build=1, source_revision=self.revision,
                             source_tree="clean", target=package.TARGET, profile="release",
                             rustc="rustc 1.98.0 (fixture)", build_unix_seconds="1789490000")
        self.bundle = self.root / "output/GitTurtle.app"
        self.archive_dir = self.root / "archives"
        self.sparkle_archive = self.root / "Sparkle-2.10.1.tar.xz"
        self.sparkle_archive.write_bytes(b"fixture-sparkle-archive")
        self.rpath = (
            "Load command 42\n"
            "          cmd LC_RPATH\n"
            "      cmdsize 48\n"
            "         path @executable_path/../Frameworks (offset 12)\n"
        )
        self.commands = []
        self.fail = None
        self.reviews = []
        self.generated = dict(CFBundleIconFile="AppIcon", CFBundleIconName="AppIcon")
        self.xcode = "Xcode 26.0\nBuild version FIXTURE\n"
        self.signature = "Executable=/private/fixture/GitTurtle.app/Contents/MacOS/gitturtle\nSignature=adhoc\nIdentifier=com.gitturtle.GitTurtle\n"
        self.catalog = '[{"Name": "AppIcon", "AssetType": "Icon Stack"}]'
        self.probe = mock.patch.object(package.identity, "probe", side_effect=lambda path: dict(self.compiled))
        self.probe.start()
        self.addCleanup(self.probe.stop)
        self.sparkle_verify = mock.patch.object(
            package.macos_bundle, "verify_sparkle_archive_file", return_value=self.sparkle_archive,
        )
        self.sparkle_verify.start()
        self.addCleanup(self.sparkle_verify.stop)
        self.sparkle_fetch = mock.patch.object(
            package.macos_bundle, "fetch_or_load_sparkle_archive", return_value=self.sparkle_archive,
        )
        self.sparkle_fetch.start()
        self.addCleanup(self.sparkle_fetch.stop)
        self.sparkle_stage = mock.patch.object(
            package.macos_bundle,
            "stage_sparkle_framework",
            side_effect=lambda archive, dest, error_cls=ValueError, **kw: _populate_fake_sparkle(dest),
        )
        self.sparkle_stage.start()
        self.addCleanup(self.sparkle_stage.stop)
        self.run = mock.patch.object(package, "run", side_effect=self.fake_run)
        self.run.start()
        self.addCleanup(self.run.stop)

    def git(self, *args):
        return subprocess.check_output(["git", "-C", str(self.project), *args], text=True, env=self.git_env)

    def args(self, *extra):
        return package.parser().parse_args(["--no-build", "--archive-dir", str(self.archive_dir), *map(str, extra), str(self.bundle)])

    def invoke(self, *extra):
        with contextlib.redirect_stderr(io.StringIO()):
            return package.package(self.args(*extra), self.project)

    def fake_run(self, command, **kwargs):
        command = list(map(str, command))
        self.commands.append(command)
        if self.fail and self.fail(command):
            raise package.PackageError("simulated Apple/tool failure")
        if command == ["xcodebuild", "-version"]:
            return self.xcode
        if command == ["xcode-select", "-p"]:
            return "/Applications/Xcode.app/Contents/Developer\n"
        if command[:2] == ["xcrun", "--find"]:
            return "/fixture/tools/" + command[2] + "\n"
        if command[:3] in (["xcrun", "metal", "--version"], ["xcrun", "actool", "--version"]):
            return "Fixture tool 26.0\n"
        if len(command) > 1 and command[1].endswith("collect-third-party-licenses.py"):
            licenses = Path(command[-1])
            licenses.mkdir()
            (licenses / "LICENSE").write_text("fixture license")
            (licenses / "THIRD_PARTY_NOTICES.md").write_text("fixture notice")
            (licenses / "dependencies.json").write_text(json.dumps(dict(
                target=package.TARGET, cargo_lock_sha256=package.identity.digest(self.project / "Cargo.lock"),
                review_required=self.reviews, dependencies=[{"name": "fixture"}]
            )))
            if self.reviews:
                (licenses / "REVIEW_REQUIRED.md").write_text("fixture missing authoritative notice")
                if "--require-complete" in command:
                    raise package.PackageError("Complete notices required (simulated collector)")
            return ""
        if command[:2] == ["xcrun", "actool"]:
            output = Path(command[command.index("--compile") + 1])
            (output / "AppIcon.icns").write_bytes(b"fixture icns")
            (output / "Assets.car").write_bytes(b"fixture car")
            (output / "icon-info.plist").write_bytes(plistlib.dumps(self.generated))
            return ""
        if command[:3] == ["xcrun", "assetutil", "--info"]:
            return self.catalog
        if command[0] == "plutil":
            plistlib.loads(Path(command[-1]).read_bytes())
            return ""
        if command[:2] == ["otool", "-l"]:
            return self.rpath
        if command[:2] == ["codesign", "--force"]:
            target = Path(command[-1])
            if target.suffix == ".dmg":
                with target.open("ab") as stream:
                    stream.write(b"+adhoc-dmg-sig")
            elif target.name == "GitTurtle.app":
                with (target / "Contents/MacOS/gitturtle").open("ab") as stream:
                    stream.write(b"simulated signature")
            return ""
        if any(item.endswith("build-dmg.py") for item in command):
            out = Path(command[command.index("--output") + 1])
            out.write_bytes(b"simulated-ulfo-dmg")
            return ""
        if command[:2] == ["codesign", "--verify"]:
            return ""
        if command[:2] == ["codesign", "--display"]:
            return self.signature
        if command[:2] == ["ditto", "-c"]:
            root, output = map(Path, command[-2:])
            _zip_tree_with_symlinks(root, output)
            return ""
        if command[:2] == ["ditto", "-x"]:
            zipped, output = map(Path, command[-2:])
            _unzip_tree_with_symlinks(zipped, output)
            return ""
        if command[0] == "ditto":
            shutil.copytree(command[-2], command[-1], symlinks=True)
            return ""
        if command[0] == "cargo":
            return ""
        raise AssertionError(f"Unexpected command: {command}")

    def legacy_bundle(self):
        (self.bundle / "Contents/MacOS").mkdir(parents=True)
        (self.bundle / "Contents/Resources").mkdir()
        shutil.copy2(self.binary, self.bundle / "Contents/MacOS/gitturtle")
        info = dict(CFBundleIdentifier=package.identity.APP_ID, CFBundleExecutable="gitturtle", CFBundlePackageType="APPL")
        (self.bundle / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
        return package.tree_digest(self.bundle)

    def assert_no_published_output(self):
        self.assertFalse(self.bundle.exists())
        if self.archive_dir.exists():
            self.assertFalse(any(path.name.startswith("GitTurtle-") for path in self.archive_dir.iterdir()))

    def test_complete_outputs_match_final_signed_bytes(self):
        original = package.identity.digest(self.binary)
        outputs = self.invoke("--expected-sha256", original)
        self.assertEqual(len(outputs), 5)
        sidecar = self.bundle.with_name("GitTurtle.app.build-info.json")
        value = package.identity.read_json(sidecar)
        self.assertEqual(value["input_binary_sha256"], original)
        self.assertNotEqual(value["binary_sha256"], original)
        self.assertEqual(value["binary_sha256"], package.identity.digest(self.bundle / "Contents/MacOS/gitturtle"))
        self.assertEqual(value["signing"], "ad-hoc")
        self.assertEqual(value["macos_package"]["notarization"], "not-performed")
        self.assertNotIn("/private/fixture", json.dumps(value))
        self.assertFalse((self.bundle / "Contents/Resources/build-info.json").exists())
        archive = self.archive_dir / package.archive_name("0.1.0", self.revision, "release")
        self.assertEqual(archive.with_name(archive.name + ".sha256").read_text(), f"{package.identity.digest(archive)}  {archive.name}\n")
        outer = json.loads(archive.with_name(archive.name + ".manifest.json").read_text())
        self.assertEqual(outer["archive_sha256"], package.identity.digest(archive))
        self.assertEqual(outer["package_manifest_sha256"], package.identity.digest(sidecar))
        with zipfile.ZipFile(archive) as zipped:
            self.assertEqual(zipped.read("build-info.json"), sidecar.read_bytes())
        self.assertEqual(package.identity.digest(self.binary), original)

    def test_legacy_matching_bundle_is_replaced_after_validation(self):
        old = self.legacy_bundle()
        self.invoke()
        self.assertNotEqual(package.tree_digest(self.bundle), old)

    def test_local_development_preserves_missing_notice_record(self):
        self.reviews = ["block-0.1.6", "objc_exception-0.1.2"]
        self.invoke()
        self.assertTrue((self.bundle / "Contents/Resources/licenses/REVIEW_REQUIRED.md").is_file())
        value = package.identity.read_json(self.bundle.with_name("GitTurtle.app.build-info.json"))
        self.assertEqual(value["distribution"], "development")
        self.assertEqual(value["license_review_required"], self.reviews)

    def test_strict_notice_failure_preserves_existing_bundle(self):
        old = self.legacy_bundle()
        self.reviews = ["block-0.1.6"]
        with self.assertRaisesRegex(package.PackageError, "Complete notices"):
            self.invoke("--distribution")
        self.assertEqual(package.tree_digest(self.bundle), old)
        self.assertFalse(any(command[0] == "codesign" for command in self.commands))
        self.assertFalse(any(command[:2] == ["xcrun", "actool"] and "--compile" in command for command in self.commands))
        self.assertEqual(len(list(self.bundle.parent.glob(".gitturtle-package-*/failure.txt"))), 1)

    def test_incomplete_inventory_cannot_bypass_collector(self):
        self.reviews = ["block-0.1.6"]
        original = self.fake_run
        def broken_collector(command, **kwargs):
            if len(command) > 1 and str(command[1]).endswith("collect-third-party-licenses.py"):
                command = [item for item in command if item != "--require-complete"]
            return original(command, **kwargs)
        self.run.stop()
        with mock.patch.object(package, "run", side_effect=broken_collector):
            with self.assertRaisesRegex(package.PackageError, "public distribution is blocked"):
                self.invoke("--distribution")
        self.assert_no_published_output()

    def test_successful_distribution_still_reports_ad_hoc(self):
        self.invoke("--distribution")
        value = package.identity.read_json(self.bundle.with_name("GitTurtle.app.build-info.json"))
        self.assertEqual(value["distribution"], "complete-notices")
        self.assertEqual(value["signing"], "ad-hoc")
        info = plistlib.loads((self.bundle / "Contents/Info.plist").read_bytes())
        self.assertEqual(info["LSApplicationCategoryType"], "public.app-category.developer-tools")
        self.assertEqual(
            info["CFBundleDocumentTypes"],
            [{
                "CFBundleTypeName": "Folder",
                "CFBundleTypeRole": "Viewer",
                "LSHandlerRank": "Alternate",
                "LSItemContentTypes": ["public.folder"],
            }],
        )
        self.assertEqual(
            info["CFBundleURLTypes"],
            [{
                "CFBundleURLName": package.identity.APP_ID,
                "CFBundleTypeRole": "Viewer",
                "CFBundleURLSchemes": ["gitturtle"],
            }],
        )

    def test_identity_refusals_preserve_existing_bundle(self):
        old = self.legacy_bundle()
        for field, value in (("source_revision", "a" * 40), ("version", "0.2.0"),
                             ("target", "x86_64-apple-darwin"), ("profile", "debug"),
                             ("source_tree", "unknown"), ("application", "Other")):
            with self.subTest(field=field):
                original = self.compiled[field]
                self.compiled[field] = value
                with self.assertRaises(package.PackageError):
                    self.invoke()
                self.compiled[field] = original
                self.assertEqual(package.tree_digest(self.bundle), old)

    def test_missing_wrong_format_or_symlink_binary_refused(self):
        original = self.binary.read_bytes()
        self.binary.unlink()
        with self.assertRaises(FileNotFoundError):
            self.invoke()
        self.binary.write_bytes(b"ELF fixture")
        with self.assertRaisesRegex(package.PackageError, "format/architecture"):
            self.invoke()
        self.binary.unlink()
        other = self.root / "other"
        other.write_bytes(original)
        self.binary.symlink_to(other)
        with self.assertRaisesRegex(package.PackageError, "regular file"):
            self.invoke()
        self.assert_no_published_output()

    def test_expected_digest_and_revision_mismatch_refused(self):
        for options in (("--expected-sha256", "0" * 64), ("--expected-revision", "a" * 40),
                        ("--expected-version", "0.2.0"), ("--expected-sha256", "bad")):
            with self.subTest(options=options):
                with self.assertRaises(package.PackageError):
                    self.invoke(*options)
        self.assert_no_published_output()

    def test_modified_local_reuse_requires_captured_digest(self):
        self.compiled["source_tree"] = "modified"
        with self.assertRaisesRegex(package.PackageError, "explicit --expected-sha256"):
            self.invoke()
        self.invoke("--expected-sha256", package.identity.digest(self.binary))

    def test_distribution_rejects_modified_build_or_checkout(self):
        self.compiled["source_tree"] = "modified"
        with self.assertRaisesRegex(package.PackageError, "clean release build"):
            self.invoke("--distribution")
        self.compiled["source_tree"] = "clean"
        (self.project / "changed.txt").write_text("uncommitted")
        with self.assertRaisesRegex(package.PackageError, "clean packaging checkout"):
            self.invoke("--distribution")
        self.assert_no_published_output()

    def test_unrelated_and_symlink_outputs_preserved(self):
        self.bundle.parent.mkdir(parents=True)
        marker = self.root / "unrelated"
        marker.write_text("preserve")
        self.bundle.symlink_to(marker)
        with self.assertRaises(package.PackageError):
            self.invoke()
        self.assertTrue(self.bundle.is_symlink())
        self.assertEqual(marker.read_text(), "preserve")
        self.bundle.unlink()
        self.legacy_bundle()
        (self.bundle / "Contents/Resources/link").symlink_to(marker)
        with self.assertRaisesRegex(package.PackageError, "symlink"):
            self.invoke()
        self.assertEqual(marker.read_text(), "preserve")

    def test_archive_collision_including_dangling_sidecar_is_preserved(self):
        self.archive_dir.mkdir()
        archive = self.archive_dir / package.archive_name("0.1.0", self.revision, "release")
        sidecar = Path(str(archive) + ".sha256")
        sidecar.symlink_to(self.root / "missing")
        with self.assertRaisesRegex(package.PackageError, "Archive or archive sidecar exists"):
            self.invoke()
        self.assertTrue(sidecar.is_symlink())
        self.assert_no_published_output_except(sidecar)

    def assert_no_published_output_except(self, allowed):
        self.assertFalse(self.bundle.exists())
        self.assertEqual(list(self.archive_dir.iterdir()), [allowed])

    def test_existing_unrelated_manifest_refused(self):
        self.bundle.parent.mkdir()
        sidecar = self.bundle.with_name("GitTurtle.app.build-info.json")
        sidecar.write_text("unrelated")
        with self.assertRaisesRegex(package.PackageError, "unrelated existing package manifest"):
            self.invoke()
        self.assertEqual(sidecar.read_text(), "unrelated")

    def test_tool_failure_at_each_apple_stage_preserves_bundle(self):
        old = self.legacy_bundle()
        failures = [lambda c: c == ["xcrun", "--find", "metal"],
                    lambda c: c[:3] == ["xcrun", "metal", "--version"],
                    lambda c: c[:2] == ["xcrun", "actool"] and "--compile" in c,
                    lambda c: c[:3] == ["xcrun", "assetutil", "--info"],
                    lambda c: c[0] == "plutil", lambda c: c[:2] == ["codesign", "--force"],
                    lambda c: c[:2] == ["codesign", "--verify"],
                    lambda c: c[:2] == ["ditto", "-c"], lambda c: c[:2] == ["ditto", "-x"]]
        for index, failure in enumerate(failures):
            with self.subTest(stage=index):
                self.fail = failure
                with self.assertRaisesRegex(package.PackageError, "simulated"):
                    self.invoke()
                self.assertEqual(package.tree_digest(self.bundle), old)
        self.assertFalse(any(path.name.startswith("GitTurtle-") for path in self.archive_dir.iterdir()))

    def test_unsupported_xcode_and_missing_catalog_metadata_refused(self):
        self.xcode = "Xcode 16.4\n"
        with self.assertRaisesRegex(package.PackageError, "Xcode 26"):
            self.invoke()
        self.xcode = "Xcode 26.0\n"
        self.catalog = "[]"
        with self.assertRaisesRegex(package.PackageError, "catalog"):
            self.invoke()
        self.assert_no_published_output()

    def test_generated_metadata_cannot_override_identity(self):
        self.generated["CFBundleExecutable"] = "unexpected"
        with self.assertRaisesRegex(package.PackageError, "unexpected bundle metadata"):
            self.invoke()
        self.assert_no_published_output()

    def test_signature_metadata_is_verified(self):
        self.signature = "Signature=Developer ID\n"
        with self.assertRaisesRegex(package.PackageError, "ad-hoc signature"):
            self.invoke()
        self.assert_no_published_output()

    def test_signing_changed_identity_refused(self):
        calls = 0
        def probe(path):
            nonlocal calls
            calls += 1
            value = dict(self.compiled)
            if calls == 3:
                value["build_unix_seconds"] = "1"
            return value
        with mock.patch.object(package.identity, "probe", side_effect=probe):
            with self.assertRaisesRegex(package.PackageError, "identity changed"):
                self.invoke()
        self.assert_no_published_output()

    def test_build_passes_explicit_target_and_reads_matching_output(self):
        args = package.parser().parse_args([str(self.bundle)])
        package.package(args, self.project)
        command = next(command for command in self.commands if command[0] == "cargo")
        self.assertEqual(command[command.index("--target") + 1], package.TARGET)
        self.assertIn("--release", command)

    def test_local_debug_and_explicit_binary_remain_supported(self):
        self.compiled["profile"] = "debug"
        args = package.parser().parse_args(["--debug", "--no-build", "--binary", str(self.binary), str(self.bundle)])
        outputs = package.package(args, self.project)
        self.assertEqual(len(outputs), 2)
        self.assertEqual(package.identity.read_json(self.bundle.with_name("GitTurtle.app.build-info.json"))["compiled_identity"]["profile"], "debug")

    def test_no_build_option_contract(self):
        for options in (["--binary", str(self.binary)], ["--distribution"], ["--distribution", "--debug", "--archive-dir", str(self.archive_dir)]):
            with self.subTest(options=options):
                args = package.parser().parse_args([*options, str(self.bundle)])
                with self.assertRaises(package.PackageError):
                    package.package(args, self.project)

    def test_prerelease_version_refuses_unsupported_plist_mapping(self):
        (self.project / "Cargo.toml").write_text('[workspace.package]\nversion="0.1.0-beta.1"\n')
        with self.assertRaisesRegex(package.PackageError, "prerelease mapping"):
            self.invoke()

    def test_publication_failure_rolls_back_original_bundle(self):
        old = self.legacy_bundle()
        real_link = os.link
        def link(source, destination, *args, **kwargs):
            if str(destination).endswith(".zip.sha256"):
                raise OSError("simulated publication failure")
            return real_link(source, destination, *args, **kwargs)
        with mock.patch.object(package.os, "link", side_effect=link):
            with self.assertRaisesRegex(OSError, "publication failure"):
                self.invoke()
        self.assertEqual(package.tree_digest(self.bundle), old)
        self.assertFalse(self.bundle.with_name("GitTurtle.app.build-info.json").exists())
        self.assertFalse(any(path.name.startswith("GitTurtle-") for path in self.archive_dir.iterdir()))

    def test_concurrent_output_change_does_not_get_removed(self):
        old = self.legacy_bundle()
        real_run = self.fake_run
        def run(command, **kwargs):
            result = real_run(command, **kwargs)
            if list(map(str, command))[:2] == ["ditto", "-x"]:
                (self.bundle / "Contents/Resources/concurrent.txt").write_text("keep this")
            return result
        with mock.patch.object(package, "run", side_effect=run):
            with self.assertRaisesRegex(package.PackageError, "changed during packaging"):
                self.invoke()
        self.assertNotEqual(package.tree_digest(self.bundle), old)
        self.assertEqual((self.bundle / "Contents/Resources/concurrent.txt").read_text(), "keep this")

    def test_zip_traversal_and_duplicate_members_refused(self):
        for name in ("../escape", "/absolute", "GitTurtle.app/../escape", "other/file", "GitTurtle.app\\escape"):
            with self.subTest(name=name):
                path = self.root / "bad.zip"
                with zipfile.ZipFile(path, "w") as archive:
                    archive.writestr(name, "bad")
                with self.assertRaises(package.PackageError):
                    package.inspect_zip(path)

    def test_app_change_during_backup_capture_restored_with_diagnostics(self):
        self.legacy_bundle()
        real_rename = package.rename_exclusive
        marker = self.bundle / "Contents/Resources/concurrent-user-file.txt"
        changed = False
        def rename(source, destination):
            nonlocal changed
            if source == self.bundle and not changed:
                marker.write_text("preserve concurrent app bytes")
                changed = True
            return real_rename(source, destination)
        with mock.patch.object(package, "rename_exclusive", side_effect=rename):
            with self.assertRaisesRegex(package.PackageError, "changed during backup capture"):
                self.invoke()
        self.assertTrue(changed)
        self.assertEqual(marker.read_text(), "preserve concurrent app bytes")
        self.assertEqual(len(list(self.bundle.parent.glob(".gitturtle-package-*/failure.txt"))), 1)
        self.assertFalse(self.bundle.with_name("GitTurtle.app.build-info.json").exists())
        self.assertFalse(any(path.name.startswith("GitTurtle-") for path in self.archive_dir.iterdir()))

    def test_sidecar_change_during_backup_capture_restores_app_and_sidecar(self):
        # Create a recognized current bundle/sidecar pair, then use a fresh
        # archive destination for the attempted replacement.
        self.invoke()
        self.archive_dir = self.root / "second-archives"
        old_app = package.tree_digest(self.bundle)
        sidecar = self.bundle.with_name("GitTurtle.app.build-info.json")
        new_bytes = sidecar.read_bytes() + b"\n"
        real_rename = package.rename_exclusive
        changed = False
        def rename(source, destination):
            nonlocal changed
            if source == sidecar and not changed:
                sidecar.write_bytes(new_bytes)
                changed = True
            return real_rename(source, destination)
        with mock.patch.object(package, "rename_exclusive", side_effect=rename):
            with self.assertRaisesRegex(package.PackageError, "changed during backup capture"):
                self.invoke()
        self.assertTrue(changed)
        self.assertEqual(package.tree_digest(self.bundle), old_app)
        self.assertEqual(sidecar.read_bytes(), new_bytes)
        self.assertEqual(len(list(self.bundle.parent.glob(".gitturtle-package-*/failure.txt"))), 1)
        self.assertFalse(any(path.name.startswith("GitTurtle-") for path in self.archive_dir.iterdir()))

    def test_captured_app_changed_during_publication_is_restored(self):
        self.legacy_bundle()
        real_link = os.link
        changed = False
        def link(source, destination, *args, **kwargs):
            nonlocal changed
            if str(destination).endswith(".zip.sha256") and not changed:
                backups = list(self.bundle.parent.glob(".gitturtle-package-*/previous-0"))
                self.assertEqual(len(backups), 1)
                (backups[0] / "Contents/Resources/concurrent-user-file.txt").write_text("preserve captured app bytes")
                changed = True
            return real_link(source, destination, *args, **kwargs)
        with mock.patch.object(package.os, "link", side_effect=link):
            with self.assertRaisesRegex(package.PackageError, "changed after backup capture"):
                self.invoke()
        self.assertTrue(changed)
        self.assertEqual((self.bundle / "Contents/Resources/concurrent-user-file.txt").read_text(), "preserve captured app bytes")
        self.assertFalse(self.bundle.with_name("GitTurtle.app.build-info.json").exists())
        self.assertFalse(any(path.name.startswith("GitTurtle-") for path in self.archive_dir.iterdir()))

    def test_exclusive_rename_preserves_existing_empty_directory(self):
        source, destination = self.root / "source", self.root / "destination"
        source.mkdir()
        destination.mkdir()
        with self.assertRaises(FileExistsError):
            package.rename_exclusive(source, destination)
        self.assertTrue(source.is_dir())
        self.assertTrue(destination.is_dir())

    def test_missing_icon_file_preserves_existing_bundle(self):
        old = self.legacy_bundle()
        real_run = self.fake_run
        def run(command, **kwargs):
            result = real_run(command, **kwargs)
            if list(map(str, command))[:2] == ["xcrun", "actool"] and "--compile" in command:
                (Path(command[command.index("--compile") + 1]) / "Assets.car").unlink()
            return result
        with mock.patch.object(package, "run", side_effect=run):
            with self.assertRaises(FileNotFoundError):
                self.invoke()
        self.assertEqual(package.tree_digest(self.bundle), old)

    def test_different_archived_bytes_fail_before_output_replacement(self):
        old = self.legacy_bundle()
        real_run = self.fake_run
        def run(command, **kwargs):
            result = real_run(command, **kwargs)
            if list(map(str, command))[:2] == ["ditto", "-x"]:
                (Path(command[-1]) / "GitTurtle.app/Contents/Resources/AppIcon.icns").write_bytes(b"corruption")
            return result
        with mock.patch.object(package, "run", side_effect=run):
            with self.assertRaisesRegex(package.PackageError, "Extracted archive differs"):
                self.invoke()
        self.assertEqual(package.tree_digest(self.bundle), old)

    def test_cancellation_preserves_existing_bundle_and_releases_lock(self):
        old = self.legacy_bundle()
        with mock.patch.object(package, "inspect_catalog", side_effect=KeyboardInterrupt):
            with self.assertRaises(KeyboardInterrupt):
                self.invoke()
        self.assertEqual(package.tree_digest(self.bundle), old)
        self.assertFalse(self.bundle.with_name(".GitTurtle.app.package-lock").exists())

    def test_bundle_and_zip_modes_normalized_under_umask_077_with_private_staging(self):
        previous_umask = os.umask(0o077)
        self.addCleanup(os.umask, previous_umask)
        observed = {}
        real_run = self.fake_run

        def run_with_observations(command, **kwargs):
            parts = list(map(str, command))
            if parts[:2] == ["xcrun", "actool"] and "--compile" in parts:
                icon_dir = Path(parts[parts.index("--compile") + 1])
                observed["icon_dir"] = stat.S_IMODE(icon_dir.lstat().st_mode)
                observed["stage"] = stat.S_IMODE(icon_dir.parent.lstat().st_mode)
                lock = self.bundle.with_name("." + self.bundle.name + ".package-lock")
                observed["lock"] = stat.S_IMODE(lock.lstat().st_mode)
            result = real_run(command, **kwargs)
            if parts[:2] == ["codesign", "--force"] and Path(parts[-1]).name == "GitTurtle.app":
                app = Path(parts[-1])
                sig_dir = app / "Contents/_CodeSignature"
                sig_dir.mkdir(mode=0o700)
                code_res = sig_dir / "CodeResources"
                code_res.write_bytes(b"fixture-code-resources")
                code_res.chmod(0o600)
            elif parts[:2] == ["codesign", "--verify"] and "verify_sig_dir" not in observed:
                app = Path(parts[-1])
                observed["verify_sig_dir"] = stat.S_IMODE((app / "Contents/_CodeSignature").lstat().st_mode)
                observed["verify_code_res"] = stat.S_IMODE(
                    (app / "Contents/_CodeSignature/CodeResources").lstat().st_mode
                )
            elif parts[:2] == ["ditto", "-c"]:
                archive_root = Path(parts[-2])
                observed["archive_root"] = stat.S_IMODE(archive_root.lstat().st_mode)
                observed["archive_stage"] = stat.S_IMODE(archive_root.parent.lstat().st_mode)
            elif parts[:2] == ["ditto", "-x"]:
                extracted = Path(parts[-1])
                observed["extracted"] = stat.S_IMODE(extracted.lstat().st_mode)
            return result

        with mock.patch.object(package, "run", side_effect=run_with_observations):
            self.invoke("--distribution")

        for key in ("lock", "stage", "icon_dir", "archive_stage", "archive_root", "extracted"):
            self.assertEqual(observed[key], 0o700, key)
        self.assertEqual(observed["verify_sig_dir"], 0o755)
        self.assertEqual(observed["verify_code_res"], 0o644)

        ditto_copy = next(cmd for cmd in self.commands if cmd[0] == "ditto" and cmd[1] not in ("-c", "-x"))
        ditto_zip = next(cmd for cmd in self.commands if cmd[:2] == ["ditto", "-c"])
        for cmd in (ditto_copy, ditto_zip):
            for flag in ("--norsrc", "--noextattr", "--noqtn", "--noacl"):
                self.assertIn(flag, cmd)
            self.assertNotIn("--sequesterRsrc", cmd)

        self.assertEqual(stat.S_IMODE(self.bundle.lstat().st_mode), 0o755)
        allowed_execs = package.macos_bundle.ALLOWED_EXECUTABLES
        allowed_links = package.macos_bundle.ALLOWED_SYMLINKS
        for directory, folders, files in os.walk(self.bundle, followlinks=False):
            for name in sorted(folders + files):
                path = Path(directory) / name
                rel = path.relative_to(self.bundle).as_posix()
                st = path.lstat()
                if stat.S_ISLNK(st.st_mode):
                    self.assertEqual(os.readlink(path), allowed_links[rel], rel)
                    if os.chmod in os.supports_follow_symlinks:
                        self.assertEqual(stat.S_IMODE(st.st_mode), 0o755, rel)
                elif stat.S_ISDIR(st.st_mode) or rel in allowed_execs:
                    self.assertEqual(stat.S_IMODE(st.st_mode), 0o755, rel)
                else:
                    mode = stat.S_IMODE(st.st_mode)
                    self.assertEqual(mode, 0o644, rel)
                    self.assertEqual(mode & 0o111, 0, rel)

        sidecar = self.bundle.with_name("GitTurtle.app.build-info.json")
        archive = self.archive_dir / package.archive_name("0.1.0", self.revision, "release")
        for private_file in (sidecar, archive, Path(str(archive) + ".sha256"), Path(str(archive) + ".manifest.json")):
            self.assertEqual(stat.S_IMODE(private_file.lstat().st_mode), 0o600, private_file.name)

        allowed_zip_execs = {f"GitTurtle.app/{rel}" for rel in allowed_execs}
        with zipfile.ZipFile(archive) as zipped:
            entries = zipped.infolist()
            self.assertTrue(entries)
            for entry in entries:
                parts = entry.filename.rstrip("/").split("/")
                self.assertNotEqual(parts[0], "__MACOSX")
                self.assertFalse(any(part.startswith("._") for part in parts), entry.filename)
                full_mode = entry.external_attr >> 16
                mode = stat.S_IMODE(full_mode)
                if stat.S_ISLNK(full_mode):
                    self.assertIn(mode, package.macos_bundle.ALLOWED_ZIP_SYMLINK_MODES, entry.filename)
                    rel = entry.filename.removeprefix("GitTurtle.app/")
                    self.assertEqual(zipped.read(entry).decode("utf-8"), allowed_links[rel], entry.filename)
                elif entry.is_dir() or entry.filename in allowed_zip_execs:
                    self.assertEqual(mode, 0o755, entry.filename)
                else:
                    self.assertEqual(mode, 0o644, entry.filename)
                    self.assertEqual(mode & 0o111, 0, entry.filename)

    def test_unexpected_executable_resource_is_refused_not_masked(self):
        real_run = self.fake_run

        def add_stray_exec(command, **kwargs):
            result = real_run(command, **kwargs)
            parts = list(map(str, command))
            if len(parts) > 1 and parts[1].endswith("collect-third-party-licenses.py"):
                stray = Path(parts[-1]) / "stray-exec.txt"
                stray.write_text("should not be executable")
                stray.chmod(0o755)
            return result

        with mock.patch.object(package, "run", side_effect=add_stray_exec):
            with self.assertRaisesRegex(package.PackageError, "Unexpected executable bundle file"):
                self.invoke("--distribution")
        self.assert_no_published_output()

    def test_inspect_zip_rejects_appledouble_macosx_and_bad_modes(self):
        base = [
            ("GitTurtle.app/", stat.S_IFDIR | 0o755, b""),
            ("GitTurtle.app/Contents/", stat.S_IFDIR | 0o755, b""),
            ("GitTurtle.app/Contents/MacOS/", stat.S_IFDIR | 0o755, b""),
            ("GitTurtle.app/Contents/MacOS/gitturtle", stat.S_IFREG | 0o755, b"bin"),
            ("GitTurtle.app/Contents/Info.plist", stat.S_IFREG | 0o644, b"plist"),
            ("build-info.json", stat.S_IFREG | 0o644, b"{}"),
        ]

        def write_zip(items):
            path = self.root / "hygiene.zip"
            with zipfile.ZipFile(path, "w") as archive:
                for name, raw_mode, data in items:
                    info = zipfile.ZipInfo(name)
                    info.create_system = 3
                    info.external_attr = raw_mode << 16
                    archive.writestr(info, data)
            return path

        package.inspect_zip(write_zip(base))
        bad_cases = (
            ("macosx-root", [*base, ("__MACOSX/._GitTurtle.app", stat.S_IFREG | 0o644, b"ad")]),
            ("inline-appledouble", [*base, ("GitTurtle.app/Contents/._Info.plist", stat.S_IFREG | 0o644, b"ad")]),
            ("root-appledouble", [*base, ("._build-info.json", stat.S_IFREG | 0o644, b"ad")]),
            ("private-dir", [(n, (stat.S_IFDIR | 0o700) if n == "GitTurtle.app/Contents/" else m, d) for n, m, d in base]),
            ("private-file", [(n, (stat.S_IFREG | 0o600) if n.endswith("Info.plist") else m, d) for n, m, d in base]),
            ("private-build-info", [(n, (stat.S_IFREG | 0o600) if n == "build-info.json" else m, d) for n, m, d in base]),
            ("exec-resource", [(n, (stat.S_IFREG | 0o755) if n.endswith("Info.plist") else m, d) for n, m, d in base]),
            ("nonexec-binary", [(n, (stat.S_IFREG | 0o644) if n.endswith("gitturtle") else m, d) for n, m, d in base]),
            ("setuid-binary", [(n, (stat.S_IFREG | 0o4755) if n.endswith("gitturtle") else m, d) for n, m, d in base]),
            ("missing-ifmt", [(n, 0o644 if n.endswith("Info.plist") else m, d) for n, m, d in base]),
            ("build-info-dir", [*base, ("build-info.json/nested", stat.S_IFREG | 0o644, b"x")]),
        )
        for label, items in bad_cases:
            with self.subTest(case=label), self.assertRaises(package.PackageError):
                package.inspect_zip(write_zip(items))
        dos_path = self.root / "hygiene-dos.zip"
        with zipfile.ZipFile(dos_path, "w") as archive:
            for name, raw_mode, data in base:
                info = zipfile.ZipInfo(name)
                info.create_system = 0
                info.external_attr = raw_mode << 16
                archive.writestr(info, data)
        with self.assertRaisesRegex(package.PackageError, "Unix mode metadata"):
            package.inspect_zip(dos_path)
        setuid_app = self.root / "Setuid.app"
        (setuid_app / "Contents/MacOS").mkdir(parents=True)
        exe = setuid_app / "Contents/MacOS/gitturtle"
        exe.write_bytes(b"bin")
        exe.chmod(0o4755)
        with self.assertRaisesRegex(package.PackageError, "special mode bits"):
            package.normalize_bundle_modes(setuid_app)

    def test_dmg_flag_requires_archive_dir_and_builds_adhoc_dmg_with_sidecars(self):
        args_no_archive = package.parser().parse_args(["--no-build", "--dmg", str(self.bundle)])
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaisesRegex(package.PackageError, "--archive-dir"):
            package.package(args_no_archive, self.project)

        outputs = self.invoke("--dmg")
        self.assertEqual(len(outputs), 8)
        dmg_name = package.dmg_archive_name("0.1.0", self.revision, "release")
        dmg_path = self.archive_dir / dmg_name
        self.assertTrue(dmg_path.is_file())
        self.assertEqual(
            Path(str(dmg_path) + ".sha256").read_text(),
            f"{package.identity.digest(dmg_path)}  {dmg_name}\n",
        )
        dmg_manifest = json.loads(Path(str(dmg_path) + ".manifest.json").read_text())
        self.assertEqual(dmg_manifest["archive"], dmg_name)
        self.assertEqual(dmg_manifest["archive_sha256"], package.identity.digest(dmg_path))
        self.assertEqual(dmg_manifest["package"]["signing"], "ad-hoc")
        build_cmd = next(cmd for cmd in self.commands if any(item.endswith("build-dmg.py") for item in cmd))
        self.assertIn("ULFO", build_cmd)
        self.assertIn("-E", build_cmd)
        self.assertIn("-s", build_cmd)
        dmg_sign = next(cmd for cmd in self.commands if cmd[:2] == ["codesign", "--force"] and cmd[-1].endswith(".dmg"))
        self.assertEqual(dmg_sign[dmg_sign.index("--identifier") + 1], "com.gitturtle.GitTurtle.dmg")

        # Existing DMG or sidecar refuses without overwriting.
        with self.assertRaisesRegex(package.PackageError, "Archive or archive sidecar exists"):
            self.invoke("--dmg")

    def test_dmg_build_failure_leaves_no_published_outputs(self):
        self.fail = lambda cmd: any(item.endswith("build-dmg.py") for item in cmd)
        with self.assertRaisesRegex(package.PackageError, "simulated Apple/tool failure"):
            self.invoke("--dmg")
        self.assert_no_published_output()

    def test_sparkle_plist_min_os_rpath_and_inside_out_adhoc_signing(self):
        self.invoke("--distribution")
        actool = next(cmd for cmd in self.commands if cmd[:2] == ["xcrun", "actool"] and "--compile" in cmd)
        self.assertEqual(actool[actool.index("--minimum-deployment-target") + 1], "12.0")
        info = plistlib.loads((self.bundle / "Contents/Info.plist").read_bytes())
        self.assertEqual(info["CFBundleShortVersionString"], "0.1.0")
        self.assertEqual(info["CFBundleVersion"], "1")
        self.assertEqual(info["SUPublicEDKey"], TEST_PUB_KEY)
        for key, expected in package.macos_bundle.REQUIRED_UPDATER_PLIST_VALUES.items():
            self.assertEqual(info[key], expected, key)
            self.assertIs(type(info[key]), type(expected), key)
        for forbidden in package.macos_bundle.FORBIDDEN_PLIST_KEYS:
            self.assertNotIn(forbidden, info, forbidden)
        sign_cmds = [cmd for cmd in self.commands if cmd[:2] == ["codesign", "--force"]]
        self.assertEqual(len(sign_cmds), 5)
        for cmd in sign_cmds:
            self.assertNotIn("--deep", cmd)
        self.assertTrue(sign_cmds[0][-1].endswith("/Versions/B/Autoupdate"))
        self.assertIn("--identifier", sign_cmds[0])
        self.assertEqual(sign_cmds[0][sign_cmds[0].index("--identifier") + 1], "org.sparkle-project.Sparkle.Autoupdate")
        self.assertTrue(sign_cmds[1][-1].endswith("/Updater.app/Contents/MacOS/Updater"))
        self.assertTrue(sign_cmds[2][-1].endswith("/Updater.app"))
        self.assertTrue(sign_cmds[3][-1].endswith("/Sparkle.framework"))
        self.assertTrue(sign_cmds[4][-1].endswith("/GitTurtle.app"))
        meta = package.identity.read_json(self.bundle.with_name("GitTurtle.app.build-info.json"))["macos_package"]
        self.assertEqual(meta["minimum_deployment_target"], "12.0")
        self.assertEqual(meta["build_number"], 1)
        self.assertEqual(meta["rpath"], "@executable_path/../Frameworks")
        self.assertEqual(meta["sparkle_public_ed_key"], TEST_PUB_KEY)

        # Missing LC_RPATH must fail before creating any output.
        shutil.rmtree(self.bundle)
        self.bundle.with_name("GitTurtle.app.build-info.json").unlink()
        shutil.rmtree(self.archive_dir)
        self.rpath = "Load command 0\n          cmd LC_SEGMENT_64\n"
        with self.assertRaisesRegex(package.PackageError, "LC_RPATH"):
            self.invoke("--distribution")
        self.assert_no_published_output()


class CatalogCommandTests(unittest.TestCase):
    """Exercise the actual consumer/command wrapper with a harmless fake xcrun."""

    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="gitturtle-catalog-command-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name).resolve()
        self.catalog = self.root / "Assets.car"
        tool = self.root / "xcrun"
        tool.write_text(
            "#!/usr/bin/env python3\n"
            "import json,sys\n"
            "from pathlib import Path\n"
            "assert sys.argv[1:3] == ['assetutil', '--info'] and len(sys.argv) == 4\n"
            "fixture=json.loads(Path(sys.argv[3]).read_text())\n"
            "sys.stdout.write(fixture['stdout'])\n"
            "sys.stderr.write(fixture['stderr'])\n"
            "sys.exit(fixture.get('exit_code', 0))\n"
        )
        tool.chmod(0o700)
        path = mock.patch.dict(os.environ, {"PATH": str(self.root) + os.pathsep + os.environ["PATH"]})
        path.start()
        self.addCleanup(path.stop)

    def fixture(self, stdout, stderr, exit_code=0):
        self.catalog.write_text(json.dumps(dict(stdout=stdout, stderr=stderr, exit_code=exit_code)))

    def test_json_stdout_with_warning_stderr_is_valid_catalog(self):
        expected = [{"Name": "AppIcon", "AssetType": "Icon Stack"}]
        warning = "dyld: fixture warning from an otherwise successful tool\n"
        self.fixture(json.dumps(expected), warning)
        diagnostics = io.StringIO()
        with contextlib.redirect_stderr(diagnostics):
            self.assertEqual(package.inspect_catalog(self.catalog), expected)
        self.assertEqual(diagnostics.getvalue(), warning)

    def test_long_stderr_keeps_bounded_first_and_last_diagnostics(self):
        warning = "FIRST_WARNING\n" + "x" * 25000 + "\nFINAL_WARNING\n"
        self.fixture('[{"Name":"AppIcon"}]', warning)
        diagnostics = io.StringIO()
        with contextlib.redirect_stderr(diagnostics):
            self.assertEqual(package.inspect_catalog(self.catalog), [{"Name": "AppIcon"}])
        text = diagnostics.getvalue()
        self.assertLessEqual(len(text), 8192)
        self.assertTrue(text.startswith("FIRST_WARNING\n"))
        self.assertTrue(text.endswith("\nFINAL_WARNING\n"))
        self.assertIn("[diagnostic output truncated]", text)

    def test_junk_stdout_and_invalid_catalog_schema_are_still_refused(self):
        for stdout, error in [('[{"Name":"AppIcon"}] junk', json.JSONDecodeError),
                              ('', json.JSONDecodeError), ('[]', package.PackageError),
                              ('{}', package.PackageError), ('[1]', package.PackageError)]:
            with self.subTest(stdout=stdout):
                self.fixture(stdout, "tool warning\n")
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(error):
                    package.inspect_catalog(self.catalog)

    def test_default_command_output_still_combines_both_streams(self):
        self.fixture("stdout bytes\n", "stderr bytes\n")
        diagnostics = io.StringIO()
        with contextlib.redirect_stderr(diagnostics):
            self.assertEqual(package.run(["xcrun", "assetutil", "--info", self.catalog]),
                             "stdout bytes\nstderr bytes\n")
        self.assertEqual(diagnostics.getvalue(), "")

    def test_structured_command_preserves_failure_status_and_output_limit(self):
        self.fixture('[{"Name":"AppIcon"}]', "real child failure", 23)
        with self.assertRaisesRegex(package.PackageError, r"failed \(23\): real child failure"):
            package.inspect_catalog(self.catalog)
        self.fixture('[{"Name":"AppIcon"}]', "x" * 1000)
        with mock.patch.object(package, "MAX_TOOL_OUTPUT", 100), self.assertRaisesRegex(package.PackageError, "diagnostic limit"):
            package.inspect_catalog(self.catalog)


class AliasedTemporaryDirectoryTests(unittest.TestCase):
    def test_backup_race_hooks_fire_with_symlinked_temporary_parent(self):
        # Reproduce macOS's /var alias on every host. The actual race fixtures
        # must inject and preserve the concurrent bytes, not merely succeed.
        with tempfile.TemporaryDirectory(prefix="gitturtle-temp-alias-") as temporary:
            parent = Path(temporary).resolve()
            real = parent / "real"
            real.mkdir()
            alias = parent / "alias"
            alias.symlink_to(real, target_is_directory=True)
            new_temporary = tempfile.TemporaryDirectory
            def aliased_temporary(*args, **kwargs):
                return new_temporary(*args, **{**kwargs, "dir": alias})
            for name in (
                "test_app_change_during_backup_capture_restored_with_diagnostics",
                "test_sidecar_change_during_backup_capture_restores_app_and_sidecar",
            ):
                with self.subTest(fixture=name), mock.patch.object(tempfile, "TemporaryDirectory", side_effect=aliased_temporary):
                    result = unittest.TestResult()
                    PackageFixtures(name).run(result)
                    self.assertTrue(result.wasSuccessful(), result.failures + result.errors)


if __name__ == "__main__":
    unittest.main()
