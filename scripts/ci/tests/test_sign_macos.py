"""Simulated signing/service responses, never evidence of Apple acceptance.

Real filesystem/subprocess assertions cover preservation and failure cleanup;
all macOS command results below are explicitly simulated on any host.
"""

from argparse import Namespace
import base64
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch
import zipfile


SCRIPT = Path(__file__).resolve().parents[2] / "release/sign-macos.py"
SPEC = importlib.util.spec_from_file_location("gitturtle_sign_macos", SCRIPT)
signing = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(signing)
SUBMISSION = "cc93306b-7c8c-4908-ba79-529969c77355"
DMG_SUBMISSION = "2b77f8e0-1d44-4d6f-9c8a-8c345a4f6601"
TEAM = "01234ABCDE"
IDENTITY = "A" * 40
SAMPLE_TIFF = b"II*\x00" + b"\x08\x00\x00\x00" + b"SIMULATED-RETINA-TIFF"
TEST_PUB_KEY = "11qYAYKxCrfVS/7TyWQHOg7hcvPapiMlrwIaaPcHURo="
ARM64_MACHO = b"\xcf\xfa\xed\xfe" + (0x0100000C).to_bytes(4, "little") + b"\x00" * 24
DEFAULT_RPATH = (
    b"Load command 12\n"
    b"          cmd LC_RPATH\n"
    b"      cmdsize 48\n"
    b"         path @executable_path/../Frameworks (offset 12)\n"
)


def _add_fake_sparkle(app: Path) -> None:
    fw = app / "Contents/Frameworks/Sparkle.framework"
    vb = fw / "Versions/B"
    (vb / "Resources/en.lproj").mkdir(parents=True)
    (vb / "Updater.app/Contents/MacOS").mkdir(parents=True)
    (vb / "Updater.app/Contents/Resources").mkdir(parents=True)
    for rel in ("Sparkle", "Autoupdate", "Updater.app/Contents/MacOS/Updater"):
        p = vb / rel
        p.write_bytes(ARM64_MACHO + rel.encode("ascii"))
        p.chmod(0o755)
    (vb / "Resources/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.sparkle-project.Sparkle",
        "CFBundleShortVersionString": signing.macos_bundle.SPARKLE_VERSION,
        "CFBundleVersion": signing.macos_bundle.SPARKLE_BUNDLE_VERSION,
        "LSMinimumSystemVersion": signing.macos_bundle.MIN_MACOS_VERSION,
    }))
    (vb / "Updater.app/Contents/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
        "CFBundleShortVersionString": signing.macos_bundle.SPARKLE_VERSION,
        "CFBundleVersion": signing.macos_bundle.SPARKLE_BUNDLE_VERSION,
        "LSMinimumSystemVersion": signing.macos_bundle.MIN_MACOS_VERSION,
    }))
    os.symlink("B", fw / "Versions/Current")
    for name in ("Sparkle", "Resources", "Autoupdate", "Updater.app"):
        os.symlink(f"Versions/Current/{name}", fw / name)


def _zip_app_with_symlinks(app: Path, output: Path, overrides: dict, extra_entries) -> None:
    with zipfile.ZipFile(output, "x") as archive:
        root_info = zipfile.ZipInfo("GitTurtle.app/")
        root_info.create_system = 3
        root_mode = overrides.get("GitTurtle.app/", stat.S_IFDIR | stat.S_IMODE(app.lstat().st_mode))
        root_info.external_attr = root_mode << 16
        archive.writestr(root_info, b"")
        for directory, folders, files in os.walk(app, followlinks=False):
            folders.sort()
            for name in sorted(folders + files):
                path = Path(directory) / name
                rel = (Path("GitTurtle.app") / path.relative_to(app)).as_posix()
                st = path.lstat()
                if stat.S_ISLNK(st.st_mode):
                    info = zipfile.ZipInfo(rel)
                    info.create_system = 3
                    info.external_attr = overrides.get(rel, stat.S_IFLNK | stat.S_IMODE(st.st_mode)) << 16
                    archive.writestr(info, os.readlink(path).encode("utf-8"))
                elif stat.S_ISDIR(st.st_mode):
                    dname = rel + "/"
                    info = zipfile.ZipInfo(dname)
                    info.create_system = 3
                    info.external_attr = overrides.get(dname, stat.S_IFDIR | stat.S_IMODE(st.st_mode)) << 16
                    archive.writestr(info, b"")
                else:
                    info = zipfile.ZipInfo(rel)
                    info.create_system = 3
                    info.external_attr = overrides.get(rel, stat.S_IFREG | stat.S_IMODE(st.st_mode)) << 16
                    archive.writestr(info, path.read_bytes())
        for name, raw_mode, data in extra_entries:
            info = zipfile.ZipInfo(name)
            info.create_system = 3
            info.external_attr = raw_mode << 16
            archive.writestr(info, data)


def _component_id_for(target: Path) -> str:
    if target.name == "Autoupdate":
        return "org.sparkle-project.Sparkle.Autoupdate"
    if target.name in ("Updater", "Updater.app"):
        return "org.sparkle-project.Sparkle.Updater"
    if target.name == "Sparkle.framework":
        return "org.sparkle-project.Sparkle"
    return "com.gitturtle.GitTurtle"


