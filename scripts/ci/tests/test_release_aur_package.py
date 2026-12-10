"""Unit tests for packaging/aur/gitturtle-bin placeholders and scripts/release/update-aur-package.py."""

from __future__ import annotations

from contextlib import redirect_stderr, redirect_stdout
import importlib.util
import io
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
AUR_DIR = ROOT / "packaging/aur/gitturtle-bin"
PKGBUILD_PATH = AUR_DIR / "PKGBUILD"
SRCINFO_PATH = AUR_DIR / ".SRCINFO"
SCRIPT_PATH = ROOT / "scripts/release/update-aur-package.py"

SCALARS = ("pkgver", "pkgrel", "epoch", "pkgdesc", "url", "install", "changelog")
ARRAYS = (
    "arch",
    "license",
    "groups",
    "depends",
    "optdepends",
    "makedepends",
    "checkdepends",
    "provides",
    "conflicts",
    "replaces",
    "backup",
    "options",
    "noextract",
    "validpgpkeys",
    "source",
    "md5sums",
    "sha1sums",
    "sha224sums",
    "sha256sums",
    "sha384sums",
    "sha512sums",
    "b2sums",
    "cksums",
)
DUMP_SCRIPT = r"""
source "$1" || exit 1
printf '%s\t%s\n' pkgname "$pkgname" _commit "$_commit"
for name in $2; do
  if [ -n "${!name-}" ]; then printf '%s\t%s\n' "$name" "${!name}"; fi
done
for base in $3; do
  for name in "$base" "${base}_x86_64" "${base}_aarch64"; do
    elements="$name[@]"
    for value in "${!elements}"; do printf '%s\t%s\n' "$name" "$value"; done
  done
done
"""


