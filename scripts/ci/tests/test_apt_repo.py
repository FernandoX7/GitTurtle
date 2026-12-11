"""Tests for scripts/release/apt_repo.py (static APT repo builder, signer, and verifier)."""
from __future__ import annotations

import gzip
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[3]
APT_REPO_PATH = ROOT / "scripts/release/apt_repo.py"
spec = importlib.util.spec_from_file_location("gitturtle_apt_repo", APT_REPO_PATH)
apt_repo = importlib.util.module_from_spec(spec)
sys.modules["gitturtle_apt_repo"] = apt_repo
spec.loader.exec_module(apt_repo)


def _make_ar_member(name: str, data: bytes) -> bytes:
    header = (
        f"{name:<16}"
        f"{0:<12}"
        f"{0:<6}"
        f"{0:<6}"
        f"{'100644':<8}"
        f"{len(data):<10}"
        "`\n"
    ).encode("ascii")
    assert len(header) == 60
    pad = b"\n" if len(data) & 1 else b""
    return header + data + pad


def make_synthetic_deb(
    directory: Path,
    *,
    version: str,
    commit: str,
    arch: str,
    extra_control: str = "",
    depends: str = "libc6 (>= 2.39), libgcc-s1, git",
    homepage: str = "https://gitturtle.com",
    package: str = "gitturtle",
    payload_seed: bytes = b"synthetic-elf",
) -> Path:
    """Create a valid Debian `.deb` archive readable by both `dpkg-deb` and pure-Python ar reader."""
    name = f"GitTurtle-{version}-{commit[:12]}-linux-{arch}.deb"
    path = directory / name
    control_text = (
        f"Package: {package}\n"
        f"Version: {version}\n"
        "Section: vcs\n"
        "Priority: optional\n"
        f"Architecture: {arch}\n"
        "Installed-Size: 1024\n"
        "Maintainer: GitTurtle Contributors <gitturtle@users.noreply.github.com>\n"
        f"Homepage: {homepage}\n"
        f"Depends: {depends}\n"
        "Recommends: libdav1d7, curl\n"
        "Suggests: git-lfs, gh\n"
        f"{extra_control}"
        "Description: Fast native Git client for history inspection and everyday Git work\n"
        " GitTurtle is a fast native Rust/GPUI Git client built for clear history\n"
        " inspection, diff review, and everyday repository work.\n"
    ).encode("utf-8")

    ctrl_buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=ctrl_buf, mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w:") as tf:
            info = tarfile.TarInfo("./control")
            info.size = len(control_text)
            info.mode = 0o644
            tf.addfile(info, io.BytesIO(control_text))

    data_buf = io.BytesIO()
    with gzip.GzipFile(filename="", mode="wb", fileobj=data_buf, mtime=0) as gz:
        with tarfile.open(fileobj=gz, mode="w:") as tf:
            info = tarfile.TarInfo("./usr/bin/gitturtle")
            info.size = len(payload_seed)
            info.mode = 0o755
            tf.addfile(info, io.BytesIO(payload_seed))

    raw = (
        b"!<arch>\n"
        + _make_ar_member("debian-binary", b"2.0\n")
        + _make_ar_member("control.tar.gz", ctrl_buf.getvalue())
        + _make_ar_member("data.tar.gz", data_buf.getvalue())
    )
    path.write_bytes(raw)
    return path


