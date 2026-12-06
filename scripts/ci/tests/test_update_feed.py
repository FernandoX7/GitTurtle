"""Exhaustive stdlib-only unit tests for Phase 5 update feed signing, verification, and Sparkle bundle allowlists.

Uses strictly ephemeral synthetic Ed25519 test keypairs (RFC 8032 test-only
signer confined to this test module) so production code stays public-key-only
for verification and invokes pinned native binaries for signing.
"""
from __future__ import annotations

import base64
import gzip
import hashlib
import importlib.util
import io
import json
import os
from pathlib import Path
import plistlib
import shutil
import signal
import stat
import subprocess
import sys
import tarfile
import tempfile
import textwrap
import time
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[3]
RELEASE_DIR = ROOT / "scripts/release"


def _load(name: str, path: Path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


ed25519 = _load("gitturtle_release_ed25519", RELEASE_DIR / "_ed25519.py")
update_feed = _load("gitturtle_update_feed_test", RELEASE_DIR / "update_feed.py")
macos_bundle = _load("gitturtle_macos_bundle_test", RELEASE_DIR / "macos_bundle.py")
packages = _load("gitturtle_ci_packages_test", ROOT / "scripts/ci/packages.py")

COMMIT_1 = "1" * 40
COMMIT_2 = "2" * 40
COMMIT_3 = "3" * 40
ARM64_MACHO = b"\xcf\xfa\xed\xfe" + (0x0100000C).to_bytes(4, "little") + b"\x00" * 24
X86_64_MACHO = b"\xcf\xfa\xed\xfe" + (0x01000007).to_bytes(4, "little") + b"\x00" * 24
FAT_MACHO = b"\xca\xfe\xba\xbe" + b"\x00" * 28


# ---------------------------------------------------------------------------
# Test-only RFC 8032 Ed25519 signer (ephemeral synthetic keys only!)
# ---------------------------------------------------------------------------

def _encode_point(point: tuple[int, int, int, int]) -> bytes:
    p = ed25519.P
    x, y, z, _ = point
    z_inv = pow(z, p - 2, p)
    x_aff = (x * z_inv) % p
    y_aff = (y * z_inv) % p
    encoded = y_aff | ((x_aff & 1) << 255)
    return encoded.to_bytes(32, "little")


def _expand_seed(seed: bytes) -> tuple[int, bytes, bytes]:
    assert len(seed) == 32
    h = hashlib.sha512(seed).digest()
    a_bytes = bytearray(h[:32])
    a_bytes[0] &= 248
    a_bytes[31] &= 63
    a_bytes[31] |= 64
    a = int.from_bytes(a_bytes, "little")
    pub = _encode_point(ed25519._scalar_mul(ed25519.BASE, a))
    return a, h[32:], pub


def _test_sign(seed: bytes, message: bytes) -> bytes:
    l = ed25519.L
    a, prefix, pub = _expand_seed(seed)
    r = int.from_bytes(hashlib.sha512(prefix + message).digest(), "little") % l
    r_bytes = _encode_point(ed25519._scalar_mul(ed25519.BASE, r))
    k = int.from_bytes(hashlib.sha512(r_bytes + pub + message).digest(), "little") % l
    s = (r + k * a) % l
    return r_bytes + s.to_bytes(32, "little")


def _make_sparkle_keypair(seed: bytes) -> tuple[str, str]:
    _, _, pub = _expand_seed(seed)
    return base64.b64encode(seed).decode("ascii"), base64.b64encode(pub).decode("ascii")


def _make_minisign_keypair(seed: bytes, keynum: bytes, *, encrypted: bool = False) -> tuple[str, str]:
    assert len(seed) == 32 and len(keynum) == 8
    _, _, pub = _expand_seed(seed)
    pub_raw = b"Ed" + keynum + pub
    pub_b64 = base64.b64encode(pub_raw).decode("ascii")
    kdf_alg = b"Sc" if encrypted else b"\x00\x00"
    cksum_alg = b"B2"
    salt = b"\x00" * 32
    opslimit = b"\x00" * 8
    memlimit = b"\x00" * 8
    # Test-only encoding placing keynum + seed + pub inside the 104-byte payload.
    payload = keynum + seed + pub
    cksum = hashlib.blake2b(b"Ed" + payload, digest_size=32).digest()
    sec_raw = b"Ed" + kdf_alg + cksum_alg + salt + opslimit + memlimit + payload + cksum
    assert len(sec_raw) == update_feed.MINISIGN_SECKEY_BYTES
    sec_text = f"untrusted comment: ephemeral test key\n{base64.b64encode(sec_raw).decode('ascii')}\n"
    return sec_text, pub_b64


def _make_minisign_sig(
    seed: bytes,
    keynum: bytes,
    data: bytes,
    trusted_comment: str,
    *,
    legacy: bool = False,
    untrusted_comment: str = "signature from synthetic test key",
) -> bytes:
    alg = b"Ed" if legacy else b"ED"
    msg = data if legacy else hashlib.blake2b(data, digest_size=64).digest()
    sig = _test_sign(seed, msg)
    global_sig = _test_sign(seed, sig + trusted_comment.encode("ascii"))
    line1 = f"untrusted comment: {untrusted_comment}"
    line2 = base64.b64encode(alg + keynum + sig).decode("ascii")
    line3 = f"trusted comment: {trusted_comment}"
    line4 = base64.b64encode(global_sig).decode("ascii")
    return f"{line1}\n{line2}\n{line3}\n{line4}\n".encode("utf-8")


# ---------------------------------------------------------------------------
# Fake `sign_update` and `minisign` CLI scripts for stdlib-only CI execution
# ---------------------------------------------------------------------------

def _write_fake_sign_update(directory: Path, *, mode: str = "ok", mutate_path: Path | None = None,
                            env_dump: Path | None = None, ready_file: Path | None = None) -> Path:
    script = directory / "fake-sign-update"
    code = textwrap.dedent(f"""\
        #!{sys.executable}
        import base64, hashlib, importlib.util, json, os, sys, time
        from pathlib import Path
        spec = importlib.util.spec_from_file_location("ed", {str(RELEASE_DIR / "_ed25519.py")!r})
        ed = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(ed)

        def encode_point(pt):
            p = ed.P; x, y, z, _ = pt; zi = pow(z, p - 2, p)
            return (((y * zi) % p) | ((((x * zi) % p) & 1) << 255)).to_bytes(32, "little")

        def sign(seed, msg):
            h = hashlib.sha512(seed).digest()
            ab = bytearray(h[:32]); ab[0] &= 248; ab[31] = (ab[31] & 63) | 64
            a = int.from_bytes(ab, "little")
            pub = encode_point(ed._scalar_mul(ed.BASE, a))
            r = int.from_bytes(hashlib.sha512(h[32:] + msg).digest(), "little") % ed.L
            rb = encode_point(ed._scalar_mul(ed.BASE, r))
            k = int.from_bytes(hashlib.sha512(rb + pub + msg).digest(), "little") % ed.L
            return rb + ((r + k * a) % ed.L).to_bytes(32, "little")

        env_dump = {str(env_dump) if env_dump else None!r}
        if env_dump:
            Path(env_dump).write_text(json.dumps(dict(os.environ)))

        raw_key = sys.stdin.read().strip()
        mode = {mode!r}
        if mode == "echo-secret-fail":
            sys.stdout.write("LEAKED:" + raw_key + "\\n")
            sys.stderr.write("STDERR_LEAK:" + raw_key + "\\n")
            sys.exit(2)
        if mode == "sleep-for-sigterm":
            rf = {str(ready_file) if ready_file else None!r}
            if rf:
                Path(rf).write_text(os.getcwd())
            time.sleep(30)
            sys.exit(0)

        args = sys.argv[1:]
        assert "--ed-key-file" in args and args[args.index("--ed-key-file") + 1] == "-"
        assert "--disable-signing-warning" in args
        print_only = "-p" in args
        target = Path(args[-1])
        seed = base64.b64decode(raw_key, validate=True)
        data = target.read_bytes()
        sig_b64 = base64.b64encode(sign(seed, data)).decode("ascii")
        mutate = {str(mutate_path) if mutate_path else None!r}
        if mutate and str(target) == mutate:
            target.write_bytes(data + b"X")
        if target.suffix == ".xml":
            assert not print_only
            if mode == "alter-xml":
                data = data + b"<!-- altered -->\\n"
            block = f"<!-- sparkle-signatures:\\nedSignature: {{sig_b64}}\\nlength: {{len(data)}}\\n-->\\n".encode("ascii")
            target.write_bytes(data + block)
        else:
            if mode == "mutate-notes" and target.suffix == ".html":
                target.write_bytes(b"<!-- tampered -->\\n" + data)
            print(sig_b64)
    """)
    script.write_text(code, encoding="utf-8")
    script.chmod(0o755)
    return script


def _write_fake_minisign(directory: Path, *, expected_password: str = "", mode: str = "ok",
                         mutate_path: Path | None = None, env_dump: Path | None = None,
                         ready_file: Path | None = None) -> Path:
    script = directory / "fake-minisign"
    code = textwrap.dedent(f"""\
        #!{sys.executable}
        import base64, hashlib, importlib.util, json, os, sys, time
        from pathlib import Path
        spec = importlib.util.spec_from_file_location("ed", {str(RELEASE_DIR / "_ed25519.py")!r})
        ed = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(ed)

        def encode_point(pt):
            p = ed.P; x, y, z, _ = pt; zi = pow(z, p - 2, p)
            return (((y * zi) % p) | ((((x * zi) % p) & 1) << 255)).to_bytes(32, "little")

        def sign(seed, msg):
            h = hashlib.sha512(seed).digest()
            ab = bytearray(h[:32]); ab[0] &= 248; ab[31] = (ab[31] & 63) | 64
            a = int.from_bytes(ab, "little")
            pub = encode_point(ed._scalar_mul(ed.BASE, a))
            r = int.from_bytes(hashlib.sha512(h[32:] + msg).digest(), "little") % ed.L
            rb = encode_point(ed._scalar_mul(ed.BASE, r))
            k = int.from_bytes(hashlib.sha512(rb + pub + msg).digest(), "little") % ed.L
            return rb + ((r + k * a) % ed.L).to_bytes(32, "little")

        env_dump = {str(env_dump) if env_dump else None!r}
        if env_dump:
            Path(env_dump).write_text(json.dumps(dict(os.environ)))

        args = sys.argv[1:]
        assert "-S" in args and "-H" in args
        key_path = Path(args[args.index("-s") + 1])
        untrusted = args[args.index("-c") + 1]
        trusted = args[args.index("-t") + 1]
        out_sig = Path(args[args.index("-x") + 1])
        msg_path = Path(args[args.index("-m") + 1])
        pw = sys.stdin.read().rstrip("\\n")
        mode = {mode!r}
        if mode == "echo-secret-fail":
            sys.stderr.write("KEY_LEAK:" + key_path.read_text() + " PW_LEAK:" + pw + "\\n")
            sys.exit(2)
        if mode == "sleep-for-sigterm":
            rf = {str(ready_file) if ready_file else None!r}
            if rf:
                Path(rf).write_text(str(key_path.parent))
            time.sleep(30)
            sys.exit(0)
        assert key_path.lstat().st_mode & 0o777 == 0o600
        lines = key_path.read_text().splitlines()
        blob = base64.b64decode(lines[1], validate=True)
        kdf = blob[2:4]
        if kdf == b"Sc":
            if pw != {expected_password!r}:
                sys.stderr.write("wrong password\\n")
                sys.exit(1)
        keynum = blob[54:62]
        seed = blob[62:94]
        data = msg_path.read_bytes()
        legacy = mode == "emit-legacy"
        alg = b"Ed" if legacy else b"ED"
        digest = data if legacy else hashlib.blake2b(data, digest_size=64).digest()
        sig = sign(seed, digest)
        gsig = sign(seed, sig + trusted.encode("ascii"))
        out_sig.write_text(
            f"untrusted comment: {{untrusted}}\\n"
            f"{{base64.b64encode(alg + keynum + sig).decode('ascii')}}\\n"
            f"trusted comment: {{trusted}}\\n"
            f"{{base64.b64encode(gsig).decode('ascii')}}\\n"
        )
        mutate = {str(mutate_path) if mutate_path else None!r}
        if mutate and str(msg_path) == mutate:
            msg_path.write_bytes(data + b"Z")
    """)
    script.write_text(code, encoding="utf-8")
    script.chmod(0o755)
    return script


def _make_macos_zip(directory: Path, version: str, build: int, commit: str, pub_b64: str,
                    *, exe_bytes: bytes = ARM64_MACHO, include_build_info: bool = True,
                    include_sparkle: bool = True, include_ticket: bool = True,
                    signing_status: str = "developer-id-notarized",
                    min_os: str = "12.0") -> Path:
    zpath = directory / update_feed.expected_macos_zip_name(version, commit)
    plist = {
        "CFBundleIdentifier": "com.gitturtle.GitTurtle",
        "CFBundleExecutable": "gitturtle",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": str(build),
        "SUPublicEDKey": pub_b64,
        **{**macos_bundle.REQUIRED_UPDATER_PLIST_VALUES, "LSMinimumSystemVersion": min_os},
    }
    build_info = {
        "format": 2,
        "application": "GitTurtle",
        "bundle_id": "com.gitturtle.GitTurtle",
        "target": "aarch64-apple-darwin",
        "signing": signing_status,
        "distribution": "complete-notices",
        "packaged_from_revision": commit,
        "compiled_identity": {
            "application": "GitTurtle",
            "version": version,
            "build": build,
            "source_revision": commit,
            "target": "aarch64-apple-darwin",
            "source_tree": "clean",
            "profile": "release",
            "rustc": "rustc fixture",
            "build_unix_seconds": "1",
        },
    }
    dirs = [
        "GitTurtle.app/",
        "GitTurtle.app/Contents/",
        "GitTurtle.app/Contents/MacOS/",
        "GitTurtle.app/Contents/Resources/",
    ]
    files: list[tuple[str, int, bytes]] = [
        ("GitTurtle.app/Contents/MacOS/gitturtle", 0o755, exe_bytes),
        ("GitTurtle.app/Contents/Info.plist", 0o644, plistlib.dumps(plist)),
    ]
    if include_ticket:
        files.append(("GitTurtle.app/Contents/CodeResources", 0o644, b"stapled-ticket"))
    links: list[tuple[str, str]] = []
    if include_sparkle:
        fw = "GitTurtle.app/Contents/Frameworks/Sparkle.framework"
        vb = f"{fw}/Versions/B"
        dirs.extend([
            "GitTurtle.app/Contents/Frameworks/",
            f"{fw}/", f"{fw}/Versions/", f"{vb}/", f"{vb}/Resources/",
            f"{vb}/Updater.app/", f"{vb}/Updater.app/Contents/", f"{vb}/Updater.app/Contents/MacOS/",
        ])
        files.extend([
            (f"{vb}/Sparkle", 0o755, ARM64_MACHO),
            (f"{vb}/Autoupdate", 0o755, ARM64_MACHO),
            (f"{vb}/Updater.app/Contents/MacOS/Updater", 0o755, ARM64_MACHO),
            (f"{vb}/Resources/Info.plist", 0o644, plistlib.dumps({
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
        ])
        links.extend((f"GitTurtle.app/{rel}", tgt) for rel, tgt in sorted(macos_bundle.ALLOWED_SYMLINKS.items()))
    if include_build_info:
        files.append(("build-info.json", 0o644, (json.dumps(build_info) + "\n").encode("utf-8")))
    with zipfile.ZipFile(zpath, "w") as zf:
        for d in dirs:
            zi = zipfile.ZipInfo(d)
            zi.create_system = 3
            zi.external_attr = (stat.S_IFDIR | 0o755) << 16
            zf.writestr(zi, b"")
        for name, mode, data in files:
            zi = zipfile.ZipInfo(name)
            zi.create_system = 3
            zi.external_attr = (stat.S_IFREG | mode) << 16
            zf.writestr(zi, data)
        for name, tgt in links:
            zi = zipfile.ZipInfo(name)
            zi.create_system = 3
            zi.external_attr = (stat.S_IFLNK | 0o755) << 16
            zf.writestr(zi, tgt.encode("ascii"))
    return zpath


def _make_signing_result(directory: Path, version: str, commit: str, zip_path: Path,
                         *, build: int = 1, public_key: str = "",
                         dmg_path: Path | None = None, same_helper_sha: bool = False,
                         omit_final_archive: bool = False,
                         status: str = "signed-notarized-stapled") -> Path:
    z_bytes = zip_path.read_bytes()
    z_sha = hashlib.sha256(z_bytes).hexdigest()
    rec = {"name": zip_path.name, "sha256": z_sha, "bytes": len(z_bytes)}
    helper_rec = dict(rec) if same_helper_sha else {
        "name": zip_path.name,
        "sha256": hashlib.sha256(z_bytes + b"pre-append").hexdigest(),
        "bytes": max(1, len(z_bytes) - 10),
    }
    dmg_rec = None
    if dmg_path is not None:
        db = dmg_path.read_bytes()
        dmg_rec = {"name": dmg_path.name, "sha256": hashlib.sha256(db).hexdigest(), "bytes": len(db)}
    report = {
        "schema_version": 1,
        "status": status,
        "version": version,
        "build_number": build,
        "source_revision": commit,
        "target": "aarch64-apple-darwin",
        "sparkle_public_ed_key": public_key,
        "staple_validation": "passed",
        "dmg_staple_validation": "passed",
        "dmg_app_matches_zip": True,
        "release_archive": rec,
        "final_dmg": dmg_rec,
        "release_dmg": dmg_rec,
    }
    if not omit_final_archive:
        report["final_archive"] = helper_rec
    out = directory / f"signing-result-{version}-{build}.json"
    out.write_text(json.dumps(report))
    return out


def _make_linux_tarball(directory: Path, target: str, version: str, commit: str,
                        *, build: int = 1, machine_override: int | None = None,
                        add_symlink: bool = False, include_build_info: bool = True,
                        add_extra_exec: bool = False) -> Path:
    name = update_feed.expected_linux_archive_name(version, commit, target)
    stem = name.removesuffix(".tar.gz")
    path = directory / name
    elf = bytearray(32)
    elf[:6] = b"\x7fELF\x02\x01"
    machine = update_feed.ELF_MACHINES[target] if machine_override is None else machine_override
    elf[18:20] = machine.to_bytes(2, "little")
    binfo = (json.dumps({
        "format": 2,
        "application": "GitTurtle",
        "bundle_id": "com.gitturtle.GitTurtle",
        "target": target,
        "signing": "unsigned",
        "distribution": "complete-notices",
        "packaged_from_revision": commit,
        "compiled_identity": {
            "application": "GitTurtle",
            "version": version,
            "build": build,
            "source_revision": commit,
            "target": target,
            "source_tree": "clean",
            "profile": "release",
            "rustc": "rustc fixture",
            "build_unix_seconds": "1",
        },
    }) + "\n").encode("utf-8")
    with gzip.GzipFile(path, "wb", mtime=0) as gz, tarfile.open(fileobj=gz, mode="w:") as tf:
        ti = tarfile.TarInfo(f"{stem}/bin/gitturtle")
        ti.size = len(elf)
        ti.mode = 0o755
        tf.addfile(ti, io.BytesIO(bytes(elf)))
        if include_build_info:
            bi = tarfile.TarInfo(f"{stem}/build-info.json")
            bi.size = len(binfo)
            bi.mode = 0o644
            tf.addfile(bi, io.BytesIO(binfo))
        if add_extra_exec:
            ex = tarfile.TarInfo(f"{stem}/README.sh")
            ex.size = 4
            ex.mode = 0o755
            tf.addfile(ex, io.BytesIO(b"#!/x"))
        if add_symlink:
            sl = tarfile.TarInfo(f"{stem}/evil")
            sl.type = tarfile.SYMTYPE
            sl.linkname = "/etc/passwd"
            tf.addfile(sl)
    return path


def _make_sparkle_app_tree(parent: Path, *, exe_bytes: bytes = ARM64_MACHO,
                           sparkle_bytes: bytes = ARM64_MACHO,
                           pub_b64: str | None = None, build: int = 1, version: str = "0.1.0") -> Path:
    if pub_b64 is None:
        _, pub_b64 = _make_sparkle_keypair(bytes(range(32)))
    app = parent / "GitTurtle.app"
    (app / "Contents/MacOS").mkdir(parents=True)
    (app / "Contents/Resources").mkdir(parents=True)
    main_exe = app / "Contents/MacOS/gitturtle"
    main_exe.write_bytes(exe_bytes)
    main_exe.chmod(0o755)
    (app / "Contents/Resources/AppIcon.icns").write_bytes(b"icns")
    (app / "Contents/Resources/Assets.car").write_bytes(b"car")
    info = {
        "CFBundleIdentifier": macos_bundle.APP_ID,
        "CFBundleExecutable": "gitturtle",
        "CFBundlePackageType": "APPL",
        "CFBundleShortVersionString": version,
        "CFBundleVersion": str(build),
        "CFBundleIconFile": "AppIcon",
        "CFBundleIconName": "AppIcon",
        "SUPublicEDKey": pub_b64,
        **macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
    }
    (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
    sf = app / macos_bundle.SPARKLE_ROOT
    (sf / "Versions/B/Resources/en.lproj").mkdir(parents=True)
    (sf / "Versions/B/Updater.app/Contents/MacOS").mkdir(parents=True)
    for rel in macos_bundle.SPARKLE_EXECUTABLES:
        p = app / rel
        p.write_bytes(sparkle_bytes)
        p.chmod(0o755)
    (sf / "Versions/B/Resources/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.sparkle-project.Sparkle",
        "CFBundleShortVersionString": macos_bundle.SPARKLE_VERSION,
        "CFBundleVersion": macos_bundle.SPARKLE_BUNDLE_VERSION,
        "LSMinimumSystemVersion": macos_bundle.MIN_MACOS_VERSION,
    }))
    (sf / "Versions/B/Updater.app/Contents/Info.plist").write_bytes(plistlib.dumps({
        "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
        "CFBundleShortVersionString": macos_bundle.SPARKLE_VERSION,
        "CFBundleVersion": macos_bundle.SPARKLE_BUNDLE_VERSION,
        "LSMinimumSystemVersion": macos_bundle.MIN_MACOS_VERSION,
    }))
    for rel, target in macos_bundle.ALLOWED_SYMLINKS.items():
        os.symlink(target, app / rel)
    macos_bundle.normalize_app_modes(app, ValueError, require_sparkle=True)
    return app


def _zip_app_preserving_symlinks(app: Path, out_zip: Path, *, include_build_info: bool = True,
                                 override_symlink_payload: dict[str, bytes] | None = None) -> Path:
    override_symlink_payload = override_symlink_payload or {}
    with zipfile.ZipFile(out_zip, "w") as zf:
        root_info = zipfile.ZipInfo("GitTurtle.app/")
        root_info.create_system = 3
        root_info.external_attr = (stat.S_IFDIR | 0o755) << 16
        zf.writestr(root_info, b"")
        for directory, dirs, files in os.walk(app, followlinks=False):
            dirs.sort()
            for name in sorted(dirs + files):
                path = Path(directory) / name
                rel = path.relative_to(app).as_posix()
                arcname = f"GitTurtle.app/{rel}"
                st = path.lstat()
                if stat.S_ISLNK(st.st_mode):
                    zi = zipfile.ZipInfo(arcname)
                    zi.create_system = 3
                    zi.external_attr = (stat.S_IFLNK | 0o755) << 16
                    payload = override_symlink_payload.get(rel, os.readlink(path).encode("ascii"))
                    zf.writestr(zi, payload)
                elif stat.S_ISDIR(st.st_mode):
                    zi = zipfile.ZipInfo(arcname + "/")
                    zi.create_system = 3
                    zi.external_attr = (stat.S_IFDIR | stat.S_IMODE(st.st_mode)) << 16
                    zf.writestr(zi, b"")
                else:
                    zi = zipfile.ZipInfo(arcname)
                    zi.create_system = 3
                    zi.external_attr = (stat.S_IFREG | stat.S_IMODE(st.st_mode)) << 16
                    zf.writestr(zi, path.read_bytes())
        if include_build_info:
            bi = zipfile.ZipInfo("build-info.json")
            bi.create_system = 3
            bi.external_attr = (stat.S_IFREG | 0o644) << 16
            zf.writestr(bi, b'{"format":2}\n')
    return out_zip


# ---------------------------------------------------------------------------
# Test suites
# ---------------------------------------------------------------------------

class Ed25519RFC8032Tests(unittest.TestCase):
    """Official RFC 8032 Section 7.1 test vectors + strict malleability/canonicality checks."""

    VECTORS = (
        (
            "9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60",
            "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a",
            "",
            "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"
            "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b",
        ),
        (
            "4ccd089b28ff96da9db6c346ec114e0f5b8a319f35aba624da8cf6ed4fb8a6fb",
            "3d4017c3e843895a92b70aa74d1b7ebc9c982ccf2ec4968cc0cd55f12af4660c",
            "72",
            "92a009a9f0d4cab8720e820b5f642540a2b27b5416503f8fb3762223ebdb69da"
            "085ac1e43e15996e458f3613d0f11d8c387b2eaeb4302aeeb00d291612bb0c00",
        ),
        (
            "c5aa8df43f9f837bedb7442f31dcb7b166d38535076f094b85ce3a2e0b4458f7",
            "fc51cd8e6218a1a38da47ed00230f0580816ed13ba3303ac5deb911548908025",
            "af82",
            "6291d657deec24024827e69c3abe01a30ce548a284743a445e3680d7db5ac3ac"
            "18ff9b538d16f290ae67f760984dc6594a7c15e9716ed28dc027beceea1ec40a",
        ),
    )

    def test_rfc8032_vectors_and_tamper(self):
        for seed_hex, pub_hex, msg_hex, sig_hex in self.VECTORS:
            seed = bytes.fromhex(seed_hex)
            pub = bytes.fromhex(pub_hex)
            msg = bytes.fromhex(msg_hex)
            sig = bytes.fromhex(sig_hex)
            self.assertEqual(_test_sign(seed, msg), sig)
            self.assertTrue(ed25519.verify(pub, msg, sig))
            self.assertTrue(ed25519.is_valid_public_key(pub))
            # Flip 1 bit in signature.
            bad_sig = bytearray(sig)
            bad_sig[0] ^= 0x01
            self.assertFalse(ed25519.verify(pub, msg, bytes(bad_sig)))
            # Flip 1 bit in message.
            self.assertFalse(ed25519.verify(pub, msg + b"\x00", sig))
            # Malleable signature S + L >= L must be rejected.
            s = int.from_bytes(sig[32:], "little")
            malleable = sig[:32] + (s + ed25519.L).to_bytes(32, "little")
            self.assertFalse(ed25519.verify(pub, msg, malleable))

    def test_rejects_small_order_and_non_canonical_encodings(self):
        identity_pub = (1).to_bytes(32, "little")
        self.assertFalse(ed25519.is_valid_public_key(identity_pub))
        order2_pub = (ed25519.P - 1).to_bytes(32, "little")
        self.assertFalse(ed25519.is_valid_public_key(order2_pub))
        # Non-canonical y == p
        non_canon_y = ed25519.P.to_bytes(32, "little")
        self.assertFalse(ed25519.is_valid_public_key(non_canon_y))
        # Non-canonical negative zero (y=1, sign=1)
        neg_zero = (1 | (1 << 255)).to_bytes(32, "little")
        self.assertFalse(ed25519.is_valid_public_key(neg_zero))
        # Wrong byte lengths
        self.assertFalse(ed25519.verify(b"\x00" * 31, b"x", b"\x00" * 64))
        self.assertFalse(ed25519.verify(b"\x00" * 32, b"x", b"\x00" * 63))


class MacOSFeedSigningTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="gt-upd-mac-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.seed1 = bytes(range(1, 33))
        self.seed2 = bytes(range(41, 73))
        self.k1_priv, self.k1_pub = _make_sparkle_keypair(self.seed1)
        self.k2_priv, self.k2_pub = _make_sparkle_keypair(self.seed2)
        self.tool = _write_fake_sign_update(self.root)

    def _sign_release(self, version: str, build: int, commit: str, *, pub=None, priv=None,
                      out_name="out", existing=None, prev_keys=(), deltas=(), with_dmg=True,
                      tool=None, flat_notes=None):
        pub = pub or self.k1_pub
        priv = priv or self.k1_priv
        zpath = _make_macos_zip(self.root, version, build, commit, pub)
        dmg_path = None
        if with_dmg:
            dmg_path = self.root / update_feed.expected_macos_dmg_name(version, commit)
            dmg_path.write_bytes(f"dmg-{version}".encode())
        sres = _make_signing_result(self.root, version, commit, zpath, build=build, public_key=pub, dmg_path=dmg_path)
        notes = self.root / f"src-notes-{version}.html"
        notes.write_bytes(update_feed.render_release_notes_html(version, f"Release {version}", ["Fast diff"]))
        out_dir = self.root / out_name
        receipt = update_feed.sign_macos(
            version=version, build=build, commit=commit,
            published_at="2026-12-05T18:00:00Z",
            zip_path=zpath, dmg_path=dmg_path, signing_result_path=sres,
            notes_html_path=notes, output_dir=out_dir,
            sign_update_bin=tool or self.tool, public_key=pub,
            private_key_env_value=priv, existing_appcast_path=existing,
            previous_public_keys=prev_keys, deltas=deltas, flat_notes_name=flat_notes,
        )
        return receipt, out_dir, zpath

    def test_valid_roundtrip_multi_item_history_delta_and_key_rotation(self):
        r1, out1, z1 = self._sign_release("0.1.0", 1, COMMIT_1, out_name="out1")
        self.assertEqual(r1["self_verification"], "passed")
        self.assertTrue(r1["post_staple_verified"])
        self.assertEqual(r1["appcast"]["item_count"], 1)

        delta_path = self.root / "GitTurtle-0.1.1-from-0.1.0-aarch64-apple-darwin.delta"
        delta_path.write_bytes(b"synthetic-binary-delta-payload")
        delta_in = update_feed.DeltaInput(delta_path, from_build=1, sparkle_executable_size=468336, sparkle_locales="en,es")

        # Update existing appcast AND rotate K1 -> K2 cleanly.
        r2, out2, z2 = self._sign_release(
            "0.1.1", 2, COMMIT_2, pub=self.k2_pub, priv=self.k2_priv,
            out_name="out2", existing=out1 / "appcast.xml", prev_keys=[self.k1_pub],
            deltas=[delta_in],
        )
        self.assertEqual(r2["appcast"]["item_count"], 2)
        verified = update_feed.verify_macos_feed(
            out2 / "appcast.xml", [self.k2_pub], zip_path=z2,
            notes_file=out2 / "notes/0.1.1.html", delta_paths={delta_path.name: delta_path},
            expected_version="0.1.1", expected_build=2, expected_commit=COMMIT_2,
        )
        self.assertEqual([i.build for i in verified["items"]], [2, 1])
        self.assertEqual([i.version for i in verified["items"]], ["0.1.1", "0.1.0"])
        self.assertEqual(len(verified["items"][0].deltas), 1)
        # Wrong key K1 cannot verify K2-signed feed.
        with self.assertRaisesRegex(update_feed.FeedError, "signature failed"):
            update_feed.verify_macos_feed(out2 / "appcast.xml", [self.k1_pub])

    def test_one_bit_tamper_on_zip_delta_notes_and_appcast_refused(self):
        delta = self.root / "GitTurtle-0.1.1-from-0.1.0-aarch64-apple-darwin.delta"
        delta.write_bytes(b"delta-bytes-1234")
        _, out, zpath = self._sign_release(
            "0.1.1", 2, COMMIT_2, out_name="out-tamper",
            deltas=[update_feed.DeltaInput(delta, 1, 468336, "en")],
        )
        # 1-bit flip in ZIP
        orig_z = zpath.read_bytes()
        bad_z = bytearray(orig_z); bad_z[-1] ^= 0x01; zpath.write_bytes(bytes(bad_z))
        with self.assertRaises(update_feed.FeedError):
            update_feed.verify_macos_feed(out / "appcast.xml", [self.k1_pub], zip_path=zpath)
        zpath.write_bytes(orig_z)
        # 1-bit flip in delta
        orig_d = delta.read_bytes()
        bad_d = bytearray(orig_d); bad_d[0] ^= 0x01; delta.write_bytes(bytes(bad_d))
        with self.assertRaises(update_feed.FeedError):
            update_feed.verify_macos_feed(out / "appcast.xml", [self.k1_pub], delta_paths={delta.name: delta})
        delta.write_bytes(orig_d)
        # 1-bit flip in release notes HTML
        npath = out / "notes/0.1.1.html"
        orig_n = npath.read_bytes()
        npath.write_bytes(orig_n.replace(b"Fast diff", b"Fast difg"))
        with self.assertRaises(update_feed.FeedError):
            update_feed.verify_macos_feed(out / "appcast.xml", [self.k1_pub], notes_file=npath)
        npath.write_bytes(orig_n)
        # 1-bit flip in appcast body
        apath = out / "appcast.xml"
        orig_a = apath.read_bytes()
        apath.write_bytes(orig_a.replace(b"GitTurtle 0.1.1", b"GitTurtle 0.1.2", 1))
        with self.assertRaises(update_feed.FeedError):
            update_feed.verify_macos_feed(apath, [self.k1_pub])
        # Trailing garbage after signature comment
        apath.write_bytes(orig_a + b" ")
        with self.assertRaisesRegex(update_feed.FeedError, "trailing bytes"):
            update_feed.verify_macos_feed(apath, [self.k1_pub])
        # Duplicate signature comment
        apath.write_bytes(b"<!-- sparkle-signatures:\nedSignature: x\nlength: 1\n-->\n" + orig_a)
        with self.assertRaisesRegex(update_feed.FeedError, "duplicate"):
            update_feed.verify_macos_feed(apath, [self.k1_pub])

    def test_post_signature_and_pre_append_order_invariants(self):
        # Missing build-info.json inside ZIP -> refused!
        z_no_bi = _make_macos_zip(self.root, "0.1.0", 1, COMMIT_1, self.k1_pub, include_build_info=False)
        sres_no_bi = _make_signing_result(self.root, "0.1.0", COMMIT_1, z_no_bi, build=1, public_key=self.k1_pub)
        notes = self.root / "n.html"
        notes.write_bytes(update_feed.render_release_notes_html("0.1.0", "Init"))
        with self.assertRaisesRegex(update_feed.FeedError, "build-info.json"):
            update_feed.sign_macos(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                zip_path=z_no_bi, signing_result_path=sres_no_bi, notes_html_path=notes,
                output_dir=self.root / "o1", sign_update_bin=self.tool,
                public_key=self.k1_pub, private_key_env_value=self.k1_priv,
            )
        # Missing stapled ticket (CodeResources), ad-hoc build-info, missing Sparkle, or omitted final_archive -> refused!
        for label, kw in (
            ("no-ticket", {"include_ticket": False}),
            ("ad-hoc-zip", {"signing_status": "ad-hoc"}),
            ("no-sparkle", {"include_sparkle": False}),
        ):
            with self.subTest(case=label):
                zb = _make_macos_zip(self.root, "0.1.0", 1, COMMIT_1, self.k1_pub, **kw)
                sr = _make_signing_result(self.root, "0.1.0", COMMIT_1, zb, build=1, public_key=self.k1_pub)
                with self.assertRaises(update_feed.FeedError):
                    update_feed.sign_macos(
                        version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                        zip_path=zb, signing_result_path=sr, notes_html_path=notes,
                        output_dir=self.root / f"o-{label}", sign_update_bin=self.tool,
                        public_key=self.k1_pub, private_key_env_value=self.k1_priv,
                    )
        # Helper ZIP digest == release_archive digest (pre-append) or omitted final_archive -> refused!
        z_ok = _make_macos_zip(self.root, "0.1.0", 1, COMMIT_1, self.k1_pub)
        sres_omit = _make_signing_result(self.root, "0.1.0", COMMIT_1, z_ok, build=1, public_key=self.k1_pub, omit_final_archive=True)
        with self.assertRaisesRegex(update_feed.FeedError, "final_archive"):
            update_feed.sign_macos(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                zip_path=z_ok, signing_result_path=sres_omit, notes_html_path=notes,
                output_dir=self.root / "o-omit", sign_update_bin=self.tool,
                public_key=self.k1_pub, private_key_env_value=self.k1_priv,
            )
        sres_same = _make_signing_result(self.root, "0.1.0", COMMIT_1, z_ok, build=1, public_key=self.k1_pub, same_helper_sha=True)
        with self.assertRaisesRegex(update_feed.FeedError, "pre-build-info"):
            update_feed.sign_macos(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                zip_path=z_ok, signing_result_path=sres_same, notes_html_path=notes,
                output_dir=self.root / "o2", sign_update_bin=self.tool,
                public_key=self.k1_pub, private_key_env_value=self.k1_priv,
            )
        # Unstapled signing-result status, wrong build_number, or wrong sparkle_public_ed_key -> refused!
        for s_kw in (
            {"status": "failed", "build": 1, "public_key": self.k1_pub},
            {"status": "signed-notarized-stapled", "build": 99, "public_key": self.k1_pub},
            {"status": "signed-notarized-stapled", "build": 1, "public_key": self.k2_pub},
        ):
            sres_bad = _make_signing_result(self.root, "0.1.0", COMMIT_1, z_ok, **s_kw)
            with self.assertRaisesRegex(update_feed.FeedError, "signed, notarized, stapled"):
                update_feed.sign_macos(
                    version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                    zip_path=z_ok, signing_result_path=sres_bad, notes_html_path=notes,
                    output_dir=self.root / "o3", sign_update_bin=self.tool,
                    public_key=self.k1_pub, private_key_env_value=self.k1_priv,
                )
        # Planned K1->K2 bridge rotation via bundle_public_key succeeds cleanly!
        z_bridge = _make_macos_zip(self.root, "0.1.2", 3, COMMIT_3, self.k2_pub)
        sres_bridge = _make_signing_result(self.root, "0.1.2", COMMIT_3, z_bridge, build=3, public_key=self.k2_pub)
        notes_b = self.root / "n-bridge.html"
        notes_b.write_bytes(update_feed.render_release_notes_html("0.1.2", "Bridge key rotation"))
        update_feed.sign_macos(
            version="0.1.2", build=3, commit=COMMIT_3, published_at="2026-12-05T18:00:00Z",
            zip_path=z_bridge, signing_result_path=sres_bridge, notes_html_path=notes_b,
            output_dir=self.root / "o-bridge", sign_update_bin=self.tool,
            public_key=self.k1_pub, bundle_public_key=self.k2_pub, private_key_env_value=self.k1_priv,
        )
        # Post-signature mutation of ZIP bytes -> self-verification fails & removes output dir!
        sres_ok = _make_signing_result(self.root, "0.1.0", COMMIT_1, z_ok, build=1, public_key=self.k1_pub)
        mut_dir = self.root / "mut-tool"
        mut_dir.mkdir()
        mut_tool = _write_fake_sign_update(mut_dir, mutate_path=z_ok)
        out_mut = self.root / "o4"
        with self.assertRaises(update_feed.FeedError):
            update_feed.sign_macos(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                zip_path=z_ok, signing_result_path=sres_ok, notes_html_path=notes, output_dir=out_mut,
                sign_update_bin=mut_tool, public_key=self.k1_pub, private_key_env_value=self.k1_priv,
            )
        self.assertFalse(out_mut.exists())

    def test_downgrade_replay_and_wrong_arch_refused(self):
        _, out1, _ = self._sign_release("0.2.0", 5, COMMIT_1, out_name="base")
        for ver, bld, label in (("0.2.0", 5, "replay"), ("0.1.9", 4, "downgrade"),
                                ("0.2.1", 5, "same-build"), ("0.2.0", 6, "same-semver")):
            with self.subTest(case=label), self.assertRaisesRegex(update_feed.FeedError, "downgrade/replay"):
                self._sign_release(ver, bld, COMMIT_2, out_name=f"bad-{label}", existing=out1 / "appcast.xml")

        for bad_macho, label in ((X86_64_MACHO, "x86_64"), (FAT_MACHO, "universal")):
            with self.subTest(arch=label):
                z_bad = _make_macos_zip(self.root, "0.3.0", 7, COMMIT_3, self.k1_pub, exe_bytes=bad_macho)
                sres_arch = _make_signing_result(self.root, "0.3.0", COMMIT_3, z_bad, build=7, public_key=self.k1_pub)
                notes = self.root / f"n-{label}.html"
                notes.write_bytes(update_feed.render_release_notes_html("0.3.0", "Notes"))
                with self.assertRaisesRegex(update_feed.FeedError, "arm64 Mach-O"):
                    update_feed.sign_macos(
                        version="0.3.0", build=7, commit=COMMIT_3, published_at="2026-12-05T18:00:00Z",
                        zip_path=z_bad, signing_result_path=sres_arch, notes_html_path=notes,
                        output_dir=self.root / f"arch-{label}",
                        sign_update_bin=self.tool, public_key=self.k1_pub, private_key_env_value=self.k1_priv,
                    )

    def test_xml_xxe_duplicate_elements_and_channel_refused(self):
        _, out, _ = self._sign_release("0.1.0", 1, COMMIT_1, out_name="xmlbase")
        raw = (out / "appcast.xml").read_bytes()
        content, _, _ = update_feed.extract_sparkle_feed_signature(raw)
        cases = (
            ("doctype", b'<?xml version="1.0"?>\n<!DOCTYPE rss [<!ENTITY x "y">]>\n' + content.split(b"\n", 1)[1]),
            ("pi", content.replace(b"<channel>", b"<?xml-stylesheet type='text/xsl' href='x'?>\n<channel>")),
            ("dup-version", content.replace(b"<sparkle:version>1</sparkle:version>", b"<sparkle:version>1</sparkle:version><sparkle:version>2</sparkle:version>")),
            ("beta-channel", content.replace(b"<sparkle:version>1</sparkle:version>", b"<sparkle:version>1</sparkle:version><sparkle:channel>beta</sparkle:channel>")),
            ("http-url", content.replace(b"https://github.com/", b"http://github.com/")),
            ("unknown-tag", content.replace(b"<language>en</language>", b"<language>en</language><evil>1</evil>")),
        )
        for label, bad_xml in cases:
            with self.subTest(case=label):
                sig = base64.b64encode(_test_sign(self.seed1, bad_xml)).decode("ascii")
                signed = bad_xml + f"<!-- sparkle-signatures:\nedSignature: {sig}\nlength: {len(bad_xml)}\n-->\n".encode()
                p = self.root / f"bad-{label}.xml"
                p.write_bytes(signed)
                with self.assertRaises(update_feed.FeedError):
                    update_feed.verify_macos_feed(p, [self.k1_pub])

    def test_release_notes_html_csp_sanitizer(self):
        good = update_feed.render_release_notes_html("0.1.0", "Summary text", ["Item 1"])
        update_feed.validate_release_notes_html(good)
        bad_docs = (
            ("missing-csp", good.replace(update_feed.EXPECTED_NOTES_CSP.encode(), b"default-src *")),
            ("script", good.replace(b"</body>", b"<script>alert(1)</script></body>")),
            ("iframe", good.replace(b"</body>", b"<iframe src='https://evil.test'></iframe></body>")),
            ("form", good.replace(b"</body>", b"<form action='https://evil.test'></form></body>")),
            ("img-remote", good.replace(b"</body>", b"<img src='https://evil.test/p.png'></body>")),
            ("meta-refresh", good.replace(b"</head>", b"<meta http-equiv='refresh' content='0;url=https://evil.test'></head>")),
            ("onclick", good.replace(b"<h1>", b"<h1 onclick='alert(1)'>")),
            ("css-url", good.replace(b"</style>", b"body{background:url(https://evil.test/x)}</style>")),
            ("css-import", good.replace(b"</style>", b"@import 'https://evil.test/a.css';</style>")),
            ("js-href", good.replace(b"https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0", b"javascript:alert(1)")),
            ("http-href", good.replace(b"https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0", b"http://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0")),
            ("comment", good + b"<!-- sneaky -->"),
            ("bidi", good.replace(b"Summary", "Sum\u202emary".encode())),
        )
        for label, payload in bad_docs:
            with self.subTest(case=label), self.assertRaises(update_feed.FeedError):
                update_feed.validate_release_notes_html(payload)


class LinuxMinisignFeedTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="gt-upd-lin-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()
        self.seed1 = bytes(range(10, 42))
        self.seed2 = bytes(range(50, 82))
        self.id1 = b"\x01\x02\x03\x04\x05\x06\x07\x08"
        self.id2 = b"\x11\x12\x13\x14\x15\x16\x17\x18"
        self.sec1_enc, self.pub1 = _make_minisign_keypair(self.seed1, self.id1, encrypted=True)
        self.sec2_raw, self.pub2 = _make_minisign_keypair(self.seed2, self.id2, encrypted=False)
        self.ms_enc = _write_fake_minisign(self.root, expected_password="pw-secret-xyz")
        sub = self.root / "plain"
        sub.mkdir()
        self.ms_plain = _write_fake_minisign(sub)

    def test_valid_roundtrip_dual_key_rotation_and_base64_secret(self):
        tx1 = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        ta1 = _make_linux_tarball(self.root, "aarch64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        out1 = self.root / "out1"
        r1 = update_feed.sign_linux(
            version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
            summary="Initial Linux release.", x86_64_path=tx1, aarch64_path=ta1,
            output_dir=out1, minisign_bin=self.ms_enc, public_keys=[self.pub1, self.pub2],
            private_key_env_value=base64.b64encode(self.sec1_enc.encode()).decode("ascii"),
            password_env_value="pw-secret-xyz",
        )
        self.assertEqual(r1["keynum_hex"], self.id1.hex())
        self.assertEqual(r1["self_verification"], "passed")

        # Rotate to secondary key K2 while retaining K1 in overlap array.
        tx2 = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.1", COMMIT_2, build=2)
        ta2 = _make_linux_tarball(self.root, "aarch64-unknown-linux-gnu", "0.1.1", COMMIT_2, build=2)
        out2 = self.root / "out2"
        r2 = update_feed.sign_linux(
            version="0.1.1", build=2, commit=COMMIT_2, published_at="2026-12-06T18:00:00Z",
            summary="Rotated key release.", x86_64_path=tx2, aarch64_path=ta2,
            output_dir=out2, minisign_bin=self.ms_plain, public_keys=[self.pub1, self.pub2],
            private_key_env_value=self.sec2_raw,
            existing_manifest_path=out1 / "linux.json",
            existing_signature_path=out1 / "linux.json.minisig",
        )
        self.assertEqual(r2["keynum_hex"], self.id2.hex())

        # Mixed keynum between manifest (K2) and archive (K1) MUST fail!
        mixed_sig = self.root / (tx2.name + ".minisig")
        m_obj = json.loads((out2 / "linux.json").read_text())
        entry = m_obj["targets"]["x86_64-unknown-linux-gnu"]
        comment = update_feed.canonical_linux_archive_comment(
            "x86_64-unknown-linux-gnu", "0.1.1", 2, COMMIT_2, entry["sha256"], entry["size"],
        )
        mixed_sig.write_bytes(_make_minisign_sig(self.seed1, self.id1, tx2.read_bytes(), comment))
        with self.assertRaisesRegex(update_feed.FeedError, "same keynum"):
            update_feed.verify_linux_feed(
                out2 / "linux.json", out2 / "linux.json.minisig", [self.pub1, self.pub2],
                archives={
                    "x86_64-unknown-linux-gnu": (tx2, mixed_sig),
                    "aarch64-unknown-linux-gnu": (ta2, out2 / (ta2.name + ".minisig")),
                },
            )

        # Duplicate keynum in trusted public keys MUST fail!
        _, dup_pub = _make_minisign_keypair(self.seed2, self.id1)
        with self.assertRaisesRegex(update_feed.FeedError, "Duplicate minisign keynum"):
            update_feed.parse_minisign_public_keys([self.pub1, dup_pub])

    def test_legacy_ed_sig_tamper_trusted_comment_and_dup_json_refused(self):
        tx = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        ta = _make_linux_tarball(self.root, "aarch64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        leg_dir = self.root / "leg"
        leg_dir.mkdir()
        ms_legacy = _write_fake_minisign(leg_dir, mode="emit-legacy")
        with self.assertRaisesRegex(update_feed.FeedError, "Legacy non-prehashed"):
            update_feed.sign_linux(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                summary="Test", x86_64_path=tx, aarch64_path=ta,
                output_dir=self.root / "out-leg", minisign_bin=ms_legacy,
                public_keys=[self.pub2], private_key_env_value=self.sec2_raw,
            )

        out = self.root / "out-good"
        update_feed.sign_linux(
            version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
            summary="Test", x86_64_path=tx, aarch64_path=ta,
            output_dir=out, minisign_bin=self.ms_plain,
            public_keys=[self.pub2], private_key_env_value=self.sec2_raw,
        )
        # 1-bit flip in manifest
        m_path = out / "linux.json"
        m_bytes = m_path.read_bytes()
        m_path.write_bytes(m_bytes.replace(b"Test", b"Tess"))
        with self.assertRaises(update_feed.FeedError):
            update_feed.verify_linux_feed(m_path, out / "linux.json.minisig", [self.pub2])
        m_path.write_bytes(m_bytes)

        # Wrong trusted comment (even when validly signed by K2!) -> refused!
        bad_comment_sig = self.root / "bad-comment.minisig"
        bad_comment_sig.write_bytes(_make_minisign_sig(
            self.seed2, self.id2, m_bytes,
            update_feed.canonical_linux_manifest_comment("0.1.0", 1, COMMIT_1) + " extra=1",
        ))
        with self.assertRaisesRegex(update_feed.FeedError, "trusted comment mismatch"):
            update_feed.verify_linux_feed(m_path, bad_comment_sig, [self.pub2])

        # Duplicate JSON key (even when validly signed by K2!) -> refused!
        dup_json = m_bytes.replace(b'"build": 1,', b'"build": 1, "build": 99,')
        dup_path = self.root / "dup.json"
        dup_path.write_bytes(dup_json)
        dup_sig = self.root / "dup.json.minisig"
        dup_sig.write_bytes(_make_minisign_sig(
            self.seed2, self.id2, dup_json,
            update_feed.canonical_linux_manifest_comment("0.1.0", 1, COMMIT_1),
        ))
        with self.assertRaisesRegex(update_feed.FeedError, "Duplicate JSON key"):
            update_feed.verify_linux_feed(dup_path, dup_sig, [self.pub2])

        # 1-bit flip in tarball
        orig_tx = tx.read_bytes()
        bad_tx = bytearray(orig_tx); bad_tx[-1] ^= 0x01; tx.write_bytes(bytes(bad_tx))
        with self.assertRaises(update_feed.FeedError):
            update_feed.verify_linux_feed(
                m_path, out / "linux.json.minisig", [self.pub2],
                archives={
                    "x86_64-unknown-linux-gnu": (tx, out / (tx.name + ".minisig")),
                    "aarch64-unknown-linux-gnu": (ta, out / (ta.name + ".minisig")),
                },
            )
        tx.write_bytes(orig_tx)

        # Downgrade/replay refused
        with self.assertRaisesRegex(update_feed.FeedError, "downgrade/replay"):
            update_feed.sign_linux(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                summary="Replay", x86_64_path=tx, aarch64_path=ta,
                output_dir=self.root / "replay", minisign_bin=self.ms_plain,
                public_keys=[self.pub2], private_key_env_value=self.sec2_raw,
                existing_manifest_path=m_path, existing_signature_path=out / "linux.json.minisig",
            )

    def test_wrong_arch_tarball_symlink_and_summary_bidi_refused(self):
        # Swapped ELF architecture (aarch64 binary inside x86_64 archive)
        tx_bad = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1, machine_override=183)
        ta = _make_linux_tarball(self.root, "aarch64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        with self.assertRaisesRegex(update_feed.FeedError, "ELF architecture mismatch"):
            update_feed.sign_linux(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                summary="Good", x86_64_path=tx_bad, aarch64_path=ta,
                output_dir=self.root / "o-arch", minisign_bin=self.ms_plain,
                public_keys=[self.pub2], private_key_env_value=self.sec2_raw,
            )
        # Symlink inside Linux tarball
        tx_sym = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1, add_symlink=True)
        with self.assertRaisesRegex(update_feed.FeedError, "forbidden link"):
            update_feed.sign_linux(
                version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                summary="Good", x86_64_path=tx_sym, aarch64_path=ta,
                output_dir=self.root / "o-sym", minisign_bin=self.ms_plain,
                public_keys=[self.pub2], private_key_env_value=self.sec2_raw,
            )
        # Bidi control character & oversize summary
        tx_ok = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        for bad_summary in ("bad\u202etext", "bad\x07bell", "a" * 1025, "   "):
            with self.assertRaises(update_feed.FeedError):
                update_feed.sign_linux(
                    version="0.1.0", build=1, commit=COMMIT_1, published_at="2026-12-05T18:00:00Z",
                    summary=bad_summary, x86_64_path=tx_ok, aarch64_path=ta,
                    output_dir=self.root / "o-sum", minisign_bin=self.ms_plain,
                    public_keys=[self.pub2], private_key_env_value=self.sec2_raw,
                )


class URLSecretHygieneAndSigtermTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="gt-upd-hyg-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()

    def test_strict_https_url_refusals(self):
        bad_urls = (
            "http://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://github.com:443/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://github.com:0443/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://github.com:8443/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://user@github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://github.com./FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://127.0.0.1/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://evil.example/FernandoX7/GitTurtle/releases/tag/v0.1.0",
            "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0?q=1",
            "https://github.com/FernandoX7/GitTurtle/releases/tag/v0.1.0#frag",
            "https://github.com/FernandoX7/GitTurtle/releases/..\\secret",
            "https://github.com/FernandoX7/GitTurtle/releases/../secret",
            "https://github.com/FernandoX7/GitTurtle/releases/%2e%2e/secret",
            "https://github.com/FernandoX7/GitTurtle/releases/a%2Fb",
            "https://github.com/FernandoX7/GitTurtle/releases/a%5cb",
            "https://github.com/" + "a" * 4100,
        )
        for url in bad_urls:
            with self.subTest(url=url[:80]), self.assertRaises(update_feed.FeedError):
                update_feed.validate_strict_https_url(url, expected_host="github.com", label="test")

    def test_secret_never_leaks_on_failure_and_env_is_stripped(self):
        seed = bytes(range(70, 102))
        priv, pub = _make_sparkle_keypair(seed)
        zpath = _make_macos_zip(self.root, "0.1.0", 1, COMMIT_1, pub)
        sres = _make_signing_result(self.root, "0.1.0", COMMIT_1, zpath, build=1, public_key=pub)
        notes = self.root / "notes.html"
        notes.write_bytes(update_feed.render_release_notes_html("0.1.0", "Notes"))
        env_dump = self.root / "child-env.json"
        leak_tool = _write_fake_sign_update(self.root, mode="echo-secret-fail", env_dump=env_dump)
        env = {
            **os.environ,
            "SPARKLE_EDDSA_PRIVATE_KEY": priv,
            "GITHUB_TOKEN": "SENTINEL_TOKEN_NEVER_PASS",
        }
        # Omitting --signing-result on CLI must fail closed immediately.
        proc_no_sr = subprocess.run(
            [sys.executable, "-B", str(RELEASE_DIR / "update_feed.py"), "sign-macos",
             "--version", "0.1.0", "--build", "1", "--commit", COMMIT_1,
             "--published-at", "2026-12-05T18:00:00Z", "--zip", str(zpath),
             "--notes-html", str(notes), "--public-key", pub,
             "--sign-update", str(leak_tool), "--output-dir", str(self.root / "out-nosr")],
            env=env, capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(proc_no_sr.returncode, 0)
        self.assertFalse(env_dump.exists())
        proc = subprocess.run(
            [sys.executable, "-B", str(RELEASE_DIR / "update_feed.py"), "sign-macos",
             "--version", "0.1.0", "--build", "1", "--commit", COMMIT_1,
             "--published-at", "2026-12-05T18:00:00Z", "--zip", str(zpath),
             "--signing-result", str(sres),
             "--notes-html", str(notes), "--public-key", pub,
             "--sign-update", str(leak_tool), "--output-dir", str(self.root / "out-leak")],
            env=env, capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(proc.returncode, 0)
        self.assertNotIn(priv, proc.stdout + proc.stderr)
        self.assertNotIn("SENTINEL_TOKEN_NEVER_PASS", proc.stdout + proc.stderr)
        dumped = json.loads(env_dump.read_text())
        self.assertTrue({"PATH", "LANG", "LC_ALL"}.issubset(set(dumped)))
        # macOS CoreFoundation/dyld may inject __CF_USER_TEXT_ENCODING on Python startup.
        self.assertEqual(set(dumped) - {"__CF_USER_TEXT_ENCODING"}, {"PATH", "LANG", "LC_ALL"})
        self.assertNotIn("SPARKLE_EDDSA_PRIVATE_KEY", dumped)
        self.assertNotIn("GITHUB_TOKEN", dumped)
        self.assertFalse((self.root / "out-leak").exists())

        # Invalid base64 key MUST also never appear in output.
        bad_secret = "NOT_VALID_BASE64_SENTINEL_SECRET!!!"
        proc_bad = subprocess.run(
            [sys.executable, "-B", str(RELEASE_DIR / "update_feed.py"), "sign-macos",
             "--version", "0.1.0", "--build", "1", "--commit", COMMIT_1,
             "--published-at", "2026-12-05T18:00:00Z", "--zip", str(zpath),
             "--signing-result", str(sres),
             "--notes-html", str(notes), "--public-key", pub,
             "--sign-update", str(leak_tool), "--output-dir", str(self.root / "out-bad")],
            env={**os.environ, "SPARKLE_EDDSA_PRIVATE_KEY": bad_secret},
            capture_output=True, text=True, check=False,
        )
        self.assertNotEqual(proc_bad.returncode, 0)
        self.assertNotIn(bad_secret, proc_bad.stdout + proc_bad.stderr)

    def test_sigterm_shreds_and_removes_private_minisign_workspace(self):
        seed = bytes(range(90, 122))
        kid = b"\xaa\xbb\xcc\xdd\xee\xff\x00\x11"
        sec, pub = _make_minisign_keypair(seed, kid, encrypted=True)
        tx = _make_linux_tarball(self.root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        ta = _make_linux_tarball(self.root, "aarch64-unknown-linux-gnu", "0.1.0", COMMIT_1)
        ready = self.root / "ready.txt"
        sleep_ms = _write_fake_minisign(self.root, mode="sleep-for-sigterm", ready_file=ready)
        out_dir = self.root / "out-term"
        proc = subprocess.Popen(
            [sys.executable, "-B", str(RELEASE_DIR / "update_feed.py"), "sign-linux",
             "--version", "0.1.0", "--build", "1", "--commit", COMMIT_1,
             "--published-at", "2026-12-05T18:00:00Z", "--summary", "Release",
             "--x86-64", str(tx), "--aarch64", str(ta), "--public-key", pub,
             "--minisign", str(sleep_ms), "--output-dir", str(out_dir)],
            env={**os.environ, "LINUX_MINISIGN_PRIVATE_KEY": sec, "LINUX_MINISIGN_KEY_PASSWORD": "pw-term-secret"},
            stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True,
        )
        deadline = time.monotonic() + 10
        while not ready.exists() and time.monotonic() < deadline:
            time.sleep(0.05)
        self.assertTrue(ready.exists(), "fake minisign never started")
        ws_path = Path(ready.read_text().strip())
        self.assertTrue(ws_path.is_dir())
        self.assertEqual(stat.S_IMODE(ws_path.lstat().st_mode), 0o700)
        if Path("/private/tmp").is_dir():
            self.assertTrue(ws_path.is_relative_to(Path("/private/tmp")))
        proc.send_signal(signal.SIGTERM)
        stdout, stderr = proc.communicate(timeout=10)
        self.assertNotEqual(proc.returncode, 0)
        self.assertFalse(ws_path.exists(), f"private key workspace leaked: {ws_path}")
        self.assertFalse(out_dir.exists())
        self.assertNotIn("pw-term-secret", stdout + stderr)
        self.assertNotIn(sec.splitlines()[1], stdout + stderr)

    def test_secure_wipe_file_never_follows_symlink(self):
        victim = self.root / "victim.txt"
        victim.write_bytes(b"KEEP_ME_INTACT")
        link = self.root / "secret-link"
        os.symlink(victim, link)
        update_feed.secure_wipe_file(link)
        self.assertFalse(os.path.lexists(link))
        self.assertEqual(victim.read_bytes(), b"KEEP_ME_INTACT")


class MacOSBundleAllowlistTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory(prefix="gt-mb-test-")
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name).resolve()

    def test_valid_sparkle_app_and_zip_roundtrip(self):
        app = _make_sparkle_app_tree(self.root)
        self.assertTrue(macos_bundle.validate_app_structure(app, ValueError, require_sparkle=True))
        macos_bundle.verify_app_modes(app, ValueError, require_sparkle=True)
        z = _zip_app_preserving_symlinks(app, self.root / "app.zip")
        macos_bundle.verify_zip_entries(z, ValueError, require_sparkle=True, require_build_info=True)
        dest = self.root / "extracted"
        packages.extract(z, dest)
        self.assertEqual(
            macos_bundle.snapshot_app(dest / "GitTurtle.app", ValueError),
            macos_bundle.snapshot_app(app, ValueError),
        )

    def test_unexpected_nested_binary_xpc_headers_and_symlinks_refused(self):
        mutations = (
            ("xpc-dir", lambda a: (a / macos_bundle.SPARKLE_ROOT / "Versions/B/XPCServices").mkdir()),
            ("xpc-link", lambda a: os.symlink("Versions/Current/XPCServices", a / macos_bundle.SPARKLE_ROOT / "XPCServices")),
            ("headers-dir", lambda a: (a / macos_bundle.SPARKLE_ROOT / "Versions/B/Headers").mkdir()),
            ("extra-framework", lambda a: (a / "Contents/Frameworks/Evil.framework").mkdir()),
            ("extra-nested-app", lambda a: (a / macos_bundle.SPARKLE_ROOT / "Versions/B/Sneaky.app").mkdir()),
            ("extra-dylib", lambda a: (a / macos_bundle.SPARKLE_ROOT / "Versions/B/libevil.dylib").write_bytes(b"data")),
            ("hidden-macho", lambda a: (a / macos_bundle.SPARKLE_ROOT / "Versions/B/Resources/blob").write_bytes(ARM64_MACHO)),
            ("stray-exec", lambda a: (
                (a / macos_bundle.SPARKLE_ROOT / "Versions/B/Resources/run.sh").write_bytes(b"#!/bin/sh\n"),
                (a / macos_bundle.SPARKLE_ROOT / "Versions/B/Resources/run.sh").chmod(0o755),
            )),
            ("extra-symlink", lambda a: os.symlink("/etc/passwd", a / macos_bundle.SPARKLE_ROOT / "Escape")),
            ("bad-symlink-target", lambda a: (
                (a / macos_bundle.SPARKLE_ROOT / "Sparkle").unlink(),
                os.symlink("../../../../etc/passwd", a / macos_bundle.SPARKLE_ROOT / "Sparkle"),
            )),
            ("missing-symlink", lambda a: (a / macos_bundle.SPARKLE_ROOT / "Resources").unlink()),
            ("missing-autoupdate", lambda a: (a / macos_bundle.SPARKLE_AUTOUPDATE).unlink()),
            ("fat-sparkle-bin", lambda a: (a / macos_bundle.SPARKLE_BIN).write_bytes(FAT_MACHO)),
        )
        for label, mutate in mutations:
            with self.subTest(case=label):
                case_dir = self.root / f"case-{label}"
                case_dir.mkdir()
                app = _make_sparkle_app_tree(case_dir)
                mutate(app)
                with self.assertRaises(ValueError):
                    macos_bundle.validate_app_structure(app, ValueError, require_sparkle=True)

    def test_zip_crafted_symlink_payload_refused(self):
        app = _make_sparkle_app_tree(self.root)
        bad_zip = _zip_app_preserving_symlinks(
            app, self.root / "bad-link.zip",
            override_symlink_payload={f"{macos_bundle.SPARKLE_ROOT}/Sparkle": b"../../../etc/passwd"},
        )
        with self.assertRaisesRegex(ValueError, "symlink target payload"):
            macos_bundle.verify_zip_entries(bad_zip, ValueError, require_sparkle=True)
        with self.assertRaisesRegex(packages.Error, "symlink payload"):
            packages.extract(bad_zip, self.root / "bad-extract")

    def test_snapshot_does_not_follow_symlinks(self):
        app = _make_sparkle_app_tree(self.root)
        snap = macos_bundle.snapshot_app(app, ValueError)
        self.assertEqual(snap[f"{macos_bundle.SPARKLE_ROOT}/Versions/Current"], ("symlink", "B"))
        # Pointing an allowlisted link to an external file fails closed without reading it.
        secret = self.root / "outside-secret"
        secret.write_bytes(b"SECRET")
        link = app / macos_bundle.SPARKLE_ROOT / "Sparkle"
        link.unlink()
        os.symlink(secret, link)
        with self.assertRaisesRegex(ValueError, "symlink target mismatch"):
            macos_bundle.snapshot_app(app, ValueError)

    def test_info_plist_and_rpath_validation(self):
        _, pub = _make_sparkle_keypair(bytes(range(32)))
        base = {
            "CFBundleIdentifier": macos_bundle.APP_ID,
            "CFBundleExecutable": "gitturtle",
            "CFBundlePackageType": "APPL",
            "CFBundleShortVersionString": "0.1.0",
            "CFBundleVersion": "1",
            "SUPublicEDKey": pub,
            **macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
        }
        macos_bundle.validate_info_plist(base, ValueError, version="0.1.0", build_number=1, expected_public_ed_key=pub)
        for forbidden in macos_bundle.FORBIDDEN_PLIST_KEYS:
            with self.subTest(forbidden=forbidden), self.assertRaisesRegex(ValueError, "Forbidden Info.plist key"):
                macos_bundle.validate_info_plist({**base, forbidden: True}, ValueError, version="0.1.0", build_number=1)
        for bad_build in ("0", "01", "0.1.0", "1a"):
            with self.subTest(bad_build=bad_build), self.assertRaises(ValueError):
                macos_bundle.validate_info_plist({**base, "CFBundleVersion": bad_build}, ValueError, version="0.1.0")

        good_otool = "Load command 20\n          cmd LC_RPATH\n      cmdsize 48\n         path @executable_path/../Frameworks (offset 12)\n"
        self.assertEqual(macos_bundle.verify_macho_rpaths(good_otool, ValueError), ["@executable_path/../Frameworks"])
        with self.assertRaises(ValueError):
            macos_bundle.verify_macho_rpaths("Load command 1\n  cmd LC_MAIN\n", ValueError)
        with self.assertRaises(ValueError):
            macos_bundle.verify_macho_rpaths(good_otool + "  cmd LC_RPATH\n  path /opt/homebrew/lib (offset 12)\n", ValueError)

    def test_stage_sparkle_framework_strips_xpc_and_thins_arm64(self):
        archive = self.root / "Sparkle-2.10.1.tar.xz"
        lic = b"Sparkle synthetic MIT license\n"
        lic_sha = hashlib.sha256(lic).hexdigest()
        with tarfile.open(archive, "w:xz") as tf:
            def add_file(name: str, data: bytes, mode: int = 0o644):
                ti = tarfile.TarInfo(name)
                ti.size = len(data); ti.mode = mode
                tf.addfile(ti, io.BytesIO(data))
            def add_link(name: str, target: str):
                ti = tarfile.TarInfo(name)
                ti.type = tarfile.SYMTYPE; ti.linkname = target
                tf.addfile(ti)
            add_file("LICENSE", lic)
            add_file("Sparkle.framework/Versions/B/Sparkle", FAT_MACHO, 0o755)
            add_file("Sparkle.framework/Versions/B/Autoupdate", FAT_MACHO, 0o755)
            add_file("Sparkle.framework/Versions/B/Updater.app/Contents/MacOS/Updater", FAT_MACHO, 0o755)
            add_file("Sparkle.framework/Versions/B/XPCServices/Installer.xpc/Contents/MacOS/Installer", FAT_MACHO, 0o755)
            add_file("Sparkle.framework/Versions/B/Headers/Sparkle.h", b"// header\n")
            add_file("Sparkle.framework/Versions/B/Modules/module.modulemap", b"framework module Sparkle {}\n")
            add_file("Sparkle.framework/Versions/B/PrivateHeaders/Priv.h", b"// priv\n")
            add_file("Sparkle.framework/Versions/B/Resources/Info.plist", plistlib.dumps({
                "CFBundleIdentifier": "org.sparkle-project.Sparkle",
                "CFBundleShortVersionString": "2.10.1", "CFBundleVersion": "2065", "LSMinimumSystemVersion": "12.0",
            }))
            add_file("Sparkle.framework/Versions/B/Updater.app/Contents/Info.plist", plistlib.dumps({
                "CFBundleIdentifier": "org.sparkle-project.Sparkle.Updater",
                "CFBundleShortVersionString": "2.10.1", "CFBundleVersion": "2065", "LSMinimumSystemVersion": "12.0",
            }))
            add_link("Sparkle.framework/XPCServices", "Versions/Current/XPCServices")
            add_link("Sparkle.framework/Headers", "Versions/Current/Headers")
            add_link("Sparkle.framework/Versions/Current", "B")
            add_link("Sparkle.framework/Sparkle", "Versions/Current/Sparkle")
            add_link("Sparkle.framework/Resources", "Versions/Current/Resources")
            add_link("Sparkle.framework/Autoupdate", "Versions/Current/Autoupdate")
            add_link("Sparkle.framework/Updater.app", "Versions/Current/Updater.app")
        arc_sha = hashlib.sha256(archive.read_bytes()).hexdigest()
        lipo_calls = []

        def fake_lipo(argv):
            lipo_calls.append(argv)
            out = Path(argv[argv.index("-output") + 1])
            out.write_bytes(ARM64_MACHO + b"thinned")

        dest = self.root / "staged/Sparkle.framework"
        meta = macos_bundle.stage_sparkle_framework(
            archive, dest, ValueError,
            expected_sha256=arc_sha, expected_bytes=archive.stat().st_size,
            expected_license_sha256=lic_sha, lipo_runner=fake_lipo,
        )
        self.assertEqual(len(lipo_calls), 3)
        self.assertEqual(meta["arch"], "arm64")
        for stripped in macos_bundle.SPARKLE_STRIP_NAMES:
            self.assertFalse(os.path.lexists(dest / stripped))
            self.assertFalse(os.path.lexists(dest / "Versions/B" / stripped))
        # Wrong SHA-256 refuses extraction!
        with self.assertRaisesRegex(ValueError, "SHA-256"):
            macos_bundle.stage_sparkle_framework(
                archive, self.root / "bad/Sparkle.framework", ValueError,
                expected_sha256="0" * 64, expected_bytes=archive.stat().st_size,
            )


class SecurityAuditRegressionTests(unittest.TestCase):
    """Targeted regression tests for every adversarial finding from the security audit."""

    def test_html5_parser_differential_csp_and_css_bypasses_refused(self):
        csp = f'<meta http-equiv="Content-Security-Policy" content="{update_feed.EXPECTED_NOTES_CSP}">'
        bad_docs = (
            ("self-closing-style", f"<!DOCTYPE html><html><head>{csp}<style/>body{{background:url(https://evil.example/x)}}</head><body><p>x</p></body></html>"),
            ("self-closing-title", f"<!DOCTYPE html><html><head><title/>{csp}</head><body><p>x</p></body></html>"),
            ("flow-tag-in-head", f"<!DOCTYPE html><html><head><p>early</p>{csp}</head><body><p>x</p></body></html>"),
            ("text-in-head", f"<!DOCTYPE html><html><head>oops{csp}</head><body><p>x</p></body></html>"),
            ("charref-in-head", f"<!DOCTYPE html><html><head>&#65;{csp}</head><body><p>x</p></body></html>"),
            ("entityref-in-head", f"<!DOCTYPE html><html><head>&amp;{csp}</head><body><p>x</p></body></html>"),
            ("charref-before-head", f"<!DOCTYPE html><html>&#65;<head>{csp}</head><body><p>x</p></body></html>"),
            ("head-after-body", f"<!DOCTYPE html><html><body><p>x</p></body><head>{csp}</head></html>"),
            ("style-before-csp", f"<!DOCTYPE html><html><head><style>p{{color:red}}</style>{csp}</head><body><p>x</p></body></html>"),
            ("cdata-decl", f"<!DOCTYPE html><html><head>{csp}</head><body><![CDATA[hi]]></body></html>"),
            ("unknown-end-tag", f"<!DOCTYPE html><html><head>{csp}</head><body><p>x</p></bogus></body></html>"),
            ("css-image-set", f'<!DOCTYPE html><html><head>{csp}<style>p{{background:image-set("https://e.example/a" 1x)}}</style></head><body><p>x</p></body></html>'),
            ("css-webkit-image-set", f'<!DOCTYPE html><html><head>{csp}<style>p{{background:-webkit-image-set("a" 1x)}}</style></head><body><p>x</p></body></html>'),
            ("css-image-fn", f'<!DOCTYPE html><html><head>{csp}<style>p{{background:image("a.png")}}</style></head><body><p>x</p></body></html>'),
            ("css-src-fn", f'<!DOCTYPE html><html><head>{csp}<style>@font-face{{src:src("a.woff")}}</style></head><body><p>x</p></body></html>'),
            ("css-https", f"<!DOCTYPE html><html><head>{csp}<style>p{{content:'https://e.example'}}</style></head><body><p>x</p></body></html>"),
            ("unclosed-style", f"<!DOCTYPE html><html><head>{csp}<style>p{{color:red}}"),
        )
        for label, html in bad_docs:
            with self.subTest(case=label), self.assertRaises(update_feed.FeedError):
                update_feed.validate_release_notes_html(html.encode("utf-8"))

    def test_mixed_order_ed25519_public_key_and_small_order_r_refused(self):
        # Order-2 point is (0, p - 1), encoded as 0xecff...ff7f.
        order2_bytes = (ed25519.P - 1).to_bytes(32, "little")
        order2 = ed25519._decode_point(order2_bytes)
        self.assertIsNotNone(order2)
        mixed = ed25519._point_add(ed25519.BASE, order2)
        mixed_bytes = _encode_point(mixed)
        self.assertFalse(ed25519.is_valid_public_key(mixed_bytes))
        self.assertFalse(ed25519.verify(mixed_bytes, b"msg", b"\x00" * 64))
        # Valid prime-order key must pass.
        _, pub_b64 = _make_sparkle_keypair(bytes(range(1, 33)))
        pub_raw = base64.b64decode(pub_b64)
        self.assertTrue(ed25519.is_valid_public_key(pub_raw))
        # Forged signature carrying small-order R point is rejected.
        self.assertFalse(ed25519.verify(pub_raw, b"msg", order2_bytes + b"\x00" * 32))

    def test_case_insensitive_nested_bundles_and_implicit_zip_dirs_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            cases = (
                ("upper-app-dir", [("GitTurtle.app/Contents/Resources/Evil.APP/", stat.S_IFDIR | 0o755, b"")]),
                ("implicit-app-file", [("GitTurtle.app/Contents/Resources/Implicit.app/Contents/Info.plist", stat.S_IFREG | 0o644, b"x")]),
                ("lower-frameworks", [("GitTurtle.app/Contents/frameworks/Evil.FRAMEWORK/Info.plist", stat.S_IFREG | 0o644, b"x")]),
                ("bad-contents-top", [("GitTurtle.app/Contents/Sneaky/file", stat.S_IFREG | 0o644, b"x")]),
                ("bad-app-root", [("GitTurtle.app/Sneaky", stat.S_IFREG | 0o644, b"x")]),
                ("mixed-case-xpc", [("GitTurtle.app/Contents/Frameworks/Sparkle.framework/Versions/b/xpcservices/a", stat.S_IFREG | 0o644, b"x")]),
            )
            for label, extra in cases:
                zp = root / f"{label}.zip"
                with zipfile.ZipFile(zp, "w") as zf:
                    for name, raw_mode, data in (
                        ("GitTurtle.app/", stat.S_IFDIR | 0o755, b""),
                        ("GitTurtle.app/Contents/", stat.S_IFDIR | 0o755, b""),
                        ("GitTurtle.app/Contents/MacOS/", stat.S_IFDIR | 0o755, b""),
                        ("GitTurtle.app/Contents/MacOS/gitturtle", stat.S_IFREG | 0o755, ARM64_MACHO),
                        *extra,
                    ):
                        zi = zipfile.ZipInfo(name)
                        zi.create_system = 3
                        zi.external_attr = raw_mode << 16
                        zf.writestr(zi, data)
                with self.subTest(case=label), self.assertRaises(ValueError):
                    macos_bundle.verify_zip_entries(zp, ValueError, roots=("GitTurtle.app",), require_sparkle=False)

    def test_non_lf_line_separators_refused_in_signature_parsers(self):
        sig_body = base64.b64encode(b"ED" + b"\x01" * 72).decode("ascii")
        glob = base64.b64encode(b"\x02" * 64).decode("ascii")
        for sep in ("\x0b", "\x0c", "\r\n", "\u2028"):
            raw = f"untrusted comment: ok{sep}{sig_body}\ntrusted comment: x\n{glob}\n".encode("utf-8")
            with self.subTest(sep=repr(sep)), self.assertRaises(update_feed.FeedError):
                update_feed.parse_minisign_signature(raw)
        ed_sig = base64.b64encode(b"\x03" * 64).decode("ascii")
        for bad_block in (
            f"<!-- sparkle-signatures:\nedSignature: {ed_sig}\x0clength: 7\n-->\n",
            f"<!-- sparkle-signatures:\nedSignature: {ed_sig}\nlength: 7-->\n",
        ):
            with self.subTest(bad_block=bad_block[:40]), self.assertRaises(update_feed.FeedError):
                update_feed.extract_sparkle_feed_signature(b"<rss/>\n" + bad_block.encode("ascii"))

    def test_linux_tarball_missing_build_info_or_extra_exec_and_symlink_verify_refused(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            t_no_bi = _make_linux_tarball(root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1, include_build_info=False)
            with self.assertRaisesRegex(update_feed.FeedError, "build-info.json"):
                update_feed.verify_linux_tarball_arch(t_no_bi, target="x86_64-unknown-linux-gnu", version="0.1.0", build=1, commit=COMMIT_1)
            t_no_bi.unlink()
            t_exec = _make_linux_tarball(root, "x86_64-unknown-linux-gnu", "0.1.0", COMMIT_1, add_extra_exec=True)
            with self.assertRaisesRegex(update_feed.FeedError, "unexpected executable"):
                update_feed.verify_linux_tarball_arch(t_exec, target="x86_64-unknown-linux-gnu", version="0.1.0", build=1, commit=COMMIT_1)
            # Symlink passed to _ed25519.verify_file returns False (O_NOFOLLOW).
            real_f = root / "real.bin"
            real_f.write_bytes(b"hello")
            link_f = root / "link.bin"
            os.symlink(real_f, link_f)
            seed = bytes(range(10, 42))
            _, pub_b64 = _make_sparkle_keypair(seed)
            sig = _test_sign(seed, b"hello")
            ok_real, _, _ = ed25519.verify_file(base64.b64decode(pub_b64), real_f, sig)
            ok_link, _, _ = ed25519.verify_file(base64.b64decode(pub_b64), link_f, sig)
            self.assertTrue(ok_real)
            self.assertFalse(ok_link)

    def test_bash_32_empty_extra_args_expansion_in_release_workflow(self):
        wf = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertNotIn('"${extra_args[@]}"', wf.replace('${extra_args[@]+"${extra_args[@]}"}', ""))
        proc = subprocess.run(
            ["/bin/bash", "--noprofile", "--norc", "-euo", "pipefail", "-c",
             'extra_args=(); printf "ok:%d\\n" "${#extra_args[@]}"; set -- ${extra_args[@]+"${extra_args[@]}"}; echo "n=$#"'],
            capture_output=True, text=True, check=False,
        )
        self.assertEqual(proc.returncode, 0, proc.stderr)
        self.assertIn("n=0", proc.stdout)


if __name__ == "__main__":
    unittest.main()
