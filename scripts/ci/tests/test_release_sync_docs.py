"""Unit tests for scripts/release/sync-release-docs.py."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import json
from pathlib import Path
import re
import shutil
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[3]
_SCRIPT = REPO_ROOT / "scripts/release/sync-release-docs.py"
_SPEC = importlib.util.spec_from_file_location("sync_release_docs", _SCRIPT)
assert _SPEC is not None and _SPEC.loader is not None
sync_docs = importlib.util.module_from_spec(_SPEC)
sys.modules[_SPEC.name] = sync_docs
_SPEC.loader.exec_module(sync_docs)

V15_VERSION = "0.1.5"
V15_COMMIT = "3e5c0be4919864a9fa2f954968258ae2be8a0ec0"
V15_BUILD = 6
V15_DIGESTS = {
    "dmg": "5fff8a82ed029aa9d273d162f50bb3ab3d320a2dc929901a4f2d0a5ea81108c3",
    "zip": "a50ffa23bdf33e0b4925afa9836eca2d6c2557f07d4aa3bb560012e361f8a136",
    "deb_amd64": "89ea254aadfa8fc9a9a63cea6b2db43d0188ec6ca5aa2a221595b5bacbaafccf",
    "deb_arm64": "1c5fcd2c7f21f365f89122a69215a6c2c1902f6011db6b8c2317ae040499ad1e",
    "tar_x86_64": "b9f8fe799a293dbacc2059830c25bf447b8d95cd3ad3ba98498684bf1d3f6ba0",
    "tar_aarch64": "ce584a60d56daf9818ef9698a87daff84fa76dd667bda52c77b822d127d4b928",
}

V16_VERSION = "0.1.6"
V16_COMMIT = "abcdef0123456789abcdef0123456789abcdef01"
V16_COMMIT12 = V16_COMMIT[:12]
V16_BUILD = 7
V16_DIGESTS = {
    "dmg": "1" * 64,
    "zip": "2" * 64,
    "deb_amd64": "3" * 64,
    "deb_arm64": "4" * 64,
    "tar_x86_64": "5" * 64,
    "tar_aarch64": "6" * 64,
}


def _sha256sums_text(version: str, commit: str, digests: dict[str, str]) -> str:
    c12 = commit[:12]
    lines = [
        f"{digests['dmg']}  GitTurtle-{version}-aarch64-apple-darwin-{c12}-notarized.dmg",
        f"{digests['zip']}  GitTurtle-{version}-aarch64-apple-darwin-{c12}-notarized.zip",
        f"{digests['deb_amd64']}  GitTurtle-{version}-{c12}-linux-amd64.deb",
        f"{digests['deb_arm64']}  GitTurtle-{version}-{c12}-linux-arm64.deb",
        f"{digests['tar_x86_64']}  GitTurtle-{version}-{c12}-linux-x86_64-release.tar.gz",
        f"{digests['tar_aarch64']}  GitTurtle-{version}-{c12}-linux-aarch64-release.tar.gz",
    ]
    return "\n".join(lines) + "\n"


def _manifest_dict(version: str, commit: str, build: int, digests: dict[str, str]) -> dict:
    c12 = commit[:12]
    dmg = f"GitTurtle-{version}-aarch64-apple-darwin-{c12}-notarized.dmg"
    zip_name = f"GitTurtle-{version}-aarch64-apple-darwin-{c12}-notarized.zip"
    deb_amd64 = f"GitTurtle-{version}-{c12}-linux-amd64.deb"
    deb_arm64 = f"GitTurtle-{version}-{c12}-linux-arm64.deb"
    tar_x64 = f"GitTurtle-{version}-{c12}-linux-x86_64-release.tar.gz"
    tar_arm = f"GitTurtle-{version}-{c12}-linux-aarch64-release.tar.gz"
    return {
        "format": 1,
        "context": {
            "macos_signing": "notarized",
            "build_number": build,
            "identity": {
                "version": version,
                "commit": commit,
                "tag": f"v{version}",
                "platforms": [
                    "aarch64-apple-darwin",
                    "x86_64-unknown-linux-gnu",
                    "aarch64-unknown-linux-gnu",
                ],
            },
        },
        "platforms": [
            {
                "target": "aarch64-apple-darwin",
                "signing": "developer-id-notarized",
                "dmg": {"archive": dmg, "archive_sha256": digests["dmg"]},
                "expected": {"archive": zip_name, "archive_sha256": digests["zip"]},
            },
            {
                "target": "x86_64-unknown-linux-gnu",
                "signing": "unsigned",
                "expected": {"archive": tar_x64, "archive_sha256": digests["tar_x86_64"]},
                "deb": {"archive": deb_amd64, "archive_sha256": digests["deb_amd64"]},
            },
            {
                "target": "aarch64-unknown-linux-gnu",
                "signing": "unsigned",
                "expected": {"archive": tar_arm, "archive_sha256": digests["tar_aarch64"]},
                "deb": {"archive": deb_arm64, "archive_sha256": digests["deb_arm64"]},
            },
        ],
        "assets": [
            {"name": dmg, "sha256": digests["dmg"]},
            {"name": zip_name, "sha256": digests["zip"]},
            {"name": deb_amd64, "sha256": digests["deb_amd64"]},
            {"name": deb_arm64, "sha256": digests["deb_arm64"]},
            {"name": tar_x64, "sha256": digests["tar_x86_64"]},
            {"name": tar_arm, "sha256": digests["tar_aarch64"]},
        ],
    }


class ReleaseSyncDocsTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.workdir = Path(self.tmp.name).resolve()

    def _copy_repo_slice(self, include_website_builder: bool = False) -> Path:
        root = self.workdir / "repo"
        for rel, _ in sync_docs.SYNC_TARGETS:
            src = REPO_ROOT / rel
            dst = root / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)
        if include_website_builder:
            for rel in ("LICENSE", "THIRD_PARTY_NOTICES.md"):
                src = REPO_ROOT / rel
                dst = root / rel
                dst.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(src, dst)
            shutil.copytree(REPO_ROOT / "docs/licenses/assets", root / "docs/licenses/assets", dirs_exist_ok=True)
            shutil.copy2(REPO_ROOT / "website/build_guides.py", root / "website/build_guides.py")
            shutil.copytree(REPO_ROOT / "website/guides", root / "website/guides", dirs_exist_ok=True)
            (root / "website/public").mkdir(parents=True, exist_ok=True)
        return root

    def _run_main(self, argv: list[str]) -> tuple[int, str, str]:
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            rc = sync_docs.main(argv)
        return rc, out.getvalue(), err.getvalue()

    def test_live_repo_matches_current_release_with_zero_diff(self):
        sums_path = self.workdir / "SHA256SUMS"
        sums_path.write_text(_sha256sums_text(V15_VERSION, V15_COMMIT, V15_DIGESTS), encoding="ascii")
        rc, out, _err = self._run_main([
            "--sha256sums", str(sums_path),
            "--version", V15_VERSION,
            "--commit", V15_COMMIT,
            "--build", str(V15_BUILD),
            "--repo-root", str(REPO_ROOT),
            "--check",
        ])
        self.assertEqual(rc, 0)
        self.assertIn("match v0.1.5 (build 6, 3e5c0be49198) across 9 files", out)

    def test_full_upgrade_sync_updates_all_files_and_preserves_history(self):
        repo = self._copy_repo_slice(include_website_builder=True)
        manifest_path = self.workdir / "release-manifest.json"
        sums_path = self.workdir / "SHA256SUMS"
        manifest_path.write_text(
            json.dumps(_manifest_dict(V16_VERSION, V16_COMMIT, V16_BUILD, V16_DIGESTS), indent=2),
            encoding="utf-8",
        )
        sums_path.write_text(_sha256sums_text(V16_VERSION, V16_COMMIT, V16_DIGESTS), encoding="ascii")

        # --check must fail before syncing and leave files untouched.
        readme_before = (repo / "README.md").read_text(encoding="utf-8")
        rc, _out, err = self._run_main([
            "--manifest", str(manifest_path),
            "--sha256sums", str(sums_path),
            "--repo-root", str(repo),
            "--check",
        ])
        self.assertEqual(rc, 1)
        self.assertIn("Release docs drift detected in 9 file(s)", err)
        self.assertEqual((repo / "README.md").read_text(encoding="utf-8"), readme_before)

        # Apply sync + website rebuild.
        rc, out, _err = self._run_main([
            "--manifest", str(manifest_path),
            "--sha256sums", str(sums_path),
            "--repo-root", str(repo),
        ])
        self.assertEqual(rc, 0)
        self.assertIn("Synced release docs to v0.1.6 (build 7, abcdef012345)", out)

        # --check must now succeed.
        rc, _out, _err = self._run_main([
            "--manifest", str(manifest_path),
            "--sha256sums", str(sums_path),
            "--repo-root", str(repo),
            "--check",
        ])
        self.assertEqual(rc, 0)

        # Every synced file must contain zero stale v0.1.5 download/tag URLs, commit12, or old digests.
        for rel, _ in sync_docs.SYNC_TARGETS:
            text = (repo / rel).read_text(encoding="utf-8")
            self.assertNotIn("3e5c0be49198", text, f"{rel} retained old commit12")
            self.assertNotIn("releases/download/v0.1.5/", text, f"{rel} retained old download URL")
            self.assertNotIn("releases/tag/v0.1.5", text, f"{rel} retained old tag URL")
            for key, old_sha in V15_DIGESTS.items():
                self.assertNotIn(old_sha, text, f"{rel} retained old {key} digest")

        # Verify historical mentions were preserved intact.
        readme_after = (repo / "README.md").read_text(encoding="utf-8")
        self.assertIn("Opt-in signed auto-updates (`v0.1.5+`):", readme_after)
        self.assertIn("december-10-unified-macos--linux-v015-release", readme_after)
        self.assertIn(f"Install **`v{V16_VERSION}`**", readme_after)
        self.assertIn(f"GitTurtle-{V16_VERSION}-{V16_COMMIT12}-linux-amd64.deb", readme_after)

        releases_after = (repo / "website/guides/reference/releases.html").read_text(encoding="utf-8")
        self.assertIn("December 9 on <code>v0.1.4</code>", releases_after)
        self.assertIn(f"<strong>GitTurtle {V16_VERSION}</strong> (build {V16_BUILD}, commit <code>{V16_COMMIT12}</code>)", releases_after)

        linux_after = (repo / "docs/linux.md").read_text(encoding="utf-8")
        self.assertIn("maintains `v0.1.5`-pinned Arch AUR packaging", linux_after)
        self.assertIn(f"Official **GitTurtle `v{V16_VERSION}`** Linux releases", linux_after)

        # Verify website/build_guides.py regenerated public install & releases pages cleanly.
        built_macos = (repo / "website/public/install/macos/index.html").read_text(encoding="utf-8")
        self.assertIn(V16_DIGESTS["dmg"], built_macos)
        self.assertIn(V16_DIGESTS["zip"], built_macos)
        self.assertIn(f"GitTurtle-{V16_VERSION}-aarch64-apple-darwin-{V16_COMMIT12}-notarized.dmg", built_macos)

        built_ubuntu = (repo / "website/public/install/ubuntu/index.html").read_text(encoding="utf-8")
        self.assertIn(V16_DIGESTS["deb_amd64"], built_ubuntu)
        self.assertIn(V16_DIGESTS["deb_arm64"], built_ubuntu)
        self.assertIn(V16_DIGESTS["tar_x86_64"], built_ubuntu)
        self.assertIn(V16_DIGESTS["tar_aarch64"], built_ubuntu)

    def test_manifest_sha256sums_mismatch_fails_closed(self):
        manifest_path = self.workdir / "release-manifest.json"
        sums_path = self.workdir / "SHA256SUMS"
        manifest_path.write_text(
            json.dumps(_manifest_dict(V16_VERSION, V16_COMMIT, V16_BUILD, V16_DIGESTS)),
            encoding="utf-8",
        )
        tampered = dict(V16_DIGESTS, dmg="f" * 64)
        sums_path.write_text(_sha256sums_text(V16_VERSION, V16_COMMIT, tampered), encoding="ascii")

        args = sync_docs.build_parser().parse_args([
            "--manifest", str(manifest_path),
            "--sha256sums", str(sums_path),
        ])
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "disagrees with release-manifest.json"):
            sync_docs.resolve_release_data(args)

    def test_manifest_rejects_duplicate_keys_and_non_notarized_and_zero_commit(self):
        dup = self.workdir / "dup.json"
        dup.write_text('{"format": 1, "format": 1}\n', encoding="utf-8")
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "duplicate JSON key"):
            sync_docs.extract_from_manifest(dup)

        bad_sign = _manifest_dict(V16_VERSION, V16_COMMIT, V16_BUILD, V16_DIGESTS)
        bad_sign["context"]["macos_signing"] = "ad-hoc"
        bad_sign_path = self.workdir / "adhoc.json"
        bad_sign_path.write_text(json.dumps(bad_sign), encoding="utf-8")
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "macos_signing must be 'notarized'"):
            sync_docs.extract_from_manifest(bad_sign_path)

        bad_commit = _manifest_dict(V16_VERSION, "0" * 40, V16_BUILD, V16_DIGESTS)
        bad_commit_path = self.workdir / "zero.json"
        bad_commit_path.write_text(json.dumps(bad_commit), encoding="utf-8")
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "invalid 40-hex commit"):
            sync_docs.extract_from_manifest(bad_commit_path)

    def test_refuses_symlinks_and_missing_expected_slot(self):
        repo = self._copy_repo_slice(include_website_builder=False)
        real_sums = self.workdir / "real-sums"
        real_sums.write_text(_sha256sums_text(V16_VERSION, V16_COMMIT, V16_DIGESTS), encoding="ascii")
        link_sums = self.workdir / "link-sums"
        link_sums.symlink_to(real_sums)
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "refusing symlink"):
            sync_docs.parse_sha256sums(link_sums)

        # Symlinked target doc must fail closed.
        real_readme = self.workdir / "outside-readme.md"
        real_readme.write_text((repo / "README.md").read_text(encoding="utf-8"), encoding="utf-8")
        (repo / "README.md").unlink()
        (repo / "README.md").symlink_to(real_readme)
        data = sync_docs.extract_from_sha256sums(
            sync_docs.parse_sha256sums(real_sums),
            version=V16_VERSION,
            commit=V16_COMMIT,
            build=V16_BUILD,
        )
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "refusing symlinked doc target"):
            sync_docs.sync_repository(repo, data, check_only=True, rebuild_website=False)

        # Deleting an expected slot must fail closed instead of silently skipping.
        (repo / "README.md").unlink()
        broken_readme = re.sub(r"Install \*\*`v[^`]+`\*\*", "Install GitTurtle", real_readme.read_text(encoding="utf-8"))
        (repo / "README.md").write_text(broken_readme, encoding="utf-8")
        with self.assertRaisesRegex(sync_docs.SyncDocsError, "quick-install-version"):
            sync_docs.sync_repository(repo, data, check_only=True, rebuild_website=False)


if __name__ == "__main__":
    unittest.main()