class SimulatedAppleCommands:
    """A fake protocol peer. No command in this class calls macOS or Apple."""

    def __init__(self, report, *, failure=None, identity=None, architecture="arm64",
                 rpath_output=None, sparkle_architecture="arm64",
                 response=None, log_changes=None, signature_changes=None,
                 component_signature_changes=None, component_entitlements=None,
                 dmg_response=None, dmg_log_changes=None, dmg_signature_changes=None,
                 dmg_mount_mutator=None, dmg_submission_response=None,
                 entitlements=None, cancel=None, nonzero_response=None, corrupt_copy=False,
                 actual_cancel=False, imported_identity=None, submission_response=None,
                 extra_zip_entries=None, override_zip_modes=None, stray_exec_stage=None,
                 observer=None, missing_default_keychain=False, duplicate_intermediate=False):
        self.report = report
        self.calls = []
        self.failure = failure
        self.identity = identity
        self.architecture = architecture
        self.rpath_output = DEFAULT_RPATH if rpath_output is None else rpath_output
        self.sparkle_architecture = sparkle_architecture
        self.response = response
        self.log_changes = log_changes or {}
        self.signature_changes = signature_changes or {}
        self.component_signature_changes = component_signature_changes or {}
        self.component_entitlements = component_entitlements or {}
        self.dmg_response = dmg_response
        self.dmg_log_changes = dmg_log_changes or {}
        self.dmg_signature_changes = dmg_signature_changes or {}
        self.dmg_mount_mutator = dmg_mount_mutator
        self.dmg_submission_response = dmg_submission_response
        self.entitlements = entitlements or {}
        self.cancel = cancel
        self.nonzero_response = nonzero_response
        self.corrupt_copy = corrupt_copy
        self.actual_cancel = actual_cancel
        self.imported_identity = imported_identity
        self.submission_response = submission_response
        self.extra_zip_entries = extra_zip_entries or {}
        self.override_zip_modes = override_zip_modes or {}
        self.stray_exec_stage = stray_exec_stage
        self.observer = observer
        self.missing_default_keychain = missing_default_keychain
        self.duplicate_intermediate = duplicate_intermediate
        self.private = None
        self.submitted = None
        self.submitted_dmg = None
        self.dmg_app_source = None
        self.dmg_bg_source = None

    def __call__(self, label, argv, timeout=60):
        self.calls.append((label, argv, timeout))
        if self.observer is not None:
            self.observer(label, argv, self.private)
        event = {"step": label, "status": "passed"}
        self.report["commands"].append(event)
        if label in (self.failure or []):
            event["status"] = "failed"
            raise signing.SigningError(f"{label} simulated failure")
        if label == self.cancel:
            event["status"] = "cancelled"
            if self.actual_cancel:
                os.kill(os.getpid(), signal.SIGTERM)
            raise signing.Cancelled("Simulated cancellation")
        if label == "copy-trusted-app":
            source, target = map(Path, argv[-2:])
            self.private = target.parent
            shutil.copytree(source, target, symlinks=True)
            if self.corrupt_copy:
                (target / "Contents/Resources/Assets.car").write_bytes(b"unexpected-replacement")
        elif label == "verify-compiled-identity":
            return json.dumps(self.identity or {
                "application": "GitTurtle", "source_revision": "b" * 40,
                "version": "0.1.0", "build": 1, "source_tree": "clean",
                "target": "aarch64-apple-darwin", "profile": "release",
            }).encode(), b""
        elif label == "verify-mach-o-architecture":
            return (self.architecture + "\n").encode(), b""
        elif label == "verify-mach-o-rpath":
            return self.rpath_output, b""
        elif label == "verify-sparkle-architecture":
            return (self.sparkle_architecture + "\n").encode(), b""
        elif label == "read-keychain-search-list":
            return b'    "/Users/test/Library/Keychains/login.keychain-db"\n', b""
        elif label == "read-default-keychain":
            if self.missing_default_keychain:
                event["status"] = "failed"
                raise signing.CommandFailure(label, 44, b"")
            return b'    "/Users/test/Library/Keychains/login.keychain-db"\n', b""
        elif label == "import-intermediate-cert":
            if self.duplicate_intermediate:
                event["status"] = "failed"
                event["diagnostic_codes"] = ["keychain-item-already-exists"]
                raise signing.CommandFailure(label, 1, b"", ("keychain-item-already-exists",))
        elif label == "create-signing-keychain":
            Path(argv[-1]).write_bytes(b"simulated-keychain")
        elif label == "delete-signing-keychain":
            Path(argv[-1]).unlink(missing_ok=True)
        elif label == "verify-imported-identity":
            if self.imported_identity is not None:
                return self.imported_identity, b""
            return f'1) {IDENTITY} "Developer ID Application: Fixture ({TEAM})"\n1 valid identities found\n'.encode(), b""
        elif label == "sign-app":
            app = Path(argv[-1])
            executable = app / "Contents/MacOS/gitturtle"
            executable.write_bytes(executable.read_bytes() + b"SIMULATED-SIGNATURE")
            sig_dir = app / "Contents/_CodeSignature"
            sig_dir.mkdir(mode=0o700, exist_ok=True)
            code_res = sig_dir / "CodeResources"
            code_res.write_bytes(b"SIMULATED-CODE-RESOURCES")
            code_res.chmod(0o600)
            if self.stray_exec_stage == label:
                stray = app / "Contents/Resources/stray"
                stray.write_bytes(b"not-an-executable")
                stray.chmod(0o755)
        elif label == "inspect-signature":
            fields = {"Identifier": "com.gitturtle.GitTurtle", "TeamIdentifier": TEAM,
                      "Authority": f"Developer ID Application: Fixture ({TEAM})",
                      "Timestamp": "Sep 15, 2026 at 12:00:00 PM",
                      "CodeDirectory": "v=20500 size=500 flags=0x10000(runtime) hashes=10+2 location=embedded"}
            fields.update(self.signature_changes)
            return b"", "\n".join(f"{key}={value}" for key, value in fields.items() if value is not None).encode()
        elif label == "inspect-component-signature":
            target = Path(argv[-1])
            fields = {"Identifier": _component_id_for(target), "TeamIdentifier": TEAM,
                      "Authority": f"Developer ID Application: Fixture ({TEAM})",
                      "Timestamp": "Sep 15, 2026 at 12:00:00 PM",
                      "CodeDirectory": "v=20500 size=500 flags=0x10000(runtime) hashes=10+2 location=embedded"}
            fields.update(self.component_signature_changes.get(target.name, {}))
            return b"", "\n".join(f"{key}={value}" for key, value in fields.items() if value is not None).encode()
        elif label == "inspect-entitlements":
            return plistlib.dumps(self.entitlements), b""
        elif label == "inspect-component-entitlements":
            target = Path(argv[-1])
            return plistlib.dumps(self.component_entitlements.get(target.name, {})), b""
        elif label in {"archive-notarization-input", "archive-stapled-app"}:
            app, output = map(Path, argv[-2:])
            _zip_app_with_symlinks(
                app,
                output,
                self.override_zip_modes.get(label, {}),
                self.extra_zip_entries.get(label, ()),
            )
            if label == "archive-notarization-input":
                self.submitted = output
        elif label == "submit-notarization":
            if self.nonzero_response == label:
                raise signing.CommandFailure(label, 1, json.dumps({"id": SUBMISSION}).encode())
            return json.dumps(self.submission_response or {"id": SUBMISSION}).encode(), b""
        elif label == "wait-for-notarization":
            saved = json.loads((self.submitted.parent / "signing-result.json").read_text())
            if saved["notarization"] != {"id": SUBMISSION, "status": "submitted"}:
                raise AssertionError("Submission identity must persist before waiting")
            data = json.dumps(self.response or {"id": SUBMISSION, "status": "Accepted"}).encode()
            if self.nonzero_response == label:
                raise signing.CommandFailure(label, 1, data)
            return data, b""
        elif label == "retrieve-notarization-log":
            data = {"jobId": SUBMISSION, "status": "Accepted", "statusCode": 0,
                    "sha256": signing.digest(self.submitted), "issues": None}
            data.update(self.log_changes)
            Path(argv[-1]).write_text(json.dumps(data))
        elif label == "staple-ticket":
            app = Path(argv[-1])
            ticket = app / "Contents/CodeResources"
            ticket.write_bytes(b"SIMULATED-STAPLE")
            ticket.chmod(0o600)
            if self.stray_exec_stage == label:
                stray = app / "Contents/Resources/stray"
                stray.write_bytes(b"not-an-executable")
                stray.chmod(0o755)
        elif label == "build-dmg":
            self.dmg_app_source = Path(argv[argv.index("--app") + 1])
            self.dmg_bg_source = Path(argv[argv.index("--background") + 1])
            out_dmg = Path(argv[argv.index("--output") + 1])
            out_dmg.write_bytes(b"SIMULATED-ULFO-DMG")
            self.submitted_dmg = out_dmg
        elif label == "sign-dmg":
            dmg_path = Path(argv[-1])
            if dmg_path.suffix != ".dmg":
                raise AssertionError(f"expected .dmg suffix for {label}: {dmg_path}")
            dmg_path.write_bytes(dmg_path.read_bytes() + b"+SIGNED")
        elif label == "verify-dmg-signature":
            dmg_path = Path(argv[-1])
            if dmg_path.suffix != ".dmg":
                raise AssertionError(f"expected .dmg suffix for {label}: {dmg_path}")
        elif label == "inspect-dmg-signature":
            dmg_path = Path(argv[-1])
            if dmg_path.suffix != ".dmg":
                raise AssertionError(f"expected .dmg suffix for {label}: {dmg_path}")
            fields = {"Identifier": "com.gitturtle.GitTurtle.dmg", "Format": "disk image",
                      "TeamIdentifier": TEAM,
                      "Authority": f"Developer ID Application: Fixture ({TEAM})",
                      "Timestamp": "Sep 15, 2026 at 12:00:30 PM"}
            fields.update(self.dmg_signature_changes)
            return b"", "\n".join(f"{key}={value}" for key, value in fields.items() if value is not None).encode()
        elif label == "submit-dmg-notarization":
            if self.nonzero_response == label:
                raise signing.CommandFailure(label, 1, json.dumps({"id": DMG_SUBMISSION}).encode())
            return json.dumps(self.dmg_submission_response or {"id": DMG_SUBMISSION}).encode(), b""
        elif label == "wait-for-dmg-notarization":
            saved = json.loads((self.submitted_dmg.parent / "signing-result.json").read_text())
            if saved["dmg_notarization"] != {"id": DMG_SUBMISSION, "status": "submitted"}:
                raise AssertionError("DMG submission identity must persist before waiting")
            data = json.dumps(self.dmg_response or {"id": DMG_SUBMISSION, "status": "Accepted"}).encode()
            if self.nonzero_response == label:
                raise signing.CommandFailure(label, 1, data)
            return data, b""
        elif label == "retrieve-dmg-notarization-log":
            data = {"jobId": DMG_SUBMISSION, "status": "Accepted", "statusCode": 0,
                    "sha256": signing.digest(self.submitted_dmg), "issues": None}
            data.update(self.dmg_log_changes)
            Path(argv[-1]).write_text(json.dumps(data))
        elif label == "staple-dmg-ticket":
            dmg_path = Path(argv[-1])
            if dmg_path.suffix != ".dmg":
                raise signing.CommandFailure(label, 66, b"")
            dmg_path.write_bytes(dmg_path.read_bytes() + b"+STAPLED")
        elif label == "validate-stapled-dmg-ticket":
            dmg_path = Path(argv[-1])
            if dmg_path.suffix != ".dmg":
                raise signing.CommandFailure(label, 66, b"")
        elif label == "attach-final-dmg":
            dmg_path = Path(argv[-1])
            if dmg_path.suffix != ".dmg":
                raise AssertionError(f"expected .dmg suffix for {label}: {dmg_path}")
            mnt = Path(argv[argv.index("-mountpoint") + 1])
            shutil.copytree(self.dmg_app_source, mnt / "GitTurtle.app", symlinks=True)
            signing.normalize_bundle_modes(mnt / "GitTurtle.app")
            os.symlink("/Applications", mnt / "Applications")
            bg_dir = mnt / ".background"
            bg_dir.mkdir(mode=0o755)
            bg_dir.chmod(0o755)
            shutil.copyfile(self.dmg_bg_source, bg_dir / "background.tiff")
            (bg_dir / "background.tiff").chmod(0o644)
            (mnt / ".DS_Store").write_bytes(b"\x00\x00\x00\x01Bud1sim")
            (mnt / ".DS_Store").chmod(0o644)
            shutil.copyfile(self.dmg_app_source / "Contents/Resources/AppIcon.icns", mnt / ".VolumeIcon.icns")
            (mnt / ".VolumeIcon.icns").chmod(0o644)
            if self.dmg_mount_mutator is not None:
                self.dmg_mount_mutator(mnt)
            return plistlib.dumps({"system-entities": [{"dev-entry": "/dev/disk88"}]}), b""
        return b"", b""


class SigningSimulationTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        # macOS's temporary directory can live beneath /var -> /private/var.
        # Resolve only our newly owned fixture; production must still reject
        # caller-supplied aliases before normalizing input/output paths.
        self.root = Path(self.temporary.name).resolve()
        self.app = self.root / "Input.app"
        resources = self.app / "Contents/Resources"
        resources.mkdir(parents=True)
        executable = self.app / "Contents/MacOS/gitturtle"
        executable.parent.mkdir()
        executable.write_bytes(ARM64_MACHO + b"SIMULATED-MACHO")
        executable.chmod(0o755)
        for resource in ("AppIcon.icns", "Assets.car"):
            (resources / resource).write_bytes(b"SIMULATED-RESOURCE")
        _add_fake_sparkle(self.app)
        plist = {
            "CFBundleIdentifier": "com.gitturtle.GitTurtle",
            "CFBundleExecutable": "gitturtle",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.1.0",
            "CFBundleVersion": "1",
            "SUPublicEDKey": TEST_PUB_KEY,
            **signing.macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
        }
        (self.app / "Contents/Info.plist").write_bytes(plistlib.dumps(plist))
        self.background = self.root / "background.tiff"
        self.background.write_bytes(SAMPLE_TIFF)
        self.args = Namespace(app=self.app, output=self.root / "signed", source="b" * 40,
                              version="0.1.0", build_number=1, sparkle_public_key=TEST_PUB_KEY,
                              target="aarch64-apple-darwin",
                              executable_sha256=signing.digest(executable),
                              identity=IDENTITY, team_id=TEAM, notary_timeout_seconds=60,
                              dmg_python=Path(sys.executable), dmg_background=self.background)
        self.environ = dict(zip(signing.CREDENTIALS, (
            base64.b64encode(b"PRIVATE-IMPORT-BUNDLE").decode(), "SECRET-PASSWORD",
            base64.b64encode(b"-----BEGIN PRIVATE KEY-----\nSECRET-API-KEY\n-----END PRIVATE KEY-----").decode(),
            "123456ABCD", "1469eaa7-a7ef-4ae9-9385-c1735e4dd579")))
        self.commands = None
        self.behavior = {}

    def run_sign(self):
        def factory(report):
            self.commands = SimulatedAppleCommands(report, **self.behavior)
            return self.commands
        return signing.sign(self.args, command_factory=factory, environ=self.environ, platform="darwin")

    def report(self):
        return json.loads((self.args.output / "signing-result.json").read_text())

    def assert_failed_without_final(self):
        self.assertEqual(self.report()["status"], "failed")
        self.assertFalse(list(self.args.output.glob("*-notarized.zip")))
        self.assertFalse(list(self.args.output.glob("*-notarized.dmg")))
        self.assertFalse((self.args.output / ".final.zip.partial").exists())
        self.assertFalse((self.args.output / ".final.partial.dmg").exists())

    def assert_cleanup(self):
        labels = [call[0] for call in self.commands.calls]
        self.assertIn("restore-keychain-search-list", labels)
        self.assertIn("delete-signing-keychain", labels)
        self.assertFalse(self.commands.private.exists())

    def test_success_records_exact_final_bytes_but_retains_native_requirement(self):
        original = signing.content_snapshot(self.app)
        report = self.run_sign()
        self.assertEqual(report["status"], "signed-notarized-stapled")
        self.assertEqual(report["build_number"], 1)
        self.assertEqual(len(report["signature"]["components"]), 5)
        self.assertEqual(report["downloaded_package_gatekeeper_and_launch"], "pending")
        archive = self.args.output / report["final_archive"]["name"]
        dmg_file = self.args.output / report["final_dmg"]["name"]
        self.assertEqual(signing.digest(archive), report["final_archive"]["sha256"])
        self.assertEqual(signing.digest(dmg_file), report["final_dmg"]["sha256"])
        self.assertEqual(report["dmg_format"], "ULFO")
        self.assertEqual(report["dmg_staple_validation"], "passed")
        self.assertTrue(report["dmg_app_matches_zip"])
        staple_calls = [call[1][-1] for call in self.commands.calls if call[0] == "staple-dmg-ticket"]
        self.assertEqual(len(staple_calls), 1)
        self.assertEqual(Path(staple_calls[0]).name, ".final.partial.dmg")
        self.assertEqual(report["dmg_detach_cleanup"], "passed")
        self.assertNotEqual(report["submitted_archive_sha256"], report["final_archive"]["sha256"])
        self.assertNotEqual(report["submitted_dmg_sha256"], report["final_dmg"]["sha256"])
        with zipfile.ZipFile(archive) as shipped:
            self.assertIn("GitTurtle.app/Contents/CodeResources", shipped.namelist())
            binary = shipped.read("GitTurtle.app/Contents/MacOS/gitturtle")
            self.assertEqual(hashlib.sha256(binary).hexdigest(), report["post_staple_executable_sha256"])
        self.assertEqual(original, signing.content_snapshot(self.app))
        self.assertNotEqual(report["pre_sign_executable_sha256"], report["signed_executable_sha256"])
        self.assertEqual(
            (self.args.output / "SHA256SUMS").read_text(),
            f"{signing.digest(dmg_file)}  {dmg_file.name}\n{signing.digest(archive)}  {archive.name}\n",
        )
        self.assert_cleanup()
        self.assertEqual(sorted(path.name for path in self.args.output.iterdir()),
                         sorted([archive.name, dmg_file.name, "SHA256SUMS", "signing-result.json"]))
        sign_steps = [(label, argv) for label, argv, _ in self.commands.calls if label.startswith("sign-") and label != "sign-dmg"]
        self.assertEqual(
            [label for label, _ in sign_steps],
            [step for step, _, _, _ in signing.macos_bundle.INSIDE_OUT_SIGNING_PLAN],
        )
        for label, argv in sign_steps:
            self.assertNotIn("--deep", argv, label)
            self.assertIn("--timestamp", argv, label)
            self.assertIn("--options", argv, label)
            self.assertIn("runtime", argv, label)
            self.assertIn("--entitlements", argv, label)
            self.assertNotEqual(argv[argv.index("--sign") + 1], "-", label)
            self.assertNotIn("--preserve-metadata", argv, label)
        self.assertEqual(
            sign_steps[0][1][sign_steps[0][1].index("--identifier") + 1],
            "org.sparkle-project.Sparkle.Autoupdate",
        )
        dmg_cmd = next(argv for label, argv, _ in self.commands.calls if label == "sign-dmg")
        self.assertNotIn("--deep", dmg_cmd)
        self.assertIn("--timestamp", dmg_cmd)
        self.assertEqual(dmg_cmd[dmg_cmd.index("--identifier") + 1], "com.gitturtle.GitTurtle.dmg")
        self.assertEqual(dmg_cmd[dmg_cmd.index("--sign") + 1], IDENTITY)

    def test_missing_credentials_fail_before_commands_and_output(self):
        for name in signing.CREDENTIALS:
            saved = self.environ.pop(name)
            with self.subTest(name=name), self.assertRaisesRegex(signing.SigningError, "missing"):
                self.run_sign()
            self.environ[name] = saved
        self.assertIsNone(self.commands)
        self.assertFalse(self.args.output.exists())

    def test_malformed_credentials_fail_closed(self):
        for name, value in ((signing.CREDENTIALS[0], "***"), (signing.CREDENTIALS[2], "YWJj"),
                            (signing.CREDENTIALS[3], "bad"), (signing.CREDENTIALS[4], "not-a-uuid")):
            original = self.environ[name]
            self.environ[name] = value
            with self.subTest(name=name), self.assertRaises(signing.SigningError):
                self.run_sign()
            self.environ[name] = original

    def test_wrong_pre_sign_digest_does_not_execute_the_input(self):
        self.args.executable_sha256 = "0" * 64
        with self.assertRaisesRegex(signing.SigningError, "digest mismatch"):
            self.run_sign()
        self.assertIsNone(self.commands)

    def test_copy_resource_mismatch_fails_before_credentials_or_execution(self):
        self.behavior = {"corrupt_copy": True}
        with self.assertRaisesRegex(signing.SigningError, "copied content changed"):
            self.run_sign()
        self.assertEqual([call[0] for call in self.commands.calls], ["copy-trusted-app"])
        self.assertFalse(self.commands.private.exists())
        self.assert_failed_without_final()

    def test_input_replaced_after_initial_digest_refuses_before_executable_invocation(self):
        snapshot = signing.content_snapshot
        executable = self.app / "Contents/MacOS/gitturtle"
        original_digest = self.args.executable_sha256
        replaced = False

        def replace_before_snapshot(app):
            nonlocal replaced
            if not replaced:
                executable.write_bytes(executable.read_bytes() + b"REPLACEMENT-AFTER-DIGEST")
                replaced = True
            return snapshot(app)

        with patch.object(signing, "content_snapshot", side_effect=replace_before_snapshot):
            with self.assertRaisesRegex(signing.SigningError, "Copied pre-sign executable digest mismatch"):
                self.run_sign()
        self.assertTrue(replaced)
        self.assertNotEqual(signing.digest(executable), original_digest)
        self.assertEqual(self.report()["pre_sign_executable_sha256"], original_digest)
        self.assertEqual([call[0] for call in self.commands.calls], ["copy-trusted-app"])
        self.assertFalse(self.commands.private.exists())
        self.assert_failed_without_final()

    def test_output_alias_inside_input_is_refused(self):
        self.args.output = self.root / "unused" / ".." / "Input.app" / "output"
        with self.assertRaisesRegex(signing.SigningError, "inside the input"):
            self.run_sign()
        self.assertFalse((self.app / "output").exists())

    def test_symlinked_input_and_output_ancestors_refuse_before_commands(self):
        alias = self.root / "alias"
        alias.symlink_to(self.root, target_is_directory=True)
        for field, name in (("app", "Input.app"), ("output", "signed")):
            with self.subTest(field=field), patch.object(self.args, field, alias / name):
                with self.assertRaisesRegex(signing.SigningError, "Symlinked"):
                    self.run_sign()
            self.assertIsNone(self.commands)
            self.assertFalse((self.root / "signed").exists())
            self.assertEqual(signing.digest(self.app / "Contents/MacOS/gitturtle"),
                             self.args.executable_sha256)

    def test_compiled_identity_and_architecture_must_match(self):
        base = {"application": "GitTurtle", "source_revision": "b" * 40,
                "version": "0.1.0", "build": 1, "source_tree": "clean", "profile": "release",
                "target": "aarch64-apple-darwin"}
        for key, value in (("source_revision", "c" * 40), ("source_tree", "modified"),
                           ("source_tree", "unknown"), ("profile", "debug"),
                           ("version", "0.2.0"), ("build", 2), ("build", "1"), ("application", "Other"),
                           ("target", "x86_64-apple-darwin")):
            self.behavior = {"identity": {**base, key: value}}
            with self.subTest(key=key, value=value), self.assertRaisesRegex(signing.SigningError, "Compiled identity"):
                self.run_sign()
            self.assertNotIn("create-signing-keychain", [call[0] for call in self.commands.calls])
            shutil.rmtree(self.args.output)
        for value in ("x86_64", "arm64 x86_64", "", "arm64 garbage"):
            self.behavior = {"architecture": value}
            with self.subTest(architecture=value), self.assertRaisesRegex(signing.SigningError, "architecture"):
                self.run_sign()
            shutil.rmtree(self.args.output)
        self.behavior = {"sparkle_architecture": "arm64 x86_64"}
        with self.assertRaisesRegex(signing.SigningError, "Sparkle Mach-O architecture"):
            self.run_sign()
        shutil.rmtree(self.args.output)
        self.behavior = {"rpath_output": b"Load command 0\n"}
        with self.assertRaisesRegex(signing.SigningError, "LC_RPATH"):
            self.run_sign()
        shutil.rmtree(self.args.output)

    def test_existing_or_dangling_output_is_never_replaced(self):
        self.args.output.mkdir()
        marker = self.args.output / "keep"
        marker.write_text("keep")
        with self.assertRaisesRegex(signing.SigningError, "already exists"):
            self.run_sign()
        self.assertEqual(marker.read_text(), "keep")
        marker.unlink()
        self.args.output.rmdir()
        self.args.output.symlink_to(self.root / "absent")
        with self.assertRaisesRegex(signing.SigningError, "already exists"):
            self.run_sign()
        self.assertTrue(self.args.output.is_symlink())

    def test_unsupported_nested_code_symlinks_and_special_files(self):
        resource = self.app / "Contents/Resources/extra"
        variants = ("symlink", "fifo", "script", "macho-without-executable-bit", "framework")
        for variant in variants:
            if variant == "symlink":
                resource.symlink_to(self.root / "unrelated")
            elif variant == "fifo":
                os.mkfifo(resource)
            elif variant == "script":
                resource.write_text("#!/bin/sh\n")
                resource.chmod(0o755)
            elif variant == "framework":
                resource = resource.with_suffix(".framework")
                resource.mkdir()
            else:
                resource.write_bytes(b"\xcf\xfa\xed\xfehidden-executable")
            with self.subTest(variant=variant), self.assertRaises(signing.SigningError):
                self.run_sign()
            self.assertIsNone(self.commands)
            if resource.is_dir():
                resource.rmdir()
            else:
                resource.unlink()

    def test_invalid_plist_or_release_options_refuse(self):
        for key, value in (("source", "HEAD"), ("version", "0.1.0-beta"),
                           ("identity", "Developer ID Application"), ("notary_timeout_seconds", 10000)):
            previous = getattr(self.args, key)
            setattr(self.args, key, value)
            with self.subTest(key=key), self.assertRaises(signing.SigningError):
                self.run_sign()
            setattr(self.args, key, previous)
        path = self.app / "Contents/Info.plist"
        value = plistlib.loads(path.read_bytes())
        value["CFBundleIdentifier"] = "other.application"
        path.write_bytes(plistlib.dumps(value))
        with self.assertRaisesRegex(signing.SigningError, r"property list|Info\.plist"):
            self.run_sign()

    def test_every_keychain_and_service_failure_cleans_and_never_succeeds(self):
        labels = ("create-signing-keychain", "configure-signing-keychain", "unlock-signing-keychain",
                  "import-signing-identity", "authorize-signing-key",
                  "activate-signing-keychain", "set-default-signing-keychain", "verify-imported-identity",
                  "sign-app", "verify-strict-signature", "inspect-signature", "inspect-entitlements",
                  "archive-notarization-input", "submit-notarization", "wait-for-notarization",
                  "retrieve-notarization-log", "staple-ticket", "validate-stapled-ticket", "archive-stapled-app",
                  "build-dmg", "sign-dmg", "verify-dmg-signature", "inspect-dmg-signature",
                  "submit-dmg-notarization", "wait-for-dmg-notarization", "retrieve-dmg-notarization-log",
                  "staple-dmg-ticket", "validate-stapled-dmg-ticket", "attach-final-dmg",
                  "verify-mounted-app-signature", "validate-mounted-app-ticket")
        for label in labels:
            self.behavior = {"failure": [label]}
            with self.subTest(label=label), self.assertRaises(signing.SigningError):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            report = self.report()
            called = [call[0] for call in self.commands.calls]
            if label in {"wait-for-notarization", "retrieve-notarization-log", "staple-ticket", "validate-stapled-ticket", "archive-stapled-app"}:
                self.assertEqual(report["notarization"]["id"], SUBMISSION)
                self.assertTrue((self.args.output / "notarization-input.zip").is_file())
            if label in {"wait-for-dmg-notarization", "retrieve-dmg-notarization-log", "staple-dmg-ticket",
                         "validate-stapled-dmg-ticket", "attach-final-dmg",
                         "verify-mounted-app-signature", "validate-mounted-app-ticket"}:
                self.assertEqual(report["dmg_notarization"]["id"], DMG_SUBMISSION)
                self.assertTrue((self.args.output / "notarization-input.dmg").is_file())
            if label in {"verify-mounted-app-signature", "validate-mounted-app-ticket"}:
                self.assertIn("detach-final-dmg", called)
            self.assertLessEqual(called.count("submit-notarization"), 1)
            self.assertLessEqual(called.count("submit-dmg-notarization"), 1)
            shutil.rmtree(self.args.output)

    def test_cancellation_during_signing_or_wait_cleans(self):
        for label in ("import-signing-identity", "sign-app", "wait-for-notarization"):
            self.behavior = {"cancel": label}
            with self.subTest(label=label), self.assertRaises(signing.Cancelled):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            shutil.rmtree(self.args.output)

    def test_actual_sigterm_invokes_cleanup_without_apple_commands(self):
        self.behavior = {"cancel": "import-signing-identity", "actual_cancel": True}
        previous = signal.getsignal(signal.SIGTERM)
        with self.assertRaises(signing.Cancelled), signing.cancellation_handler():
            self.run_sign()
        self.assertEqual(signal.getsignal(signal.SIGTERM), previous)
        self.assert_cleanup()
        self.assert_failed_without_final()

    def test_cleanup_failure_withholds_final_archive_and_still_deletes_workspace(self):
        for label in ("restore-default-keychain", "restore-keychain-search-list", "delete-signing-keychain"):
            self.behavior = {"failure": [label]}
            with self.subTest(label=label), self.assertRaisesRegex(signing.SigningError, "cleanup failed"):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            self.assertEqual(self.report()["keychain_cleanup"]["status"], "failed")
            shutil.rmtree(self.args.output)

    def test_headless_keychain_activation_partition_list_and_intermediate_cert(self):
        cert = self.root / "DeveloperIDG2CA.cer"
        cert.write_bytes(b"\x30\x82\x00\x10" + b"\x00" * 16)
        self.args.intermediate_cert = cert
        report = self.run_sign()
        self.assertEqual(report["status"], "signed-notarized-stapled")
        by_label = {label: argv for label, argv, _ in self.commands.calls}
        self.assertIn("-f", by_label["import-signing-identity"])
        self.assertIn("pkcs12", by_label["import-signing-identity"])
        self.assertEqual(
            by_label["import-intermediate-cert"][:3],
            ["/usr/bin/security", "import", str(cert)],
        )
        self.assertIn("apple-tool:,apple:,codesign:", by_label["authorize-signing-key"])
        activate = by_label["activate-signing-keychain"]
        self.assertEqual(activate[:5], ["/usr/bin/security", "list-keychains", "-d", "user", "-s"])
        self.assertTrue(activate[5].endswith("/signing.keychain-db"))
        self.assertEqual(activate[6], "/Users/test/Library/Keychains/login.keychain-db")
        self.assertEqual(
            by_label["set-default-signing-keychain"][:5],
            ["/usr/bin/security", "default-keychain", "-d", "user", "-s"],
        )
        self.assertEqual(
            by_label["restore-default-keychain"],
            ["/usr/bin/security", "default-keychain", "-d", "user", "-s", "/Users/test/Library/Keychains/login.keychain-db"],
        )

    def test_duplicate_intermediate_cert_is_tolerated_while_other_errors_fail(self):
        cert = self.root / "DeveloperIDG2CA.cer"
        cert.write_bytes(b"\x30\x82\x00\x10" + b"\x00" * 16)
        self.args.intermediate_cert = cert
        self.behavior = {"duplicate_intermediate": True}
        report = self.run_sign()
        self.assertEqual(report["status"], "signed-notarized-stapled")
        self.assert_cleanup()
        shutil.rmtree(self.args.output)
        self.behavior = {"failure": ["import-intermediate-cert"]}
        with self.assertRaises(signing.SigningError):
            self.run_sign()
        self.assert_cleanup()
        self.assert_failed_without_final()

    def test_missing_previous_default_keychain_still_succeeds_and_skips_restore(self):
        self.behavior = {"missing_default_keychain": True}
        report = self.run_sign()
        self.assertEqual(report["status"], "signed-notarized-stapled")
        labels = [call[0] for call in self.commands.calls]
        self.assertIn("set-default-signing-keychain", labels)
        self.assertNotIn("restore-default-keychain", labels)
        self.assert_cleanup()

    def test_invalid_intermediate_cert_paths_are_rejected(self):
        bad_der = self.root / "bad.cer"
        bad_der.write_bytes(b"NOT-DER-CERT")
        link = self.root / "link.cer"
        good = self.root / "good.cer"
        good.write_bytes(b"\x30\x00")
        link.symlink_to(good)
        inside = self.app / "Contents/Resources/inside.cer"
        inside.write_bytes(b"\x30\x00")
        oversized = self.root / "big.cer"
        oversized.write_bytes(b"\x30" + b"\x00" * signing.MAX_CERT_BYTES)
        for candidate in (Path("relative.cer"), bad_der, link, inside, oversized, self.root / "missing.cer"):
            self.args.intermediate_cert = candidate
            with self.subTest(candidate=candidate), self.assertRaises(signing.SigningError):
                self.run_sign()
        inside.unlink()

    def test_notary_status_and_log_bind_to_this_submission_and_archive(self):
        variants = (
            {"response": {"id": SUBMISSION, "status": "In Progress"}},
            {"response": {"id": "138cf36c-2fe5-466b-b3b5-d0028b22b3a4", "status": "Accepted"}},
            {"response": {"status": "Accepted"}},
            {"response": {"id": SUBMISSION, "status": "Invalid"}, "log_changes": {"status": "Invalid", "statusCode": 4000}},
            {"log_changes": {"sha256": "0" * 64}},
            {"log_changes": {"jobId": "138cf36c-2fe5-466b-b3b5-d0028b22b3a4"}},
            {"log_changes": {"jobId": None}},
            {"log_changes": {"jobId": "not-a-uuid"}},
            {"log_changes": {"jobId": 17}},
            {"log_changes": {"statusCode": 4000}},
            {"log_changes": {"issues": [{"severity": "error", "code": 123}]}},
        )
        for changes in variants:
            self.behavior = changes
            with self.subTest(changes=changes), self.assertRaises(signing.SigningError):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            self.assertNotIn("staple-ticket", [call[0] for call in self.commands.calls])
            shutil.rmtree(self.args.output)

    def test_equivalent_uuid_case_in_submission_wait_and_log_is_accepted(self):
        for changes in (
            {"log_changes": {"jobId": SUBMISSION.upper()}},
            {"submission_response": {"id": SUBMISSION.upper()},
             "response": {"id": SUBMISSION.upper(), "status": "Accepted"},
             "log_changes": {"jobId": SUBMISSION.upper()}},
        ):
            self.behavior = changes
            with self.subTest(changes=changes):
                try:
                    report = self.run_sign()
                    self.assertEqual(report["status"], "signed-notarized-stapled")
                    self.assertEqual(report["notarization"]["id"], SUBMISSION)
                    self.assertEqual(report["notarization"]["log"]["job_id"], SUBMISSION)
                    self.assert_cleanup()
                finally:
                    if self.args.output.exists():
                        shutil.rmtree(self.args.output)

    def test_nonzero_rejection_retains_validated_log_without_stapling(self):
        self.behavior = {"nonzero_response": "wait-for-notarization",
                         "response": {"id": SUBMISSION, "status": "Invalid"},
                         "log_changes": {"status": "Invalid", "statusCode": 4000}}
        with self.assertRaisesRegex(signing.SigningError, "did not accept"):
            self.run_sign()
        self.assertEqual(self.report()["notarization"]["log"]["status"], "Invalid")
        self.assertNotIn("staple-ticket", [call[0] for call in self.commands.calls])
        self.assert_cleanup()

    def test_nonzero_upload_with_id_is_preserved_as_uncertain_and_not_retried(self):
        self.behavior = {"nonzero_response": "submit-notarization"}
        with self.assertRaises(signing.CommandFailure):
            self.run_sign()
        self.assertEqual(self.report()["notarization"], {"id": SUBMISSION, "status": "submission-uncertain"})
        labels = [call[0] for call in self.commands.calls]
        self.assertNotIn("wait-for-notarization", labels)
        self.assertEqual(labels.count("submit-notarization"), 1)
        self.assert_cleanup()
        self.assert_failed_without_final()

    def test_nonzero_wait_cannot_succeed_even_with_accepted_body(self):
        self.behavior = {"nonzero_response": "wait-for-notarization"}
        with self.assertRaisesRegex(signing.SigningError, "wait failed"):
            self.run_sign()
        self.assert_failed_without_final()

    def test_imported_certificate_must_match_and_be_the_only_identity(self):
        matching = f'1) {IDENTITY} "Developer ID Application: Fixture ({TEAM})"\n'
        for value in ("", matching.replace(IDENTITY, "B" * 40), matching + matching,
                      matching.replace(TEAM, "ABCDE12345"), matching.replace("Developer ID Application", "Apple Development")):
            self.behavior = {"imported_identity": value.encode()}
            with self.subTest(value=value), self.assertRaisesRegex(signing.SigningError, "Imported identity"):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            shutil.rmtree(self.args.output)

    def test_signature_team_timestamp_runtime_and_entitlements_are_required(self):
        variants = (
            {"signature_changes": {"TeamIdentifier": "OTHERTEAMX"}},
            {"signature_changes": {"Identifier": "other.app"}},
            {"signature_changes": {"Authority": f"Apple Development: Fixture ({TEAM})"}},
            {"signature_changes": {"Timestamp": None}},
            {"signature_changes": {"CodeDirectory": "v=20500 flags=0x0(none)"}},
            {"entitlements": {"com.apple.security.get-task-allow": True}},
            {"entitlements": {"com.apple.security.cs.allow-jit": True}},
        )
        for changes in variants:
            self.behavior = changes
            with self.subTest(changes=changes), self.assertRaises(signing.SigningError):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            self.assertNotIn("submit-notarization", [call[0] for call in self.commands.calls])
            shutil.rmtree(self.args.output)

    def test_report_omits_raw_service_paths_messages_and_credentials(self):
        self.behavior = {"log_changes": {"issues": [{"severity": "warning", "code": 123,
                          "message": self.environ[signing.CREDENTIALS[1]],
                          "path": "/private/SENSITIVE-LOCATION/file"}]}}
        self.run_sign()
        report_text = (self.args.output / "signing-result.json").read_text()
        for secret in self.environ.values():
            self.assertNotIn(secret, report_text)
        self.assertNotIn("SENSITIVE-LOCATION", report_text)
        self.assertEqual(self.report()["notarization"]["log"]["issue_counts"], {"warning": 1, "error": 0})

    def test_modes_normalized_under_umask_077_with_private_staging_and_no_appledouble(self):
        previous_umask = os.umask(0o077)
        self.addCleanup(os.umask, previous_umask)
        # Simulate a legacy umask-077 ad-hoc input bundle (0700 dirs, 0600 files).
        allowed_execs = signing.macos_bundle.ALLOWED_EXECUTABLES
        allowed_links = signing.macos_bundle.ALLOWED_SYMLINKS
        self.app.chmod(0o700)
        original_modes = {}
        for directory, folders, files in os.walk(self.app, followlinks=False):
            for name in sorted(folders + files):
                path = Path(directory) / name
                rel = path.relative_to(self.app).as_posix()
                st = path.lstat()
                if stat.S_ISLNK(st.st_mode):
                    if os.chmod in os.supports_follow_symlinks:
                        os.chmod(path, 0o700, follow_symlinks=False)
                    original_modes[rel] = ("symlink", os.readlink(path))
                elif stat.S_ISDIR(st.st_mode):
                    path.chmod(0o700)
                    original_modes[rel] = ("dir", 0o700)
                elif rel not in allowed_execs:
                    path.chmod(0o600)
                    original_modes[rel] = ("file", 0o600)
                else:
                    original_modes[rel] = ("file", stat.S_IMODE(st.st_mode))
        observed = {}

        def observe(label, argv, private):
            if label == "import-signing-identity":
                observed["private"] = stat.S_IMODE(private.lstat().st_mode)
                observed["output"] = stat.S_IMODE(self.args.output.lstat().st_mode)
                observed["p12"] = stat.S_IMODE((private / "identity.p12").lstat().st_mode)
                observed["p8_during_import"] = (private / "AuthKey.p8").exists()
                observed["entitlements"] = stat.S_IMODE((private / "empty-entitlements.plist").lstat().st_mode)
                observed["keychain"] = stat.S_IMODE((private / "signing.keychain-db").lstat().st_mode)
            elif label == "submit-notarization":
                observed["p8"] = stat.S_IMODE((private / "AuthKey.p8").lstat().st_mode)
            elif label == "build-dmg":
                observed["p8_during_build_dmg"] = (private / "AuthKey.p8").exists()
            elif label == "attach-final-dmg":
                observed["p8_during_mount"] = (private / "AuthKey.p8").exists()
                mnt = Path(argv[argv.index("-mountpoint") + 1])
                observed["mount_outside_private"] = not mnt.is_relative_to(private)
            elif label == "verify-strict-signature" and "sig_dir" not in observed:
                app = Path(argv[-1])
                observed["sig_dir"] = stat.S_IMODE((app / "Contents/_CodeSignature").lstat().st_mode)
                observed["sig_file"] = stat.S_IMODE((app / "Contents/_CodeSignature/CodeResources").lstat().st_mode)
            elif label == "validate-stapled-ticket":
                app = Path(argv[-1])
                observed["ticket"] = stat.S_IMODE((app / "Contents/CodeResources").lstat().st_mode)

        self.behavior = {"observer": observe}
        report = self.run_sign()

        self.assertEqual(observed["private"], 0o700)
        self.assertEqual(observed["output"], 0o700)
        self.assertFalse(observed["p8_during_import"])
        self.assertFalse(observed["p8_during_build_dmg"])
        self.assertFalse(observed["p8_during_mount"])
        self.assertTrue(observed["mount_outside_private"])
        for key in ("p12", "p8", "entitlements", "keychain"):
            self.assertEqual(observed[key], 0o600, key)
        self.assertEqual(observed["sig_dir"], 0o755)
        self.assertEqual(observed["sig_file"], 0o644)
        self.assertEqual(observed["ticket"], 0o644)

        for label in ("copy-trusted-app", "archive-notarization-input", "archive-stapled-app"):
            argv = next(cmd for step, cmd, _ in self.commands.calls if step == label)
            for flag in ("--norsrc", "--noextattr", "--noqtn", "--noacl"):
                self.assertIn(flag, argv, label)
            self.assertNotIn("--sequesterRsrc", argv, label)

        # Input app stays completely unchanged on disk.
        self.assertEqual(stat.S_IMODE(self.app.lstat().st_mode), 0o700)
        after_modes = {}
        for directory, folders, files in os.walk(self.app, followlinks=False):
            for name in sorted(folders + files):
                path = Path(directory) / name
                rel = path.relative_to(self.app).as_posix()
                st = path.lstat()
                if stat.S_ISLNK(st.st_mode):
                    after_modes[rel] = ("symlink", os.readlink(path))
                elif stat.S_ISDIR(st.st_mode):
                    after_modes[rel] = ("dir", stat.S_IMODE(st.st_mode))
                else:
                    after_modes[rel] = ("file", stat.S_IMODE(st.st_mode))
        self.assertEqual(after_modes, original_modes)

        # Private signing output directory and outer files stay 0700/0600.
        archive = self.args.output / report["final_archive"]["name"]
        dmg_file = self.args.output / report["final_dmg"]["name"]
        self.assertEqual(stat.S_IMODE(self.args.output.lstat().st_mode), 0o700)
        for item in (archive, dmg_file, self.args.output / "SHA256SUMS", self.args.output / "signing-result.json"):
            self.assertEqual(stat.S_IMODE(item.lstat().st_mode), 0o600, item.name)

        # Every entry inside the shipped ZIP has normalized 0755/0644 modes and zero ._* sidecars.
        allowed_zip_execs = {f"GitTurtle.app/{rel}" for rel in allowed_execs}
        with zipfile.ZipFile(archive) as shipped:
            names = shipped.namelist()
            self.assertIn("GitTurtle.app/Contents/_CodeSignature/CodeResources", names)
            self.assertIn("GitTurtle.app/Contents/CodeResources", names)
            for entry in shipped.infolist():
                parts = entry.filename.rstrip("/").split("/")
                self.assertEqual(parts[0], "GitTurtle.app")
                self.assertFalse(any(part.startswith("._") for part in parts), entry.filename)
                full_mode = entry.external_attr >> 16
                mode = stat.S_IMODE(full_mode)
                if stat.S_ISLNK(full_mode):
                    self.assertIn(mode, signing.macos_bundle.ALLOWED_ZIP_SYMLINK_MODES, entry.filename)
                    rel = entry.filename.removeprefix("GitTurtle.app/")
                    self.assertEqual(shipped.read(entry).decode("utf-8"), allowed_links[rel], entry.filename)
                elif entry.is_dir() or entry.filename in allowed_zip_execs:
                    self.assertEqual(mode, 0o755, entry.filename)
                else:
                    self.assertEqual(mode, 0o644, entry.filename)
                    self.assertEqual(mode & 0o111, 0, entry.filename)

    def test_archive_hygiene_rejects_appledouble_macosx_and_bad_modes(self):
        for stage in ("archive-notarization-input", "archive-stapled-app"):
            cases = (
                ("macosx", {"extra_zip_entries": {stage: [("__MACOSX/._GitTurtle.app", stat.S_IFREG | 0o644, b"ad")]}}),
                ("inline-appledouble", {"extra_zip_entries": {stage: [("GitTurtle.app/Contents/._Info.plist", stat.S_IFREG | 0o644, b"ad")]}}),
                ("private-dir", {"override_zip_modes": {stage: {"GitTurtle.app/Contents/": stat.S_IFDIR | 0o700}}}),
                ("private-file", {"override_zip_modes": {stage: {"GitTurtle.app/Contents/Info.plist": stat.S_IFREG | 0o600}}}),
                ("private-symlink", {"override_zip_modes": {stage: {"GitTurtle.app/Contents/Frameworks/Sparkle.framework/Resources": stat.S_IFLNK | 0o700}}}),
                ("exec-resource", {"override_zip_modes": {stage: {"GitTurtle.app/Contents/Info.plist": stat.S_IFREG | 0o755}}}),
            )
            for label, behavior in cases:
                self.behavior = behavior
                with self.subTest(stage=stage, case=label), self.assertRaises(signing.SigningError):
                    self.run_sign()
                self.assert_cleanup()
                self.assert_failed_without_final()
                shutil.rmtree(self.args.output)

    def test_stray_executable_created_during_signing_or_stapling_is_refused(self):
        for stage in ("sign-app", "staple-ticket"):
            self.behavior = {"stray_exec_stage": stage}
            with self.subTest(stage=stage), self.assertRaisesRegex(signing.SigningError, "Unexpected executable"):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            shutil.rmtree(self.args.output)
        special_file = self.app / "Contents/Resources/special"
        special_file.write_bytes(b"data")
        special_file.chmod(0o2644)
        with self.assertRaisesRegex(signing.SigningError, "special mode bits"):
            signing.normalize_bundle_modes(self.app)
        special_file.unlink()
        dos_zip = self.root / "dos.zip"
        with zipfile.ZipFile(dos_zip, "w") as archive:
            info = zipfile.ZipInfo("GitTurtle.app/Contents/MacOS/gitturtle")
            info.create_system = 0
            info.external_attr = (stat.S_IFREG | 0o755) << 16
            archive.writestr(info, b"bin")
        with self.assertRaisesRegex(signing.SigningError, "Unix mode metadata"):
            signing.verify_archive_hygiene(dos_zip)
        with patch.object(signing, "MAX_ARCHIVE_BYTES", 1):
            with self.assertRaisesRegex(signing.SigningError, "size limit"):
                signing.verify_archive_hygiene(dos_zip)

    def test_dmg_layout_mismatch_disallowed_symlink_and_detach_cleanup(self):
        cases = (
            ("wrong-app-bytes", lambda m: (
                (m / "GitTurtle.app/Contents/MacOS/gitturtle").write_bytes(b"\xcf\xfa\xed\xfeTAMPERED"),
                (m / "GitTurtle.app/Contents/MacOS/gitturtle").chmod(0o755),
            )),
            ("disallowed-applications-symlink", lambda m: (
                (m / "Applications").unlink(),
                os.symlink("/tmp/other", m / "Applications"),
            )),
            ("extra-root-symlink", lambda m: os.symlink("/etc/hosts", m / "Extra")),
            ("extra-root-file", lambda m: (m / "README.txt").write_text("no")),
            ("appledouble-root", lambda m: (m / "._GitTurtle.app").write_bytes(b"ad")),
            ("bad-mounted-mode", lambda m: (m / "GitTurtle.app/Contents/Info.plist").chmod(0o600)),
        )
        for label, mutator in cases:
            self.behavior = {"dmg_mount_mutator": mutator}
            with self.subTest(case=label), self.assertRaisesRegex(signing.SigningError, r"^DMG layout verification failed$"):
                self.run_sign()
            self.assertEqual(self.report()["failure"], "DMG layout verification failed")
            self.assertIn("detach-final-dmg", [call[0] for call in self.commands.calls])
            self.assert_cleanup()
            self.assert_failed_without_final()
            shutil.rmtree(self.args.output)

    def test_symlinked_tmpdir_still_passes_canonical_app_path_to_build_dmg(self):
        real_tmp = self.root / "real-tmp"
        real_tmp.mkdir()
        alias_tmp = self.root / "var-alias"
        alias_tmp.symlink_to(real_tmp, target_is_directory=True)
        real_td = tempfile.TemporaryDirectory
        seen_app = []

        def observe(label, argv, _private):
            if label == "build-dmg":
                seen_app.append(Path(argv[argv.index("--app") + 1]))

        self.behavior = {"observer": observe}
        with patch.object(tempfile, "TemporaryDirectory", side_effect=lambda *a, **kw: real_td(*a, dir=alias_tmp, **kw)):
            report = self.run_sign()
        self.assertEqual(report["status"], "signed-notarized-stapled")
        self.assertEqual(len(seen_app), 1)
        # Must pass build-dmg's strict no_symlink_components check (e.g. macOS /var -> /private/var).
        signing.dmg_builder.no_symlink_components(seen_app[0])

    def test_dmg_detach_force_fallback_and_total_detach_failure(self):
        # Busy regular detach falls back to -force and succeeds cleanly.
        self.behavior = {"failure": ["detach-final-dmg"]}
        report = self.run_sign()
        self.assertEqual(report["status"], "signed-notarized-stapled")
        self.assertEqual(report["dmg_detach_cleanup"], "passed")
        self.assertIn("detach-final-dmg-force", [call[0] for call in self.commands.calls])
        shutil.rmtree(self.args.output)

        # If both regular and -force detach fail, final outputs are withheld.
        real_mkdtemp = tempfile.mkdtemp
        self.behavior = {"failure": ["detach-final-dmg", "detach-final-dmg-force"]}
        with (
            patch.object(
                tempfile,
                "mkdtemp",
                side_effect=lambda suffix=None, prefix=None, dir=None: real_mkdtemp(
                    suffix=suffix, prefix=prefix, dir=self.root if dir is None else dir
                ),
            ),
            self.assertRaisesRegex(signing.SigningError, "DMG detach cleanup failed"),
        ):
            self.run_sign()
        self.assertEqual(self.report()["dmg_detach_cleanup"], "failed")
        self.assert_cleanup()
        self.assert_failed_without_final()

    def test_dmg_signature_and_notary_refusals_withhold_outputs_without_retry(self):
        for changes in (
            {"dmg_signature_changes": {"Timestamp": None}},
            {"dmg_signature_changes": {"Format": "app bundle"}},
            {"dmg_signature_changes": {"TeamIdentifier": "OTHERTEAMX"}},
            {"dmg_signature_changes": {"Identifier": "notarization-input"}},
            {"dmg_response": {"id": DMG_SUBMISSION, "status": "Invalid"},
             "dmg_log_changes": {"status": "Invalid", "statusCode": 4000}},
            {"dmg_log_changes": {"sha256": "0" * 64}},
            {"nonzero_response": "submit-dmg-notarization"},
        ):
            self.behavior = changes
            with self.subTest(changes=changes), self.assertRaises(signing.SigningError):
                self.run_sign()
            called = [call[0] for call in self.commands.calls]
            self.assertLessEqual(called.count("submit-dmg-notarization"), 1)
            self.assertNotIn("staple-dmg-ticket", called)
            self.assert_cleanup()
            self.assert_failed_without_final()
            shutil.rmtree(self.args.output)

    def test_invalid_dmg_background_and_python_refuse_before_commands(self):
        bad_bg = self.root / "bad.tiff"
        bad_bg.write_bytes(b"not-a-tiff")
        self.args.dmg_background = bad_bg
        with self.assertRaisesRegex(signing.SigningError, "DMG background TIFF"):
            self.run_sign()
        self.assertIsNone(self.commands)
        link_bg = self.root / "link.tiff"
        link_bg.symlink_to(self.background)
        self.args.dmg_background = link_bg
        with self.assertRaisesRegex(signing.SigningError, "DMG background TIFF"):
            self.run_sign()
        self.args.dmg_background = self.background
        self.args.dmg_python = self.root / "nonexistent-python3"
        with self.assertRaisesRegex(signing.SigningError, "DMG Python"):
            self.run_sign()
        self.assertIsNone(self.commands)

    def test_sparkle_allowlist_and_inner_component_signature_refusals(self):
        # Inner component wrong Team ID, missing runtime, or non-empty entitlements fail closed.
        for label, behavior in (
            ("wrong-team", {"component_signature_changes": {"Autoupdate": {"TeamIdentifier": "OTHERTEAMX"}}}),
            ("wrong-id", {"component_signature_changes": {"Autoupdate": {"Identifier": "Autoupdate-random"}}}),
            ("no-runtime", {"component_signature_changes": {"Sparkle.framework": {"CodeDirectory": "v=20500 flags=0x0(none)"}}}),
            ("nonempty-ent", {"component_entitlements": {"Updater.app": {"com.apple.security.cs.allow-jit": True}}}),
        ):
            self.behavior = behavior
            with self.subTest(case=label), self.assertRaises(signing.SigningError):
                self.run_sign()
            self.assert_cleanup()
            self.assert_failed_without_final()
            shutil.rmtree(self.args.output)
        self.behavior = {}
        self.commands = None

        # Unexpected nested binary / stripped XPCServices / extra symlink fail before any command.
        vb = self.app / "Contents/Frameworks/Sparkle.framework/Versions/B"
        evil_bin = vb / "evil"
        evil_bin.write_bytes(ARM64_MACHO + b"evil")
        evil_bin.chmod(0o755)
        with self.assertRaises(signing.SigningError):
            self.run_sign()
        self.assertIsNone(self.commands)
        evil_bin.unlink()

        xpc = vb / "XPCServices/Downloader.xpc"
        xpc.mkdir(parents=True)
        with self.assertRaises(signing.SigningError):
            self.run_sign()
        self.assertIsNone(self.commands)
        shutil.rmtree(vb / "XPCServices")

        stray_link = vb / "Resources/escape"
        os.symlink("/etc/passwd", stray_link)
        with self.assertRaises(signing.SigningError):
            self.run_sign()
        self.assertIsNone(self.commands)
        stray_link.unlink()

        shutil.rmtree(self.app / "Contents/Frameworks")
        with self.assertRaisesRegex(signing.SigningError, "Sparkle.framework"):
            self.run_sign()
        self.assertIsNone(self.commands)

    def test_content_snapshot_records_symlinks_without_following(self):
        snap = signing.content_snapshot(self.app)
        for rel, target in signing.macos_bundle.ALLOWED_SYMLINKS.items():
            self.assertEqual(snap[rel], ("symlink", target))


