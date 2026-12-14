"""Simulated release transport and fabricated package fixtures; no public writes,
Apple service calls, actual executable launches or native evidence are produced.
"""
from __future__ import annotations

import copy
import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shutil
import stat
import sys
import tarfile
import tempfile
import types
import unittest
from unittest.mock import patch
import urllib.error
import zipfile

ROOT = Path(__file__).resolve().parents[3]
spec = importlib.util.spec_from_file_location("release_workflow_tests", ROOT / "scripts/release/workflow.py")
release = importlib.util.module_from_spec(spec)
sys.modules[spec.name] = release
spec.loader.exec_module(release)
github = release.github
MAC, LINUX_X86, LINUX_ARM, LINUX_TARGETS = release.MAC, release.LINUX_X86, release.LINUX_ARM, release.LINUX_TARGETS
SHA = "a" * 40
TAG = "b" * 40
LOCK = "c" * 64
REQUIRED = ["Quality gate", "Rust formatting",
            "Rust build · macos-15",
            "Rust tests · macos-15 · 1/4", "Rust tests · macos-15 · 2/4",
            "Rust tests · macos-15 · 3/4", "Rust tests · macos-15 · 4/4",
            "Rust build · ubuntu-24.04",
            "Rust tests · ubuntu-24.04 · 1/4", "Rust tests · ubuntu-24.04 · 2/4",
            "Rust tests · ubuntu-24.04 · 3/4", "Rust tests · ubuntu-24.04 · 4/4",
            "Rust Clippy · macos-15", "Rust Clippy · ubuntu-24.04",
            "Rust release · macos-26", "Rust release · ubuntu-24.04", "Rust release · ubuntu-24.04-arm"]
ARM_RELEASE_JOB = "Rust release · ubuntu-24.04-arm"


def context(platforms=LINUX_TARGETS, signed=False, *, build_number=1, sign_updates=False, release_summary=None):
    value = {"format": 1, "identity": {"tag": "v0.1.0", "version": "0.1.0", "commit": SHA,
        "tag_object": TAG, "platforms": sorted(platforms), "cargo_lock_sha256": LOCK},
        "build_number": build_number,
        "macos_signing": "notarized" if signed else "ad-hoc",
        "signing_identity": {"certificate_sha1": "D" * 40, "team_id": "EXAMPLE123" + "4"} if signed else None,
        "sign_updates": sign_updates,
        "run_id": 123, "run_attempt": 1, "quality": {"run_id": 45, "run_attempt": 1,
        "url": f"https://github.com/{github.REPOSITORY}/actions/runs/45", "required_jobs": sorted(REQUIRED)}}
    if sign_updates:
        value["release_summary"] = release_summary if release_summary is not None else "Initial signed release."
    value["approval_sha256"] = hashlib.sha256(github.canonical(release.approval_context(value))).hexdigest()
    return value


def environment(ctx):
    return {"GITHUB_REPOSITORY": github.REPOSITORY, "GITHUB_EVENT_NAME": "workflow_dispatch",
            "GITHUB_REF": "refs/heads/main", "GITHUB_SHA": SHA, "GITHUB_WORKFLOW_SHA": SHA,
            "GITHUB_WORKFLOW_REF": github.REPOSITORY + "/.github/workflows/release.yml@refs/heads/main",
            "GITHUB_RUN_ID": "123", "GITHUB_RUN_ATTEMPT": "1", "RELEASE_CONTEXT": json.dumps(ctx)}


class FakeGitHub:
    """The state machine uses real request/response boundaries with an in-memory
    remote. No fake success replaces a required real hosted/package attestation.
    """
    def __init__(self):
        self.releases = []
        self.assets = []
        self.contents = {}
        self.calls = []
        self.downloads = []
        self.main = SHA
        self.tag = TAG
        self.peeled = SHA
        self.quality = {"head_sha": SHA, "head_branch": "main", "event": "push",
            "path": ".github/workflows/quality.yml", "repository": {"full_name": github.REPOSITORY},
            "head_repository": {"full_name": github.REPOSITORY}, "status": "completed",
            "conclusion": "success", "run_attempt": 1}
        self.jobs = [{"name": name, "head_sha": SHA, "status": "completed", "conclusion": "success"}
                     for name in REQUIRED]
        self.fail = None

    def request(self, method, route, value=None):
        self.calls.append((method, route, copy.deepcopy(value)))
        if self.fail == "create" and method == "POST":
            raise github.Error("Simulated ambiguous create")
        if method == "GET":
            if route.endswith("/git/ref/heads/main"):
                return {"object": {"type": "commit", "sha": self.main}}
            if "/git/ref/tags/" in route:
                return {"object": {"type": "tag", "sha": self.tag}}
            if "/git/tags/" in route:
                return {"sha": self.tag, "object": {"type": "commit", "sha": self.peeled}}
            if route.endswith("/actions/runs/45"):
                return copy.deepcopy(self.quality)
            if route.endswith("/releases/99"):
                return copy.deepcopy(self.releases[0])
        if method == "POST" and route.endswith("/releases"):
            result = {**value, "id": 99}
            self.releases.append(result)
            return copy.deepcopy(result)
        if method == "PATCH":
            self.releases[0].update(value)
            if self.fail == "publish":
                raise github.Error("Simulated lost publication reply")
            return copy.deepcopy(self.releases[0])
        raise AssertionError((method, route))

    def pages(self, route, key=None):
        self.calls.append(("LIST", route, key))
        if "/jobs" in route:
            return copy.deepcopy(self.jobs)
        return copy.deepcopy(self.assets if route.endswith("/assets") else self.releases)

    def upload(self, release_id, path):
        self.calls.append(("UPLOAD", path.name, release_id))
        if self.fail == "upload":
            raise github.Error("Simulated uncertain upload")
        item = {"name": path.name, "id": len(self.assets) + 1, "size": path.stat().st_size, "state": "uploaded"}
        self.assets.append(item)
        self.contents[item["id"]] = path.read_bytes()
        return copy.deepcopy(item)

    def download_digest(self, item):
        self.downloads.append((item["id"], item["name"]))
        return hashlib.sha256(self.contents[item["id"]]).hexdigest()


class Fixture(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="gitturtle-release-fixture-")
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.ctx = context()
        self.inputs = self.root / "inputs"
        self.inputs.mkdir()
        self.build_index = 0
        self._deb_fixtures = {}
        self._deb_fixtures_by_name = {}

    def _register_deb_fixture(self, deb_path, *, target, version, binary):
        meta = {"target": target, "version": version, "binary": binary}
        self._deb_fixtures[Path(deb_path).resolve()] = meta
        self._deb_fixtures_by_name[Path(deb_path).name] = meta

    def _deb_fixture_for(self, deb_path):
        resolved = Path(deb_path).resolve()
        if resolved in self._deb_fixtures:
            return self._deb_fixtures[resolved]
        if Path(deb_path).name in self._deb_fixtures_by_name:
            return self._deb_fixtures_by_name[Path(deb_path).name]
        raise AssertionError(f"Unexpected unregistered fabricated .deb path: {deb_path}")

    @staticmethod
    def fake_deb_info(
        target,
        version,
        *,
        package="gitturtle",
        homepage="https://gitturtle.com",
        depends="libc6 (>= 2.39), libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libvulkan1, libegl1, git, hicolor-icon-theme",
        recommends="libdav1d7, curl, mesa-vulkan-drivers, libwayland-cursor0, gnome-keyring | kwallet6 | keepassxc, xdg-desktop-portal, xdg-utils, libglib2.0-0t64 | libglib2.0-0, fontconfig, openssh-client",
        extra_lines=(),
    ):
        arch = release.DEB_ARCHS[target]
        lines = [
            " new Debian package, version 2.0.",
            " size 12345 bytes: control archive=512 bytes.",
            "     420 bytes,    12 lines      control",
        ]
        if package is not None:
            lines.append(f" Package: {package}")
        if version is not None:
            lines.append(f" Version: {version}")
        lines.extend([
            " Section: vcs",
            " Priority: optional",
            f" Architecture: {arch}",
            " Installed-Size: 64",
            " Maintainer: GitTurtle Contributors <gitturtle@users.noreply.github.com>",
        ])
        if homepage is not None:
            lines.append(f" Homepage: {homepage}")
        if depends is not None:
            lines.append(f" Depends: {depends}")
        if recommends is not None:
            lines.append(f" Recommends: {recommends}")
        lines.extend(extra_lines)
        lines.extend([
            " Description: Fast native Git client for history inspection and everyday Git work",
            "  GitTurtle is a fast native Rust/GPUI Git client built for clear history",
            "  inspection, diff review, and everyday repository work.",
        ])
        return "\n".join(lines) + "\n"

    @staticmethod
    def fake_deb_contents(
        binary_size,
        *,
        omit_paths=(),
        extra_entries=(),
        dir_mode="drwxr-xr-x",
        owner="root/root",
        binary_mode="-rwxr-xr-x",
        doc_mode="-rw-r--r--",
    ):
        ts = "2026-12-10 07:51"
        dirs = [
            "./",
            "./usr/",
            "./usr/bin/",
            "./usr/share/",
            "./usr/share/applications/",
            "./usr/share/doc/",
            "./usr/share/doc/gitturtle/",
            "./usr/share/doc/gitturtle/licenses/",
            "./usr/share/icons/",
            "./usr/share/icons/hicolor/",
            *(f"./usr/share/icons/hicolor/{size}x{size}/" for size in (16, 24, 32, 48, 64, 128, 256, 512)),
            *(f"./usr/share/icons/hicolor/{size}x{size}/apps/" for size in (16, 24, 32, 48, 64, 128, 256, 512)),
            "./usr/share/metainfo/",
        ]
        files = [
            ("./usr/bin/gitturtle", binary_mode, binary_size),
            ("./usr/share/applications/com.gitturtle.GitTurtle.desktop", doc_mode, 320),
            ("./usr/share/doc/gitturtle/README.md", doc_mode, 128),
            ("./usr/share/doc/gitturtle/copyright", doc_mode, 64),
            ("./usr/share/doc/gitturtle/licenses/LICENSE", doc_mode, 64),
            ("./usr/share/doc/gitturtle/licenses/THIRD_PARTY_NOTICES.md", doc_mode, 128),
            ("./usr/share/doc/gitturtle/licenses/dependencies.json", doc_mode, 256),
            *(
                (f"./usr/share/icons/hicolor/{size}x{size}/apps/com.gitturtle.GitTurtle.png", doc_mode, 64)
                for size in (16, 24, 32, 48, 64, 128, 256, 512)
            ),
            ("./usr/share/metainfo/com.gitturtle.GitTurtle.metainfo.xml", doc_mode, 512),
        ]
        omitted = set(omit_paths)
        entries = [f"{dir_mode} {owner}         0 {ts} {path}" for path in dirs if path not in omitted]
        for path, mode, size in files:
            if path not in omitted:
                entries.append(f"{mode} {owner} {size:9d} {ts} {path}")
        entries.extend(extra_entries)
        return "\n".join(entries) + "\n"

    @staticmethod
    def valid_desktop_entry():
        return (
            "[Desktop Entry]\n"
            "Type=Application\n"
            "Name=GitTurtle\n"
            "Comment=Browse Git history and manage local repositories\n"
            "Exec=gitturtle %f\n"
            "Icon=com.gitturtle.GitTurtle\n"
            "Terminal=false\n"
            "Categories=Development;RevisionControl;\n"
            "Keywords=Git;VersionControl;VCS;Repository;Commit;Diff;Branch;PR;Merge;\n"
            "SingleMainWindow=true\n"
            "StartupWMClass=com.gitturtle.GitTurtle\n"
        )

    def _run_fake_deb_tool(self, argv):
        tool = Path(argv[0]).name
        if tool == "dpkg-deb":
            flag, deb_path = argv[1], Path(argv[2])
            meta = self._deb_fixture_for(deb_path)
            if flag == "-I":
                return 0, self.fake_deb_info(meta["target"], meta["version"])
            if flag == "-c":
                return 0, self.fake_deb_contents(len(meta["binary"]))
            if flag == "-x":
                dest = Path(argv[3])
                bin_path = dest / "usr/bin/gitturtle"
                bin_path.parent.mkdir(parents=True, exist_ok=True)
                bin_path.write_bytes(meta["binary"])
                bin_path.chmod(0o755)
                desktop_path = dest / "usr/share/applications/com.gitturtle.GitTurtle.desktop"
                desktop_path.parent.mkdir(parents=True, exist_ok=True)
                desktop_path.write_text(self.valid_desktop_entry(), encoding="utf-8")
                desktop_path.chmod(0o644)
                return 0, ""
        if tool == "desktop-file-validate":
            return 0, ""
        raise AssertionError(f"Unexpected deb tool invocation: {argv}")

    def executable(self, target):
        if target in LINUX_TARGETS:
            machine = release.package_id.ELF_MACHINES[target].to_bytes(2, "little")
            return b"\x7fELF\x02\x01" + b"\0" * 12 + machine + b"\0" * 12
        return bytes.fromhex("cffaedfe0c000001") + b"\0" * 24

    def archive(self, directory, target, *, name=None, executable=None, gaps=False, signing=None, build_number=1):
        """Write one fabricated archive, its checksum and its manifest into directory."""
        linux = target in LINUX_TARGETS
        self.build_index += 1
        tree = self.root / ("tree" + str(self.build_index))
        tree.mkdir()
        suffix = ".tar.gz" if linux else ".zip"
        name = name or f"GitTurtle-0.1.0-{SHA[:12]}-{release.packages.TARGETS[target]}-release{suffix}"
        root = tree / (name.removesuffix(suffix) if linux else "GitTurtle.app")
        root.mkdir()
        binary = root / ("bin/gitturtle" if linux else "Contents/MacOS/gitturtle")
        binary.parent.mkdir(parents=True)
        binary.write_bytes(executable or self.executable(target))
        binary.chmod(0o755)
        licenses = root / ("licenses" if linux else "Contents/Resources/licenses")
        licenses.mkdir(parents=True)
        (licenses / "LICENSE").write_text("Fabricated test license\n")
        (licenses / "THIRD_PARTY_NOTICES.md").write_text("Fixture full notices\n")
        (licenses / "dependency.txt").write_text("Entire fixture dependency notice\n")
        inventory = {"target": target, "cargo_lock_sha256": LOCK, "review_required": ["missing-1"] if gaps else [],
            "dependencies": [{"name": "fixture", "version": "1", "notices": [{"path": "dependency.txt",
                "sha256": release.package_id.digest(licenses / "dependency.txt")}]}]}
        release.write_json(licenses / "dependencies.json", inventory)
        if gaps:
            (licenses / "REVIEW_REQUIRED.md").write_text("Fixture gap\n")
        package = {"format": 2, "application": "GitTurtle", "bundle_id": "com.gitturtle.GitTurtle", "target": target,
            "packaged_from_revision": SHA, "packaging_tree_status": "clean", "release_built_by_packager": False,
            "binary_sha256": release.package_id.digest(binary), "input_binary_sha256": release.package_id.digest(binary),
            "compiled_identity": {"application": "GitTurtle", "source_revision": SHA, "version": "0.1.0",
                "build": build_number, "target": target, "profile": "release", "source_tree": "clean", "rustc": "rustc fixture",
                "build_unix_seconds": "1"}, "cargo_lock_sha256": LOCK,
            "license_inventory_sha256": release.package_id.digest(licenses / "dependencies.json"),
            "license_review_required": inventory["review_required"], "distribution": "complete-notices",
            "signing": signing or ("unsigned" if linux else "ad-hoc")}
        info = (root if linux else tree) / "build-info.json"
        release.write_json(info, package)
        archive = directory / name
        if linux:
            with tarfile.open(archive, "w:gz") as stream:
                stream.add(root, arcname=root.name)
        else:
            for path in (root, *sorted(root.rglob("*"))):
                path.chmod(0o755 if (path.is_dir() or path == binary) else 0o644)
            info.chmod(0o644)
            with zipfile.ZipFile(archive, "w") as stream:
                for path in sorted(tree.rglob("*")):
                    entry = zipfile.ZipInfo.from_file(path, path.relative_to(tree).as_posix())
                    entry.create_system = 3
                    if path.is_dir():
                        stream.writestr(entry, b"")
                    else:
                        stream.writestr(entry, path.read_bytes())
        release.write_json(Path(str(archive) + ".manifest.json"), release.package_id.archive_manifest(archive, info))
        Path(str(archive) + ".sha256").write_text(f"{release.package_id.digest(archive)}  {name}\n")
        return archive, package, binary

    def package(self, target=LINUX_X86, *, ctx=None, name=None, gaps=False, signing=None):
        ctx = ctx or self.ctx
        signed = signing == "developer-id-notarized"
        directory = self.inputs / (("release-signed-" if signed else "release-package-") + target + "-123-1")
        directory.mkdir()
        archive, package, binary = self.archive(
            directory, target, name=name, gaps=gaps, signing=signing, build_number=ctx.get("build_number", 1),
        )
        expected = release.expected_package(directory, ctx, target)
        receipt = {"format": 1, "context": ctx, "expected": expected,
            "producer": "signed-release-build" if signed else "fresh-release-build", "platform_checks": "passed",
            "native_interaction": "fixture-only", "signing": package["signing"]}
        if target in LINUX_TARGETS:
            deb_name = release.deb_name(ctx, target)
            deb_path = directory / deb_name
            binary_bytes = binary.read_bytes()
            deb_path.write_bytes(
                f"!<arch>\ndebian-binary   \n# fabricated deb {target} {ctx['identity']['version']}\n".encode()
                + binary_bytes
            )
            info_path = binary.parents[1] / "build-info.json"
            deb_manifest = Path(str(deb_path) + ".manifest.json")
            release.write_json(deb_manifest, release.package_id.archive_manifest(deb_path, info_path))
            deb_rec = github.file_record(deb_path)
            Path(str(deb_path) + ".sha256").write_text(f"{deb_rec['sha256']}  {deb_name}\n")
            receipt["deb"] = {
                "archive": deb_name,
                "archive_sha256": deb_rec["sha256"],
                "manifest_sha256": release.package_id.digest(deb_manifest),
                "bytes": deb_rec["bytes"],
            }
            self._register_deb_fixture(
                deb_path, target=target, version=ctx["identity"]["version"], binary=binary_bytes,
            )
        if signed:
            dmg_name = release.notarized_dmg_name(ctx)
            dmg_path = directory / dmg_name
            dmg_path.write_bytes(b"FABRICATED-NOTARIZED-ULFO-DMG")
            info_path = self.root / f"tree{self.build_index}/build-info.json"
            dmg_manifest = Path(str(dmg_path) + ".manifest.json")
            release.write_json(dmg_manifest, release.package_id.archive_manifest(dmg_path, info_path))
            dmg_rec = github.file_record(dmg_path)
            Path(str(dmg_path) + ".sha256").write_text(f"{dmg_rec['sha256']}  {dmg_name}\n")
            report = self.signing_report(ctx, package, dmg_record=dmg_rec)
            report["release_archive"] = github.file_record(archive)
            report["release_dmg"] = dmg_rec
            release.write_json(directory / "signing-result.json", report)
            receipt["dmg"] = {"archive": dmg_name, "archive_sha256": dmg_rec["sha256"],
                              "manifest_sha256": release.package_id.digest(dmg_manifest),
                              "bytes": dmg_rec["bytes"]}
            receipt["signing_report_sha256"] = release.package_id.digest(directory / "signing-result.json")
        release.write_json(directory / "receipt.json", receipt)
        return directory, package, binary

    def linux(self, **fault):
        """Both archives of a Linux release; a requested fault goes into the x86-64 one."""
        self.package(LINUX_ARM)
        return self.package(LINUX_X86, **fault)

    def fresh_inputs(self, name):
        self.inputs = self.root / ("inputs-" + name)
        self.inputs.mkdir()

    def signing_report(self, ctx, package, *, dmg_record=None):
        executable = package["binary_sha256"]
        keys = ("application", "source_revision", "version", "build", "target", "source_tree", "profile")
        dmg_rec = dmg_record or {
            "name": release.notarized_dmg_name(ctx),
            "sha256": "9" * 64,
            "bytes": 128,
        }
        components = [
            {"path": rel, "identifier": expected_id, "team_id": ctx["signing_identity"]["team_id"],
             "hardened_runtime": True, "entitlements": {}, "secure_timestamp": True}
            for _step, rel, expected_id, _explicit in release.macos_bundle.INSIDE_OUT_SIGNING_PLAN
        ]
        return {"schema_version": 1, "status": "signed-notarized-stapled", "source_revision": SHA,
            "version": "0.1.0", "build_number": ctx["build_number"], "target": MAC, "staple_validation": "passed",
            "dmg_staple_validation": "passed", "dmg_format": "ULFO", "dmg_app_matches_zip": True,
            "dmg_detach_cleanup": "passed",
            "dmg_background_sha256": release.package_id.digest(ROOT / "assets/dmg/background.tiff"),
            "credential_workspace_cleanup": "passed",
            "keychain_cleanup": {"status": "passed"}, "compiled_identity": {k: package["compiled_identity"][k] for k in keys},
            "signature": {"type": "Developer ID Application", **ctx["signing_identity"], "hardened_runtime": True,
                          "secure_timestamp": True, "entitlements": {}, "components": components},
            "dmg_signature": {"type": "Developer ID Application", **ctx["signing_identity"], "secure_timestamp": True},
            "pre_sign_executable_sha256": executable, "signed_executable_sha256": executable,
            "post_staple_executable_sha256": executable, "submitted_archive_sha256": "e" * 64,
            "submitted_dmg_sha256": "d" * 64, "final_dmg": dmg_rec,
            "notarization": {"id": "f" * 32, "status": "Accepted", "log": {"job_id": "f" * 32,
                "status": "Accepted", "status_code": 0, "sha256": "e" * 64, "issue_counts": {"error": 0}}},
            "dmg_notarization": {"id": "8" * 32, "status": "Accepted", "log": {"job_id": "8" * 32,
                "status": "Accepted", "status_code": 0, "sha256": "d" * 64, "issue_counts": {"error": 0}}}}

    def assemble(self, ctx=None, name="assembled"):
        output = self.root / name
        orig_run = release.packages.run

        def run_with_deb(command, **kwargs):
            argv = [str(item) for item in command]
            if Path(argv[0]).name in ("dpkg-deb", "desktop-file-validate"):
                return self._run_fake_deb_tool(argv)
            return orig_run(command, **kwargs)

        with patch.object(release, "local_identity"), \
                patch.object(release.packages, "run", side_effect=run_with_deb):
            release.assemble(types.SimpleNamespace(directory=self.inputs, output=output), ctx or self.ctx)
        return output

    def mutate_receipt(self, directory, mutate):
        path = directory / "receipt.json"
        value = json.loads(path.read_text())
        mutate(value)
        path.write_bytes(github.canonical(value))