def generate_ephemeral_gpg_keypair(tmp: Path, passphrase: str = "ephemeral-test-pw"):
    """Generate an ephemeral Ed25519 Certify-only primary + 2-year Ed25519 signing subkey."""
    homedir = tmp / f"gpg-gen-{os.urandom(4).hex()}"
    homedir.mkdir(mode=0o700)
    env = {"PATH": "/usr/bin:/bin", "LC_ALL": "C", "TZ": "UTC", "HOME": str(tmp)}
    try:
        subprocess.run(
            [
                "gpg", "--homedir", str(homedir), "--batch", "--no-tty",
                "--passphrase", passphrase, "--pinentry-mode", "loopback",
                "--quick-generate-key", "GitTurtle Test APT <test-apt@example.invalid>",
                "ed25519", "cert", "never",
            ],
            check=True, env=env, capture_output=True,
        )
        listed = subprocess.run(
            ["gpg", "--homedir", str(homedir), "--batch", "--with-colons", "--list-keys"],
            check=True, env=env, capture_output=True, text=True,
        ).stdout
        primary_fingerprint = [l.split(":")[9] for l in listed.splitlines() if l.startswith("fpr:")][0]
        subprocess.run(
            [
                "gpg", "--homedir", str(homedir), "--batch", "--no-tty",
                "--passphrase", passphrase, "--pinentry-mode", "loopback",
                "--quick-add-key", primary_fingerprint, "ed25519", "sign", "2y",
            ],
            check=True, env=env, capture_output=True,
        )
        listed = subprocess.run(
            ["gpg", "--homedir", str(homedir), "--batch", "--with-colons", "--list-keys"],
            check=True, env=env, capture_output=True, text=True,
        ).stdout
        subkey_fingerprint = [l.split(":")[9] for l in listed.splitlines() if l.startswith("fpr:")][1]
        pub_asc = subprocess.run(
            ["gpg", "--homedir", str(homedir), "--batch", "--armor", "--export", primary_fingerprint],
            check=True, env=env, capture_output=True,
        ).stdout
        sub_sec_asc = subprocess.run(
            [
                "gpg", "--homedir", str(homedir), "--batch", "--no-tty",
                "--passphrase", passphrase, "--pinentry-mode", "loopback",
                "--armor", "--export-secret-subkeys", primary_fingerprint,
            ],
            check=True, env=env, capture_output=True,
        ).stdout.decode("ascii")
        full_sec_asc = subprocess.run(
            [
                "gpg", "--homedir", str(homedir), "--batch", "--no-tty",
                "--passphrase", passphrase, "--pinentry-mode", "loopback",
                "--armor", "--export-secret-keys", primary_fingerprint,
            ],
            check=True, env=env, capture_output=True,
        ).stdout.decode("ascii")
        return {
            "primary_fingerprint": primary_fingerprint,
            "subkey_fingerprint": subkey_fingerprint,
            "pub_asc": pub_asc,
            "pub_sha256": hashlib.sha256(pub_asc).hexdigest(),
            "sub_sec_asc": sub_sec_asc,
            "full_sec_asc": full_sec_asc,
            "passphrase": passphrase,
        }
    finally:
        subprocess.run(["gpgconf", "--homedir", str(homedir), "--kill", "all"], capture_output=True)
        shutil.rmtree(homedir, ignore_errors=True)


