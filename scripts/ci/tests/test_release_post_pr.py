"""Unit tests for scripts/release/prepare-post-release.py."""

from __future__ import annotations

import contextlib
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

REPO_ROOT = Path(__file__).resolve().parents[3]
_SCRIPT = REPO_ROOT / "scripts/release/prepare-post-release.py"
_SPEC = importlib.util.spec_from_file_location("prepare_post_release", _SCRIPT)
assert _SPEC is not None and _SPEC.loader is not None
post_release = importlib.util.module_from_spec(_SPEC)
sys.modules[_SPEC.name] = post_release
_SPEC.loader.exec_module(post_release)

_CHANGES_SPEC = importlib.util.spec_from_file_location("ci_changes_post_pr", REPO_ROOT / "scripts/ci/changes.py")
assert _CHANGES_SPEC is not None and _CHANGES_SPEC.loader is not None
ci_changes = importlib.util.module_from_spec(_CHANGES_SPEC)
sys.modules[_CHANGES_SPEC.name] = ci_changes
_CHANGES_SPEC.loader.exec_module(ci_changes)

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


def _sha256_bytes(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


class PostReleasePreparationTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.workdir = Path(self.tmp.name).resolve()

    def _copy_repo_slice(self) -> Path:
        repo = self.workdir / "repo"
        files = [
            "README.md",
            "LICENSE",
            "THIRD_PARTY_NOTICES.md",
            "docs/linux.md",
            "docs/user-guide.md",
            "docs/doc-manifest.json",
            "rust-toolchain.toml",
            "Cargo.toml",
            "Cargo.lock",
            "CONTRIBUTING.md",
            "scripts/check-docs-sync.py",
            "scripts/release/updater-config.json",
            "scripts/release/update-homebrew-cask.py",
            "scripts/release/update-aur-package.py",
            "scripts/release/sync-release-docs.py",
            "packaging/homebrew/gitturtle.rb",
            "packaging/aur/gitturtle-bin/PKGBUILD",
            "packaging/aur/gitturtle-bin/.SRCINFO",
            "website/build_guides.py",
            "website/public/index.html",
            "website/public/_redirects",
        ]
        for rel in files:
            src = REPO_ROOT / rel
            dst = repo / rel
            dst.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(src, dst)
        for rel_dir in (
            "docs/licenses/assets",
            "website/guides",
            "website/public/updates",
            "website/public/apt",
        ):
            shutil.copytree(REPO_ROOT / rel_dir, repo / rel_dir, dirs_exist_ok=True)
        return repo

    def _make_artifacts(self, *, retain_v15: bool = True) -> tuple[Path, Path, str, str]:
        assembly = self.workdir / "assembly"
        apt_dir = self.workdir / "apt-artifact"
        assembly.mkdir()
        (apt_dir / "apt/dists/stable/main/binary-amd64").mkdir(parents=True)
        (apt_dir / "apt/dists/stable/main/binary-arm64").mkdir(parents=True)

        dmg_name = f"GitTurtle-{V16_VERSION}-aarch64-apple-darwin-{V16_COMMIT12}-notarized.dmg"
        zip_name = f"GitTurtle-{V16_VERSION}-aarch64-apple-darwin-{V16_COMMIT12}-notarized.zip"
        deb_amd64 = f"GitTurtle-{V16_VERSION}-{V16_COMMIT12}-linux-amd64.deb"
        deb_arm64 = f"GitTurtle-{V16_VERSION}-{V16_COMMIT12}-linux-arm64.deb"
        tar_x64 = f"GitTurtle-{V16_VERSION}-{V16_COMMIT12}-linux-x86_64-release.tar.gz"
        tar_arm = f"GitTurtle-{V16_VERSION}-{V16_COMMIT12}-linux-aarch64-release.tar.gz"
        notes_name = f"GitTurtle-{V16_VERSION}-macos-notes.html"

        notes_bytes = (
            b'<!doctype html><meta http-equiv="Content-Security-Policy" '
            b"content=\"default-src 'none'; style-src 'unsafe-inline'\"><p>v0.1.6</p>\n"
        )
        items_xml = (
            f"    <item>\n"
            f"      <title>GitTurtle {V16_VERSION}</title>\n"
            f"      <sparkle:version>{V16_BUILD}</sparkle:version>\n"
            f"      <sparkle:shortVersionString>{V16_VERSION}</sparkle:shortVersionString>\n"
            f"      <sparkle:minimumSystemVersion>12.0</sparkle:minimumSystemVersion>\n"
            f"      <sparkle:releaseNotesLink sparkle:edSignature=\"AA==\" sparkle:length=\"{len(notes_bytes)}\">"
            f"https://gitturtle.com/updates/macos/notes/{V16_VERSION}.html</sparkle:releaseNotesLink>\n"
            f"      <enclosure url=\"https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{zip_name}\" "
            f"length=\"27205356\" type=\"application/octet-stream\" sparkle:edSignature=\"AA==\" />\n"
            f"    </item>\n"
        )
        if retain_v15:
            items_xml += (
                "    <item>\n"
                "      <title>GitTurtle 0.1.5</title>\n"
                "      <sparkle:version>6</sparkle:version>\n"
                "      <sparkle:shortVersionString>0.1.5</sparkle:shortVersionString>\n"
                "      <sparkle:minimumSystemVersion>12.0</sparkle:minimumSystemVersion>\n"
                "      <enclosure url=\"https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/"
                "GitTurtle-0.1.5-aarch64-apple-darwin-3e5c0be49198-notarized.zip\" "
                "length=\"27205356\" type=\"application/octet-stream\" sparkle:edSignature=\"AA==\" />\n"
                "    </item>\n"
            )
        appcast_bytes = (
            '<?xml version="1.0" encoding="utf-8"?>\n'
            '<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">\n'
            "  <channel>\n"
            "    <title>GitTurtle Updates</title>\n"
            "    <link>https://gitturtle.com</link>\n"
            f"{items_xml}"
            "  </channel>\n"
            "</rss>\n"
        ).encode("utf-8")

        linux_json_bytes = (
            json.dumps(
                {
                    "schema_version": 1,
                    "application": "com.gitturtle.GitTurtle",
                    "channel": "stable",
                    "published_at": "2026-12-12T18:00:00Z",
                    "version": V16_VERSION,
                    "build": V16_BUILD,
                    "source_revision": V16_COMMIT,
                    "release_notes_url": f"https://github.com/FernandoX7/GitTurtle/releases/tag/v{V16_VERSION}",
                    "summary": "v0.1.6 release",
                    "targets": {
                        "x86_64-unknown-linux-gnu": {
                            "url": f"https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{tar_x64}",
                            "signature_url": f"https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{tar_x64}.minisig",
                            "size": 34000000,
                            "sha256": V16_DIGESTS["tar_x86_64"],
                        },
                        "aarch64-unknown-linux-gnu": {
                            "url": f"https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{tar_arm}",
                            "signature_url": f"https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{tar_arm}.minisig",
                            "size": 34000000,
                            "sha256": V16_DIGESTS["tar_aarch64"],
                        },
                    },
                },
                indent=2,
            )
            + "\n"
        ).encode("utf-8")
        linux_sig_bytes = b"untrusted comment: minisign\nAAAA\ntrusted comment: test\nBBBB\n"

        sums_bytes = (
            "\n".join([
                f"{V16_DIGESTS['dmg']}  {dmg_name}",
                f"{V16_DIGESTS['zip']}  {zip_name}",
                f"{V16_DIGESTS['deb_amd64']}  {deb_amd64}",
                f"{V16_DIGESTS['deb_arm64']}  {deb_arm64}",
                f"{V16_DIGESTS['tar_x86_64']}  {tar_x64}",
                f"{V16_DIGESTS['tar_aarch64']}  {tar_arm}",
                f"{_sha256_bytes(appcast_bytes)}  appcast.xml",
                f"{_sha256_bytes(notes_bytes)}  {notes_name}",
                f"{_sha256_bytes(linux_json_bytes)}  linux.json",
                f"{_sha256_bytes(linux_sig_bytes)}  linux.json.minisig",
            ])
            + "\n"
        ).encode("ascii")

        (assembly / "SHA256SUMS").write_bytes(sums_bytes)
        (assembly / "appcast.xml").write_bytes(appcast_bytes)
        (assembly / notes_name).write_bytes(notes_bytes)
        (assembly / "linux.json").write_bytes(linux_json_bytes)
        (assembly / "linux.json.minisig").write_bytes(linux_sig_bytes)

        # Build APT artifact files.
        apt_files_data = {
            "apt/gitturtle-archive-keyring.asc": b"-----BEGIN PGP PUBLIC KEY BLOCK-----\ntest\n-----END PGP PUBLIC KEY BLOCK-----\n",
            "apt/dists/stable/InRelease": b"-----BEGIN PGP SIGNED MESSAGE-----\nSuite: stable\n",
            "apt/dists/stable/main/binary-amd64/Packages": (
                f"Package: gitturtle\nVersion: {V16_VERSION}\nArchitecture: amd64\n"
                f"Filename: pool/main/g/gitturtle/{deb_amd64}\n"
                f"SHA256: {V16_DIGESTS['deb_amd64']}\n"
            ).encode("utf-8"),
            "apt/dists/stable/main/binary-arm64/Packages": (
                f"Package: gitturtle\nVersion: {V16_VERSION}\nArchitecture: arm64\n"
                f"Filename: pool/main/g/gitturtle/{deb_arm64}\n"
                f"SHA256: {V16_DIGESTS['deb_arm64']}\n"
            ).encode("utf-8"),
            "_redirects.apt": (
                f"/apt/pool/main/g/gitturtle/{deb_amd64} https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{deb_amd64} 302\n"
                f"/apt/pool/main/g/gitturtle/{deb_arm64} https://github.com/FernandoX7/GitTurtle/releases/download/v{V16_VERSION}/{deb_arm64} 302\n"
            ).encode("utf-8"),
            "apt-signing-result.json": b'{"self_verification": "passed"}\n',
        }
        apt_file_records = {}
        for rel, data in apt_files_data.items():
            dest = apt_dir / rel
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(data)
            apt_file_records[rel] = {"bytes": len(data), "sha256": _sha256_bytes(data)}

        ctx = {
            "format": 1,
            "macos_signing": "notarized",
            "sign_updates": True,
            "build_number": V16_BUILD,
            "identity": {
                "version": V16_VERSION,
                "commit": V16_COMMIT,
                "tag": f"v{V16_VERSION}",
                "platforms": [
                    "aarch64-apple-darwin",
                    "x86_64-unknown-linux-gnu",
                    "aarch64-unknown-linux-gnu",
                ],
            },
        }
        receipt_bytes = (
            json.dumps({"format": 1, "producer": "signed-apt-repo", "context": ctx, "files": apt_file_records}, indent=2)
            + "\n"
        ).encode("utf-8")
        (apt_dir / "receipt.json").write_bytes(receipt_bytes)

        manifest = {
            "format": 1,
            "context": ctx,
            "platforms": [
                {
                    "target": "aarch64-apple-darwin",
                    "signing": "developer-id-notarized",
                    "expected": {
                        "version": V16_VERSION,
                        "revision": V16_COMMIT,
                        "target": "aarch64-apple-darwin",
                        "archive": zip_name,
                        "archive_sha256": V16_DIGESTS["zip"],
                    },
                    "dmg": {"archive": dmg_name, "archive_sha256": V16_DIGESTS["dmg"], "bytes": 123456},
                },
                {
                    "target": "x86_64-unknown-linux-gnu",
                    "signing": "unsigned",
                    "expected": {"archive": tar_x64, "archive_sha256": V16_DIGESTS["tar_x86_64"]},
                    "deb": {"archive": deb_amd64, "archive_sha256": V16_DIGESTS["deb_amd64"]},
                },
                {
                    "target": "aarch64-unknown-linux-gnu",
                    "signing": "unsigned",
                    "expected": {"archive": tar_arm, "archive_sha256": V16_DIGESTS["tar_aarch64"]},
                    "deb": {"archive": deb_arm64, "archive_sha256": V16_DIGESTS["deb_arm64"]},
                },
            ],
            "assets": [
                {"name": dmg_name, "sha256": V16_DIGESTS["dmg"], "bytes": 123456},
                {"name": zip_name, "sha256": V16_DIGESTS["zip"], "bytes": 27205356},
                {"name": deb_amd64, "sha256": V16_DIGESTS["deb_amd64"], "bytes": 24600000},
                {"name": deb_arm64, "sha256": V16_DIGESTS["deb_arm64"], "bytes": 24500000},
                {"name": tar_x64, "sha256": V16_DIGESTS["tar_x86_64"], "bytes": 34000000},
                {"name": tar_arm, "sha256": V16_DIGESTS["tar_aarch64"], "bytes": 34000000},
                {"name": "SHA256SUMS", "sha256": _sha256_bytes(sums_bytes), "bytes": len(sums_bytes)},
                {"name": "appcast.xml", "sha256": _sha256_bytes(appcast_bytes), "bytes": len(appcast_bytes)},
                {"name": notes_name, "sha256": _sha256_bytes(notes_bytes), "bytes": len(notes_bytes)},
                {"name": "linux.json", "sha256": _sha256_bytes(linux_json_bytes), "bytes": len(linux_json_bytes)},
                {"name": "linux.json.minisig", "sha256": _sha256_bytes(linux_sig_bytes), "bytes": len(linux_sig_bytes)},
            ],
            "update_feeds": {
                "apt": {
                    "artifact": "release-apt-123-1",
                    "receipt_sha256": _sha256_bytes(receipt_bytes),
                    "inrelease_sha256": _sha256_bytes(apt_files_data["apt/dists/stable/InRelease"]),
                    "files": apt_file_records,
                }
            },
        }
        manifest_bytes = (json.dumps(manifest, indent=2) + "\n").encode("utf-8")
        (assembly / "release-manifest.json").write_bytes(manifest_bytes)
        return assembly, apt_dir, _sha256_bytes(manifest_bytes), json.dumps(ctx)

    def test_end_to_end_post_release_preparation_updates_all_surfaces_and_prunes_old_notes(self):
        repo = self._copy_repo_slice()
        assembly, apt_dir, manifest_sha, ctx_json = self._make_artifacts(retain_v15=True)
        gh_out = self.workdir / "gh_output.txt"

        out, err = io.StringIO(), io.StringIO()
        prev_ctx = os.environ.get("RELEASE_CONTEXT")
        os.environ["RELEASE_CONTEXT"] = ctx_json
        try:
            with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
                rc = post_release.main([
                    "--assembly", str(assembly),
                    "--apt-artifact", str(apt_dir),
                    "--repo-root", str(repo),
                    "--expected-manifest-sha256", manifest_sha,
                    "--check-env-context",
                    "--skip-checks",
                    "--github-output", str(gh_out),
                ])
        finally:
            if prev_ctx is None:
                os.environ.pop("RELEASE_CONTEXT", None)
            else:
                os.environ["RELEASE_CONTEXT"] = prev_ctx

        self.assertEqual(rc, 0, err.getvalue())
        self.assertIn("Prepared post-release update for v0.1.6 (build 7, abcdef012345)", out.getvalue())

        # GITHUB_OUTPUT records exact branch & Conventional Commit PR title.
        gh_text = gh_out.read_text(encoding="utf-8")
        self.assertIn("branch=release/post-v0.1.6\n", gh_text)
        self.assertIn("title=chore(release): publish v0.1.6 feeds, APT repo, cask, and docs\n", gh_text)

        # Orphaned 0.1.4.html pruned while retained 0.1.5.html and new 0.1.6.html exist.
        notes_dir = repo / "website/public/updates/macos/notes"
        self.assertFalse((notes_dir / "0.1.4.html").exists())
        self.assertTrue((notes_dir / "0.1.5.html").is_file())
        self.assertTrue((notes_dir / "0.1.6.html").is_file())

        # APT tree and _redirects synced cleanly.
        self.assertIn(V16_COMMIT12, (repo / "website/public/_redirects").read_text(encoding="utf-8"))
        self.assertIn(
            f"Version: {V16_VERSION}",
            (repo / "website/public/apt/dists/stable/main/binary-amd64/Packages").read_text(encoding="utf-8"),
        )

        # Homebrew cask, AUR PKGBUILD/.SRCINFO, README, docs, and rebuilt website synced cleanly.
        cask = (repo / "packaging/homebrew/gitturtle.rb").read_text(encoding="utf-8")
        self.assertIn(f'version "{V16_VERSION},{V16_COMMIT12}"', cask)
        self.assertIn(f'sha256 "{V16_DIGESTS["dmg"]}"', cask)

        pkgbuild = (repo / "packaging/aur/gitturtle-bin/PKGBUILD").read_text(encoding="utf-8")
        self.assertIn(f"pkgver={V16_VERSION}", pkgbuild)
        self.assertIn(f"_commit={V16_COMMIT}", pkgbuild)

        readme = (repo / "README.md").read_text(encoding="utf-8")
        self.assertIn(f"Install **`v{V16_VERSION}`**", readme)
        self.assertNotIn("3e5c0be49198", readme)

        # Check check-docs-sync.py published_release_sync passes against the updated repo!
        doc_manifest = json.loads((repo / "docs/doc-manifest.json").read_text(encoding="utf-8"))
        check_spec = importlib.util.spec_from_file_location("check_docs_sync_post", repo / "scripts/check-docs-sync.py")
        assert check_spec is not None and check_spec.loader is not None
        check_mod = importlib.util.module_from_spec(check_spec)
        sys.modules[check_spec.name] = check_mod
        check_spec.loader.exec_module(check_mod)
        issues = check_mod._check_published_release_sync(repo, doc_manifest["published_release_sync"])
        self.assertEqual(issues, [])

        # website/build_guides.py --check must pass too.
        built = subprocess.run(
            [sys.executable, "-B", str(repo / "website/build_guides.py"), "--check"],
            cwd=repo,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertEqual(built.returncode, 0, built.stderr + built.stdout)

    def test_tampered_manifest_context_or_apt_artifact_fails_closed(self):
        repo = self._copy_repo_slice()
        assembly, apt_dir, manifest_sha, ctx_json = self._make_artifacts(retain_v15=True)

        with self.assertRaisesRegex(post_release.PostReleaseError, "disagrees with --expected-manifest-sha256"):
            post_release.prepare_post_release(
                repo_root=repo,
                assembly_dir=assembly,
                apt_dir=apt_dir,
                expected_manifest_sha256="0" * 64,
                run_checks=False,
            )

        with self.assertRaisesRegex(post_release.PostReleaseError, "disagrees with RELEASE_CONTEXT"):
            post_release.prepare_post_release(
                repo_root=repo,
                assembly_dir=assembly,
                apt_dir=apt_dir,
                expected_manifest_sha256=manifest_sha,
                expected_context_json='{"different": true}',
                run_checks=False,
            )

        # Tampering with an APT file after manifest assembly must fail closed.
        (apt_dir / "_redirects.apt").write_text("tampered\n", encoding="utf-8")
        with self.assertRaisesRegex(post_release.PostReleaseError, "SHA-256 mismatch against release-manifest.json"):
            post_release.prepare_post_release(
                repo_root=repo,
                assembly_dir=assembly,
                apt_dir=apt_dir,
                expected_manifest_sha256=manifest_sha,
                expected_context_json=ctx_json,
                run_checks=False,
            )

    def test_release_workflow_post_release_pr_allowlist_stages_every_generated_file_cleanly(self):
        """Every file modified/added/deleted by prepare-post-release.py (incl. llms*.txt) passes release.yml's guard."""
        repo = self._copy_repo_slice()
        # Copy the rest of website/public so build_guides.py has the real tracked baseline.
        shutil.copytree(REPO_ROOT / "website/public", repo / "website/public", dirs_exist_ok=True)
        git_env = {
            **os.environ,
            "GIT_CONFIG_NOSYSTEM": "1",
            "GIT_CONFIG_GLOBAL": os.devnull,
            "GIT_AUTHOR_NAME": "Test",
            "GIT_AUTHOR_EMAIL": "test@example.com",
            "GIT_COMMITTER_NAME": "Test",
            "GIT_COMMITTER_EMAIL": "test@example.com",
        }
        subprocess.run(["git", "init", "-q", str(repo)], env=git_env, check=True)
        subprocess.run(["git", "-C", str(repo), "add", "-A"], env=git_env, check=True)
        subprocess.run(["git", "-C", str(repo), "commit", "-q", "-m", "baseline"], env=git_env, check=True)

        assembly, apt_dir, manifest_sha, ctx_json = self._make_artifacts(retain_v15=True)
        post_release.prepare_post_release(
            repo_root=repo,
            assembly_dir=assembly,
            apt_dir=apt_dir,
            expected_manifest_sha256=manifest_sha,
            expected_context_json=ctx_json,
            run_checks=False,
        )

        # Parse the exact `git add -A --` allowlist from .github/workflows/release.yml.
        release_text = (REPO_ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        post_pr = release_text.split("\n  post-release-pr:\n", 1)[1]
        match = re.search(r"git add -A -- \\\n((?:[ ]+[^\n]+\\\n)+[ ]+[^\n]+\n)", post_pr)
        self.assertIsNotNone(match, "post-release-pr git add allowlist not found in release.yml")
        allowlist = [line.strip().rstrip("\\").strip() for line in match.group(1).splitlines() if line.strip()]

        subprocess.run(["git", "-C", str(repo), "add", "-A", "--", *allowlist], env=git_env, check=True)
        porcelain = subprocess.run(
            ["git", "-C", str(repo), "status", "--porcelain", "--untracked-files=all"],
            env=git_env,
            capture_output=True,
            text=True,
            check=True,
        ).stdout
        # Exact equivalent of release.yml's `grep -v '^[MADRC] '` fail-closed allowlist guard.
        outside = [line for line in porcelain.splitlines() if not re.match(r"^[MADRC] ", line)]
        self.assertEqual(
            outside,
            [],
            f"prepare-post-release.py modified files outside release.yml post-release-pr allowlist: {outside}",
        )

        staged = subprocess.run(
            ["git", "-C", str(repo), "diff", "--cached", "--name-only", "-z", "--no-renames"],
            env=git_env,
            capture_output=True,
            check=True,
        ).stdout
        staged_paths = ci_changes.parse_paths(staged)
        self.assertIn(b"website/public/llms.txt", staged_paths)
        self.assertIn(b"website/public/llms-full.txt", staged_paths)
        self.assertIn(f"Version v{V16_VERSION}".encode(), (repo / "website/public/llms.txt").read_bytes())
        self.assertIn(f"current release v{V16_VERSION}".encode(), (repo / "website/public/llms-full.txt").read_bytes())

        plan = ci_changes.classify_paths(staged_paths)
        ci_changes.validate_plan(plan)
        self.assertFalse(plan["product"])
        self.assertTrue(plan["tooling"])
        self.assertTrue(plan["website"])
        self.assertFalse(plan["has_images"])


if __name__ == "__main__":
    unittest.main()