class Packages(Fixture):
    def test_linux_archive_assembly_verifies_actual_bytes_without_executing_them(self):
        directory, package, binary = self.linux()
        with patch.object(release.package_id, "probe", side_effect=AssertionError("cross-platform assembly executed a binary")):
            output = self.assemble()
        value = json.loads((output / "release-manifest.json").read_bytes())
        self.assertEqual(value["context"], self.ctx)
        self.assertEqual(value["platforms"][0]["signing"], "unsigned")
        notes = (output / "RELEASE_NOTES.md").read_text()
        sums = (output / "SHA256SUMS").read_text()
        self.assertIn("complete target-specific license", notes)
        for item in value["platforms"]:
            deb_name = release.deb_name(self.ctx, item["target"])
            self.assertEqual(item["deb"]["archive"], deb_name)
            self.assertIn(f"- `{deb_name}` — `{item['target']}`, unsigned (Debian/Ubuntu package).", notes)
            self.assertIn(f"- `{item['expected']['archive']}` — `{item['target']}`, unsigned (application archive).", notes)
            self.assertLess(notes.index(deb_name), notes.index(item["expected"]["archive"]))
            for suffix in ("", ".sha256", ".manifest.json"):
                self.assertTrue((output / (deb_name + suffix)).is_file(), deb_name + suffix)
            self.assertIn(f"{release.package_id.digest(output / deb_name)}  {deb_name}\n", sums)
        for item in value["assets"]:
            self.assertEqual(github.file_record(output / item["name"]), item)

    def test_deb_filename_determinism_and_release_path_alignment(self):
        spec_check = importlib.util.spec_from_file_location("website_check_for_deb", ROOT / "website/check.py")
        website_check = importlib.util.module_from_spec(spec_check)
        spec_check.loader.exec_module(website_check)
        ctx = context(release.PLATFORMS["linux"])
        self.assertEqual(release.deb_name(ctx, LINUX_X86), f"GitTurtle-0.1.0-{SHA[:12]}-linux-amd64.deb")
        self.assertEqual(release.deb_name(ctx, LINUX_ARM), f"GitTurtle-0.1.0-{SHA[:12]}-linux-arm64.deb")
        for target in LINUX_TARGETS:
            name = release.deb_name(ctx, target)
            url_path = f"/FernandoX7/GitTurtle/releases/download/{ctx['identity']['tag']}/{name}"
            self.assertRegex(url_path, website_check.RELEASE_PATH_RE)
        with self.assertRaisesRegex(github.Error, "Unsupported Linux target"):
            release.deb_name(ctx, MAC)
        bad_ctx = copy.deepcopy(ctx)
        bad_ctx["identity"]["version"] = "0.1.0+dirty"
        with self.assertRaisesRegex(github.Error, "Invalid Linux .deb package filename"):
            release.deb_name(bad_ctx, LINUX_X86)

    def test_one_linux_archive_without_the_other_fails_assembly(self):
        self.ctx = context(release.PLATFORMS["linux"])
        for present in LINUX_TARGETS:
            with self.subTest(present=present):
                self.fresh_inputs(present)
                self.package(present)
                with self.assertRaises(FileNotFoundError):
                    self.assemble(name="assembled-" + present)
                self.assertFalse((self.root / ("assembled-" + present) / "release-manifest.json").exists())

    def test_archive_that_no_selection_promised_fails_assembly(self):
        for selection, extra in (("linux", MAC), ("macos", LINUX_ARM), ("macos", LINUX_X86)):
            with self.subTest(selection=selection, extra=extra):
                self.ctx = context(release.PLATFORMS[selection])
                self.fresh_inputs(selection + "-" + extra)
                for target in (*release.PLATFORMS[selection], extra):
                    self.package(target)
                output = "assembled-" + selection + "-" + extra
                with self.assertRaisesRegex(github.Error, "Unexpected platform artifacts"):
                    self.assemble(name=output)
                self.assertFalse((self.root / output / "release-manifest.json").exists())

    def test_linux_package_under_another_or_no_targets_name_is_refused(self):
        # One archive must never stand in for the other: its name is all that
        # tells the two Linux downloads apart.
        arm, x86 = (f"GitTurtle-0.1.0-{SHA[:12]}-linux-{machine}-release.tar.gz" for machine in ("aarch64", "x86_64"))
        undeclared = f"GitTurtle-0.1.0-{SHA[:12]}-linux-riscv64-release.tar.gz"
        for case, names in (("x86-64 under the AArch64 name", {LINUX_ARM: arm, LINUX_X86: arm}),
                            ("both names swapped", {LINUX_ARM: x86, LINUX_X86: arm}),
                            ("an undeclared label", {LINUX_ARM: arm, LINUX_X86: undeclared})):
            with self.subTest(case=case):
                self.fresh_inputs(case.replace(" ", "-"))
                for target, name in names.items():
                    self.package(target, name=name)
                output = "assembled-" + case.replace(" ", "-")
                with self.assertRaisesRegex(github.Error, "not named for its target"):
                    self.assemble(name=output)
                self.assertFalse((self.root / output / "release-manifest.json").exists())

    def test_two_packages_with_one_asset_name_are_refused_not_overwritten(self):
        # Reachable only if two targets ever derive one name: here, one shared label.
        with patch.dict(release.packages.TARGETS, {LINUX_ARM: release.packages.TARGETS[LINUX_X86]}):
            self.linux()
            with self.assertRaisesRegex(github.Error, "same release asset name"):
                self.assemble()
        self.assertFalse((self.root / "assembled" / "release-manifest.json").exists())

    def test_notarized_archive_keeps_the_signing_name_but_never_another_targets(self):
        self.ctx = context((MAC,), signed=True)
        self.package(MAC, signing="developer-id-notarized", name=f"GitTurtle-0.1.0-{MAC}-{SHA[:12]}-notarized.zip")
        self.assertTrue((self.assemble() / f"GitTurtle-0.1.0-{MAC}-{SHA[:12]}-notarized.zip").is_file())
        self.fresh_inputs("linux-name")
        self.package(MAC, signing="developer-id-notarized", name=f"GitTurtle-0.1.0-{SHA[:12]}-linux-aarch64-release.tar.gz")
        with self.assertRaisesRegex(github.Error, "not named for its target"):
            self.assemble(name="assembled-linux-name")

    def test_missing_promised_macos_is_a_failure(self):
        self.ctx = context((*LINUX_TARGETS, MAC))
        self.linux()
        with self.assertRaises((OSError, github.Error)):
            self.assemble()

    def test_explicit_macos_ad_hoc_is_labelled_without_notarization_claim(self):
        self.ctx = context((MAC,))
        self.package(MAC)
        output = self.assemble()
        value = json.loads((output / "release-manifest.json").read_bytes())
        self.assertEqual(value["platforms"][0]["signing"], "ad-hoc")
        self.assertIn("not Developer ID signed or notarized", (output / "RELEASE_NOTES.md").read_text())

    def test_signed_fixture_requires_report_and_actual_final_manifest_digests(self):
        self.ctx = context((MAC,), signed=True)
        self.package(MAC, signing="developer-id-notarized")
        output = self.assemble()
        dmg_name = release.notarized_dmg_name(self.ctx)
        self.assertTrue((output / "macos-signing-result.json").is_file())
        for suffix in ("", ".sha256", ".manifest.json"):
            self.assertTrue((output / (dmg_name + suffix)).is_file(), dmg_name + suffix)
        manifest = json.loads((output / "release-manifest.json").read_bytes())
        self.assertEqual(manifest["platforms"][0]["signing"], "developer-id-notarized")
        self.assertEqual(manifest["platforms"][0]["dmg"]["archive"], dmg_name)
        notes = (output / "RELEASE_NOTES.md").read_text()
        self.assertIn(dmg_name, notes)
        self.assertLess(notes.index(dmg_name), notes.index(manifest["platforms"][0]["expected"]["archive"]))
        sums = (output / "SHA256SUMS").read_text()
        self.assertIn(f"{release.package_id.digest(output / dmg_name)}  {dmg_name}\n", sums)

    def test_assemble_rejects_missing_or_tampered_dmg_and_sidecars(self):
        cases = ("missing-dmg", "tampered-dmg", "bad-dmg-sha256", "tampered-dmg-manifest", "missing-receipt-dmg")
        for label in cases:
            with self.subTest(case=label):
                self.fresh_inputs(label)
                self.ctx = context((MAC,), signed=True)
                directory, _, _ = self.package(MAC, signing="developer-id-notarized")
                dmg_path = directory / release.notarized_dmg_name(self.ctx)
                if label == "missing-dmg":
                    dmg_path.unlink()
                elif label == "tampered-dmg":
                    dmg_path.write_bytes(b"TAMPERED-DMG-BYTES")
                elif label == "bad-dmg-sha256":
                    Path(str(dmg_path) + ".sha256").write_text(f"{'0' * 64}  {dmg_path.name}\n")
                elif label == "tampered-dmg-manifest":
                    m_path = Path(str(dmg_path) + ".manifest.json")
                    m_data = json.loads(m_path.read_text())
                    m_data["package"]["signing"] = "ad-hoc"
                    m_path.write_bytes(github.canonical(m_data))
                    self.mutate_receipt(directory, lambda r: r["dmg"].update(manifest_sha256=release.package_id.digest(m_path)))
                elif label == "missing-receipt-dmg":
                    self.mutate_receipt(directory, lambda r: r.pop("dmg"))
                with self.assertRaises((github.Error, release.package_id.PackageError, FileNotFoundError)):
                    self.assemble(name="assembled-" + label)
                self.assertFalse((self.root / ("assembled-" + label) / "release-manifest.json").exists())

    def test_assemble_rejects_missing_or_tampered_deb_and_sidecars(self):
        cases = (
            "missing-deb",
            "symlink-deb",
            "tampered-deb",
            "bad-deb-sha256",
            "tampered-deb-manifest-digest",
            "tampered-deb-manifest-body",
            "missing-receipt-deb",
            "wrong-receipt-deb-name",
            "bad-receipt-deb-bytes",
        )
        for label in cases:
            with self.subTest(case=label):
                self.fresh_inputs(label)
                self.ctx = context(release.PLATFORMS["linux"])
                directory, _, _ = self.linux()
                deb_path = directory / release.deb_name(self.ctx, LINUX_X86)
                if label == "missing-deb":
                    deb_path.unlink()
                elif label == "symlink-deb":
                    target = self.root / f"symlink-target-{label}.deb"
                    target.write_bytes(deb_path.read_bytes())
                    deb_path.unlink()
                    os.symlink(target, deb_path)
                elif label == "tampered-deb":
                    deb_path.write_bytes(b"TAMPERED-DEB-BYTES")
                elif label == "bad-deb-sha256":
                    Path(str(deb_path) + ".sha256").write_text(f"{'0' * 64}  {deb_path.name}\n")
                elif label == "tampered-deb-manifest-digest":
                    m_path = Path(str(deb_path) + ".manifest.json")
                    m_data = json.loads(m_path.read_text())
                    m_data["package"]["signing"] = "tampered"
                    m_path.write_bytes(github.canonical(m_data))
                elif label == "tampered-deb-manifest-body":
                    m_path = Path(str(deb_path) + ".manifest.json")
                    m_data = json.loads(m_path.read_text())
                    m_data["package"]["target"] = LINUX_ARM
                    m_path.write_bytes(github.canonical(m_data))
                    self.mutate_receipt(directory, lambda r: r["deb"].update(manifest_sha256=release.package_id.digest(m_path)))
                elif label == "missing-receipt-deb":
                    self.mutate_receipt(directory, lambda r: r.pop("deb"))
                elif label == "wrong-receipt-deb-name":
                    self.mutate_receipt(directory, lambda r: r["deb"].update(archive=release.deb_name(self.ctx, LINUX_ARM)))
                elif label == "bad-receipt-deb-bytes":
                    self.mutate_receipt(directory, lambda r: r["deb"].update(bytes=0))
                with self.assertRaises((github.Error, release.package_id.PackageError, FileNotFoundError)):
                    self.assemble(name="assembled-" + label)
                self.assertFalse((self.root / ("assembled-" + label) / "release-manifest.json").exists())

    def test_verify_deb_archive_refusal_cases(self):
        binary_bytes = self.executable(LINUX_X86)
        expected_sha = hashlib.sha256(binary_bytes).hexdigest()
        deb_path = self.root / "candidate.deb"
        deb_path.write_bytes(b"!<arch>\nfixture-deb\n")
        work_dir = self.root / "deb-work"
        work_dir.mkdir()

        def run_case(*, info_text=None, contents_text=None, extracted_binary=binary_bytes,
                     desktop_ok=True, validate_desktop=False, target=LINUX_X86, version="0.1.0",
                     path=deb_path):
            seen_flags = []

            def fake_run(command, **_kwargs):
                argv = [str(item) for item in command]
                tool = Path(argv[0]).name
                if tool == "dpkg-deb":
                    seen_flags.append(argv[1])
                    if argv[1] == "-I":
                        return 0, info_text if info_text is not None else self.fake_deb_info(LINUX_X86, "0.1.0")
                    if argv[1] == "-c":
                        return 0, contents_text if contents_text is not None else self.fake_deb_contents(len(binary_bytes))
                    if argv[1] == "-x":
                        dest = Path(argv[3])
                        (dest / "usr/bin").mkdir(parents=True, exist_ok=True)
                        (dest / "usr/bin/gitturtle").write_bytes(extracted_binary)
                        (dest / "usr/share/applications").mkdir(parents=True, exist_ok=True)
                        (dest / "usr/share/applications/com.gitturtle.GitTurtle.desktop").write_text(
                            self.valid_desktop_entry(), encoding="utf-8",
                        )
                        return 0, ""
                if tool == "desktop-file-validate":
                    if not desktop_ok:
                        raise release.packages.Error("desktop-file-validate failed (1): invalid desktop entry")
                    return 0, ""
                raise AssertionError(f"Unexpected command: {argv}")

            with patch.object(release.packages, "run", side_effect=fake_run):
                release.verify_deb_archive(
                    path,
                    target=target,
                    version=version,
                    expected_binary_sha256=expected_sha,
                    work_dir=work_dir,
                    validate_desktop=validate_desktop,
                )
            return seen_flags

        # Baseline passes (including libdav1d7 in Recommends).
        self.assertEqual(run_case(validate_desktop=True), ["-I", "-c", "-x"])

        with self.assertRaisesRegex(github.Error, "Unsupported Linux target"):
            run_case(target=MAC)
        with self.assertRaisesRegex(github.Error, "not a bounded regular file"):
            run_case(path=self.root / "missing.deb")

        info_cases = [
            ("wrong-arch", self.fake_deb_info(LINUX_ARM, "0.1.0"), "Architecture"),
            ("wrong-version", self.fake_deb_info(LINUX_X86, "0.1.9"), "Version"),
            ("wrong-package", self.fake_deb_info(LINUX_X86, "0.1.0", package="other"), "Package"),
            ("wrong-homepage", self.fake_deb_info(LINUX_X86, "0.1.0", homepage="https://example.invalid"), "Homepage"),
            ("duplicate-key", self.fake_deb_info(LINUX_X86, "0.1.0", extra_lines=(" Version: 0.1.0",)), "Duplicate Debian control field"),
            ("hard-libdav1d", self.fake_deb_info(LINUX_X86, "0.1.0", depends="libc6 (>= 2.39), libdav1d7"), "libdav1d"),
            ("missing-libc6", self.fake_deb_info(LINUX_X86, "0.1.0", depends="libgcc-s1, git"), "libc6"),
        ]
        for label, info_text, pattern in info_cases:
            with self.subTest(info_case=label), self.assertRaisesRegex(github.Error, pattern):
                run_case(info_text=info_text)

        contents_cases = [
            ("empty-contents", "", "no entries"),
            ("non-0755-dir", self.fake_deb_contents(len(binary_bytes), dir_mode="drwxrwxr-x"), "invalid mode or size"),
            ("non-root-owner", self.fake_deb_contents(len(binary_bytes), owner="runner/runner"), "root/root"),
            ("symlink-entry", self.fake_deb_contents(len(binary_bytes), extra_entries=(
                "lrwxrwxrwx root/root         0 2026-12-10 07:51 ./usr/bin/link -> /etc/passwd",)), "links"),
            ("hardlink-entry", self.fake_deb_contents(len(binary_bytes), extra_entries=(
                "hrwxr-xr-x root/root         0 2026-12-10 07:51 ./usr/bin/hard link to ./usr/bin/gitturtle",)), "links"),
            ("exec-doc", self.fake_deb_contents(len(binary_bytes), doc_mode="-rwxr-xr-x"), "mode 0644"),
            ("non-exec-binary", self.fake_deb_contents(len(binary_bytes), binary_mode="-rw-r--r--"), "mode 0755"),
            ("dotdot-path", self.fake_deb_contents(len(binary_bytes), extra_entries=(
                "-rw-r--r-- root/root         4 2026-12-10 07:51 ./usr/../evil",)), "Unsafe"),
            ("missing-license", self.fake_deb_contents(len(binary_bytes), omit_paths=("./usr/share/doc/gitturtle/licenses/LICENSE",)), "missing required payload files"),
            ("missing-icon", self.fake_deb_contents(len(binary_bytes), omit_paths=("./usr/share/icons/hicolor/128x128/apps/com.gitturtle.GitTurtle.png",)), "missing required payload files"),
        ]
        for label, contents_text, pattern in contents_cases:
            with self.subTest(contents_case=label), self.assertRaisesRegex(github.Error, pattern):
                run_case(contents_text=contents_text)

        # Over-bound entry count and byte size must fail BEFORE invoking dpkg-deb -x.
        seen_on_count = []
        with patch.object(release.packages, "MAX_ENTRIES", 5):
            def count_run(command, **_kwargs):
                argv = [str(item) for item in command]
                seen_on_count.append(argv[1])
                if argv[1] == "-I":
                    return 0, self.fake_deb_info(LINUX_X86, "0.1.0")
                if argv[1] == "-c":
                    return 0, self.fake_deb_contents(len(binary_bytes))
                raise AssertionError("dpkg-deb -x must not run when entry count exceeds bound")

            with patch.object(release.packages, "run", side_effect=count_run), \
                    self.assertRaisesRegex(github.Error, "entry count exceeds bound"):
                release.verify_deb_archive(
                    deb_path, target=LINUX_X86, version="0.1.0",
                    expected_binary_sha256=expected_sha, work_dir=work_dir, validate_desktop=False,
                )
            self.assertEqual(seen_on_count, ["-I", "-c"])

        seen_on_size = []
        with patch.object(release.packages, "MAX_TREE", 100):
            def size_run(command, **_kwargs):
                argv = [str(item) for item in command]
                seen_on_size.append(argv[1])
                if argv[1] == "-I":
                    return 0, self.fake_deb_info(LINUX_X86, "0.1.0")
                if argv[1] == "-c":
                    return 0, self.fake_deb_contents(len(binary_bytes))
                raise AssertionError("dpkg-deb -x must not run when payload size exceeds bound")

            with patch.object(release.packages, "run", side_effect=size_run), \
                    self.assertRaisesRegex(github.Error, "exceeds byte bound"):
                release.verify_deb_archive(
                    deb_path, target=LINUX_X86, version="0.1.0",
                    expected_binary_sha256=expected_sha, work_dir=work_dir, validate_desktop=False,
                )
            self.assertEqual(seen_on_size, ["-I", "-c"])

        # Binary SHA-256 mismatch and desktop-file-validate failure.
        with self.assertRaisesRegex(github.Error, "differs from verified tarball binary"):
            run_case(extracted_binary=binary_bytes + b"tampered")
        with self.assertRaisesRegex(release.packages.Error, "desktop-file-validate"):
            run_case(desktop_ok=False, validate_desktop=True)

    def test_incomplete_licenses_block_assembly(self):
        self.linux(gaps=True)
        with self.assertRaises(release.package_id.PackageError):
            self.assemble()

    def test_changed_archive_fails_even_if_the_outer_manifest_still_exists(self):
        directory, _, _ = self.linux()
        archive = next(directory.glob("*.tar.gz"))
        archive.write_bytes(archive.read_bytes() + b"changed")
        with self.assertRaises(release.package_id.PackageError):
            self.assemble()

    def test_mixed_source_receipt_is_refused(self):
        directory, _, _ = self.linux()
        self.mutate_receipt(directory, lambda value: value["expected"].update(revision="d" * 40))
        with self.assertRaises(github.Error):
            self.assemble()

    def test_wrong_run_receipt_is_refused(self):
        directory, _, _ = self.linux()
        self.mutate_receipt(directory, lambda value: value["context"].update(run_id=456))
        with self.assertRaises(github.Error):
            self.assemble()

    def test_pr_artifact_cannot_masquerade_as_release_producer(self):
        directory, _, _ = self.linux()
        self.mutate_receipt(directory, lambda value: value.update(producer="pull_request"))
        with self.assertRaises(github.Error):
            self.assemble()

    def test_unexpected_extra_asset_is_refused(self):
        directory, _, _ = self.linux()
        (directory / "unexpected.txt").write_text("No wildcard publication")
        with self.assertRaises(github.Error):
            self.assemble()

    def test_archive_name_cannot_escape_download_directory(self):
        directory, _, _ = self.linux()
        self.mutate_receipt(directory, lambda value: value["expected"].update(archive="../another.tar.gz"))
        with self.assertRaises(github.Error):
            self.assemble()

    def test_missing_platform_check_or_unsigned_fallback_is_refused(self):
        directory, _, _ = self.linux()
        self.mutate_receipt(directory, lambda value: value.update(platform_checks="skipped"))
        with self.assertRaises(github.Error):
            self.assemble()

    def test_unsafe_archive_entry_is_refused_before_publication(self):
        directory, _, _ = self.linux()
        archive = next(directory.glob("*.tar.gz"))
        with tarfile.open(archive, "w:gz") as output:
            item = tarfile.TarInfo("../escape")
            item.size = 1
            output.addfile(item, io.BytesIO(b"x"))
        value = json.loads((directory / "receipt.json").read_bytes())
        value["expected"]["archive_sha256"] = release.package_id.digest(archive)
        outer_path = Path(str(archive) + ".manifest.json")
        outer = json.loads(outer_path.read_bytes())
        outer.update(archive_sha256=value["expected"]["archive_sha256"], archive_bytes=archive.stat().st_size)
        outer_path.write_bytes(github.canonical(outer))
        value["expected"]["manifest_sha256"] = release.package_id.digest(outer_path)
        (directory / "receipt.json").write_bytes(github.canonical(value))
        Path(str(archive) + ".sha256").write_text(f"{outer['archive_sha256']}  {archive.name}\n")
        with self.assertRaises(release.package_id.PackageError):
            self.assemble()
        self.assertFalse((directory / "escape").exists())

    def test_notarization_failure_cleanup_identity_and_certificate_are_required(self):
        ctx = context((MAC,), signed=True)
        _, package, _ = self.package(MAC, ctx=ctx, signing="developer-id-notarized")
        report = self.signing_report(ctx, package)
        mutations = [lambda r: r.update(status="failed"), lambda r: r.update(staple_validation="failed"),
            lambda r: r.update(dmg_staple_validation="failed"),
            lambda r: r.update(dmg_format="UDZO"),
            lambda r: r.update(dmg_app_matches_zip=False),
            lambda r: r.update(dmg_detach_cleanup="failed"),
            lambda r: r.update(dmg_background_sha256="bad"),
            lambda r: r.update(submitted_dmg_sha256=r["submitted_archive_sha256"]),
            lambda r: (r["dmg_notarization"].update(id=r["notarization"]["id"]),
                       r["dmg_notarization"]["log"].update(job_id=r["notarization"]["id"])),
            lambda r: r.update(keychain_cleanup="not-a-dict"),
            lambda r: r.update(signature="not-a-dict"),
            lambda r: r["notarization"]["log"].update(issue_counts="not-a-dict"),
            lambda r: r.pop("final_dmg"),
            lambda r: r["dmg_notarization"].update(status="Rejected"),
            lambda r: r["dmg_notarization"]["log"].update(sha256="0" * 64),
            lambda r: r["dmg_signature"].update(certificate_sha1="0" * 40),
            lambda r: r["dmg_signature"].update(secure_timestamp=False),
            lambda r: r.update(credential_workspace_cleanup="failed"),
            lambda r: r["keychain_cleanup"].update(status="failed"),
            lambda r: r["notarization"].update(status="Rejected"),
            lambda r: r["notarization"]["log"].update(sha256="0" * 64),
            lambda r: r["signature"].update(certificate_sha1="0" * 40),
            lambda r: r["signature"].update(entitlements={"com.apple.security.get-task-allow": True}),
            lambda r: r["signature"].pop("components"),
            lambda r: r["signature"]["components"].pop(0),
            lambda r: r.update(build_number=2),
            lambda r: r.update(post_staple_executable_sha256="0" * 64)]
        for mutate in mutations:
            with self.subTest(mutation=mutations.index(mutate)):
                changed = copy.deepcopy(report)
                mutate(changed)
                with self.assertRaises(github.Error):
                    release.signing_report(changed, ctx, package)

    def _write_helper_zip(self, app, archive, *, binary, extra_entries=(), mode_overrides=None):
        overrides = mode_overrides or {}
        app.chmod(0o755)
        for path in sorted(app.rglob("*")):
            path.chmod(0o755 if (path.is_dir() or path == binary) else 0o644)
        with zipfile.ZipFile(archive, "w") as stream:
            for path in (app, *sorted(app.rglob("*"))):
                rel = "GitTurtle.app" if path == app else (Path("GitTurtle.app") / path.relative_to(app)).as_posix()
                entry = zipfile.ZipInfo.from_file(path, rel)
                entry.create_system = 3
                if entry.filename in overrides:
                    entry.external_attr = overrides[entry.filename] << 16
                if path.is_dir():
                    stream.writestr(entry, b"")
                else:
                    stream.writestr(entry, path.read_bytes())
            for name, raw_mode, data in extra_entries:
                entry = zipfile.ZipInfo(name)
                entry.create_system = 3
                entry.external_attr = raw_mode << 16
                stream.writestr(entry, data)

    @staticmethod
    def _simulate_ditto_native(calls, *, dmg_app=None, dmg_mutator=None, fail_detach=False, fail_codesign_mounted=False):
        def native(command, **kwargs):
            argv = [str(item) for item in command]
            calls.append(argv)
            if argv[0] == "/usr/bin/ditto":
                # Explicitly simulated native extraction for an already bounded
                # fabricated fixture; actual Apple signature/staple tests remain C4.
                root = Path(argv[4])
                with zipfile.ZipFile(argv[3]) as stream:
                    for item in stream.infolist():
                        path = root / item.filename
                        if item.is_dir():
                            path.mkdir(parents=True, exist_ok=True)
                        else:
                            path.parent.mkdir(parents=True, exist_ok=True)
                            path.write_bytes(stream.read(item))
                    for item in stream.infolist():
                        (root / item.filename).chmod(stat.S_IMODE(item.external_attr >> 16))
            elif argv[:2] == ["/usr/bin/hdiutil", "attach"]:
                mnt = Path(argv[argv.index("-mountpoint") + 1])
                source_app = dmg_app
                if source_app is not None:
                    shutil.copytree(source_app, mnt / "GitTurtle.app")
                    release.dmg_builder.normalize_app_modes(mnt / "GitTurtle.app")
                    os.symlink("/Applications", mnt / "Applications")
                    bg = mnt / ".background"
                    bg.mkdir(mode=0o755)
                    bg.chmod(0o755)
                    shutil.copyfile(ROOT / "assets/dmg/background.tiff", bg / "background.tiff")
                    (bg / "background.tiff").chmod(0o644)
                    (mnt / ".DS_Store").write_bytes(b"\x00\x00\x00\x01Bud1sim")
                    (mnt / ".DS_Store").chmod(0o644)
                    icon_src = source_app / "Contents/Resources/AppIcon.icns"
                    icon_bytes = icon_src.read_bytes() if icon_src.is_file() else b"fixture-icon"
                    (mnt / ".VolumeIcon.icns").write_bytes(icon_bytes)
                    (mnt / ".VolumeIcon.icns").chmod(0o644)
                    if dmg_mutator is not None:
                        dmg_mutator(mnt)
                return 0, "/dev/disk55\tGUID_partition_scheme\n/dev/disk55s1\tApple_HFS\t" + str(mnt) + "\n"
            elif argv[:2] == ["/usr/bin/hdiutil", "detach"]:
                if fail_detach:
                    return 1, "busy"
                return 0, ""
            elif argv[0] == "codesign" and fail_codesign_mounted and "mounted-final-dmg" in argv[-1]:
                raise release.packages.Error("simulated mounted codesign failure")
            return 0, "simulated"
        return native

    def test_finish_signing_preserves_signed_entries_and_hashes_the_repacked_archive(self):
        self.ctx = context((MAC,), signed=True)
        directory, original, binary = self.package(MAC, ctx=self.ctx)
        helper = self.root / "signing"
        helper.mkdir()
        app = binary.parents[2]
        (app / "Contents/Resources/AppIcon.icns").write_bytes(b"fixture-icns")
        signed_binary = binary.read_bytes() + b"simulated signature"
        binary.write_bytes(signed_binary)
        (app / "Contents/CodeResources").write_bytes(b"simulated stapled ticket")
        signed_package = {**original, "binary_sha256": release.package_id.digest(binary)}
        dmg_name = release.notarized_dmg_name(self.ctx)
        helper_dmg = helper / dmg_name
        helper_dmg.write_bytes(b"SIMULATED-STAPLED-ULFO-DMG")
        dmg_rec = github.file_record(helper_dmg)
        report = self.signing_report(self.ctx, signed_package, dmg_record=dmg_rec)
        report["pre_sign_executable_sha256"] = original["binary_sha256"]
        archive = helper / "GitTurtle-0.1.0-aarch64-apple-darwin-aaaaaaaaaaaa-notarized.zip"
        self._write_helper_zip(app, archive, binary=binary)
        report["final_archive"] = github.file_record(archive)
        release.write_json(helper / "signing-result.json", report)
        calls = []
        output = self.root / "signed-upload"
        args = types.SimpleNamespace(directory=directory, signing=helper, output=output)
        with patch.object(release, "local_identity"), \
                patch.object(release.packages, "run", side_effect=self._simulate_ditto_native(calls, dmg_app=app)), \
                patch.object(release.package_id, "probe", return_value=original["compiled_identity"]):
            release.finish_signing(args, self.ctx)
        final = output / archive.name
        final_dmg = output / dmg_name
        self.assertNotEqual(release.package_id.digest(final), report["final_archive"]["sha256"])
        self.assertEqual(github.file_record(final_dmg), dmg_rec)
        final_report = json.loads((output / "signing-result.json").read_bytes())
        self.assertEqual(final_report["release_archive"], github.file_record(final))
        self.assertEqual(final_report["release_dmg"], dmg_rec)
        self.assertEqual(final_report["final_archive"], report["final_archive"])
        self.assertEqual(Path(str(final_dmg) + ".sha256").read_text(), f"{dmg_rec['sha256']}  {dmg_name}\n")
        dmg_manifest = json.loads(Path(str(final_dmg) + ".manifest.json").read_bytes())
        self.assertEqual(dmg_manifest["archive"], dmg_name)
        self.assertEqual(dmg_manifest["archive_sha256"], dmg_rec["sha256"])
        self.assertEqual(dmg_manifest["package"]["signing"], "developer-id-notarized")
        with zipfile.ZipFile(final) as stream:
            self.assertEqual(stream.read("GitTurtle.app/Contents/MacOS/gitturtle"), signed_binary)
            self.assertEqual(stream.read("GitTurtle.app/Contents/CodeResources"), b"simulated stapled ticket")
            self.assertEqual(json.loads(stream.read("build-info.json"))["signing"], "developer-id-notarized")
            self.assertEqual(stat.S_IMODE(stream.getinfo("build-info.json").external_attr >> 16), 0o644)
        self.assertIn(["/usr/bin/hdiutil", "detach", "/dev/disk55", "-quiet"], calls)
        self.assertEqual(json.loads((helper / "signing-result.json").read_bytes()), report)

    def test_finish_signing_rejects_missing_tampered_or_mismatched_dmg_and_detaches(self):
        self.ctx = context((MAC,), signed=True)
        directory, original, binary = self.package(MAC, ctx=self.ctx)
        app = binary.parents[2]
        (app / "Contents/Resources/AppIcon.icns").write_bytes(b"fixture-icns")
        binary.write_bytes(binary.read_bytes() + b"simulated signature")
        (app / "Contents/CodeResources").write_bytes(b"simulated stapled ticket")
        signed_package = {**original, "binary_sha256": release.package_id.digest(binary)}
        dmg_name = release.notarized_dmg_name(self.ctx)

        def setup_helper(tag):
            helper = self.root / f"signing-dmg-{tag}"
            helper.mkdir()
            archive = helper / "GitTurtle-0.1.0-aarch64-apple-darwin-aaaaaaaaaaaa-notarized.zip"
            self._write_helper_zip(app, archive, binary=binary)
            helper_dmg = helper / dmg_name
            helper_dmg.write_bytes(b"SIMULATED-STAPLED-ULFO-DMG")
            dmg_rec = github.file_record(helper_dmg)
            report = self.signing_report(self.ctx, signed_package, dmg_record=dmg_rec)
            report["pre_sign_executable_sha256"] = original["binary_sha256"]
            report["final_archive"] = github.file_record(archive)
            release.write_json(helper / "signing-result.json", report)
            return helper, helper_dmg

        # Missing or tampered helper DMG fails before creating output.
        for tag in ("missing", "tampered"):
            with self.subTest(case=tag):
                helper, helper_dmg = setup_helper(tag)
                if tag == "missing":
                    helper_dmg.unlink()
                else:
                    helper_dmg.write_bytes(b"TAMPERED")
                out = self.root / f"out-{tag}"
                with patch.object(release, "local_identity"), \
                        patch.object(release.packages, "run", side_effect=self._simulate_ditto_native([], dmg_app=app)), \
                        patch.object(release.package_id, "probe", return_value=original["compiled_identity"]), \
                        self.assertRaises(github.Error):
                    release.finish_signing(types.SimpleNamespace(directory=directory, signing=helper, output=out), self.ctx)
                self.assertFalse(out.exists())

        # Mounted DMG mismatch, bad symlink, and mounted codesign failure all detach cleanly.
        for tag, kwargs in (
            ("inner-app-mismatch", {"dmg_mutator": lambda m: (
                (m / "GitTurtle.app/Contents/MacOS/gitturtle").write_bytes(b"DIFFERENT"),
                (m / "GitTurtle.app/Contents/MacOS/gitturtle").chmod(0o755),
            )}),
            ("disallowed-symlink", {"dmg_mutator": lambda m: (
                (m / "Applications").unlink(),
                os.symlink("/tmp/evil", m / "Applications"),
            )}),
            ("mounted-codesign-fail", {"fail_codesign_mounted": True}),
            ("detach-fail", {"fail_detach": True}),
        ):
            with self.subTest(case=tag):
                helper, _ = setup_helper(tag)
                calls = []
                out = self.root / f"out-{tag}"
                with patch.object(release, "local_identity"), \
                        patch.object(release.packages, "run", side_effect=self._simulate_ditto_native(calls, dmg_app=app, **kwargs)), \
                        patch.object(release.package_id, "probe", return_value=original["compiled_identity"]), \
                        self.assertRaises((github.Error, release.packages.Error)):
                    release.finish_signing(types.SimpleNamespace(directory=directory, signing=helper, output=out), self.ctx)
                self.assertIn(["/usr/bin/hdiutil", "detach", "/dev/disk55", "-quiet"], calls)
                self.assertFalse((out / "receipt.json").exists())

    def test_finish_signing_normalizes_build_info_under_umask_077_and_rejects_appledouble(self):
        previous_umask = os.umask(0o077)
        self.addCleanup(os.umask, previous_umask)
        self.ctx = context((MAC,), signed=True)
        directory, original, binary = self.package(MAC, ctx=self.ctx)
        app = binary.parents[2]
        (app / "Contents/Resources/AppIcon.icns").write_bytes(b"fixture-icns")
        signed_binary = binary.read_bytes() + b"simulated signature"
        binary.write_bytes(signed_binary)
        (app / "Contents/CodeResources").write_bytes(b"simulated stapled ticket")
        signed_package = {**original, "binary_sha256": release.package_id.digest(binary)}
        dmg_name = release.notarized_dmg_name(self.ctx)

        # Clean path keeps private staging/outputs 0700/0600 and ZIP entries 0755/0644.
        helper = self.root / "signing-clean"
        helper.mkdir(mode=0o700)
        archive = helper / "GitTurtle-0.1.0-aarch64-apple-darwin-aaaaaaaaaaaa-notarized.zip"
        self._write_helper_zip(app, archive, binary=binary)
        helper_dmg = helper / dmg_name
        helper_dmg.write_bytes(b"SIMULATED-STAPLED-ULFO-DMG")
        dmg_rec = github.file_record(helper_dmg)
        base_report = self.signing_report(self.ctx, signed_package, dmg_record=dmg_rec)
        base_report["pre_sign_executable_sha256"] = original["binary_sha256"]
        report = {**base_report, "final_archive": github.file_record(archive)}
        release.write_json(helper / "signing-result.json", report)
        output = self.root / "signed-clean-upload"
        calls = []
        args = types.SimpleNamespace(directory=directory, signing=helper, output=output)
        with patch.object(release, "local_identity"), \
                patch.object(release.packages, "run", side_effect=self._simulate_ditto_native(calls, dmg_app=app)), \
                patch.object(release.package_id, "probe", return_value=original["compiled_identity"]):
            release.finish_signing(args, self.ctx)
        for private_dir in (output, helper / "verified", helper / "restored-final", helper / "mounted-final-dmg"):
            self.assertEqual(stat.S_IMODE(private_dir.lstat().st_mode), 0o700, private_dir.name)
        final = output / archive.name
        final_dmg = output / dmg_name
        for private_file in (
            helper / "verified/build-info.json",
            final,
            Path(str(final) + ".sha256"),
            Path(str(final) + ".manifest.json"),
            final_dmg,
            Path(str(final_dmg) + ".sha256"),
            Path(str(final_dmg) + ".manifest.json"),
            output / "signing-result.json",
            output / "receipt.json",
        ):
            self.assertEqual(stat.S_IMODE(private_file.lstat().st_mode), 0o600, private_file.name)
        with zipfile.ZipFile(final) as stream:
            for item in stream.infolist():
                parts = item.filename.rstrip("/").split("/")
                self.assertNotEqual(parts[0], "__MACOSX")
                self.assertFalse(any(part.startswith("._") for part in parts), item.filename)
                mode = stat.S_IMODE(item.external_attr >> 16)
                if item.is_dir() or item.filename == "GitTurtle.app/Contents/MacOS/gitturtle":
                    self.assertEqual(mode, 0o755, item.filename)
                else:
                    self.assertEqual(mode, 0o644, item.filename)
                    self.assertEqual(mode & 0o111, 0, item.filename)

        # Reject AppleDouble sidecars, __MACOSX roots, and bad modes in helper archives.
        bad_cases = (
            ("macosx", {"extra_entries": [("__MACOSX/._GitTurtle.app", stat.S_IFREG | 0o644, b"ad")]}),
            ("inline-appledouble", {"extra_entries": [("GitTurtle.app/Contents/._CodeResources", stat.S_IFREG | 0o644, b"ad")]}),
            ("private-dir", {"mode_overrides": {"GitTurtle.app/Contents/": stat.S_IFDIR | 0o700}}),
            ("private-file", {"mode_overrides": {"GitTurtle.app/Contents/CodeResources": stat.S_IFREG | 0o600}}),
            ("exec-resource", {"mode_overrides": {"GitTurtle.app/Contents/Resources/licenses/LICENSE": stat.S_IFREG | 0o755}}),
        )
        for label, kwargs in bad_cases:
            with self.subTest(case=label):
                bad_helper = self.root / f"signing-bad-{label}"
                bad_helper.mkdir(mode=0o700)
                bad_archive = bad_helper / archive.name
                self._write_helper_zip(app, bad_archive, binary=binary, **kwargs)
                bad_dmg = bad_helper / dmg_name
                bad_dmg.write_bytes(b"SIMULATED-STAPLED-ULFO-DMG")
                bad_report = {**base_report, "final_archive": github.file_record(bad_archive)}
                release.write_json(bad_helper / "signing-result.json", bad_report)
                bad_output = self.root / f"signed-bad-{label}"
                bad_args = types.SimpleNamespace(directory=directory, signing=bad_helper, output=bad_output)
                with patch.object(release, "local_identity"), \
                        patch.object(release.packages, "run", side_effect=self._simulate_ditto_native([], dmg_app=app)), \
                        patch.object(release.package_id, "probe", return_value=original["compiled_identity"]), \
                        self.assertRaises((github.Error, release.package_id.PackageError)):
                    release.finish_signing(bad_args, self.ctx)
                self.assertFalse((bad_helper / "verified").exists())
                self.assertFalse(bad_output.exists())