class AptRepoUnitTests(unittest.TestCase):
    def setUp(self):
        td = tempfile.TemporaryDirectory(prefix="gt-apt-test-")
        self.addCleanup(td.cleanup)
        self.root = Path(td.name)

    def test_dearmor_public_key_validates_crc24_and_rejects_corruption(self):
        payload = bytes([0x99, 0x00, 0x10]) + bytes(range(16))
        crc = apt_repo._crc24_openpgp(payload)
        import base64
        body_b64 = base64.b64encode(payload).decode("ascii")
        crc_b64 = base64.b64encode(crc.to_bytes(3, "big")).decode("ascii")
        armored = (
            "-----BEGIN PGP PUBLIC KEY BLOCK-----\n"
            "Comment: GitTurtle test\n"
            "\n"
            f"{body_b64}\n"
            f"={crc_b64}\n"
            "-----END PGP PUBLIC KEY BLOCK-----\n"
        ).encode("ascii")
        self.assertEqual(apt_repo.dearmor_pgp_public_key(armored), payload)

        # Corrupt CRC-24 must fail.
        bad_crc = base64.b64encode((crc ^ 1).to_bytes(3, "big")).decode("ascii")
        bad_armored = armored.replace(f"={crc_b64}".encode("ascii"), f"={bad_crc}".encode("ascii"))
        with self.assertRaisesRegex(apt_repo.AptRepoError, "CRC-24"):
            apt_repo.dearmor_pgp_public_key(bad_armored)

        # Multiple blocks refused.
        with self.assertRaisesRegex(apt_repo.AptRepoError, "multiple armor blocks"):
            apt_repo.dearmor_pgp_public_key(armored + armored)

    def test_deb_control_parsing_and_injection_rejection(self):
        commit = "a" * 40
        good = make_synthetic_deb(self.root, version="0.1.5", commit=commit, arch="amd64")
        stanza = apt_repo.build_stanza_from_deb(good, expected_version="0.1.5", expected_commit=commit, expected_arch="amd64")
        self.assertEqual(stanza.version, "0.1.5")
        self.assertEqual(stanza.architecture, "amd64")
        self.assertEqual(stanza.filename, f"pool/main/g/gitturtle/{good.name}")
        self.assertEqual(stanza.size, good.stat().st_size)

        # Pure-Python ar fallback produces identical control bytes.
        self.assertEqual(
            apt_repo._extract_control_from_ar(good),
            apt_repo.extract_deb_control_bytes(good),
        )

        # Reject pre-injected Filename or SHA256 inside DEBIAN/control.
        inj_dir = self.root / "inj"
        inj_dir.mkdir()
        injected = make_synthetic_deb(inj_dir, version="0.1.5", commit=commit, arch="amd64", extra_control="Filename: evil.deb\n")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "pre-declare"):
            apt_repo.build_stanza_from_deb(injected)

        # Reject hard libdav1d dependency.
        dav_dir = self.root / "dav"
        dav_dir.mkdir()
        bad_dav = make_synthetic_deb(dav_dir, version="0.1.5", commit=commit, arch="amd64", depends="libc6 (>= 2.39), libdav1d7")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "libdav1d"):
            apt_repo.build_stanza_from_deb(bad_dav)

        # Reject wrong homepage.
        hp_dir = self.root / "hp"
        hp_dir.mkdir()
        bad_hp = make_synthetic_deb(hp_dir, version="0.1.5", commit=commit, arch="amd64", homepage="https://evil.example")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "Homepage"):
            apt_repo.build_stanza_from_deb(bad_hp)

        # Reject unrecognized control field (M5 closed allowlist).
        extra_dir = self.root / "extra"
        extra_dir.mkdir()
        bad_extra = make_synthetic_deb(extra_dir, version="0.1.5", commit=commit, arch="amd64", extra_control="Essential: yes\n")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "unsupported field"):
            apt_repo.build_stanza_from_deb(bad_extra)

        # Reject whitespace-only continuation line (M5) and repeated blank lines in Packages.
        with self.assertRaisesRegex(apt_repo.AptRepoError, "blank or whitespace-only"):
            apt_repo.parse_rfc822_stanza("Package: gitturtle\nDescription: line1\n \n line2\n", "test")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "blank lines"):
            apt_repo.parse_packages_index(b"\nPackage: gitturtle\n", expected_arch="amd64")

        # Pure-Python ar fallback rejects corrupted gzip, duplicate control, and traversal names (M1).
        bad_gz_deb = self.root / "bad-gz.deb"
        bad_gz_deb.write_bytes(
            b"!<arch>\n"
            + _make_ar_member("debian-binary", b"2.0\n")
            + _make_ar_member("control.tar.gz", b"not-valid-gzip")
        )
        with self.assertRaisesRegex(apt_repo.AptRepoError, "not valid gzip"):
            apt_repo._extract_control_from_ar(bad_gz_deb)

        dup_buf = io.BytesIO()
        with gzip.GzipFile(filename="", mode="wb", fileobj=dup_buf, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w:") as tf:
                for member_name in ("./control", "control"):
                    info = tarfile.TarInfo(member_name)
                    info.size = 4
                    tf.addfile(info, io.BytesIO(b"a:1\n"))
        dup_deb = self.root / "dup.deb"
        dup_deb.write_bytes(
            b"!<arch>\n"
            + _make_ar_member("debian-binary", b"2.0\n")
            + _make_ar_member("control.tar.gz", dup_buf.getvalue())
        )
        with self.assertRaisesRegex(apt_repo.AptRepoError, "duplicate control"):
            apt_repo._extract_control_from_ar(dup_deb)

        trav_buf = io.BytesIO()
        with gzip.GzipFile(filename="", mode="wb", fileobj=trav_buf, mtime=0) as gz:
            with tarfile.open(fileobj=gz, mode="w:") as tf:
                info = tarfile.TarInfo("../../control")
                info.size = 4
                tf.addfile(info, io.BytesIO(b"a:1\n"))
        trav_deb = self.root / "trav.deb"
        trav_deb.write_bytes(
            b"!<arch>\n"
            + _make_ar_member("debian-binary", b"2.0\n")
            + _make_ar_member("control.tar.gz", trav_buf.getvalue())
        )
        with self.assertRaisesRegex(apt_repo.AptRepoError, "missing control"):
            apt_repo._extract_control_from_ar(trav_deb)

        # secure_wipe_file handles 0400 read-only files cleanly (M6).
        ro = self.root / "readonly.secret"
        ro.write_bytes(b"secret-material")
        ro.chmod(0o400)
        apt_repo.secure_wipe_file(ro)
        self.assertFalse(ro.exists())

    def test_redirects_strict_validator_rejects_wildcards_wrong_status_and_orphans(self):
        commit = "b" * 40
        amd = make_synthetic_deb(self.root, version="0.1.5", commit=commit, arch="amd64")
        arm = make_synthetic_deb(self.root, version="0.1.5", commit=commit, arch="arm64")
        by_arch = {
            "amd64": [apt_repo.build_stanza_from_deb(amd)],
            "arm64": [apt_repo.build_stanza_from_deb(arm)],
        }
        red = self.root / "_redirects"
        red.write_bytes(apt_repo.render_apt_redirects(by_arch))
        self.assertEqual(len(apt_repo.verify_apt_redirects(red, by_arch)), 2)

        for bad_line in (
            "/apt/pool/* https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/:splat 302\n",
            f"/apt/pool/main/g/gitturtle/{amd.name} https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/{amd.name} 301\n",
            f"/apt/pool/main/g/gitturtle/{amd.name} https://evil.example/{amd.name} 302\n",
            f"/apt/pool/main/g/gitturtle/{amd.name} https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/{amd.name}?x=1 302\n",
        ):
            with self.subTest(bad_line=bad_line.strip()):
                red.write_text(bad_line, encoding="ascii")
                with self.assertRaises(apt_repo.AptRepoError):
                    apt_repo.verify_apt_redirects(red, by_arch)

        # Missing arm64 entry rejected.
        red.write_text(
            f"/apt/pool/main/g/gitturtle/{amd.name} https://github.com/FernandoX7/GitTurtle/releases/download/v0.1.5/{amd.name} 302\n",
            encoding="ascii",
        )
        with self.assertRaisesRegex(apt_repo.AptRepoError, "missing 1"):
            apt_repo.verify_apt_redirects(red, by_arch)

    def test_load_apt_config_accepts_committed_config_and_rejects_primary_as_subkey(self):
        cfg = apt_repo.load_apt_config(ROOT / "scripts/release/updater-config.json", require_keys=False)
        self.assertEqual(cfg["suite"], "stable")
        self.assertEqual(cfg["retain_versions"], 3)

        bad_cfg = json.loads((ROOT / "scripts/release/updater-config.json").read_text(encoding="utf-8"))
        bad_cfg["apt"]["primary_fingerprint"] = "A" * 40
        bad_cfg["apt"]["signing_subkey_fingerprints"] = ["A" * 40]
        bad_cfg["apt"]["public_key_sha256"] = "0" * 64
        p = self.root / "bad-cfg.json"
        p.write_text(json.dumps(bad_cfg), encoding="utf-8")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "distinct"):
            apt_repo.load_apt_config(p, require_keys=True)