class LocalSubprocessTests(unittest.TestCase):
    def test_no_credentials_or_loader_environment_reaches_commands(self):
        report = {"commands": []}
        with patch.dict(os.environ, {"GITTURTLE_SIGNING_P12_PASSWORD": "secret", "DYLD_INSERT_LIBRARIES": "bad", "PYTHONPATH": "bad"}):
            command = signing.Commands(report)
            output, _ = command("environment-fixture", [sys.executable, "-I", "-c", "import os,json;print(json.dumps(dict(os.environ)))"])
        environment = json.loads(output)
        self.assertNotIn("GITTURTLE_SIGNING_P12_PASSWORD", environment)
        self.assertNotIn("DYLD_INSERT_LIBRARIES", environment)
        self.assertNotIn("PYTHONPATH", environment)

    def test_failure_output_and_arguments_are_not_logged(self):
        report = {"commands": []}
        command = signing.Commands(report)
        with self.assertRaises(signing.SigningError):
            command("failure-fixture", [sys.executable, "-I", "-c", "import sys;print('SECRET');sys.exit(4)"])
        self.assertNotIn("SECRET", json.dumps(report))
        self.assertEqual(report["commands"][0]["exit_code"], 4)
        self.assertNotIn("diagnostic_codes", report["commands"][0])

        diag_report = {"commands": []}
        diag_cmd = signing.Commands(diag_report)
        with self.assertRaises(signing.SigningError):
            diag_cmd(
                "sign-sparkle-autoupdate",
                [sys.executable, "-I", "-c", "import sys;sys.stderr.write('/private/secret/path: errSecInternalComponent\\n');sys.exit(1)"],
            )
        self.assertEqual(diag_report["commands"][0]["diagnostic_codes"], ["errSecInternalComponent"])
        self.assertNotIn("/private/secret/path", json.dumps(diag_report))

        secret_report = {"commands": []}
        secret_cmd = signing.Commands(secret_report)
        with self.assertRaises(signing.SigningError):
            secret_cmd(
                "import-signing-identity",
                [sys.executable, "-I", "-c", "import sys;sys.stderr.write('errSecInternalComponent SECRET-PW\\n');sys.exit(1)"],
            )
        self.assertNotIn("diagnostic_codes", secret_report["commands"][0])
        self.assertNotIn("SECRET-PW", json.dumps(secret_report))

    def test_oversized_and_timed_out_commands_are_stopped(self):
        for source, timeout in (("import sys;sys.stdout.write('x'*3000000)", 5),
                                ("import time;time.sleep(10)", 0.15)):
            report = {"commands": []}
            command = signing.Commands(report)
            with self.subTest(source=source), self.assertRaises(signing.SigningError):
                command("bounded-fixture", [sys.executable, "-I", "-c", source], timeout)
            self.assertEqual(report["commands"][0]["status"], "failed")
            self.assertLess(report["commands"][0]["elapsed_seconds"], 5)

    def test_duplicate_identity_keys_are_rejected(self):
        with self.assertRaises(signing.SigningError):
            signing.read_json(b'{"application":"Other","application":"GitTurtle"}', "identity")

    def test_sigterm_stops_a_real_child_and_restores_signal_handler(self):
        source = f"""
import importlib.util, json, sys
spec = importlib.util.spec_from_file_location('signing', {str(SCRIPT)!r})
signing = importlib.util.module_from_spec(spec)
spec.loader.exec_module(signing)
report = {{'commands': []}}
try:
    with signing.cancellation_handler():
        signing.Commands(report)('cancel-fixture', [sys.executable, '-I', '-c',
            'import os,signal,time;os.kill(os.getppid(),signal.SIGTERM);time.sleep(20)'])
except signing.Cancelled:
    print(json.dumps(report))
else:
    raise SystemExit(2)
"""
        result = subprocess.run([sys.executable, "-I", "-c", source], capture_output=True, check=True, timeout=5)
        report = json.loads(result.stdout)
        self.assertEqual(report["commands"][0]["status"], "failed")
        self.assertLess(report["commands"][0]["elapsed_seconds"], 5)


if __name__ == "__main__":
    unittest.main()