class Preparation(Fixture):
    def prepare(self, target):
        """The real prepare step around a fabricated compiled executable and packager."""
        source = self.root / ("source-" + target)
        compiled = source / "target" / target / "release/gitturtle"
        compiled.parent.mkdir(parents=True)
        compiled.write_bytes(self.executable(target))
        directory = self.root / ("job-" + target)
        calls, built = [], []

        def packager(command, **_):
            # Each real packager builds for its own platform only; the Linux one
            # builds for the machine it runs on, which is this leg's runner.
            command = [str(item) for item in command]
            calls.append(command)
            tool = Path(command[0]).name
            if tool == "package-linux.sh":
                executable = Path(command[command.index("--binary") + 1]).read_bytes()
                bundle = Path(command[-1])
                built.append(self.archive(bundle.parent, target, name=bundle.name + ".tar.gz", executable=executable)[1])
                return 0, ""
            if tool == "package-macos.sh":
                executable = Path(command[command.index("--binary") + 1]).read_bytes()
                archives = Path(command[command.index("--archive-dir") + 1])
                built.append(self.archive(archives, MAC, executable=executable)[1])
                return 0, ""
            if tool == "package-deb.sh":
                bundle = Path(command[command.index("--bundle") + 1])
                deb_out = Path(command[command.index("--output") + 1])
                binary_bytes = (bundle / "bin/gitturtle").read_bytes()
                deb_out.write_bytes(
                    f"!<arch>\ndebian-binary   \n# fabricated deb {target} {self.ctx['identity']['version']}\n".encode()
                    + binary_bytes
                )
                self._register_deb_fixture(
                    deb_out, target=target, version=self.ctx["identity"]["version"], binary=binary_bytes,
                )
                return 0, ""
            if tool in ("dpkg-deb", "desktop-file-validate"):
                return self._run_fake_deb_tool(command)
            raise AssertionError(f"Unexpected command in prepare(): {command}")

        with patch.object(release, "ROOT", source), patch.object(release, "local_identity"), \
                patch.object(release.packages, "run", side_effect=packager), \
                patch.object(release.packages, "platform_checks") as checks, \
                patch.object(release.package_id, "probe", side_effect=lambda binary: built[-1]["compiled_identity"]):
            release.prepare(types.SimpleNamespace(target=target, directory=directory), self.ctx)
        return directory / "upload", calls, checks

    def test_linux_release_is_two_archives_that_differ_only_by_target(self):
        self.ctx = context(release.PLATFORMS["linux"])
        archives = {LINUX_ARM: f"GitTurtle-0.1.0-{SHA[:12]}-linux-aarch64-release.tar.gz",
                    LINUX_X86: f"GitTurtle-0.1.0-{SHA[:12]}-linux-x86_64-release.tar.gz"}
        debs = {target: release.deb_name(self.ctx, target) for target in archives}
        for target, archive in archives.items():
            deb = debs[target]
            upload, calls, checks = self.prepare(target)
            self.assertEqual(
                [Path(call[0]).name for call in calls],
                ["package-linux.sh", "package-deb.sh", "dpkg-deb", "dpkg-deb", "dpkg-deb", "desktop-file-validate"],
            )
            self.assertEqual(sorted(p.name for p in upload.iterdir()), sorted(
                [archive + suffix for suffix in ("", ".manifest.json", ".sha256")]
                + [deb + suffix for suffix in ("", ".manifest.json", ".sha256")]
                + ["receipt.json"],
            ))
            self.assertEqual(checks.call_args.args[2]["target"], target)
            receipt_data = json.loads((upload / "receipt.json").read_text())
            self.assertEqual(receipt_data["deb"]["archive"], deb)
            self.assertEqual(receipt_data["deb"]["archive_sha256"], release.package_id.digest(upload / deb))
            self.assertEqual(
                receipt_data["deb"]["manifest_sha256"],
                release.package_id.digest(upload / (deb + ".manifest.json")),
            )
            shutil.copytree(upload, self.inputs / f"release-package-{target}-123-1")
        output = self.assemble()
        sbom_name = f"GitTurtle-0.1.0-{SHA[:12]}-sbom.cdx.json"
        self.assertEqual(sorted(p.name for p in output.iterdir()), sorted(
            [name + suffix for name in (*archives.values(), *debs.values()) for suffix in ("", ".manifest.json", ".sha256")]
            + [sbom_name, "RELEASE_NOTES.md", "SHA256SUMS", "release-manifest.json"]))
        value = json.loads((output / "release-manifest.json").read_bytes())
        self.assertEqual(
            [(item["target"], item["expected"]["archive"], item["deb"]["archive"], item["signing"])
             for item in value["platforms"]],
            [(target, archive, debs[target], "unsigned") for target, archive in archives.items()],
        )
        notes, sums = (output / "RELEASE_NOTES.md").read_text(), (output / "SHA256SUMS").read_text()
        for target, archive in archives.items():
            deb = debs[target]
            self.assertIn(f"- `{deb}` — `{target}`, unsigned (Debian/Ubuntu package).\n", notes)
            self.assertIn(f"- `{archive}` — `{target}`, unsigned (application archive).\n", notes)
            self.assertIn(f"{release.package_id.digest(output / archive)}  {archive}\n", sums)
            self.assertIn(f"{release.package_id.digest(output / deb)}  {deb}\n", sums)

    @unittest.skipUnless(
        shutil.which("dpkg-deb") and shutil.which("desktop-file-validate"),
        "dpkg-deb and desktop-file-validate are required for real .deb integration",
    )
    def test_real_package_deb_and_verify_deb_archive_parity_for_amd64_and_arm64(self):
        for target in LINUX_TARGETS:
            with self.subTest(target=target):
                bundle = self.root / f"real-bundle-{target}"
                (bundle / "bin").mkdir(parents=True)
                (bundle / "licenses").mkdir(parents=True)
                binary_bytes = self.executable(target)
                (bundle / "bin/gitturtle").write_bytes(binary_bytes)
                (bundle / "bin/gitturtle").chmod(0o755)
                (bundle / "README.md").write_text("# GitTurtle Linux\n", encoding="utf-8")
                (bundle / "licenses/LICENSE").write_text("MIT\n", encoding="utf-8")
                (bundle / "licenses/THIRD_PARTY_NOTICES.md").write_text("# Notices\n", encoding="utf-8")
                (bundle / "licenses/dependencies.json").write_text('{"dependencies":[]}\n', encoding="utf-8")
                release.write_json(bundle / "build-info.json", {
                    "format": 2,
                    "application": "GitTurtle",
                    "bundle_id": "com.gitturtle.GitTurtle",
                    "target": target,
                    "compiled_identity": {
                        "application": "GitTurtle",
                        "version": "0.1.5",
                        "build": 1,
                        "target": target,
                        "profile": "release",
                    },
                })
                for size in (16, 24, 32, 48, 64, 128, 256, 512):
                    icon_dir = bundle / f"icons/hicolor/{size}x{size}/apps"
                    icon_dir.mkdir(parents=True)
                    (icon_dir / "com.gitturtle.GitTurtle.png").write_bytes(b"\x89PNG\r\n\x1a\n")
                deb_path = self.root / f"GitTurtle-0.1.5-{SHA[:12]}-linux-{release.DEB_ARCHS[target]}.deb"
                release.packages.run(
                    [ROOT / "scripts/package-deb.sh", "--bundle", bundle, "--output", deb_path],
                    timeout=60,
                )
                work_dir = self.root / f"real-deb-work-{target}"
                work_dir.mkdir()
                record = release.verify_deb_archive(
                    deb_path,
                    target=target,
                    version="0.1.5",
                    expected_binary_sha256=hashlib.sha256(binary_bytes).hexdigest(),
                    work_dir=work_dir,
                    validate_desktop=True,
                )
                self.assertEqual(record, github.file_record(deb_path))

    def test_macos_keeps_its_own_packager(self):
        self.ctx = context((MAC,))
        upload, calls, checks = self.prepare(MAC)
        self.assertEqual([Path(call[0]).name for call in calls], ["package-macos.sh"])
        self.assertEqual(calls[0][calls[0].index("--archive-dir") + 1], str(upload))
        self.assertEqual(checks.call_args.args[2]["target"], MAC)