def load_module(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


updater = load_module("gitturtle_update_aur_package", SCRIPT_PATH)


def parse_pkgbuild_via_bash(pkgbuild: Path) -> dict[str, list[str]]:
    printed = subprocess.run(
        ["bash", "--noprofile", "--norc", "-c", DUMP_SCRIPT, "bash", str(pkgbuild), " ".join(SCALARS), " ".join(ARRAYS)],
        env={"PATH": os.environ.get("PATH", os.defpath)},
        capture_output=True,
        text=True,
        timeout=30,
        check=True,
    )
    values: dict[str, list[str]] = {}
    for line in printed.stdout.splitlines():
        name, value = line.split("\t", 1)
        values.setdefault(name, []).append(value)
    return values


def parse_srcinfo(srcinfo: Path) -> tuple[dict[str, list[str]], list[str]]:
    sections = srcinfo.read_text(encoding="utf-8").strip().split("\n\n")
    values: dict[str, list[str]] = {}
    for line in sections[0].splitlines():
        name, value = line.strip().split(" = ", 1)
        values.setdefault(name, []).append(value)
    return values, [section.strip() for section in sections[1:]]


def write_checksums(
    root: Path,
    *,
    version: str = "0.1.5",
    commit: str = "a" * 40,
    x86_sha: str = "1" * 64,
    arm_sha: str = "2" * 64,
    include_full_release_assets: bool = False,
) -> Path:
    commit12 = commit[:12]
    lines = [
        f"{x86_sha}  GitTurtle-{version}-{commit12}-linux-x86_64-release.tar.gz",
        f"{arm_sha}  GitTurtle-{version}-{commit12}-linux-aarch64-release.tar.gz",
    ]
    if include_full_release_assets:
        lines.extend(
            [
                f"{'3' * 64}  GitTurtle-{version}-{commit12}-linux-amd64.deb",
                f"{'4' * 64}  GitTurtle-{version}-{commit12}-linux-amd64.deb.sha256",
                f"{'5' * 64}  GitTurtle-{version}-{commit12}-linux-amd64.deb.manifest.json",
                f"{'6' * 64}  GitTurtle-{version}-{commit12}-linux-arm64.deb",
                f"{'7' * 64}  GitTurtle-{version}-{commit12}-linux-arm64.deb.sha256",
                f"{'8' * 64}  GitTurtle-{version}-{commit12}-linux-arm64.deb.manifest.json",
                f"{'9' * 64}  GitTurtle-{version}-{commit12}-linux-x86_64-release.tar.gz.minisig",
                f"{'a' * 64}  GitTurtle-{version}-{commit12}-linux-aarch64-release.tar.gz.minisig",
                f"{'b' * 64}  linux.json",
                f"{'c' * 64}  linux.json.minisig",
                f"{'d' * 64}  GitTurtle-{version}-aarch64-apple-darwin-{commit12}-notarized.dmg",
                f"{'e' * 64}  GitTurtle-{version}-aarch64-apple-darwin-{commit12}-notarized.zip",
                f"{'f' * 64}  GitTurtle-{version}-{commit12}-sbom.cdx.json",
                f"{'0' * 64}  RELEASE_NOTES.md",
            ]
        )
    path = root / "SHA256SUMS"
    path.write_text("\n".join(lines) + "\n", encoding="utf-8")
    return path


class CheckedInAurPlaceholderTests(unittest.TestCase):
    maxDiff = None

    def test_checked_in_pkgbuild_and_srcinfo_keep_unreleased_placeholders(self):
        pkgbuild_text = PKGBUILD_PATH.read_text(encoding="utf-8")
        srcinfo_text = SRCINFO_PATH.read_text(encoding="utf-8")

        self.assertIn(f"_commit={'0' * 40}\n", pkgbuild_text)
        self.assertIn("sha256sums_x86_64=('not-released')\n", pkgbuild_text)
        self.assertIn("sha256sums_aarch64=('not-released')\n", pkgbuild_text)
        self.assertIn(f"GitTurtle-0.1.0-{'0' * 12}-linux-x86_64-release.tar.gz", srcinfo_text)
        self.assertIn(f"GitTurtle-0.1.0-{'0' * 12}-linux-aarch64-release.tar.gz", srcinfo_text)
        self.assertIn("\tsha256sums_x86_64 = not-released\n", srcinfo_text)
        self.assertIn("\tsha256sums_aarch64 = not-released\n", srcinfo_text)

    def test_rendered_canonical_metadata_and_package_fn_match_checked_in_files(self):
        checked_pkgbuild = PKGBUILD_PATH.read_text(encoding="utf-8")
        checked_srcinfo = SRCINFO_PATH.read_text(encoding="utf-8")

        commit = "abcdef0123456789abcdef0123456789abcdef01"
        x86_sha = "1" * 64
        arm_sha = "2" * 64
        rendered_pkgbuild = updater.render_pkgbuild(
            updater.AurPackageData(
                version="0.1.0",
                pkgrel="1",
                commit=commit,
                sha256_x86_64=x86_sha,
                sha256_aarch64=arm_sha,
            )
        )
        rendered_srcinfo = updater.render_srcinfo(
            updater.AurPackageData(
                version="0.1.0",
                pkgrel="1",
                commit=commit,
                sha256_x86_64=x86_sha,
                sha256_aarch64=arm_sha,
            )
        )

        # Normalize the checked-in placeholder comment + values to the rendered example.
        placeholder_comment = (
            "#\n"
            "# Not published yet. Until the first GitHub Release exists, _commit and the\n"
            "# checksums below are placeholders that makepkg refuses; packaging/aur/README.md\n"
            "# in the GitTurtle repository has the release-time steps.\n"
        )
        self.assertIn(placeholder_comment, checked_pkgbuild)
        normalized_pkgbuild = (
            checked_pkgbuild.replace(placeholder_comment, "")
            .replace(f"_commit={'0' * 40}\n", f"_commit={commit}\n")
            .replace("sha256sums_x86_64=('not-released')\n", f"sha256sums_x86_64=('{x86_sha}')\n")
            .replace("sha256sums_aarch64=('not-released')\n", f"sha256sums_aarch64=('{arm_sha}')\n")
        )
        self.assertEqual(normalized_pkgbuild, rendered_pkgbuild)

        normalized_srcinfo = (
            checked_srcinfo.replace("0" * 12, commit[:12])
            .replace("\tsha256sums_x86_64 = not-released\n", f"\tsha256sums_x86_64 = {x86_sha}\n")
            .replace("\tsha256sums_aarch64 = not-released\n", f"\tsha256sums_aarch64 = {arm_sha}\n")
        )
        self.assertEqual(normalized_srcinfo, rendered_srcinfo)


class UpdateAurPackageTests(unittest.TestCase):
    maxDiff = None

    def _run_cli(self, argv: list[str]) -> tuple[int, str, str]:
        stdout, stderr = io.StringIO(), io.StringIO()
        with redirect_stdout(stdout), redirect_stderr(stderr):
            code = updater.main(argv)
        return code, stdout.getvalue(), stderr.getvalue()

    def test_generates_and_checks_from_full_sha256sums_with_default_and_custom_pkgrel(self):
        commit = "deadbeefcafe0123456789abcdef0123456789ab"
        x86_sha = "a" * 64
        arm_sha = "b" * 64
        for pkgrel, extra_args in (("1", []), ("2", ["--pkgrel", "2"])):
            with self.subTest(pkgrel=pkgrel), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                sums = write_checksums(
                    root,
                    version="0.1.5",
                    commit=commit,
                    x86_sha=x86_sha,
                    arm_sha=arm_sha,
                    include_full_release_assets=True,
                )
                pkgbuild = root / "PKGBUILD"
                srcinfo = root / ".SRCINFO"
                code, out, err = self._run_cli(
                    [
                        "--version",
                        "0.1.5",
                        "--commit",
                        commit,
                        "--checksums",
                        str(sums),
                        "--pkgbuild",
                        str(pkgbuild),
                        "--srcinfo",
                        str(srcinfo),
                        *extra_args,
                    ]
                )
                self.assertEqual(code, 0, err)
                self.assertIn(f"v0.1.5-{pkgrel} ({commit[:12]})", out)
                self.assertEqual(pkgbuild.stat().st_mode & 0o777, 0o644)
                self.assertEqual(srcinfo.stat().st_mode & 0o777, 0o644)

                pkg_text = pkgbuild.read_text(encoding="utf-8")
                src_text = srcinfo.read_text(encoding="utf-8")
                self.assertIn(f"pkgver=0.1.5\npkgrel={pkgrel}\n", pkg_text)
                self.assertIn(f"_commit={commit}\n", pkg_text)
                self.assertIn(f"sha256sums_x86_64=('{x86_sha}')\n", pkg_text)
                self.assertIn(f"sha256sums_aarch64=('{arm_sha}')\n", pkg_text)
                self.assertIn(f"\tpkgver = 0.1.5\n\tpkgrel = {pkgrel}\n", src_text)

                # Parsed bash PKGBUILD vs .SRCINFO consistency runs on all hosts.
                bash_values = parse_pkgbuild_via_bash(pkgbuild)
                src_values, src_packages = parse_srcinfo(srcinfo)
                expected = {k: v for k, v in bash_values.items() if k not in ("pkgname", "_commit")}
                expected["pkgbase"] = bash_values["pkgname"]
                self.assertEqual(src_values, expected)
                self.assertEqual(src_packages, ["pkgname = gitturtle-bin"])
                self.assertEqual(bash_values["_commit"], [commit])
                self.assertEqual(bash_values["sha256sums_x86_64"], [x86_sha])
                self.assertEqual(bash_values["sha256sums_aarch64"], [arm_sha])

                # --check passes on exact match.
                code, _, err = self._run_cli(
                    [
                        "--version",
                        "0.1.5",
                        "--commit",
                        commit,
                        "--checksums",
                        str(sums),
                        "--pkgbuild",
                        str(pkgbuild),
                        "--srcinfo",
                        str(srcinfo),
                        *extra_args,
                        "--check",
                    ]
                )
                self.assertEqual(code, 0, err)

                # --check fails with unified diff to stderr on drift without modifying files.
                drifted = pkg_text.replace(f"pkgrel={pkgrel}\n", "pkgrel=99\n")
                pkgbuild.write_text(drifted, encoding="utf-8")
                code, _, err = self._run_cli(
                    [
                        "--version",
                        "0.1.5",
                        "--commit",
                        commit,
                        "--checksums",
                        str(sums),
                        "--pkgbuild",
                        str(pkgbuild),
                        "--srcinfo",
                        str(srcinfo),
                        *extra_args,
                        "--check",
                    ]
                )
                self.assertEqual(code, 1)
                self.assertIn(f"-pkgrel=99", err)
                self.assertIn(f"+pkgrel={pkgrel}", err)
                self.assertIn("does not match verified release metadata", err)
                self.assertEqual(pkgbuild.read_text(encoding="utf-8"), drifted)

    @unittest.skipUnless(
        shutil.which("makepkg") and os.geteuid() != 0,
        "makepkg is not installed or running as root; parsed bash vs .SRCINFO check still runs",
    )
    def test_makepkg_printsrcinfo_matches_rendered_srcinfo_byte_for_byte(self):
        commit = "abcdef0123456789abcdef0123456789abcdef01"
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = write_checksums(root, version="0.1.5", commit=commit)
            pkgbuild = root / "PKGBUILD"
            srcinfo = root / ".SRCINFO"
            code, _, err = self._run_cli(
                [
                    "--version",
                    "0.1.5",
                    "--commit",
                    commit,
                    "--checksums",
                    str(sums),
                    "--pkgbuild",
                    str(pkgbuild),
                    "--srcinfo",
                    str(srcinfo),
                    "--pkgrel",
                    "2",
                ]
            )
            self.assertEqual(code, 0, err)
            printed = subprocess.run(
                ["makepkg", "--printsrcinfo"],
                cwd=root,
                capture_output=True,
                env={**os.environ, "LC_ALL": "C"},
                timeout=60,
                check=True,
            ).stdout
            self.assertEqual(printed, srcinfo.read_bytes())

    def test_refuses_invalid_identity_arguments(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = write_checksums(root, version="0.1.5", commit=commit)
            pkgbuild = root / "PKGBUILD"
            srcinfo = root / ".SRCINFO"

            bad_versions = ("v0.1.5", "0.1", "01.0.0", "0.1.5-rc.1", "0.1.5+1", "")
            for bad_ver in bad_versions:
                with self.subTest(version=bad_ver):
                    code, _, err = self._run_cli(
                        ["--version", bad_ver, "--commit", commit, "--checksums", str(sums),
                         "--pkgbuild", str(pkgbuild), "--srcinfo", str(srcinfo)]
                    )
                    self.assertEqual(code, 1)
                    self.assertIn("invalid semantic version", err)

            bad_commits = ("0" * 40, "A" * 40, "a" * 39, "a" * 41, "g" * 40, "")
            for bad_commit in bad_commits:
                with self.subTest(commit=bad_commit):
                    code, _, err = self._run_cli(
                        ["--version", "0.1.5", "--commit", bad_commit, "--checksums", str(sums),
                         "--pkgbuild", str(pkgbuild), "--srcinfo", str(srcinfo)]
                    )
                    self.assertEqual(code, 1)
                    self.assertIn("invalid commit", err)

            bad_pkgrels = ("0", "01", "-1", "1.2", "abc", "")
            for bad_pkgrel in bad_pkgrels:
                with self.subTest(pkgrel=bad_pkgrel):
                    code, _, err = self._run_cli(
                        ["--version", "0.1.5", "--commit", commit, "--pkgrel", bad_pkgrel, "--checksums", str(sums),
                         "--pkgbuild", str(pkgbuild), "--srcinfo", str(srcinfo)]
                    )
                    self.assertEqual(code, 1)
                    self.assertIn("invalid pkgrel", err)

            self.assertFalse(pkgbuild.exists())
            self.assertFalse(srcinfo.exists())

    def test_refuses_placeholders_missing_extra_or_malformed_checksums(self):
        version = "0.1.5"
        commit = "a" * 40
        commit12 = commit[:12]
        x86_name = f"GitTurtle-{version}-{commit12}-linux-x86_64-release.tar.gz"
        arm_name = f"GitTurtle-{version}-{commit12}-linux-aarch64-release.tar.gz"
        bad_cases = [
            ("skip-upper", f"SKIP  {x86_name}\n{'2' * 64}  {arm_name}\n", "placeholder checksum"),
            ("skip-lower", f"skip  {x86_name}\n{'2' * 64}  {arm_name}\n", "placeholder checksum"),
            ("not-released", f"not-released  {x86_name}\n{'2' * 64}  {arm_name}\n", "placeholder checksum"),
            ("missing-x86", f"{'2' * 64}  {arm_name}\n", "missing expected archive"),
            ("missing-arm", f"{'1' * 64}  {x86_name}\n", "missing expected archive"),
            (
                "extra-tarball",
                f"{'1' * 64}  {x86_name}\n{'2' * 64}  {arm_name}\n"
                f"{'3' * 64}  GitTurtle-0.1.4-{commit12}-linux-x86_64-release.tar.gz\n",
                "unexpected Linux release tarball",
            ),
            ("blank-line", f"{'1' * 64}  {x86_name}\n\n{'2' * 64}  {arm_name}\n", "unexpected blank line"),
            ("crlf", f"{'1' * 64}  {x86_name}\r\n{'2' * 64}  {arm_name}\r\n", "CR characters"),
            ("uppercase-digest", f"{'A' * 64}  {x86_name}\n{'2' * 64}  {arm_name}\n", "malformed checksum"),
            ("duplicate-entry", f"{'1' * 64}  {x86_name}\n{'1' * 64}  {x86_name}\n", "duplicate asset"),
            ("dot-filename", f"{'1' * 64}  .{x86_name}\n{'2' * 64}  {arm_name}\n", "unsafe asset filename"),
            ("path-filename", f"{'1' * 64}  dir/{x86_name}\n{'2' * 64}  {arm_name}\n", "malformed checksum"),
            ("empty", "", "empty checksum file"),
        ]
        for label, content, pattern in bad_cases:
            with self.subTest(case=label), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp)
                sums = root / "SHA256SUMS"
                sums.write_bytes(content.encode("ascii"))
                pkgbuild = root / "PKGBUILD"
                srcinfo = root / ".SRCINFO"
                code, _, err = self._run_cli(
                    ["--version", version, "--commit", commit, "--checksums", str(sums),
                     "--pkgbuild", str(pkgbuild), "--srcinfo", str(srcinfo)]
                )
                self.assertEqual(code, 1)
                self.assertRegex(err, re.escape(pattern))
                self.assertFalse(pkgbuild.exists())
                self.assertFalse(srcinfo.exists())

        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = root / "SHA256SUMS"
            sums.write_bytes(b"\xff\xfeinvalid-ascii\n")
            code, _, err = self._run_cli(
                ["--version", version, "--commit", commit, "--checksums", str(sums),
                 "--pkgbuild", str(root / "PKGBUILD"), "--srcinfo", str(root / ".SRCINFO")]
            )
            self.assertEqual(code, 1)
            self.assertIn("non-ASCII", err)

    def test_refuses_symlinks_and_non_regular_files_on_inputs_and_outputs(self):
        commit = "a" * 40
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            sums = write_checksums(root, version="0.1.5", commit=commit)
            pkgbuild = root / "PKGBUILD"
            srcinfo = root / ".SRCINFO"

            # Symlinked input SHA256SUMS.
            sums_link = root / "SHA256SUMS.link"
            os.symlink(sums, sums_link)
            with self.assertRaisesRegex(updater.AurUpdateError, "symlink"):
                updater.parse_sha256sums(sums_link)

            # Directory as input SHA256SUMS.
            sums_dir = root / "sums-dir"
            sums_dir.mkdir()
            with self.assertRaisesRegex(updater.AurUpdateError, "not a regular file"):
                updater.parse_sha256sums(sums_dir)

            # Symlinked output PKGBUILD / .SRCINFO.
            real_out = root / "real-out"
            real_out.write_text("keep", encoding="utf-8")
            link_out = root / "link-out"
            os.symlink(real_out, link_out)
            with self.assertRaisesRegex(updater.AurUpdateError, "symlink"):
                updater.write_file_atomic(link_out, "new")
            self.assertEqual(real_out.read_text(encoding="utf-8"), "keep")

            # Non-regular directory as output path.
            out_dir = root / "out-dir"
            out_dir.mkdir()
            with self.assertRaisesRegex(updater.AurUpdateError, "not a regular file"):
                updater.write_file_atomic(out_dir, "new")

            # Symlinked output parent directory.
            real_parent = root / "real-parent"
            real_parent.mkdir()
            link_parent = root / "link-parent"
            os.symlink(real_parent, link_parent)
            with self.assertRaisesRegex(updater.AurUpdateError, "regular directory"):
                updater.write_file_atomic(link_parent / "PKGBUILD", "new")

            # Symlinked PKGBUILD passed to --check.
            updater.main(
                ["--version", "0.1.5", "--commit", commit, "--checksums", str(sums),
                 "--pkgbuild", str(pkgbuild), "--srcinfo", str(srcinfo)]
            )
            pkgbuild_link = root / "PKGBUILD.link"
            os.symlink(pkgbuild, pkgbuild_link)
            code, _, err = self._run_cli(
                ["--version", "0.1.5", "--commit", commit, "--checksums", str(sums),
                 "--pkgbuild", str(pkgbuild_link), "--srcinfo", str(srcinfo), "--check"]
            )
            self.assertEqual(code, 1)
            self.assertIn("symlink", err)


if __name__ == "__main__":
    unittest.main()