class AptRepoGpgLiveTests(unittest.TestCase):
    """Live Ed25519 OpenPGP subkey-only signing, gpgv/sqv verification, retention, and tamper tests."""

    def setUp(self):
        has_gpg = bool(shutil.which("gpg", path="/usr/bin:/bin") and shutil.which("gpgv", path="/usr/bin:/bin"))
        if not has_gpg:
            if sys.platform.startswith("linux"):
                self.fail("gpg and gpgv are required on Linux hosts")
            self.skipTest("gpg/gpgv not installed on non-Linux host")
        td = tempfile.TemporaryDirectory(prefix="gt-apt-gpg-")
        self.addCleanup(td.cleanup)
        self.root = Path(td.name)
        self.keys = generate_ephemeral_gpg_keypair(self.root)
        self.keyring = self.root / apt_repo.APT_KEYRING_NAME
        self.keyring.write_bytes(self.keys["pub_asc"])

    def test_subkey_only_enforcement_retention_downgrade_and_tamper_refusal(self):
        c1 = "1" * 40
        c2 = "2" * 40
        c3 = "3" * 40
        c4 = "4" * 40

        # 1. Live primary secret key MUST be rejected when require_subkey_only=True.
        d1_amd = make_synthetic_deb(self.root, version="0.1.5", commit=c1, arch="amd64", payload_seed=b"v015-amd")
        d1_arm = make_synthetic_deb(self.root, version="0.1.5", commit=c1, arch="arm64", payload_seed=b"v015-arm")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "Refusing live primary secret key"):
            apt_repo.sign_apt_repo(
                version="0.1.5", commit=c1, published_at="2026-12-10T18:00:00Z",
                amd64_deb=d1_amd, arm64_deb=d1_arm, keyring_asc_path=self.keyring,
                output_dir=self.root / "bad-full-key",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
                expected_public_key_sha256=self.keys["pub_sha256"],
                private_key_env_value=self.keys["full_sec_asc"],
                passphrase_env_value=self.keys["passphrase"],
            )
        self.assertFalse((self.root / "bad-full-key").exists())

        # Primary fingerprint listed as signing subkey MUST be rejected (M2).
        with self.assertRaisesRegex(apt_repo.AptRepoError, "distinct"):
            apt_repo.sign_apt_repo(
                version="0.1.5", commit=c1, published_at="2026-12-10T18:00:00Z",
                amd64_deb=d1_amd, arm64_deb=d1_arm, keyring_asc_path=self.keyring,
                output_dir=self.root / "bad-same-key",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["primary_fingerprint"]],
                expected_public_key_sha256=self.keys["pub_sha256"],
                private_key_env_value=self.keys["sub_sec_asc"],
                passphrase_env_value=self.keys["passphrase"],
            )

        # 2. Subkey-only signing succeeds and passes full gpgv + by-hash + _redirects verification.
        out1 = self.root / "repo-v1"
        r1 = apt_repo.sign_apt_repo(
            version="0.1.5", commit=c1, published_at="2026-12-10T18:00:00Z",
            amd64_deb=d1_amd, arm64_deb=d1_arm, keyring_asc_path=self.keyring,
            output_dir=out1,
            primary_fingerprint=self.keys["primary_fingerprint"],
            signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
            expected_public_key_sha256=self.keys["pub_sha256"],
            private_key_env_value=self.keys["sub_sec_asc"],
            passphrase_env_value=self.keys["passphrase"],
        )
        self.assertEqual(r1["retained_versions"], ["0.1.5"])
        self.assertEqual(r1["self_verification"], "passed")
        self.assertEqual(r1["signing_subkey_fingerprint"], self.keys["subkey_fingerprint"])

        # verify_inrelease_signature also rejects primary listed as subkey (M2).
        with self.assertRaisesRegex(apt_repo.AptRepoError, "distinct"):
            apt_repo.verify_apt_repo(
                out1 / "apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["primary_fingerprint"]],
            )

        # inspect-keyring reports the exact fingerprints and SHA-256.
        inspected = apt_repo._inspect_keyring_public(self.keys["pub_asc"])
        self.assertEqual(inspected["primary_fingerprint"], self.keys["primary_fingerprint"])
        self.assertEqual([s["fingerprint"] for s in inspected["signing_subkeys"]], [self.keys["subkey_fingerprint"]])
        self.assertEqual(inspected["public_key_sha256"], self.keys["pub_sha256"])

        # 3. Downgrade/replay refused.
        with self.assertRaisesRegex(apt_repo.AptRepoError, "downgrade/replay"):
            apt_repo.sign_apt_repo(
                version="0.1.5", commit=c1, published_at="2026-12-10T19:00:00Z",
                amd64_deb=d1_amd, arm64_deb=d1_arm, keyring_asc_path=self.keyring,
                output_dir=self.root / "replay",
                existing_repo_dir=out1 / "apt",
                existing_redirects_path=out1 / "_redirects.apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
                private_key_env_value=self.keys["sub_sec_asc"],
                passphrase_env_value=self.keys["passphrase"],
            )

        # 4. Retaining latest 3 versions across 4 sequential releases drops 0.1.5 on v0.1.8.
        prev_out = out1
        for ver, com, tag in (("0.1.6", c2, "v2"), ("0.1.7", c3, "v3"), ("0.1.8", c4, "v4")):
            da = make_synthetic_deb(self.root, version=ver, commit=com, arch="amd64", payload_seed=f"{tag}-a".encode())
            dr = make_synthetic_deb(self.root, version=ver, commit=com, arch="arm64", payload_seed=f"{tag}-r".encode())
            nxt = self.root / f"repo-{tag}"
            rec = apt_repo.sign_apt_repo(
                version=ver, commit=com, published_at="2026-12-10T20:00:00Z",
                amd64_deb=da, arm64_deb=dr, keyring_asc_path=self.keyring,
                output_dir=nxt,
                existing_repo_dir=prev_out / "apt",
                existing_redirects_path=prev_out / "_redirects.apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
                expected_public_key_sha256=self.keys["pub_sha256"],
                private_key_env_value=self.keys["sub_sec_asc"],
                passphrase_env_value=self.keys["passphrase"],
                retain_versions=3,
            )
            prev_out = nxt
        self.assertEqual(rec["retained_versions"], ["0.1.8", "0.1.7", "0.1.6"])
        self.assertEqual(len((prev_out / "_redirects.apt").read_text().splitlines()), 6)

        # 5. Tampering InRelease, Packages, by-hash, trailing armor garbage, or stray file fails verification.
        inrel = prev_out / "apt/dists/stable/InRelease"
        orig_inrel = inrel.read_bytes()
        # Trailing garbage outside PGP block refused.
        inrel.write_bytes(orig_inrel + b"\nInjected: trailing\n")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "END PGP SIGNATURE"):
            apt_repo.verify_apt_repo(
                prev_out / "apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
            )
        # 1-bit flip inside signed Release body refused by gpgv.
        flipped = bytearray(orig_inrel)
        idx = orig_inrel.index(b"Origin: GitTurtle")
        flipped[idx + 10] ^= 0x01
        inrel.write_bytes(bytes(flipped))
        with self.assertRaisesRegex(apt_repo.AptRepoError, "gpgv rejected"):
            apt_repo.verify_apt_repo(
                prev_out / "apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
            )
        inrel.write_bytes(orig_inrel)

        # Wrong pinned subkey fingerprint refused even when signature is valid under another key.
        with self.assertRaisesRegex(apt_repo.AptRepoError, "subkey fingerprint"):
            apt_repo.verify_apt_repo(
                prev_out / "apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=["F" * 40],
            )

        # Tampered Packages index refused.
        pkg_file = prev_out / "apt/dists/stable/main/binary-amd64/Packages"
        orig_pkg = pkg_file.read_bytes()
        pkg_file.write_bytes(orig_pkg + b" ")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "do not match signed InRelease"):
            apt_repo.verify_apt_repo(
                prev_out / "apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
            )
        pkg_file.write_bytes(orig_pkg)

        # Stray .deb inside apt/ refused.
        stray = prev_out / "apt/stray.deb"
        stray.write_bytes(b"nope")
        with self.assertRaisesRegex(apt_repo.AptRepoError, "inventory"):
            apt_repo.verify_apt_repo(
                prev_out / "apt",
                primary_fingerprint=self.keys["primary_fingerprint"],
                signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
            )
        stray.unlink()

        # Clean verification passes again.
        verified = apt_repo.verify_apt_repo(
            prev_out / "apt",
            primary_fingerprint=self.keys["primary_fingerprint"],
            signing_subkey_fingerprints=[self.keys["subkey_fingerprint"]],
            expected_public_key_sha256=self.keys["pub_sha256"],
            redirects_path=prev_out / "_redirects.apt",
            expected_version="0.1.8",
            expected_commit=c4,
        )
        self.assertEqual(verified["latest_version"], "0.1.8")


if __name__ == "__main__":
    unittest.main()