class XcodeSelection(unittest.TestCase):
    def test_selects_newest_verified_xcode_26_or_later(self):
        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            for name in ("Xcode.app", "Xcode_16.4.app", "Xcode_26.3.app", "Xcode_26.6.app",
                         "Xcode_26.7_beta.app", "Xcode_26.8_RC.app"):
                (applications / name / "Contents/Developer").mkdir(parents=True)
            output = applications / "job-environment"
            versions = {
                str(applications / "Xcode.app/Contents/Developer"): (0, "Xcode 16.4\nBuild version 16F6\n"),
                str(applications / "Xcode_16.4.app/Contents/Developer"): (0, "Xcode 16.4\nBuild version 16F6\n"),
                str(applications / "Xcode_26.3.app/Contents/Developer"): (0, "Xcode 26.3\nBuild version 17C529\n"),
                str(applications / "Xcode_26.6.app/Contents/Developer"): (0, "Xcode 26.6\nBuild version 17F113\n"),
                str(applications / "Xcode_26.7_beta.app/Contents/Developer"): (0, "Xcode 26.7\nBuild version 17G100a\n"),
                str(applications / "Xcode_26.8_RC.app/Contents/Developer"): (0, "Xcode 26.8\nBuild version 17H100\n"),
            }

            def fake_run(_argv, *, env, **_kwargs):
                return versions[env["DEVELOPER_DIR"]]

            with patch.object(release.packages, "run", side_effect=fake_run):
                release.select_xcode(applications=applications, environ={"GITHUB_ENV": str(output)})
            selected = str(applications / "Xcode_26.6.app/Contents/Developer")
            self.assertEqual(output.read_text(), "DEVELOPER_DIR=" + selected + "\n")

    def test_plist_prefilter_skips_old_xcode_and_runs_xcodebuild_only_on_selected_candidate(self):
        import plistlib

        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            installs = [
                ("Xcode_15.4.app", "15.4"),
                ("Xcode_16.4.app", "16.4"),
                ("Xcode_26.1.app", "26.1"),
                ("Xcode_26.3.app", "26.3"),
                ("Xcode_26.6.app", "26.6"),
                ("Xcode_26.7_beta.app", "26.7"),
            ]
            for name, ver in installs:
                app = applications / name
                (app / "Contents/Developer").mkdir(parents=True)
                (app / "Contents/version.plist").write_bytes(plistlib.dumps({"CFBundleShortVersionString": ver}))
            output = applications / "job-environment"
            probed = []

            def fake_run(_argv, *, env, **_kwargs):
                probed.append(Path(env["DEVELOPER_DIR"]).parent.parent.name)
                return (0, "Xcode 26.6\nBuild version 17F113\n")

            with patch.object(release.packages, "run", side_effect=fake_run):
                release.select_xcode(applications=applications, environ={"GITHUB_ENV": str(output)})
            self.assertEqual(probed, ["Xcode_26.6.app"])
            self.assertEqual(
                output.read_text(),
                f"DEVELOPER_DIR={applications / 'Xcode_26.6.app/Contents/Developer'}\n",
            )

    def test_plist_prefilter_falls_back_on_broken_top_candidate_and_malformed_plist(self):
        import plistlib

        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            for name, raw in (
                ("Xcode_16.4.app", plistlib.dumps({"CFBundleShortVersionString": "16.4"})),
                ("Xcode_26.6.app", plistlib.dumps({"CFBundleShortVersionString": "26.6"})),
                ("Xcode_26.3.app", plistlib.dumps({"CFBundleShortVersionString": "26.3"})),
                ("Xcode_broken_plist.app", b"not a plist"),
            ):
                app = applications / name
                (app / "Contents/Developer").mkdir(parents=True)
                (app / "Contents/version.plist").write_bytes(raw)
            output = applications / "job-environment"
            probed = []
            answers = {
                "Xcode_26.6.app": (1, "broken install\n"),
                "Xcode_26.3.app": (0, "Xcode 26.3\nBuild version 17C529\n"),
                "Xcode_broken_plist.app": (0, "Xcode 16.2\nBuild version 16C5032a\n"),
            }

            def fake_run(_argv, *, env, **_kwargs):
                app_name = Path(env["DEVELOPER_DIR"]).parent.parent.name
                probed.append(app_name)
                return answers[app_name]

            with patch.object(release.packages, "run", side_effect=fake_run):
                release.select_xcode(applications=applications, environ={"GITHUB_ENV": str(output)})
            # Xcode_16.4.app was skipped via plistlib; Xcode_26.6 failed so 26.3 was verified;
            # Xcode_broken_plist had an unparseable plist so it was safely probed via fallback.
            self.assertEqual(probed, ["Xcode_26.6.app", "Xcode_26.3.app", "Xcode_broken_plist.app"])
            self.assertEqual(
                output.read_text(),
                f"DEVELOPER_DIR={applications / 'Xcode_26.3.app/Contents/Developer'}\n",
            )

    def test_missing_or_older_xcode_never_exports_the_path(self):
        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            for name in ("Xcode.app", "Xcode_16.4.app"):
                (applications / name / "Contents/Developer").mkdir(parents=True)
            with patch.object(release.packages, "run", return_value=(0, "Xcode 16.4\nBuild version 16F6\n")), \
                    self.assertRaisesRegex(github.Error, "Xcode 26.0 or later"):
                release.select_xcode(applications=applications, environ={"GITHUB_ENV": str(applications / "output")})
            self.assertFalse((applications / "output").exists())

    def test_failed_or_malformed_xcodebuild_output_never_exports_the_path(self):
        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            (applications / "Xcode_26.3.app/Contents/Developer").mkdir(parents=True)
            output = applications / "output"
            output.write_text("EXISTING=value\n")
            for result in ((1, "Xcode 26.3\nBuild version 17C529\n"),
                           (0, "Xcode 25.9\nBuild version 16Z999\n"),
                           (0, "Xcode 26.3\nBuild version bad-build!\n"),
                           (0, "Xcode 26.3\n"), (0, "unexpected")):
                with self.subTest(result=result), patch.object(release.packages, "run", return_value=result), \
                        self.assertRaisesRegex(github.Error, "Xcode 26.0 or later"):
                    release.select_xcode(applications=applications, environ={"GITHUB_ENV": str(applications / "output")})
                self.assertEqual(output.read_text(), "EXISTING=value\n")

    def test_quality_cli_selects_tools_without_a_release_context(self):
        with tempfile.TemporaryDirectory() as directory:
            applications = Path(directory)
            (applications / "Xcode_26.3.app/Contents/Developer").mkdir(parents=True)
            output = applications / "output"
            select = release.select_xcode
            with patch.dict(os.environ, {"GITHUB_ENV": str(output)}, clear=True), \
                    patch.object(sys, "argv", ["workflow.py", "select-xcode"]), \
                    patch.object(release, "select_xcode", side_effect=lambda: select(applications=applications)), \
                    patch.object(release, "context_from_env") as context_probe, \
                    patch.object(release.packages, "run", return_value=(0, "Xcode 26.3\nBuild version 17C529\n")):
                self.assertEqual(release.main(), 0)
            context_probe.assert_not_called()
            self.assertEqual(output.read_text(), "DEVELOPER_DIR=" + str(applications / "Xcode_26.3.app/Contents/Developer") + "\n")

    def test_other_cli_operations_still_refuse_absent_or_bad_release_context(self):
        operations = [*(("prepare", ["--target", target, "--directory", "unused"]) for target in (MAC, *LINUX_TARGETS)),
                      ("signing-input", ["--directory", "unused"]),
                      ("finish-signing", ["--directory", "unused", "--signing", "unused", "--output", "unused"]),
                      ("assemble", ["--directory", "unused", "--output", "unused"]),
                      ("activate-signing", []),
                      ("activate-sparkle-signing", []),
                      ("activate-linux-signing", []),
                      ("sign-sparkle-input", ["--directory", "unused"]),
                      ("finish-sparkle-signing", ["--directory", "unused", "--signing", "unused", "--output", "unused"]),
                      ("sign-linux-input", ["--directory", "unused"]),
                      ("finish-linux-signing", ["--directory", "unused", "--signing", "unused", "--output", "unused"]),
                      ("publish", ["--directory", "unused", "--report", "unused"])]
        for name, args in operations:
            for context in (None, "{}"):
                env = {} if context is None else {"RELEASE_CONTEXT": context}
                with self.subTest(command=name, context=context), patch.dict(os.environ, env, clear=True), \
                        patch.object(sys, "argv", ["workflow.py", name, *args]), \
                        patch.object(release, "api") as api, \
                        patch.object(release, "local_identity") as source, \
                        contextlib.redirect_stderr(io.StringIO()):
                    self.assertEqual(release.main(), 2)
                api.assert_not_called()
                source.assert_not_called()



class Trust(unittest.TestCase):
    def preflight(self, selection, output, api=None):
        """The real preflight against the in-memory remote; the local source check
        is replaced by one that keeps exactly the platforms preflight asked for.
        """
        env = {**environment(context()), "GITHUB_OUTPUT": str(output),
               "RELEASE_PLATFORMS": selection, "RELEASE_MACOS_SIGNING": "ad-hoc",
               "RELEASE_QUALITY_RUN": "45", "RELEASE_PUBLISH": "false",
               "RELEASE_TAG": "v0.1.0", "RELEASE_VERSION": "0.1.0",
               "RELEASE_COMMIT": SHA, "RELEASE_TAG_OBJECT": TAG}

        def selected(_root, *, platforms, **_):
            return release.identity.ReleaseIdentity("v0.1.0", TAG, SHA, "0.1.0", tuple(sorted(platforms)), LOCK)

        with patch.dict(os.environ, env, clear=True), patch.object(release, "api", return_value=api or FakeGitHub()), \
                patch.object(release.identity, "verify_release_identity", side_effect=selected), \
                contextlib.redirect_stdout(io.StringIO()):
            release.preflight(None)
        return dict(line.split("=", 1) for line in output.read_text().splitlines())

    def test_preflight_emits_macos26_build_matrix_and_keeps_linux_independent(self):
        x86, arm, mac = ("x86_64-unknown-linux-gnu", "ubuntu-24.04"), ("aarch64-unknown-linux-gnu", "ubuntu-24.04-arm"), \
            ("aarch64-apple-darwin", "macos-26")
        for selection, legs in (("linux", [x86, arm]), ("macos", [mac]), ("linux,macos", [x86, arm, mac])):
            with self.subTest(selection=selection), tempfile.TemporaryDirectory() as directory:
                outputs = self.preflight(selection, Path(directory) / "job-output")
                self.assertEqual(json.loads(outputs["matrix"]),
                                 {"include": [{"target": target, "os": runner} for target, runner in legs]})
                self.assertEqual(outputs["linux"], str("linux" in selection).lower())
                self.assertEqual(outputs["macos"], str("macos" in selection).lower())
                ctx = json.loads(outputs["context"])
                self.assertEqual(ctx["identity"]["platforms"], sorted(target for target, _ in legs))
                self.assertEqual(release.context_from_env(environment(ctx)), ctx)

    def test_no_selection_names_one_linux_target(self):
        options = re.search(r"^      platforms:\n(?:        .*\n)*?        options: \[(.*)\]$",
                            (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8"), re.M)
        self.assertEqual(["".join(option) for option in re.findall(r"'([^']*)'|([^,'\s]+)", options.group(1))],
                         ["linux", "macos", "linux,macos"])
        self.assertEqual(list(release.PLATFORMS), ["linux", "macos", "linux,macos"])
        for selection in (LINUX_X86, LINUX_ARM, "linux-x86_64", "linux-aarch64", "linux,linux", "macos,linux", ""):
            with self.subTest(selection=selection), tempfile.TemporaryDirectory() as directory:
                output = Path(directory) / "job-output"
                with self.assertRaisesRegex(github.Error, "explicit supported platform set"):
                    self.preflight(selection, output)
                self.assertFalse(output.exists())

    def test_context_promises_only_a_set_a_dispatch_can_select(self):
        for platforms in ((LINUX_X86,), (LINUX_ARM,), (LINUX_X86, MAC), (LINUX_ARM, MAC)):
            with self.subTest(platforms=platforms), self.assertRaisesRegex(github.Error, "no selection offers"):
                release.context_from_env(environment(context(platforms)))
        for platforms in release.PLATFORMS.values():
            with self.subTest(platforms=platforms):
                ctx = context(platforms)
                self.assertEqual(release.context_from_env(environment(ctx)), ctx)

    def test_preflight_refuses_quality_without_a_successful_arm_linux_release_job(self):
        # "missing" is every Quality run from before Quality built this target.
        for selection in release.PLATFORMS:
            for variant in ("missing", "skipped", "failure", "cancelled", "duplicate", "other-source"):
                with self.subTest(selection=selection, variant=variant), tempfile.TemporaryDirectory() as directory:
                    api = FakeGitHub()
                    job = next(item for item in api.jobs if item["name"] == ARM_RELEASE_JOB)
                    if variant == "missing":
                        api.jobs.remove(job)
                    elif variant == "duplicate":
                        api.jobs.append(copy.deepcopy(job))
                    elif variant == "other-source":
                        job["head_sha"] = "d" * 40
                    else:
                        job["conclusion"] = variant
                    output = Path(directory) / "job-output"
                    with self.assertRaisesRegex(github.Error, ARM_RELEASE_JOB):
                        self.preflight(selection, output, api)
                    self.assertFalse(output.exists())

    def test_only_exact_main_dispatch_and_workflow_revision_are_accepted(self):
        ctx = context()
        good = environment(ctx)
        self.assertEqual(release.context_from_env(good), ctx)
        for key, value in {"GITHUB_EVENT_NAME": "pull_request", "GITHUB_REPOSITORY": "someone/fork",
            "GITHUB_REF": "refs/tags/v0.1.0", "GITHUB_SHA": "d" * 40,
            "GITHUB_WORKFLOW_SHA": "d" * 40, "GITHUB_WORKFLOW_REF": github.REPOSITORY + "/.github/workflows/other.yml@refs/heads/main",
            "GITHUB_RUN_ID": "124", "GITHUB_RUN_ATTEMPT": "2"}.items():
            with self.subTest(key=key), self.assertRaises(github.Error):
                release.context_from_env({**good, key: value})

    def test_approval_context_must_match_the_exact_selected_inputs(self):
        ctx = context()
        ctx["identity"]["version"] = "1.2.3"
        with self.assertRaises(github.Error):
            release.context_from_env(environment(ctx))

    def test_protected_environment_requires_the_specific_approval_digest(self):
        ctx = context()
        for env in ({}, {"GITTURTLE_RELEASE_CONTEXT": "enabled"}, {"GITTURTLE_RELEASE_CONTEXT": "0" * 64}):
            with self.assertRaises(github.Error):
                github.require_activation(ctx, env, "GITTURTLE_RELEASE_CONTEXT")
        github.require_activation(ctx, {"GITTURTLE_RELEASE_CONTEXT": ctx["approval_sha256"]}, "GITTURTLE_RELEASE_CONTEXT")

    def test_remote_tag_object_and_peeled_source_must_both_match(self):
        api = FakeGitHub()
        github.remote_identity(api, context()["identity"])
        for field in ("main", "tag", "peeled"):
            with self.subTest(field=field), self.assertRaises(github.Error):
                api = FakeGitHub()
                setattr(api, field, "d" * 40)
                github.remote_identity(api, context()["identity"])

    def test_quality_requires_trusted_source_and_all_actual_platform_jobs(self):
        api = FakeGitHub()
        self.assertEqual(github.quality_evidence(api, SHA, 45), context()["quality"])
        mutations = [lambda a: a.quality.update(event="pull_request"),
            lambda a: a.quality.update(head_sha="d" * 40), lambda a: a.quality.update(path="other.yml"),
            lambda a: a.quality.update(head_repository={"full_name": "fork/repo"}),
            lambda a: a.jobs.pop(), lambda a: a.jobs[2].update(conclusion="skipped"),
            lambda a: a.jobs[0].update(conclusion="failure"), lambda a: a.jobs.append(a.jobs[0])]
        for mutate in mutations:
            with self.subTest(mutation=mutations.index(mutate)), self.assertRaises(github.Error):
                api = FakeGitHub()
                mutate(api)
                github.quality_evidence(api, SHA, 45)

    def test_required_jobs_are_names_the_quality_workflow_produces(self):
        # A renamed Quality job would otherwise leave every release preflight
        # requiring a job that no longer runs.
        body = (ROOT / ".github/workflows/quality.yml").read_text(encoding="utf-8").split("\njobs:\n", 1)[1]
        produced = set()
        for block in re.split(r"^  [a-z][a-z0-9-]*:\n", body, flags=re.M)[1:]:
            name = re.search(r"^    name: (.+)$", block, re.M)
            if not name:
                continue
            # Every matrix axis in the name, expanded from `include:`, `fromJSON(...)` in changes.py, or inline lists.
            if "matrix: ${{ fromJSON(needs.changes.outputs.image-privacy-matrix) }}" in block:
                import importlib.util as _iu
                _spec = _iu.spec_from_file_location("ci_changes_check", ROOT / "scripts/ci/changes.py")
                _mod = _iu.module_from_spec(_spec)
                _spec.loader.exec_module(_mod)
                names = []
                for entry in _mod.image_privacy_matrix(_mod.full_plan("release-check"))["include"]:
                    rendered = name.group(1)
                    for key, value in entry.items():
                        rendered = rendered.replace(f"${{{{ matrix.{key} }}}}", str(value))
                    names.append(rendered)
            elif "        include:\n" in block:
                inc_block = re.split(r"\n    [a-z]", block.split("        include:\n", 1)[1], maxsplit=1)[0]
                entries = []
                for raw in inc_block.splitlines():
                    if raw.startswith("          - "):
                        entries.append({})
                        key, value = raw[len("          - "):].split(": ", 1)
                        entries[-1][key.strip()] = value.strip()
                    elif raw.startswith("            ") and entries:
                        key, value = raw.strip().split(": ", 1)
                        entries[-1][key.strip()] = value.strip()
                names = []
                for entry in entries:
                    rendered = name.group(1)
                    for key, value in entry.items():
                        rendered = rendered.replace(f"${{{{ matrix.{key} }}}}", value)
                    names.append(rendered)
            else:
                names = [name.group(1)]
                for axis in dict.fromkeys(re.findall(r"\$\{\{ matrix\.([a-z-]+) \}\}", name.group(1))):
                    listed = re.search(rf"^        {axis}: \[(.*)\]$", block, re.M)
                    values = [value.strip() for value in listed.group(1).split(",")] if listed else []
                    self.assertTrue(values, name.group(1))
                    names = [item.replace(f"${{{{ matrix.{axis} }}}}", value) for item in names for value in values]
            self.assertNotIn("${{", "".join(names))
            produced.update(names)
        required = set(github.quality_evidence(FakeGitHub(), SHA, 45)["required_jobs"])
        self.assertLessEqual(required, produced)
        # All build jobs and all shards of each required platform (4 macOS + 4 Ubuntu), so no release counts partial suites.
        builds = sorted(name for name in produced if name.startswith("Rust build · ") and "archlinux" not in name)
        self.assertEqual(builds, sorted(name for name in required if name.startswith("Rust build · ")))
        self.assertEqual(len(builds), 2)
        tests = sorted(name for name in produced if name.startswith("Rust tests · ") and "archlinux" not in name)
        self.assertEqual(tests, sorted(name for name in required if name.startswith("Rust tests · ")))
        self.assertEqual(len(tests), 8)
        # The later job that downloads and verifies the Linux packages has names of its own, one a leg.
        # The preflight's seventeen names include both build jobs and all eight test shards; Arch and package-transfer remain required via Quality gate.
        transfer = sorted(name for name in produced if name.startswith("Package transfer"))
        self.assertEqual(transfer, ["Package transfer · ubuntu-24.04", "Package transfer · ubuntu-24.04-arm"])
        self.assertEqual(sorted(required), sorted(REQUIRED))
        self.assertEqual(len(required), 17)
        self.assertFalse(required & set(transfer))
        self.assertIn("Quality gate", required)

    def test_every_test_shard_is_required_and_no_unsharded_job_stands_in_for_one(self):
        shards = [name for name in REQUIRED if name.startswith("Rust tests · ")]
        self.assertEqual(shards, ["Rust tests · macos-15 · 1/4", "Rust tests · macos-15 · 2/4",
                                  "Rust tests · macos-15 · 3/4", "Rust tests · macos-15 · 4/4",
                                  "Rust tests · ubuntu-24.04 · 1/4", "Rust tests · ubuntu-24.04 · 2/4",
                                  "Rust tests · ubuntu-24.04 · 3/4", "Rust tests · ubuntu-24.04 · 4/4"])
        for shard in shards:
            for variant in ("missing", "duplicate", "unsharded", "skipped", "failure", "cancelled"):
                with self.subTest(shard=shard, variant=variant):
                    api = FakeGitHub()
                    job = next(item for item in api.jobs if item["name"] == shard)
                    if variant == "missing":
                        api.jobs.remove(job)
                    elif variant == "duplicate":
                        api.jobs.append(copy.deepcopy(job))
                    elif variant == "unsharded":
                        # The name every run from before the split gave the whole platform's job.
                        job["name"] = shard.rsplit(" · ", 1)[0]
                    else:
                        job["conclusion"] = variant
                    with self.assertRaisesRegex(github.Error, re.escape(shard)):
                        github.quality_evidence(api, SHA, 45)

    def test_macos26_package_job_cannot_be_replaced_by_old_or_unsuccessful_checks(self):
        for variant in ("old-runner", "missing", "duplicate", "skipped", "failure", "cancelled"):
            with self.subTest(variant=variant):
                api = FakeGitHub()
                job = next(item for item in api.jobs if item["name"] == "Rust release · macos-26")
                if variant == "old-runner":
                    job["name"] = "Rust release · macos-15"
                elif variant == "missing":
                    api.jobs.remove(job)
                elif variant == "duplicate":
                    api.jobs.append(copy.deepcopy(job))
                else:
                    job["conclusion"] = variant
                with self.assertRaisesRegex(github.Error, "Rust release · macos-26"):
                    github.quality_evidence(api, SHA, 45)

    def test_changed_quality_attempt_requires_new_context(self):
        api = FakeGitHub()
        api.quality["run_attempt"] = 2
        with self.assertRaises(github.Error):
            github.verify_checks(api, context())


class Publication(Fixture):
    # Reuse real archive assembly as publication input.
    def assembled(self):
        self.linux()
        return self.assemble()

    def publish(self, api, output, name="result.json"):
        return github.publish(api, self.ctx, output, self.root / name)

    def test_publish_creates_draft_verifies_bytes_and_then_publishes(self):
        output = self.assembled()
        api = FakeGitHub()
        result = self.publish(api, output)
        self.assertEqual(result["status"], "published")
        self.assertFalse(api.releases[0]["draft"])
        self.assertEqual(sum(call[0] == "POST" for call in api.calls), 1)
        self.assertEqual(sum(call[0] == "PATCH" for call in api.calls), 1)
        self.assertTrue(all(op["state"] == "verified" for op in result["operations"]))
        # Each uploaded asset is downloaded and SHA-256-verified exactly once
        # immediately after upload (no redundant second full-asset download pass).
        self.assertEqual(len(api.downloads), len(api.assets))
        self.assertEqual(sorted(name for _, name in api.downloads), sorted(item["name"] for item in api.assets))

    def test_publish_refuses_draft_asset_drift_before_publishing_without_redownload(self):
        output = self.assembled()
        for label, mutate in (
            ("replaced-id", lambda assets: assets[0].update(id=999)),
            ("missing-id", lambda assets: assets[0].pop("id")),
            ("non-int-id", lambda assets: assets[0].update(id="1")),
            ("changed-size", lambda assets: assets[0].update(size=assets[0]["size"] + 1)),
            ("non-uploaded-state", lambda assets: assets[0].update(state="starter")),
            ("mismatched-digest", lambda assets: assets[0].update(digest="sha256:" + "0" * 64)),
            ("non-sha256-digest", lambda assets: assets[0].update(digest="sha512:" + "a" * 128)),
            ("empty-digest", lambda assets: assets[0].update(digest="")),
            ("non-string-digest", lambda assets: assets[0].update(digest=123)),
            ("changed-updated-at", lambda assets: assets[0].update(updated_at="2026-12-12T12:00:00Z")),
            ("changed-url", lambda assets: assets[0].update(browser_download_url="https://example.invalid/asset")),
            ("missing-asset", lambda assets: assets.pop()),
            ("extra-asset", lambda assets: assets.append({"name": "unexpected.bin", "id": 999, "size": 1, "state": "uploaded"})),
        ):
            with self.subTest(drift=label):
                api = FakeGitHub()
                orig_pages = api.pages

                def drifted_pages(route, key=None, _orig=orig_pages, _mutate=mutate):
                    items = _orig(route, key)
                    if route.endswith("/assets"):
                        _mutate(items)
                    return items

                api.pages = drifted_pages
                with self.assertRaisesRegex(github.Error, "Final remote asset set"):
                    self.publish(api, output, f"drift-{label}.json")
                self.assertTrue(api.releases[0]["draft"])
                self.assertEqual(sum(call[0] == "PATCH" for call in api.calls), 0)

        # If upload returned a digest or updated_at, dropping it from the listing also fails closed.
        for label, field in (("dropped-digest", "digest"), ("dropped-updated-at", "updated_at")):
            with self.subTest(drift=label):
                api = FakeGitHub()
                orig_upload = api.upload
                orig_pages = api.pages

                def upload_with_meta(release_id, path, _orig=orig_upload):
                    item = _orig(release_id, path)
                    digest = hashlib.sha256(path.read_bytes()).hexdigest()
                    item["digest"] = f"sha256:{digest}"
                    item["updated_at"] = "2026-12-12T10:00:00Z"
                    api.assets[-1].update(digest=item["digest"], updated_at=item["updated_at"])
                    return item

                def drop_field(route, key=None, _orig=orig_pages, _field=field):
                    items = _orig(route, key)
                    if route.endswith("/assets"):
                        items[0].pop(_field, None)
                    return items

                api.upload = upload_with_meta
                api.pages = drop_field
                with self.assertRaisesRegex(github.Error, "Final remote asset set"):
                    self.publish(api, output, f"drift-{label}.json")
                self.assertTrue(api.releases[0]["draft"])
                self.assertEqual(sum(call[0] == "PATCH" for call in api.calls), 0)

    def test_release_workflow_checkouts_use_blobless_full_history(self):
        text = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        checkouts = re.findall(r"uses: actions/checkout@[0-9a-f]{40}[^\n]*\n(?:        with:\n(?:          [^\n]+\n)+)", text)
        self.assertEqual(len(checkouts), 10)
        for idx, block in enumerate(checkouts, 1):
            with self.subTest(checkout=idx):
                self.assertIn("          fetch-depth: 0\n", block)
                self.assertIn("          filter: blob:none\n", block)
                self.assertIn("          persist-credentials: false\n", block)

    def test_linux_publication_uploads_both_archives_and_debs_with_checksums_and_manifests(self):
        output = self.assembled()
        api = FakeGitHub()
        self.publish(api, output)
        archives = [f"GitTurtle-0.1.0-{SHA[:12]}-linux-{machine}-release.tar.gz" for machine in ("aarch64", "x86_64")]
        debs = [release.deb_name(self.ctx, target) for target in LINUX_TARGETS]
        sbom_name = f"GitTurtle-0.1.0-{SHA[:12]}-sbom.cdx.json"
        self.assertEqual(sorted(item["name"] for item in api.assets), sorted(
            [name + suffix for name in (*archives, *debs) for suffix in ("", ".manifest.json", ".sha256")]
            + [sbom_name, "RELEASE_NOTES.md", "SHA256SUMS", "release-manifest.json"]))

    def test_identical_retry_reads_all_assets_without_any_remote_write(self):
        output = self.assembled()
        api = FakeGitHub()
        self.publish(api, output)
        api.calls.clear()
        result = self.publish(api, output, "retry.json")
        self.assertEqual(result["status"], "already-published-identical")
        self.assertFalse(any(call[0] in ("POST", "PATCH", "UPLOAD", "DELETE") for call in api.calls))

    def test_different_published_bytes_are_never_overwritten(self):
        output = self.assembled()
        api = FakeGitHub()
        self.publish(api, output)
        api.contents[1] += b"tampered"
        api.calls.clear()
        with self.assertRaises(github.Error):
            self.publish(api, output, "collision.json")
        self.assertFalse(any(call[0] in ("POST", "PATCH", "UPLOAD", "DELETE") for call in api.calls))

    def test_partial_draft_is_not_automatically_resumed(self):
        output = self.assembled()
        api = FakeGitHub()
        api.fail = "upload"
        with self.assertRaises(github.Error):
            self.publish(api, output)
        report = json.loads((self.root / "result.json").read_bytes())
        self.assertEqual(report["status"], "upload-uncertain")
        self.assertTrue(report["inspection_required"])
        self.assertEqual(len(api.releases), 1)
        api.fail = None
        api.calls.clear()
        with self.assertRaisesRegex(github.Error, "partial release"):
            self.publish(api, output, "retry.json")
        self.assertFalse(any(call[0] in ("POST", "PATCH", "UPLOAD", "DELETE") for call in api.calls))

    def test_uncertain_create_and_publish_are_recorded_without_retry(self):
        output = self.assembled()
        for failure, state in (("create", "creating-draft-uncertain"), ("publish", "publishing-uncertain")):
            with self.subTest(failure=failure):
                api = FakeGitHub()
                api.fail = failure
                with self.assertRaises(github.Error):
                    self.publish(api, output, failure + ".json")
                report = json.loads((self.root / (failure + ".json")).read_bytes())
                self.assertEqual(report["status"], state)
                self.assertTrue(report["inspection_required"])
                self.assertEqual(sum(call[0] == "POST" for call in api.calls), 1)
                self.assertLessEqual(sum(call[0] == "PATCH" for call in api.calls), 1)
                self.assertFalse(any(call[0] == "DELETE" for call in api.calls))

    def test_modified_local_asset_fails_before_any_network_operation(self):
        output = self.assembled()
        (output / "RELEASE_NOTES.md").write_text("Changed after review")
        api = FakeGitHub()
        with self.assertRaises(github.Error):
            self.publish(api, output)
        self.assertEqual(api.calls, [])

    def test_incomplete_existing_asset_set_and_metadata_mismatch_are_refused(self):
        output = self.assembled()
        api = FakeGitHub()
        self.publish(api, output)
        api.assets.pop()
        api.calls.clear()
        with self.assertRaises(github.Error):
            self.publish(api, output, "missing.json")
        self.assertFalse(any(call[0] in ("POST", "PATCH", "UPLOAD") for call in api.calls))
        api.releases[0]["target_commitish"] = "other"
        with self.assertRaises(github.Error):
            self.publish(api, output, "metadata.json")

    def test_moved_remote_tag_prevents_all_publication_writes(self):
        output = self.assembled()
        api = FakeGitHub()
        api.tag = "d" * 40
        with self.assertRaises(github.Error):
            self.publish(api, output)
        self.assertFalse(any(call[0] in ("POST", "PATCH", "UPLOAD") for call in api.calls))


class Transport(unittest.TestCase):
    def test_download_redirect_does_not_forward_token(self):
        api = github.GitHub("secret-test-token")
        calls = []
        data = b"actual downloaded fixture"

        def open_request(request, timeout):
            calls.append(request)
            if len(calls) == 1:
                raise urllib.error.HTTPError(request.full_url, 302, "redirect",
                    {"Location": "https://release-assets.githubusercontent.com/path?signature=opaque"}, None)
            return io.BytesIO(data)

        api.opener.open = open_request
        self.assertEqual(api.download_digest({"id": 1, "size": len(data)}), hashlib.sha256(data).hexdigest())
        self.assertEqual(calls[0].get_header("Authorization"), "Bearer secret-test-token")
        self.assertIsNone(calls[1].get_header("Authorization"))

    def test_download_refuses_untrusted_redirect_and_wrong_length(self):
        api = github.GitHub("secret-test-token")
        for location in ("http://release-assets.githubusercontent.com/path", "https://example.invalid/file",
                         "https://release-assets.githubusercontent.com.evil.invalid/path"):
            with self.subTest(location=location):
                api.opener.open = lambda req, timeout: (_ for _ in ()).throw(urllib.error.HTTPError(req.full_url, 302,
                    "redirect", {"Location": location}, None))
                with self.assertRaises(github.Error):
                    api.download_digest({"id": 1, "size": 3})
        api.opener.open = lambda req, timeout: io.BytesIO(b"short")
        with self.assertRaises(github.Error):
            api.download_digest({"id": 1, "size": 9})

    def test_failure_message_never_includes_response_or_token(self):
        api = github.GitHub("secret-test-token")
        api.opener.open = lambda req, timeout: (_ for _ in ()).throw(urllib.error.HTTPError(req.full_url, 403,
            "body echoes secret-test-token", {}, io.BytesIO(b"private service body")))
        with self.assertRaises(github.Error) as failure:
            api.request("POST", "/repos/FernandoX7/GitTurtle/releases", {})
        self.assertNotIn("secret-test-token", str(failure.exception))
        self.assertNotIn("private", str(failure.exception))


class UpdateFeedWorkflowTests(Fixture):
    """End-to-end release workflow update signing & assemble tests with ephemeral synthetic keys."""

    def _load_feed_test_helpers(self):
        path = Path(__file__).with_name("test_update_feed.py")
        sp = importlib.util.spec_from_file_location("gt_test_update_feed_helpers", path)
        mod = importlib.util.module_from_spec(sp)
        sp.loader.exec_module(mod)
        return mod

    def test_preflight_refuses_ad_hoc_macos_with_sign_updates(self):
        env = {**environment(context((MAC,), signed=False)),
               "GITHUB_OUTPUT": str(self.root / "out"),
               "RELEASE_PLATFORMS": "macos", "RELEASE_MACOS_SIGNING": "ad-hoc",
               "RELEASE_SIGN_UPDATES": "true",
               "RELEASE_QUALITY_RUN": "45", "RELEASE_PUBLISH": "false",
               "RELEASE_TAG": "v0.1.0", "RELEASE_VERSION": "0.1.0",
               "RELEASE_COMMIT": SHA, "RELEASE_TAG_OBJECT": TAG}
        with patch.dict(os.environ, env, clear=True):
            with self.assertRaisesRegex(github.Error, "notarized macOS signing"):
                release.preflight(None)

    def test_sign_updates_roundtrip_activation_pre_append_refusal_and_tamper_refusal(self):
        helpers = self._load_feed_test_helpers()
        mac_seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        mac_priv, mac_pub = helpers._make_sparkle_keypair(mac_seed)
        lin_seed = bytes.fromhex("4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb")
        lin_keynum = b"\x11\x22\x33\x44\x55\x66\x77\x88"
        lin_key_text, lin_pub = helpers._make_minisign_keypair(lin_seed, lin_keynum, encrypted=True)
        fake_sign_update = helpers._write_fake_sign_update(self.root)
        fake_minisign = helpers._write_fake_minisign(self.root, expected_password="ephemeral-passphrase")

        self.ctx = context((*LINUX_TARGETS, MAC), signed=True, build_number=1, sign_updates=True,
                           release_summary="Initial signed test release.")
        # Mutating release_summary must invalidate approval_sha256.
        tampered_ctx = copy.deepcopy(self.ctx)
        tampered_ctx["release_summary"] = "Tampered summary text."
        with self.assertRaises(github.Error):
            release.context_from_env(environment(tampered_ctx))
        # Dual-control activation requires exact per-environment approval digest.
        for var in ("GITTURTLE_SPARKLE_SIGNING_CONTEXT", "GITTURTLE_LINUX_SIGNING_CONTEXT", "GITTURTLE_APT_SIGNING_CONTEXT"):
            with self.assertRaises(github.Error):
                github.require_activation(self.ctx, {}, var)
            github.require_activation(self.ctx, {var: self.ctx["approval_sha256"]}, var)

        # Stage full valid Sparkle 2.10.1 + stapled CodeResources macOS notarized archive
        # (with distinct pre-append final_archive vs post-append release_archive) and both Linux archives.
        import plistlib
        mac_dir, _, _ = self.package(MAC, ctx=self.ctx, signing="developer-id-notarized",
                                     name=f"GitTurtle-0.1.0-{MAC}-{SHA[:12]}-notarized.zip")
        mac_zip = mac_dir / f"GitTurtle-0.1.0-{MAC}-{SHA[:12]}-notarized.zip"
        plist_bytes = plistlib.dumps({
            "CFBundleIdentifier": "com.gitturtle.GitTurtle",
            "CFBundleExecutable": "gitturtle",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.1.0",
            "CFBundleVersion": "1",
            "SUPublicEDKey": mac_pub,
            **release.macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
        })
        arm64 = release.macos_bundle.ARM64_MACHO_PREFIX + b"\x00" * 24
        fw = "GitTurtle.app/Contents/Frameworks/Sparkle.framework"
        vb = f"{fw}/Versions/B"
        with zipfile.ZipFile(mac_zip, "a") as zf:
            for d in (
                "GitTurtle.app/Contents/Frameworks/",
                f"{fw}/", f"{fw}/Versions/", f"{vb}/", f"{vb}/Resources/",
                f"{vb}/Updater.app/", f"{vb}/Updater.app/Contents/", f"{vb}/Updater.app/Contents/MacOS/",
            ):
                di = zipfile.ZipInfo(d)
                di.create_system = 3
                di.external_attr = (stat.S_IFDIR | 0o755) << 16
                zf.writestr(di, b"")
            for name, mode, data in (
                ("GitTurtle.app/Contents/Info.plist", 0o644, plist_bytes),
                ("GitTurtle.app/Contents/CodeResources", 0o644, b"stapled-ticket"),
                (f"{vb}/Sparkle", 0o755, arm64),
                (f"{vb}/Autoupdate", 0o755, arm64),
                (f"{vb}/Updater.app/Contents/MacOS/Updater", 0o755, arm64),
                (f"{vb}/Resources/Info.plist", 0o644, plistlib.dumps({
                    "CFBundleIdentifier": "org.sparkle-project.Sparkle",
                    "CFBundleShortVersionString": release.macos_bundle.SPARKLE_VERSION,
                    "CFBundleVersion": release.macos_bundle.SPARKLE_BUNDLE_VERSION,
                    "LSMinimumSystemVersion": release.macos_bundle.MIN_MACOS_VERSION,
                })),
                (f"{vb}/Updater.app/Contents/Info.plist", 0o644, plistlib.dumps({
                    "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
                    "CFBundleShortVersionString": release.macos_bundle.SPARKLE_VERSION,
                    "CFBundleVersion": release.macos_bundle.SPARKLE_BUNDLE_VERSION,
                    "LSMinimumSystemVersion": release.macos_bundle.MIN_MACOS_VERSION,
                })),
            ):
                fi = zipfile.ZipInfo(name)
                fi.create_system = 3
                fi.external_attr = (stat.S_IFREG | mode) << 16
                zf.writestr(fi, data)
            for rel, tgt in sorted(release.macos_bundle.ALLOWED_SYMLINKS.items()):
                li = zipfile.ZipInfo(f"GitTurtle.app/{rel}")
                li.create_system = 3
                li.external_attr = (stat.S_IFLNK | 0o755) << 16
                zf.writestr(li, tgt.encode("ascii"))
        zip_rec = github.file_record(mac_zip)
        Path(str(mac_zip) + ".sha256").write_text(f"{zip_rec['sha256']}  {mac_zip.name}\n")
        outer_path = Path(str(mac_zip) + ".manifest.json")
        outer_data = json.loads(outer_path.read_text())
        outer_data.update(archive_sha256=zip_rec["sha256"], archive_bytes=zip_rec["bytes"])
        outer_path.write_bytes(github.canonical(outer_data))
        report_path = mac_dir / "signing-result.json"
        report_data = json.loads(report_path.read_text())
        report_data["sparkle_public_ed_key"] = mac_pub
        report_data["release_archive"] = zip_rec
        report_data["final_archive"] = {"name": zip_rec["name"], "sha256": "1" * 64, "bytes": 10}
        report_path.write_bytes(github.canonical(report_data))
        self.mutate_receipt(mac_dir, lambda r: (
            r["expected"].update(archive_sha256=zip_rec["sha256"], manifest_sha256=release.package_id.digest(outer_path)),
            r.update(signing_report_sha256=release.package_id.digest(report_path)),
        ))
        self.package(LINUX_X86, ctx=self.ctx)
        self.package(LINUX_ARM, ctx=self.ctx)

        # Pre-append refusal: when final_archive.sha256 == release_archive.sha256, sign-sparkle-input refuses!
        pre_append_dir = self.root / "pre-append-mac"
        shutil.copytree(mac_dir, pre_append_dir)
        bad_report = json.loads((pre_append_dir / "signing-result.json").read_text())
        bad_report["final_archive"] = dict(bad_report["release_archive"])
        (pre_append_dir / "signing-result.json").write_bytes(github.canonical(bad_report))
        self.mutate_receipt(pre_append_dir, lambda r: r.update(signing_report_sha256=release.package_id.digest(pre_append_dir / "signing-result.json")))
        with patch.object(release, "local_identity"), patch.object(release, "api", return_value=FakeGitHub()):
            with self.assertRaisesRegex(github.Error, "pre-append"):
                release.sign_sparkle_input(types.SimpleNamespace(directory=pre_append_dir), self.ctx)

        gh_out = self.root / "gh-out.txt"
        with patch.object(release, "local_identity"), patch.object(release, "api", return_value=FakeGitHub()), \
                patch.dict(os.environ, {"GITHUB_OUTPUT": str(gh_out)}):
            release.sign_sparkle_input(types.SimpleNamespace(directory=mac_dir), self.ctx)
            release.sign_linux_input(types.SimpleNamespace(directory=self.inputs), self.ctx)
        parsed = dict(line.split("=", 1) for line in gh_out.read_text().splitlines())

        notes_src = self.root / "notes.html"
        notes_src.write_bytes(release.update_feed.render_release_notes_html("0.1.0", "Initial signed test release.", []))
        # Also exercise Sparkle .delta propagation through sign-macos -> finish-sparkle-signing -> assemble -> publish.
        deltas_dir = self.root / "macos-deltas"
        deltas_dir.mkdir()
        delta_name = "GitTurtle-0.1.0-from-0.0.9-aarch64-apple-darwin.delta"
        delta_file = deltas_dir / delta_name
        delta_file.write_bytes(b"synthetic-sparkle-delta-v4-payload")
        # Use build=2 for this test? Keep build=1 in this test and verify deltas in a dedicated build=2 test below.
        mac_sign_out = self.root / "mac-sign-out"
        release.update_feed.sign_macos(
            version="0.1.0",
            build=1,
            commit=SHA,
            published_at="2026-12-05T18:00:00Z",
            zip_path=Path(parsed["zip"]),
            dmg_path=Path(parsed["dmg"]),
            notes_html_path=notes_src,
            output_dir=mac_sign_out,
            public_key=mac_pub,
            private_key_env_value=mac_priv,
            sign_update_bin=fake_sign_update,
            signing_result_path=Path(parsed["signing_result"]),
            flat_notes_name=parsed["notes_name"],
        )
        lin_sign_out = self.root / "lin-sign-out"
        release.update_feed.sign_linux(
            version="0.1.0",
            build=1,
            commit=SHA,
            published_at="2026-12-05T18:00:00Z",
            x86_64_path=Path(parsed["x86_64_archive"]),
            aarch64_path=Path(parsed["aarch64_archive"]),
            summary="Initial signed Linux release.",
            output_dir=lin_sign_out,
            public_keys=[lin_pub],
            private_key_env_value=lin_key_text,
            password_env_value="ephemeral-passphrase",
            minisign_bin=fake_minisign,
        )

        apt_helpers_spec = importlib.util.spec_from_file_location("gt_test_apt_helpers", Path(__file__).with_name("test_apt_repo.py"))
        apt_helpers = importlib.util.module_from_spec(apt_helpers_spec)
        apt_helpers_spec.loader.exec_module(apt_helpers)
        # Replace dummy .deb bytes in Linux fixtures with valid ar+control.tar.gz .deb archives so real dpkg-deb -f works.
        for target in LINUX_TARGETS:
            pkg_dir = self.inputs / f"release-package-{target}-123-1"
            dname = release.deb_name(self.ctx, target)
            dpath = pkg_dir / dname
            darch = release.DEB_ARCHS[target]
            real_deb = apt_helpers.make_synthetic_deb(
                pkg_dir, version="0.1.0", commit=SHA, arch=darch,
                payload_seed=self.executable(target),
            )
            self.assertEqual(real_deb, dpath)
            deb_rec = github.file_record(dpath)
            Path(str(dpath) + ".sha256").write_text(f"{deb_rec['sha256']}  {dname}\n")
            dman_path = Path(str(dpath) + ".manifest.json")
            dman = json.loads(dman_path.read_text())
            dman.update(archive_sha256=deb_rec["sha256"], archive_bytes=deb_rec["bytes"])
            dman_path.write_bytes(github.canonical(dman))
            self.mutate_receipt(pkg_dir, lambda r, dr=deb_rec, mp=dman_path: r["deb"].update(
                archive_sha256=dr["sha256"], manifest_sha256=release.package_id.digest(mp), bytes=dr["bytes"],
            ))
            self._register_deb_fixture(dpath, target=target, version="0.1.0", binary=self.executable(target))
        has_gpg = bool(shutil.which("gpg", path="/usr/bin:/bin") and shutil.which("gpgv", path="/usr/bin:/bin"))
        apt_upd_dir = self.inputs / "release-apt-123-1"
        if has_gpg:
            apt_gh_out = self.root / "apt-gh-out.txt"
            with patch.object(release, "local_identity"), patch.object(release, "api", return_value=FakeGitHub()), \
                    patch.object(release.packages, "run", side_effect=lambda argv, **_: self._run_fake_deb_tool(argv)), \
                    patch.dict(os.environ, {"GITHUB_OUTPUT": str(apt_gh_out)}):
                release.sign_apt_input(types.SimpleNamespace(directory=self.inputs), self.ctx)
            apt_parsed = dict(line.split("=", 1) for line in apt_gh_out.read_text().splitlines())
            gpg_keys = apt_helpers.generate_ephemeral_gpg_keypair(self.root)
            keyring_asc = self.root / "gitturtle-archive-keyring.asc"
            keyring_asc.write_bytes(gpg_keys["pub_asc"])
            apt_sign_out = self.root / "apt-sign-out"
            release.apt_repo.sign_apt_repo(
                version="0.1.0",
                commit=SHA,
                published_at="2026-12-05T18:00:00Z",
                amd64_deb=Path(apt_parsed["amd64_deb"]),
                arm64_deb=Path(apt_parsed["arm64_deb"]),
                expected_amd64_sha256=apt_parsed["amd64_sha256"],
                expected_arm64_sha256=apt_parsed["arm64_sha256"],
                keyring_asc_path=keyring_asc,
                output_dir=apt_sign_out,
                primary_fingerprint=gpg_keys["primary_fingerprint"],
                signing_subkey_fingerprints=[gpg_keys["subkey_fingerprint"]],
                expected_public_key_sha256=gpg_keys["pub_sha256"],
                private_key_env_value=gpg_keys["sub_sec_asc"],
                passphrase_env_value=gpg_keys["passphrase"],
            )
            fake_apt_cfg = {
                "repo_url": "https://gitturtle.com/apt/",
                "suite": "stable",
                "component": "main",
                "architectures": ["amd64", "arm64"],
                "retain_versions": 3,
                "keyring_url": "https://gitturtle.com/apt/gitturtle-archive-keyring.asc",
                "primary_fingerprint": gpg_keys["primary_fingerprint"],
                "signing_subkey_fingerprints": [gpg_keys["subkey_fingerprint"]],
                "public_key_sha256": gpg_keys["pub_sha256"],
            }
        else:
            fake_apt_cfg = {
                "repo_url": "https://gitturtle.com/apt/",
                "suite": "stable",
                "component": "main",
                "architectures": ["amd64", "arm64"],
                "retain_versions": 3,
                "keyring_url": "https://gitturtle.com/apt/gitturtle-archive-keyring.asc",
                "primary_fingerprint": "A" * 40,
                "signing_subkey_fingerprints": ["B" * 40],
                "public_key_sha256": "0" * 64,
            }
            apt_sign_out = self.root / "apt-sign-out"
            (apt_sign_out / "apt/dists/stable").mkdir(parents=True)
            (apt_sign_out / "apt/dists/stable/InRelease").write_text("stub")
            (apt_sign_out / "_redirects.apt").write_text("")
            (apt_sign_out / "apt-signing-result.json").write_text(json.dumps({
                "schema_version": 1, "version": "0.1.0", "source_revision": SHA,
                "primary_fingerprint": "A" * 40,
                "signing_subkey_fingerprint": "B" * 40,
                "public_key_sha256": "0" * 64,
                "retained_versions": ["0.1.0"],
                "inrelease": {"sha256": "c" * 64}, "self_verification": "passed",
            }))

        fake_cfg = {
            "schema_version": 1,
            "build_number": 1,
            "macos": {"sparkle_public_ed_key": mac_pub},
            "linux": {"minisign_public_keys": [lin_pub]},
            "apt": fake_apt_cfg,
        }
        mac_upd_dir = self.inputs / "release-update-macos-123-1"
        lin_upd_dir = self.inputs / "release-update-linux-123-1"
        verify_apt_ctx = (
            patch.object(
                release.apt_repo, "verify_apt_repo",
                return_value={
                    "inrelease_sha256": "c" * 64,
                    "signature": {"signing_subkey_fingerprint": "B" * 40},
                    "versions": ["0.1.0"],
                },
            )
            if not has_gpg
            else contextlib.nullcontext()
        )
        with patch.object(release, "local_identity"), \
                patch.object(release.update_feed, "load_config", return_value=fake_cfg), \
                patch.object(release.apt_repo, "load_apt_config", return_value=fake_apt_cfg), \
                verify_apt_ctx:
            release.finish_sparkle_signing(
                types.SimpleNamespace(directory=mac_dir, signing=mac_sign_out, deltas_dir=None, output=mac_upd_dir), self.ctx,
            )
            release.finish_linux_signing(
                types.SimpleNamespace(directory=self.inputs, signing=lin_sign_out, output=lin_upd_dir), self.ctx,
            )
            release.finish_apt_signing(
                types.SimpleNamespace(directory=self.inputs, signing=apt_sign_out, output=apt_upd_dir), self.ctx,
            )
            assembled = self.assemble(ctx=self.ctx, name="assembled-signed-updates")

        sums = (assembled / "SHA256SUMS").read_text()
        manifest = json.loads((assembled / "release-manifest.json").read_bytes())
        expected_deb_assets = {
            release.deb_name(self.ctx, target) + suffix
            for target in LINUX_TARGETS
            for suffix in ("", ".sha256", ".manifest.json")
        }
        expected_update_assets = {
            "appcast.xml",
            "GitTurtle-0.1.0-macos-notes.html",
            "macos-update-signing-result.json",
            "linux.json",
            "linux.json.minisig",
            f"GitTurtle-0.1.0-{SHA[:12]}-linux-x86_64-release.tar.gz.minisig",
            f"GitTurtle-0.1.0-{SHA[:12]}-linux-aarch64-release.tar.gz.minisig",
            "linux-update-signing-result.json",
        }
        asset_names = {item["name"] for item in manifest["assets"]}
        self.assertTrue(expected_update_assets <= asset_names)
        self.assertTrue(expected_deb_assets <= asset_names)
        # APT metadata stays out of GitHub Release assets (30 manifest assets), while recorded in update_feeds["apt"].
        self.assertEqual(len(manifest["assets"]), 30)
        for name in (*expected_update_assets, *expected_deb_assets):
            self.assertIn(f"{release.package_id.digest(assembled / name)}  {name}\n", sums)
        self.assertEqual(set(manifest["update_feeds"]), {"macos", "linux", "apt"})
        self.assertEqual(manifest["update_feeds"]["apt"]["artifact"], "release-apt-123-1")
        self.assertNotIn("InRelease", asset_names)
        # sign-linux-updates signs strictly .tar.gz + linux.json, never .deb.
        self.assertFalse(any(".deb" in p.name for p in lin_upd_dir.iterdir()))

        # Full linux,macos + notarized + sign_updates publication uploads all 31 assets
        # (30 manifest assets + release-manifest.json) including both .deb packages, without APT clutter.
        api = FakeGitHub()
        pub_result = github.publish(api, self.ctx, assembled, self.root / "full-publish-result.json")
        self.assertEqual(pub_result["status"], "published")
        self.assertEqual(len(api.assets), 31)
        published_names = {item["name"] for item in api.assets}
        self.assertIn("release-manifest.json", published_names)
        self.assertTrue(expected_deb_assets <= published_names)
        notes = (assembled / "RELEASE_NOTES.md").read_text()
        for target in LINUX_TARGETS:
            self.assertIn(release.deb_name(self.ctx, target), notes)
        self.assertIn("Debian/Ubuntu APT repository metadata", notes)

        # Unexpected top-level empty directory in release-apt artifact is rejected (M7).
        stray_dir = apt_upd_dir / "unexpected-empty-dir"
        stray_dir.mkdir()
        with self.assertRaisesRegex(release.Error, "top-level entries"):
            release._verify_apt_artifact_receipt(apt_upd_dir, self.ctx)
        stray_dir.rmdir()

        # Verify a 1-bit tamper in APT InRelease (even with updated receipt) fails assemble when gpgv is present!
        if has_gpg:
            for sub in self.inputs.iterdir():
                if (sub / "extracted").is_dir():
                    shutil.rmtree(sub / "extracted")
            inrel_file = apt_upd_dir / "apt/dists/stable/InRelease"
            orig_inrel = inrel_file.read_bytes()
            tampered_inrel = bytearray(orig_inrel)
            pos = orig_inrel.index(b"Origin: GitTurtle") + 8
            tampered_inrel[pos] ^= 0x01
            inrel_file.write_bytes(bytes(tampered_inrel))
            apt_rec_path = apt_upd_dir / "receipt.json"
            apt_rec = json.loads(apt_rec_path.read_text())
            apt_rec["files"]["apt/dists/stable/InRelease"] = {
                "bytes": len(tampered_inrel),
                "sha256": release.package_id.digest(inrel_file),
            }
            apt_rec_path.write_bytes(github.canonical(apt_rec))
            with patch.object(release, "local_identity"), \
                    patch.object(release.update_feed, "load_config", return_value=fake_cfg), \
                    patch.object(release.apt_repo, "load_apt_config", return_value=fake_apt_cfg), \
                    self.assertRaises(release.apt_repo.AptRepoError):
                self.assemble(ctx=self.ctx, name="assembled-tampered-apt")
            inrel_file.write_bytes(orig_inrel)
            apt_rec["files"]["apt/dists/stable/InRelease"] = {
                "bytes": len(orig_inrel),
                "sha256": release.package_id.digest(inrel_file),
            }
            apt_rec_path.write_bytes(github.canonical(apt_rec))

        # Remove extracted verification subdirs left by earlier assemble() calls, then
        # verify a 1-bit tamper in appcast.xml (even with updated receipt digest) fails assemble!
        for sub in self.inputs.iterdir():
            if (sub / "extracted").is_dir():
                shutil.rmtree(sub / "extracted")
        appcast_file = mac_upd_dir / "appcast.xml"
        appcast_bytes = bytearray(appcast_file.read_bytes())
        appcast_bytes[10] ^= 0x01
        appcast_file.write_bytes(bytes(appcast_bytes))
        self.mutate_receipt(mac_upd_dir, lambda r: r["files"].update({"appcast.xml": github.file_record(appcast_file)}))
        with patch.object(release, "local_identity"), \
                patch.object(release.update_feed, "load_config", return_value=fake_cfg), \
                patch.object(release.apt_repo, "load_apt_config", return_value=fake_apt_cfg), \
                verify_apt_ctx, \
                self.assertRaises(release.update_feed.FeedError):
            self.assemble(ctx=self.ctx, name="assembled-tampered-appcast")
        self.assertFalse((self.root / "assembled-tampered-appcast/release-manifest.json").exists())

    def test_macos_delta_propagation_and_tamper_refusal_in_assemble(self):
        helpers = self._load_feed_test_helpers()
        mac_seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
        mac_priv, mac_pub = helpers._make_sparkle_keypair(mac_seed)
        fake_sign_update = helpers._write_fake_sign_update(self.root)
        self.ctx = context((MAC,), signed=True, build_number=2, sign_updates=True,
                           release_summary="Signed macOS release with verified delta.")
        import plistlib
        mac_dir, _, _ = self.package(MAC, ctx=self.ctx, signing="developer-id-notarized",
                                     name=f"GitTurtle-0.1.0-{MAC}-{SHA[:12]}-notarized.zip")
        mac_zip = mac_dir / f"GitTurtle-0.1.0-{MAC}-{SHA[:12]}-notarized.zip"
        plist_bytes = plistlib.dumps({
            "CFBundleIdentifier": "com.gitturtle.GitTurtle",
            "CFBundleExecutable": "gitturtle",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.1.0",
            "CFBundleVersion": "2",
            "SUPublicEDKey": mac_pub,
            **release.macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
        })
        arm64 = release.macos_bundle.ARM64_MACHO_PREFIX + b"\x00" * 24
        fw = "GitTurtle.app/Contents/Frameworks/Sparkle.framework"
        vb = f"{fw}/Versions/B"
        with zipfile.ZipFile(mac_zip, "a") as zf:
            for d in (
                "GitTurtle.app/Contents/Frameworks/",
                f"{fw}/", f"{fw}/Versions/", f"{vb}/", f"{vb}/Resources/",
                f"{vb}/Updater.app/", f"{vb}/Updater.app/Contents/", f"{vb}/Updater.app/Contents/MacOS/",
            ):
                di = zipfile.ZipInfo(d)
                di.create_system = 3
                di.external_attr = (stat.S_IFDIR | 0o755) << 16
                zf.writestr(di, b"")
            for name, mode, data in (
                ("GitTurtle.app/Contents/Info.plist", 0o644, plist_bytes),
                ("GitTurtle.app/Contents/CodeResources", 0o644, b"stapled-ticket"),
                (f"{vb}/Sparkle", 0o755, arm64),
                (f"{vb}/Autoupdate", 0o755, arm64),
                (f"{vb}/Updater.app/Contents/MacOS/Updater", 0o755, arm64),
                (f"{vb}/Resources/Info.plist", 0o644, plistlib.dumps({
                    "CFBundleIdentifier": "org.sparkle-project.Sparkle",
                    "CFBundleShortVersionString": release.macos_bundle.SPARKLE_VERSION,
                    "CFBundleVersion": release.macos_bundle.SPARKLE_BUNDLE_VERSION,
                    "LSMinimumSystemVersion": release.macos_bundle.MIN_MACOS_VERSION,
                })),
                (f"{vb}/Updater.app/Contents/Info.plist", 0o644, plistlib.dumps({
                    "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
                    "CFBundleShortVersionString": release.macos_bundle.SPARKLE_VERSION,
                    "CFBundleVersion": release.macos_bundle.SPARKLE_BUNDLE_VERSION,
                    "LSMinimumSystemVersion": release.macos_bundle.MIN_MACOS_VERSION,
                })),
            ):
                fi = zipfile.ZipInfo(name)
                fi.create_system = 3
                fi.external_attr = (stat.S_IFREG | mode) << 16
                zf.writestr(fi, data)
            for rel, tgt in sorted(release.macos_bundle.ALLOWED_SYMLINKS.items()):
                li = zipfile.ZipInfo(f"GitTurtle.app/{rel}")
                li.create_system = 3
                li.external_attr = (stat.S_IFLNK | 0o755) << 16
                zf.writestr(li, tgt.encode("ascii"))
        zip_rec = github.file_record(mac_zip)
        Path(str(mac_zip) + ".sha256").write_text(f"{zip_rec['sha256']}  {mac_zip.name}\n")
        outer_path = Path(str(mac_zip) + ".manifest.json")
        outer_data = json.loads(outer_path.read_text())
        outer_data.update(archive_sha256=zip_rec["sha256"], archive_bytes=zip_rec["bytes"])
        outer_path.write_bytes(github.canonical(outer_data))
        report_path = mac_dir / "signing-result.json"
        report_data = json.loads(report_path.read_text())
        report_data["sparkle_public_ed_key"] = mac_pub
        report_data["release_archive"] = zip_rec
        report_data["final_archive"] = {"name": zip_rec["name"], "sha256": "1" * 64, "bytes": 10}
        report_path.write_bytes(github.canonical(report_data))
        self.mutate_receipt(mac_dir, lambda r: (
            r["expected"].update(archive_sha256=zip_rec["sha256"], manifest_sha256=release.package_id.digest(outer_path)),
            r.update(signing_report_sha256=release.package_id.digest(report_path)),
        ))

        deltas_dir = self.root / "deltas-in"
        deltas_dir.mkdir()
        delta_name = "GitTurtle-0.1.0-from-0.0.9-aarch64-apple-darwin.delta"
        delta_path = deltas_dir / delta_name
        delta_path.write_bytes(b"verified-binary-delta-payload-bytes")
        notes_src = self.root / "delta-notes.html"
        notes_src.write_bytes(release.update_feed.render_release_notes_html("0.1.0", "Release with delta.", []))
        mac_sign_out = self.root / "mac-delta-sign-out"
        release.update_feed.sign_macos(
            version="0.1.0", build=2, commit=SHA, published_at="2026-12-06T18:00:00Z",
            zip_path=mac_zip, dmg_path=mac_dir / release.notarized_dmg_name(self.ctx),
            notes_html_path=notes_src, output_dir=mac_sign_out,
            public_key=mac_pub, private_key_env_value=mac_priv,
            sign_update_bin=fake_sign_update, signing_result_path=report_path,
            flat_notes_name=release.macos_notes_asset_name(self.ctx),
            deltas=[release.update_feed._parse_delta_arg(f"{delta_path}|1|468528|de,en")],
        )
        fake_cfg = {"schema_version": 1, "build_number": 2, "macos": {"sparkle_public_ed_key": mac_pub}, "linux": {"minisign_public_keys": []}}
        mac_upd_dir = self.inputs / "release-update-macos-123-1"
        with patch.object(release, "local_identity"), patch.object(release.update_feed, "load_config", return_value=fake_cfg):
            # Missing --deltas-dir when appcast declares deltas must fail closed.
            with self.assertRaisesRegex(github.Error, "--deltas-dir"):
                release.finish_sparkle_signing(
                    types.SimpleNamespace(directory=mac_dir, signing=mac_sign_out, deltas_dir=None, output=self.root / "bad-no-delta"), self.ctx,
                )
            release.finish_sparkle_signing(
                types.SimpleNamespace(directory=mac_dir, signing=mac_sign_out, deltas_dir=deltas_dir, output=mac_upd_dir), self.ctx,
            )
            assembled = self.assemble(ctx=self.ctx, name="assembled-with-delta")

        manifest = json.loads((assembled / "release-manifest.json").read_bytes())
        asset_names = {item["name"] for item in manifest["assets"]}
        self.assertIn(delta_name, asset_names)
        self.assertIn(delta_name, (assembled / "SHA256SUMS").read_text())
        self.assertIn(delta_name, (assembled / "RELEASE_NOTES.md").read_text())

        # 1-bit tamper in copied .delta (even with updated receipt) must fail assemble EdDSA check!
        for sub in self.inputs.iterdir():
            if (sub / "extracted").is_dir():
                shutil.rmtree(sub / "extracted")
        copied_delta = mac_upd_dir / delta_name
        tampered = bytearray(copied_delta.read_bytes())
        tampered[0] ^= 0x01
        copied_delta.write_bytes(bytes(tampered))
        self.mutate_receipt(mac_upd_dir, lambda r: r["files"].update({delta_name: github.file_record(copied_delta)}))
        with patch.object(release, "local_identity"), \
                patch.object(release.update_feed, "load_config", return_value=fake_cfg), \
                self.assertRaises(release.update_feed.FeedError):
            self.assemble(ctx=self.ctx, name="assembled-tampered-delta")

    def test_release_workflow_downloads_use_explicit_artifact_names_not_pattern(self):
        """actions/download-artifact v8 drops the artifact subdirectory when pattern matches 1 item."""
        text = (release.ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        lines = text.splitlines()
        download_indices = [i for i, line in enumerate(lines) if "uses: actions/download-artifact@" in line]
        self.assertGreaterEqual(len(download_indices), 10)
        for idx in download_indices:
            block = []
            for follow in lines[idx + 1:]:
                stripped = follow.lstrip()
                if stripped.startswith("- ") and (len(follow) - len(stripped)) <= 6:
                    break
                if follow and not follow.startswith(" "):
                    break
                block.append(stripped)
            joined = "\n".join(block)
            self.assertNotIn("pattern:", joined, f"download-artifact at line {idx + 1} must use explicit name:")
            self.assertIn("name:", joined, f"download-artifact at line {idx + 1} missing explicit name:")
            self.assertIn("digest-mismatch: error", joined)

    def test_release_workflow_publish_overrides_implicit_success_for_skipped_ancestors(self):
        """GitHub Actions implicit success() skips publish when any transitive ancestor was skipped."""
        text = (release.ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        publish_block = text.split("\n  publish:\n", 1)[1].split("\n    steps:\n", 1)[0]
        self.assertIn("needs: [context, assemble]", publish_block)
        self.assertIn("!cancelled()", publish_block)
        self.assertIn("inputs.publish", publish_block)
        self.assertIn("needs.context.result == 'success'", publish_block)
        self.assertIn("needs.assemble.result == 'success'", publish_block)

    def test_release_workflow_preserves_attestation_signing_upload_and_context_invariants(self):
        text = (release.ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertEqual(release.packages.HOSTED_UPLOAD_PLATFORMS, frozenset({"linux"}))

        publish_job = text.split("\n  publish:\n", 1)[1]
        self.assertIn("uses: actions/attest-build-provenance@", publish_job)
        self.assertIn("subject-checksums: ${{ runner.temp }}/release-publication/SHA256SUMS", publish_job)

        linux_sign_job = text.split("\n  sign-linux-updates:\n", 1)[1].split("\n  sign-apt:\n", 1)[0]
        self.assertIn("--x86-64 \"$X86_ARCHIVE\"", linux_sign_job)
        self.assertIn("--aarch64 \"$ARM_ARCHIVE\"", linux_sign_job)
        self.assertNotIn(".deb", linux_sign_job)

        apt_sign_job = text.split("\n  sign-apt:\n", 1)[1].split("\n  assemble:\n", 1)[0]
        self.assertIn("environment: gitturtle-apt-signing", apt_sign_job)
        self.assertIn("vars.GITTURTLE_APT_SIGNING_CONTEXT", apt_sign_job)
        self.assertIn("secrets.APT_GPG_PRIVATE_KEY", apt_sign_job)

        post_pr_job = text.split("\n  post-release-pr:\n", 1)[1]
        self.assertIn("needs: [context, assemble, publish]", post_pr_job)
        self.assertIn("!cancelled()", post_pr_job)
        self.assertIn("needs.publish.result == 'success'", post_pr_job)
        self.assertIn("inputs.sign_updates", post_pr_job)
        self.assertIn("pull-requests: write", post_pr_job)
        self.assertIn("persist-credentials: false", post_pr_job)
        self.assertIn("scripts/release/prepare-post-release.py", post_pr_job)
        self.assertIn("--expected-manifest-sha256", post_pr_job)
        self.assertIn("--check-env-context", post_pr_job)
        self.assertNotIn("secrets.", post_pr_job)
        self.assertNotIn("environment:", post_pr_job)
        self.assertIn("secrets.APT_GPG_KEY_PASSPHRASE", apt_sign_job)
        self.assertNotIn("LINUX_MINISIGN_PRIVATE_KEY", apt_sign_job)
        self.assertNotIn("SPARKLE_EDDSA_PRIVATE_KEY", apt_sign_job)
        self.assertNotIn("GITTURTLE_SIGNING_P12_BASE64", apt_sign_job)

        sparkle_job = text.split("\n  sign-sparkle:\n", 1)[1].split("\n  sign-linux-updates:\n", 1)[0]
        delta_pos = sparkle_job.index("scripts/release/macos_deltas.py")
        secret_pos = sparkle_job.index("secrets.SPARKLE_EDDSA_PRIVATE_KEY")
        self.assertLess(delta_pos, secret_pos, "BinaryDelta pre-step must run strictly before Sparkle EdDSA key exposure")

        # GITTURTLE_*_CONTEXT must only be read from protected environment vars, never hardcoded/assigned in workflow env.
        context_assignments = re.findall(r"GITTURTLE_[A-Z_]*CONTEXT\s*:\s*(.+)", text)
        self.assertTrue(context_assignments)
        for expr in context_assignments:
            self.assertRegex(expr.strip(), r"^\$\{\{\s*vars\.GITTURTLE_[A-Z_]*CONTEXT\s*\}\}$")

    def test_release_workflow_decouples_linux_and_macos_builds_and_avoids_devnull_gitconfig(self):
        text = (release.ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertNotIn("GIT_CONFIG_GLOBAL: /dev/null", text)
        build_linux = text.split("\n  build-linux:\n", 1)[1].split("\n  build-macos:\n", 1)[0]
        build_macos = text.split("\n  build-macos:\n", 1)[1].split("\n  sign:\n", 1)[0]
        sign_job = text.split("\n  sign:\n", 1)[1].split("\n  sign-sparkle:\n", 1)[0]
        linux_sign = text.split("\n  sign-linux-updates:\n", 1)[1].split("\n  sign-apt:\n", 1)[0]
        apt_sign = text.split("\n  sign-apt:\n", 1)[1].split("\n  assemble:\n", 1)[0]
        assemble_job = text.split("\n  assemble:\n", 1)[1].split("\n  publish:\n", 1)[0]

        for name, block in (("build-linux", build_linux), ("build-macos", build_macos)):
            self.assertIn('GIT_CONFIG_GLOBAL=%s/gitturtle-ci-gitconfig', block, name)
            self.assertNotIn("vendor-reuse", block, name)
        self.assertIn("if: needs.context.outputs.linux == 'true'", build_linux)
        self.assertIn("if: needs.context.outputs.macos == 'true'", build_macos)
        self.assertIn("needs: [context, build-macos]", sign_job)
        self.assertIn("needs: [context, build-linux]", linux_sign)
        self.assertIn("needs: [context, build-linux]", apt_sign)
        self.assertIn("needs: [context, build-linux, build-macos, sign, sign-sparkle, sign-linux-updates, sign-apt]", assemble_job)
        self.assertIn("needs.build-linux.result == 'success' || (needs.build-linux.result == 'skipped' && needs.context.outputs.linux != 'true')", assemble_job)
        self.assertIn("needs.build-macos.result == 'success' || (needs.build-macos.result == 'skipped' && needs.context.outputs.macos != 'true')", assemble_job)

    def test_release_workflow_assemble_publish_and_post_release_pr_guards_cover_all_dispatch_combinations(self):
        """Evaluate exact release.yml job `if:` guards across all 3 platforms, signing modes, and update-signing flags."""
        text = (release.ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        body = text.split("\njobs:\n", 1)[1]
        parts = re.split(r"^  ([a-z][a-z0-9-]*):\n", body, flags=re.M)
        job_blocks = dict(zip(parts[1::2], parts[2::2]))

        def parse_job_meta(job_id: str) -> tuple[list[str], str]:
            header = job_blocks[job_id].split("\n    steps:\n", 1)[0]
            needs_m = re.search(r"^    needs:\s*(\[[^\]]+\]|\S+)\s*$", header, re.M)
            if not needs_m:
                needs = []
            elif needs_m.group(1).startswith("["):
                needs = [x.strip() for x in needs_m.group(1).strip("[]").split(",") if x.strip()]
            else:
                needs = [needs_m.group(1).strip()]
            if_m = re.search(r"^    if:\s*(.+)$", header, re.M)
            self.assertIsNotNone(if_m, f"{job_id} missing if: guard")
            first = if_m.group(1).strip()
            if first in (">-", ">", "|-", "|"):
                lines = []
                for line in header[if_m.end():].splitlines():
                    if not line.strip():
                        continue
                    if line.startswith("      "):
                        lines.append(line.strip())
                    else:
                        break
                expr = " ".join(lines)
            else:
                expr = first
            return needs, expr

        token_re = re.compile(r"\s*(?:(\|\||&&|==|!=|[()!])|('[^']*')|([A-Za-z_][A-Za-z0-9_.-]*(?:\(\))?))")

        def eval_expr(expr: str, *, inputs: dict[str, object], needs_ctx: dict[str, dict], is_cancelled: bool) -> bool:
            tokens: list[str] = []
            pos = 0
            while pos < len(expr):
                m = token_re.match(expr, pos)
                self.assertIsNotNone(m, f"Unrecognized token in release.yml if: {expr[pos:]!r}")
                tokens.append(m.group(1) or m.group(2) or m.group(3))
                pos = m.end()
            idx = 0

            def peek() -> str | None:
                return tokens[idx] if idx < len(tokens) else None

            def take() -> str:
                nonlocal idx
                tok = tokens[idx]
                idx += 1
                return tok

            def parse_or() -> object:
                val = parse_and()
                while peek() == "||":
                    take()
                    rhs = parse_and()
                    val = bool(val) or bool(rhs)
                return val

            def parse_and() -> object:
                val = parse_cmp()
                while peek() == "&&":
                    take()
                    rhs = parse_cmp()
                    val = bool(val) and bool(rhs)
                return val

            def parse_cmp() -> object:
                val = parse_unary()
                if peek() in ("==", "!="):
                    op = take()
                    rhs = parse_unary()
                    return (val == rhs) if op == "==" else (val != rhs)
                return val

            def parse_unary() -> object:
                if peek() == "!":
                    take()
                    return not bool(parse_unary())
                if peek() == "(":
                    take()
                    val = parse_or()
                    self.assertEqual(take(), ")")
                    return val
                tok = take()
                if tok.startswith("'") and tok.endswith("'"):
                    return tok[1:-1]
                if tok == "always()":
                    return True
                if tok == "cancelled()":
                    return is_cancelled
                if tok.startswith("inputs."):
                    return inputs[tok.split(".", 1)[1]]
                if tok.startswith("needs."):
                    segs = tok.split(".")
                    if len(segs) == 3 and segs[2] == "result":
                        return needs_ctx[segs[1]]["result"]
                    if len(segs) == 4 and segs[2] == "outputs":
                        return needs_ctx[segs[1]].get("outputs", {}).get(segs[3], "")
                raise AssertionError(f"Unsupported identifier in release.yml if: {tok!r}")

            result = bool(parse_or())
            self.assertEqual(idx, len(tokens), f"Trailing tokens in {expr!r}: {tokens[idx:]}")
            return result

        ordered_jobs = (
            "build-linux",
            "build-macos",
            "sign",
            "sign-sparkle",
            "sign-linux-updates",
            "sign-apt",
            "assemble",
            "publish",
            "post-release-pr",
        )
        meta = {job: parse_job_meta(job) for job in ordered_jobs}

        def transitive_ancestors(job: str) -> set[str]:
            seen: set[str] = set()
            stack = list(meta[job][0]) if job in meta else []
            while stack:
                dep = stack.pop()
                if dep in seen:
                    continue
                seen.add(dep)
                if dep in meta:
                    stack.extend(meta[dep][0])
            return seen

        ancestors_map = {job: transitive_ancestors(job) for job in ordered_jobs}

        def should_run(
            job: str,
            *,
            inputs: dict[str, object],
            needs_ctx: dict[str, dict],
            is_cancelled: bool = False,
            expr_override: str | None = None,
        ) -> bool:
            _needs, default_expr = meta[job]
            expr = default_expr if expr_override is None else expr_override
            has_status_fn = any(fn in expr for fn in ("always()", "cancelled()", "success()", "failure()"))
            if not has_status_fn:
                # GitHub Actions prepends implicit `success()` whenever no status-check function is used,
                # which requires EVERY direct AND transitive ancestor in the DAG to have succeeded.
                if is_cancelled or any(needs_ctx[dep]["result"] != "success" for dep in ancestors_map[job]):
                    return False
            return eval_expr(expr, inputs=inputs, needs_ctx=needs_ctx, is_cancelled=is_cancelled)

        # Simulate all 3 platforms x 2 signing modes x 2 sign_updates x 2 publish combinations.
        for platforms in ("linux", "macos", "linux,macos"):
            has_linux = "linux" in platforms.split(",")
            has_macos = "macos" in platforms.split(",")
            for macos_signing in ("ad-hoc", "notarized"):
                for sign_updates in (False, True):
                    for publish_flag in (False, True):
                        with self.subTest(
                            platforms=platforms,
                            macos_signing=macos_signing,
                            sign_updates=sign_updates,
                            publish=publish_flag,
                        ):
                            inputs = {
                                "macos_signing": macos_signing,
                                "sign_updates": sign_updates,
                                "publish": publish_flag,
                            }
                            # Preflight refuses notarized on linux-only and sign_updates with ad-hoc macOS;
                            # even if context were hypothetically forced to succeed, assemble stays consistent.
                            preflight_valid = not (
                                (not has_macos and macos_signing == "notarized")
                                or (has_macos and sign_updates and macos_signing != "notarized")
                            )
                            needs_ctx: dict[str, dict] = {
                                "context": {
                                    "result": "success" if preflight_valid else "failure",
                                    "outputs": {
                                        "linux": "true" if has_linux else "false",
                                        "macos": "true" if has_macos else "false",
                                    },
                                }
                            }
                            for job in ordered_jobs:
                                ran = should_run(job, inputs=inputs, needs_ctx=needs_ctx)
                                needs_ctx[job] = {"result": "success" if ran else "skipped", "outputs": {}}

                            if not preflight_valid:
                                for job in ordered_jobs:
                                    self.assertEqual(needs_ctx[job]["result"], "skipped", job)
                                continue

                            self.assertEqual(needs_ctx["build-linux"]["result"], "success" if has_linux else "skipped")
                            self.assertEqual(needs_ctx["build-macos"]["result"], "success" if has_macos else "skipped")
                            self.assertEqual(
                                needs_ctx["sign"]["result"],
                                "success" if (has_macos and macos_signing == "notarized") else "skipped",
                            )
                            self.assertEqual(
                                needs_ctx["sign-sparkle"]["result"],
                                "success" if (sign_updates and has_macos and macos_signing == "notarized") else "skipped",
                            )
                            self.assertEqual(
                                needs_ctx["sign-linux-updates"]["result"],
                                "success" if (sign_updates and has_linux) else "skipped",
                            )
                            self.assertEqual(
                                needs_ctx["sign-apt"]["result"],
                                "success" if (sign_updates and has_linux) else "skipped",
                            )
                            self.assertEqual(needs_ctx["assemble"]["result"], "success")
                            self.assertEqual(needs_ctx["publish"]["result"], "success" if publish_flag else "skipped")
                            expect_post_pr = (
                                has_linux and has_macos and macos_signing == "notarized" and sign_updates and publish_flag
                            )
                            self.assertEqual(
                                needs_ctx["post-release-pr"]["result"],
                                "success" if expect_post_pr else "skipped",
                            )

        # Negative cases: any required upstream failure, cancellation, or unexpected skip blocks assemble & publish.
        full_inputs = {"macos_signing": "notarized", "sign_updates": True, "publish": True}
        all_ok = {
            "context": {"result": "success", "outputs": {"linux": "true", "macos": "true"}},
            **{job: {"result": "success", "outputs": {}} for job in ordered_jobs[:6]},
        }
        self.assertTrue(should_run("assemble", inputs=full_inputs, needs_ctx=all_ok))
        self.assertFalse(should_run("assemble", inputs=full_inputs, needs_ctx=all_ok, is_cancelled=True))
        for bad_job in ("context", "build-linux", "build-macos", "sign", "sign-sparkle", "sign-linux-updates", "sign-apt"):
            for bad_result in ("failure", "cancelled", "skipped"):
                with self.subTest(bad_job=bad_job, bad_result=bad_result):
                    mutated = copy.deepcopy(all_ok)
                    mutated[bad_job]["result"] = bad_result
                    self.assertFalse(should_run("assemble", inputs=full_inputs, needs_ctx=mutated))
                    mutated["assemble"] = {"result": "skipped", "outputs": {}}
                    self.assertFalse(should_run("publish", inputs=full_inputs, needs_ctx=mutated))
                    mutated["publish"] = {"result": "skipped", "outputs": {}}
                    self.assertFalse(should_run("post-release-pr", inputs=full_inputs, needs_ctx=mutated))

        # Transitive-ancestor regression check: on a linux-only run (where build-macos is skipped
        # while assemble succeeds via always()), stripping !cancelled() from publish would cause
        # GitHub Actions' implicit transitive success() to skip publish.
        linux_only_inputs = {"macos_signing": "ad-hoc", "sign_updates": True, "publish": True}
        linux_only_ctx = {
            "context": {"result": "success", "outputs": {"linux": "true", "macos": "false"}},
            "build-linux": {"result": "success", "outputs": {}},
            "build-macos": {"result": "skipped", "outputs": {}},
            "sign": {"result": "skipped", "outputs": {}},
            "sign-sparkle": {"result": "skipped", "outputs": {}},
            "sign-linux-updates": {"result": "success", "outputs": {}},
            "sign-apt": {"result": "success", "outputs": {}},
            "assemble": {"result": "success", "outputs": {}},
        }
        self.assertTrue(should_run("publish", inputs=linux_only_inputs, needs_ctx=linux_only_ctx))
        publish_without_status_fn = meta["publish"][1].replace("!cancelled() && ", "")
        self.assertFalse(
            should_run(
                "publish",
                inputs=linux_only_inputs,
                needs_ctx=linux_only_ctx,
                expr_override=publish_without_status_fn,
            )
        )


if __name__ == "__main__":
    unittest.main()
