#!/usr/bin/env python3
"""Trusted release assembly; ordinary runs default to preparing reviewable bytes.

The workflow supplies the validated context through RELEASE_CONTEXT. No command
creates tags, chooses versions, consumes a PR artifact or retries remote writes.
"""
from __future__ import annotations

import argparse
from dataclasses import asdict
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import signal
import stat
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parents[2]


def load(name, path):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


github = load("release_github", ROOT / "scripts/release/github.py")
identity = load("release_identity", ROOT / "scripts/release/identity.py")
packages = load("release_packages", ROOT / "scripts/ci/packages.py")
dmg_builder = load("release_build_dmg", ROOT / "scripts/release/build-dmg.py")
macos_bundle = dmg_builder.macos_bundle
update_feed = load("release_update_feed", ROOT / "scripts/release/update_feed.py")
apt_repo = load("release_apt_repo", ROOT / "scripts/release/apt_repo.py")
package_id = packages.identity
Error = github.Error
MAC = "aarch64-apple-darwin"
LINUX_X86 = "x86_64-unknown-linux-gnu"
LINUX_ARM = "aarch64-unknown-linux-gnu"
LINUX_TARGETS = (LINUX_X86, LINUX_ARM)
DEB_ARCHS = {
    LINUX_X86: "amd64",
    LINUX_ARM: "arm64",
}
DEB_NAME_PATTERN = r"GitTurtle-[A-Za-z0-9._-]{1,180}\.deb"
# Each target builds natively on its own runner; nothing is cross-compiled.
RUNNERS = {MAC: "macos-26", LINUX_X86: "ubuntu-24.04", LINUX_ARM: "ubuntu-24.04-arm"}
# One Linux promise: `linux` is always both Linux targets, never one of them.
PLATFORMS = {"linux": [*LINUX_TARGETS], "macos": [MAC], "linux,macos": [*LINUX_TARGETS, MAC]}


def write_json(path, value):
    with path.open("xb") as stream:
        stream.write(github.canonical(value))


def expected_package(directory, context, target):
    archives = [p for p in directory.iterdir() if p.name.endswith((".tar.gz", ".zip"))]
    if len(archives) != 1:
        raise Error("Expected exactly one platform archive")
    archive = archives[0]
    outer_file = Path(str(archive) + ".manifest.json")
    outer = package_id.read_json(outer_file)
    package = outer.get("package", {})
    return {"archive": archive.name, "archive_sha256": package_id.digest(archive),
            "manifest_sha256": package_id.digest(outer_file), "target": target,
            "revision": context["identity"]["commit"], "version": context["identity"]["version"],
            "input_binary_sha256": package.get("input_binary_sha256"),
            "cargo_lock_sha256": context["identity"]["cargo_lock_sha256"]}


def context_from_env(environ=None):
    env = os.environ if environ is None else environ
    raw = env.get("RELEASE_CONTEXT", "")
    if len(raw.encode()) > package_id.MAX_JSON:
        raise Error("Release context exceeds the bound")
    value = json.loads(raw, object_pairs_hook=github.unique_object)
    if not isinstance(value, dict) or value.get("format") != 1:
        raise Error("Unsupported release context")
    approved = approval_context(value)
    if value.get("approval_sha256") != hashlib.sha256(github.canonical(approved)).hexdigest():
        raise Error("Release context approval identity is inconsistent")
    github.validate_context(value, env)
    # Only a set a dispatch can select: one Linux target is never promised alone.
    if value["identity"]["platforms"] not in [sorted(targets) for targets in PLATFORMS.values()]:
        raise Error("Release context promises a platform set that no selection offers")
    return value


def approval_context(context):
    # Run IDs are provenance, not the owner's enduring release choice. A retry
    # of the same approved source/context cannot silently change that choice.
    keys = ("identity", "build_number", "macos_signing", "signing_identity", "sign_updates", "quality")
    if any(key not in context for key in keys):
        raise Error("Release context is missing required approval fields")
    build = macos_bundle.validate_build_number(context["build_number"], Error)
    if type(context["build_number"]) is not int or build != context["build_number"]:
        raise Error("Release context build_number must be a positive integer")
    if type(context["sign_updates"]) is not bool:
        raise Error("Release context sign_updates must be a boolean")
    approved = {key: context[key] for key in keys}
    if context["sign_updates"]:
        summary = context.get("release_summary")
        if not isinstance(summary, str) or not summary.strip():
            raise Error("Release context requires a validated release_summary when sign_updates is true")
        update_feed.validate_plain_text(summary, max_bytes=update_feed.MAX_SUMMARY_BYTES, label="release_summary")
        approved["release_summary"] = summary
    elif "release_summary" in context and context["release_summary"] not in ("", None):
        raise Error("release_summary applies only when sign_updates is true")
    return approved


def api():
    return github.GitHub(os.environ.get("GH_TOKEN", ""))


def preflight(args):
    env = os.environ
    values = PLATFORMS.get(env.get("RELEASE_PLATFORMS"))
    if values is None:
        raise Error("Select an explicit supported platform set")
    signing = env.get("RELEASE_MACOS_SIGNING")
    if signing not in ("ad-hoc", "notarized") or (MAC not in values and signing != "ad-hoc"):
        raise Error("Notarization requires an explicitly promised macOS platform")
    raw_sign_updates = env.get("RELEASE_SIGN_UPDATES", "false")
    if raw_sign_updates not in ("true", "false"):
        raise Error("Update feed signing must be explicitly true or false")
    sign_updates = raw_sign_updates == "true"
    if sign_updates and MAC in values and signing != "notarized":
        raise Error("Signed macOS update feeds require notarized macOS signing")
    selected = asdict(identity.verify_release_identity(ROOT, tag=env.get("RELEASE_TAG"),
        version=env.get("RELEASE_VERSION"), commit=env.get("RELEASE_COMMIT"), platforms=values,
        expected_tag_object=env.get("RELEASE_TAG_OBJECT")))
    selected["platforms"] = list(selected["platforms"])
    updater_cfg = macos_bundle.read_updater_config(ROOT, Error)
    build_number = updater_cfg["build_number"]
    raw_summary = env.get("RELEASE_SUMMARY", "")
    release_summary = ""
    if sign_updates:
        if not raw_summary.strip():
            raise Error("release_summary is required when sign_updates is true")
        release_summary = update_feed.validate_plain_text(
            raw_summary, max_bytes=update_feed.MAX_SUMMARY_BYTES, label="release_summary",
        )
        if MAC in values:
            macos_bundle.validate_public_ed_key(
                updater_cfg.get("macos", {}).get("sparkle_public_ed_key", ""), Error,
            )
        if set(LINUX_TARGETS) <= set(values):
            update_feed.parse_minisign_public_keys(
                updater_cfg.get("linux", {}).get("minisign_public_keys", []),
            )
            apt_repo.load_apt_config(ROOT / "scripts/release/updater-config.json", require_keys=True)
    elif raw_summary.strip():
        raise Error("release_summary applies only when sign_updates is true")
    signing_identity = None
    if signing == "notarized":
        certificate = env.get("RELEASE_CERTIFICATE", "").upper()
        team = env.get("RELEASE_TEAM", "")
        if not re.fullmatch(r"[0-9A-F]{40}", certificate) or not re.fullmatch(r"[A-Z0-9]{10}", team):
            raise Error("Notarization requires the explicit Developer ID certificate fingerprint and Team ID")
        signing_identity = {"certificate_sha1": certificate, "team_id": team}
    elif env.get("RELEASE_CERTIFICATE") or env.get("RELEASE_TEAM"):
        raise Error("Certificate identity applies only to an explicitly notarized macOS release")
    context = {"format": 1, "identity": selected, "build_number": build_number,
               "macos_signing": signing, "signing_identity": signing_identity,
               "sign_updates": sign_updates,
               "run_id": github.positive(env.get("GITHUB_RUN_ID")),
               "run_attempt": github.positive(env.get("GITHUB_RUN_ATTEMPT"))}
    if sign_updates:
        context["release_summary"] = release_summary
    github.validate_context(context, env)
    service = api()
    github.remote_identity(service, selected)
    context["quality"] = github.quality_evidence(service, selected["commit"], env.get("RELEASE_QUALITY_RUN"))
    context["approval_sha256"] = hashlib.sha256(github.canonical(approval_context(context))).hexdigest()
    if env.get("RELEASE_PUBLISH") not in ("true", "false"):
        raise Error("Publication must be explicitly selected or disabled")
    # This output is bounded JSON, never a workflow expression or shell command.
    with Path(env["GITHUB_OUTPUT"]).open("a") as output:
        output.write("context=" + github.canonical(context).decode().strip() + "\n")
        output.write("linux=" + str(set(LINUX_TARGETS) <= set(values)).lower() + "\n")
        output.write("macos=" + str(MAC in values).lower() + "\n")
        output.write(f"build_number={build_number}\n")
        output.write(f"sign_updates={str(sign_updates).lower()}\n")
        output.write(f"release_summary={release_summary}\n")
        matrix = {"include": [{"target": target, "os": RUNNERS[target]} for target in values]}
        output.write("matrix=" + github.canonical(matrix).decode().strip() + "\n")
    print("Release context approval SHA-256: " + context["approval_sha256"])
    print("Source preflight passed; package, signing and publication evidence remain separate.")


def _xcode_plist_version(app_path):
    """Read (major, minor, patch) from Contents/version.plist when present and valid, else None."""
    plist_path = app_path / "Contents/version.plist"
    try:
        if plist_path.is_symlink() or not plist_path.is_file():
            return None
        raw = plist_path.read_bytes()
        if len(raw) > 64 * 1024:
            return None
        data = plistlib.loads(raw)
    except (OSError, plistlib.InvalidFileException, ValueError, TypeError):
        return None
    if not isinstance(data, dict):
        return None
    short_version = data.get("CFBundleShortVersionString")
    if not isinstance(short_version, str):
        return None
    match = re.fullmatch(r"(\d+)\.(\d+)(?:\.(\d+))?", short_version.strip())
    if not match:
        return None
    return (int(match.group(1)), int(match.group(2)), int(match.group(3) or 0))


def _probe_xcode(developer, env):
    """Verify one Xcode installation via xcodebuild -version; return (key, developer, ver, build) or None."""
    status, text = packages.run(
        ["/usr/bin/xcodebuild", "-version"],
        env={**env, "DEVELOPER_DIR": str(developer)},
        allowed=tuple(range(256)),
        timeout=20,
    )
    if status != 0:
        return None
    lines = [line.strip() for line in text.strip().splitlines() if line.strip()]
    if len(lines) != 2:
        return None
    version_match = re.fullmatch(r"Xcode (\d+)\.(\d+)(?:\.(\d+))?", lines[0])
    build_match = re.fullmatch(r"Build version ([A-Za-z0-9]+)", lines[1])
    if not version_match or not build_match:
        return None
    major = int(version_match.group(1))
    minor = int(version_match.group(2))
    patch = int(version_match.group(3) or 0)
    if major < 26:
        return None
    return ((major, minor, patch, developer.parent.parent.name), developer, lines[0], lines[1])


def select_xcode(_args=None, _context=None, *, applications=Path("/Applications"), environ=None):
    """Select the newest installed Xcode 26.0 or later for Quality and release jobs.

    Pre-filters /Applications/Xcode*.app via Contents/version.plist so older
    Xcode installations (< 26) and lower-version candidates do not incur
    repeated xcodebuild -version startups, while always verifying the selected
    installation via xcodebuild -version and falling back cleanly when
    version.plist is absent or unreadable.

    The selected toolchain applies through DEVELOPER_DIR; no shared host setting
    or developer directory is changed. Exact observed version and build are
    recorded in stdout for provenance; older or unverified installations fail.
    """
    env = os.environ if environ is None else environ
    apps = sorted(
        path
        for path in applications.glob("Xcode*.app")
        if (path / "Contents/Developer").is_dir()
        and not any(char in str(path) for char in "\r\n")
        and not any(tag in path.name.lower() for tag in ("beta", "rc"))
    )
    plist_candidates = []
    unparsed_candidates = []
    for app in apps:
        developer = app / "Contents/Developer"
        plist_ver = _xcode_plist_version(app)
        if plist_ver is None:
            unparsed_candidates.append(developer)
        elif plist_ver[0] >= 26:
            plist_candidates.append(((*plist_ver, app.name), developer))
    plist_candidates.sort(key=lambda item: item[0], reverse=True)
    best = None
    for index, (_plist_key, developer) in enumerate(plist_candidates):
        verified = _probe_xcode(developer, env)
        if verified is not None and (best is None or verified[0] > best[0]):
            best = verified
        if best is not None and index + 1 < len(plist_candidates):
            if best[0] >= plist_candidates[index + 1][0]:
                break
    for developer in unparsed_candidates:
        verified = _probe_xcode(developer, env)
        if verified is not None and (best is None or verified[0] > best[0]):
            best = verified
    if best is None:
        raise Error("CI requires installed Xcode 26.0 or later; none verified")
    _key, selected, version_line, build_line = best
    with Path(env["GITHUB_ENV"]).open("a") as output:
        output.write("DEVELOPER_DIR=" + str(selected) + "\n")
    print(f"Selected {selected.parent.parent.name} ({version_line}, {build_line})")


def local_identity(context):
    wanted = context["identity"]
    actual = asdict(identity.verify_release_identity(ROOT, tag=wanted["tag"], version=wanted["version"],
        commit=wanted["commit"], platforms=wanted["platforms"], expected_tag_object=wanted["tag_object"]))
    actual["platforms"] = list(actual["platforms"])
    if actual != wanted:
        raise Error("Source checkout no longer matches the captured release context")


def archive_stem(context, target):
    """The one name a fresh package of this target carries, before its archive suffix."""
    return (f"GitTurtle-{context['identity']['version']}-{context['identity']['commit'][:12]}-"
            f"{packages.TARGETS[target]}-release")


def archive_name(context, target):
    return archive_stem(context, target) + (".tar.gz" if target in LINUX_TARGETS else ".zip")


def deb_name(context, target):
    if target not in DEB_ARCHS:
        raise Error("Unsupported Linux target for .deb package")
    name = (
        f"GitTurtle-{context['identity']['version']}-"
        f"{context['identity']['commit'][:12]}-linux-{DEB_ARCHS[target]}.deb"
    )
    if not re.fullmatch(DEB_NAME_PATTERN, name):
        raise Error("Invalid Linux .deb package filename")
    return name


def notarized_dmg_name(context):
    return f"GitTurtle-{context['identity']['version']}-{MAC}-{context['identity']['commit'][:12]}-notarized.dmg"


def macos_notes_asset_name(context):
    return f"GitTurtle-{context['identity']['version']}-macos-notes.html"


def context_build_number(context):
    value = context.get("build_number", 1)
    return macos_bundle.validate_build_number(value, Error)


def prepare(args, context):
    """Package this job's fresh release build; strict notices fail before upload."""
    local_identity(context)
    if args.target not in context["identity"]["platforms"]:
        raise Error("Build target was not promised")
    args.directory.mkdir(mode=0o700)
    output = args.directory / "upload"
    output.mkdir(mode=0o700)
    binary = ROOT / "target" / args.target / "release/gitturtle"
    original = package_id.digest(binary)
    stem = archive_stem(context, args.target)
    command = [ROOT / f"scripts/package-{'linux' if args.target in LINUX_TARGETS else 'macos'}.sh",
               "--no-build", "--binary", binary, "--distribution",
               "--expected-revision", context["identity"]["commit"],
               "--expected-version", context["identity"]["version"], "--expected-sha256", original]
    if args.target == MAC:
        if "build_number" in context:
            command.extend(("--build-number", str(context_build_number(context))))
        sparkle_archive = os.environ.get("GITTURTLE_SPARKLE_ARCHIVE")
        if sparkle_archive:
            command.extend(("--sparkle-archive", sparkle_archive))
        command.extend(("--archive-dir", output, args.directory / "GitTurtle.app"))
    else:
        command.append(args.directory / stem)
    packages.run(command, timeout=900)
    if args.target in LINUX_TARGETS:
        for suffix in (".tar.gz", ".tar.gz.sha256", ".tar.gz.manifest.json"):
            shutil.move(str(args.directory / (stem + suffix)), output)
    expected = expected_package(output, context, args.target)
    if expected["input_binary_sha256"] != original:
        raise Error("Package does not identify the fresh executable")
    payload, extracted, package = packages.verify_payload(output, expected, complete=True)
    packages.platform_checks(payload, extracted, package, args.directory)
    receipt_payload = {
        "format": 1,
        "context": context,
        "expected": expected,
        "producer": "fresh-release-build",
        "platform_checks": "passed",
        "native_interaction": "not-established-by-ci",
        "signing": package["signing"],
    }
    if args.target in LINUX_TARGETS:
        deb_filename = deb_name(context, args.target)
        if deb_filename == expected["archive"]:
            raise Error("Linux .deb package filename collides with platform archive")
        deb_path = output / deb_filename
        packages.run(
            [ROOT / "scripts/package-deb.sh", "--bundle", payload, "--output", deb_path],
            timeout=300,
        )
        deb_record = verify_deb_archive(
            deb_path,
            target=args.target,
            version=context["identity"]["version"],
            expected_binary_sha256=package_id.digest(extracted),
            work_dir=args.directory,
            validate_desktop=True,
        )
        Path(str(deb_path) + ".sha256").write_text(f"{deb_record['sha256']}  {deb_path.name}\n")
        deb_manifest_path = Path(str(deb_path) + ".manifest.json")
        write_json(deb_manifest_path, package_id.archive_manifest(deb_path, payload / "build-info.json"))
        receipt_payload["deb"] = {
            "archive": deb_filename,
            "archive_sha256": deb_record["sha256"],
            "manifest_sha256": package_id.digest(deb_manifest_path),
            "bytes": deb_record["bytes"],
        }
    shutil.rmtree(output / "extracted")
    write_json(output / "receipt.json", receipt_payload)


def receipt(directory, context, target, *, signed=False):
    value = package_id.read_json(directory / "receipt.json")
    expected = value.get("expected", {})
    if (value.get("format") != 1 or value.get("context") != context
            or expected.get("target") != target or value.get("platform_checks") != "passed"
            or value.get("producer") != ("signed-release-build" if signed else "fresh-release-build")):
        raise Error("Artifact receipt is not the expected same-run release producer")
    for key, wanted in {"revision": context["identity"]["commit"], "version": context["identity"]["version"],
                        "cargo_lock_sha256": context["identity"]["cargo_lock_sha256"]}.items():
        if expected.get(key) != wanted:
            raise Error("Artifact receipt has a different release identity")
    archive = expected.get("archive")
    if not isinstance(archive, str) or not re.fullmatch(r"[A-Za-z0-9][A-Za-z0-9._+-]{0,199}", archive):
        raise Error("Invalid platform archive name")
    names = {archive, archive + ".sha256", archive + ".manifest.json", "receipt.json"}
    if target in LINUX_TARGETS:
        deb = value.get("deb")
        if not isinstance(deb, dict):
            raise Error("Linux receipt is missing .deb record")
        deb_archive = deb.get("archive")
        if (not isinstance(deb_archive, str)
                or deb_archive != deb_name(context, target)
                or not re.fullmatch(DEB_NAME_PATTERN, deb_archive)
                or deb_archive == archive):
            raise Error("Invalid Linux .deb filename in receipt")
        for key in ("archive_sha256", "manifest_sha256"):
            if not isinstance(deb.get(key), str) or not re.fullmatch(r"[0-9a-f]{64}", deb[key]):
                raise Error("Linux receipt .deb record is missing exact digest")
        if type(deb.get("bytes")) is not int or not 1 <= deb["bytes"] <= github.MAX_ASSET:
            raise Error("Linux receipt .deb record has invalid size")
        names.update({deb_archive, deb_archive + ".sha256", deb_archive + ".manifest.json"})
    if signed:
        dmg = value.get("dmg")
        if not isinstance(dmg, dict):
            raise Error("Signed macOS receipt is missing DMG record")
        dmg_name = dmg.get("archive")
        if (not isinstance(dmg_name, str)
                or not re.fullmatch(r"GitTurtle-[A-Za-z0-9._+-]{1,180}\.dmg", dmg_name)
                or dmg_name == archive):
            raise Error("Invalid signed macOS DMG filename")
        for key in ("archive_sha256", "manifest_sha256"):
            if not isinstance(dmg.get(key), str) or not re.fullmatch(r"[0-9a-f]{64}", dmg[key]):
                raise Error("Signed macOS receipt DMG record is missing exact digest")
        if type(dmg.get("bytes")) is not int or not 1 <= dmg["bytes"] <= github.MAX_ASSET:
            raise Error("Signed macOS receipt DMG record has invalid size")
        names.update({dmg_name, dmg_name + ".sha256", dmg_name + ".manifest.json", "signing-result.json"})
    if set(p.name for p in directory.iterdir()) != names:
        raise Error("Platform artifact contains missing or unexpected files")
    return value


def signing_input(args, context):
    local_identity(context)
    if context["macos_signing"] != "notarized" or MAC not in context["identity"]["platforms"]:
        raise Error("Notarized macOS was not selected")
    github.remote_identity(api(), context["identity"])
    github.verify_checks(api(), context)
    value = receipt(args.directory, context, MAC)
    payload, binary, package = packages.verify_payload(args.directory, value["expected"], complete=True)
    packages.platform_checks(payload, binary, package, args.directory)
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        output.write(f"app={payload}\n")
        output.write(f"binary_sha256={package_id.digest(binary)}\n")


def _validate_notarization_block(block, submitted_sha256, label):
    if not isinstance(block, dict) or block.get("status") != "Accepted":
        raise Error(f"Signing did not establish accepted {label} notarization")
    log = block.get("log")
    counts = log.get("issue_counts") if isinstance(log, dict) else None
    if (not isinstance(log, dict) or not isinstance(counts, dict)
            or log.get("status") != "Accepted" or log.get("status_code") != 0
            or log.get("sha256") != submitted_sha256
            or not isinstance(block.get("id"), str) or not block.get("id")
            or log.get("job_id") != block.get("id")
            or counts.get("error") != 0):
        raise Error(f"Signing report has no matching accepted {label} notarization log")


def signing_report(report, context, package=None):
    keychain_cleanup = report.get("keychain_cleanup")
    notarization = report.get("notarization")
    if (report.get("schema_version") != 1 or report.get("status") != "signed-notarized-stapled"
            or report.get("source_revision") != context["identity"]["commit"]
            or report.get("version") != context["identity"]["version"] or report.get("target") != MAC
            or report.get("staple_validation") != "passed"
            or report.get("dmg_staple_validation") != "passed"
            or report.get("dmg_format") != "ULFO"
            or report.get("dmg_app_matches_zip") is not True
            or report.get("dmg_detach_cleanup") != "passed"
            or report.get("credential_workspace_cleanup") != "passed"
            or not isinstance(keychain_cleanup, dict) or keychain_cleanup.get("status") != "passed"
            or not isinstance(notarization, dict) or notarization.get("status") != "Accepted"):
        raise Error("Signing did not establish accepted, stapled bytes and completed cleanup")
    for key in ("pre_sign_executable_sha256", "signed_executable_sha256", "post_staple_executable_sha256",
                "submitted_archive_sha256", "submitted_dmg_sha256", "dmg_background_sha256"):
        if not isinstance(report.get(key), str) or not re.fullmatch(r"[0-9a-f]{64}", report[key]):
            raise Error("Signing report is missing exact byte identity")
    _validate_notarization_block(notarization, report["submitted_archive_sha256"], "app")
    dmg_notarization = report.get("dmg_notarization")
    _validate_notarization_block(dmg_notarization, report["submitted_dmg_sha256"], "DMG")
    if (report["submitted_archive_sha256"] == report["submitted_dmg_sha256"]
            or notarization["id"] == dmg_notarization["id"]):
        raise Error("App and DMG notarization submissions must be distinct")
    final_dmg = report.get("final_dmg")
    if (not isinstance(final_dmg, dict)
            or not isinstance(final_dmg.get("name"), str)
            or not re.fullmatch(r"GitTurtle-[A-Za-z0-9._+-]{1,180}\.dmg", final_dmg["name"])
            or not isinstance(final_dmg.get("sha256"), str)
            or not re.fullmatch(r"[0-9a-f]{64}", final_dmg["sha256"])
            or type(final_dmg.get("bytes")) is not int
            or not 1 <= final_dmg["bytes"] <= github.MAX_ASSET):
        raise Error("Signing report is missing valid final DMG metadata")
    expected_build = context_build_number(context)
    if type(report.get("build_number")) is not int or report.get("build_number") != expected_build:
        raise Error("Signing report build_number does not match the approved release context")
    expected_identity = dict(application="GitTurtle", source_revision=context["identity"]["commit"],
                             version=context["identity"]["version"], build=expected_build,
                             target=MAC, source_tree="clean", profile="release")
    signature = report.get("signature")
    dmg_signature = report.get("dmg_signature")
    if (context.get("signing_identity") is None
            or not isinstance(signature, dict) or not isinstance(dmg_signature, dict)
            or any(signature.get(key) != value for key, value in context["signing_identity"].items())
            or signature.get("type") != "Developer ID Application" or signature.get("hardened_runtime") is not True
            or signature.get("secure_timestamp") is not True or signature.get("entitlements") != {}
            or any(dmg_signature.get(key) != value for key, value in context["signing_identity"].items())
            or dmg_signature.get("type") != "Developer ID Application"
            or dmg_signature.get("secure_timestamp") is not True
            or report.get("compiled_identity") != expected_identity):
        raise Error("Signing report does not match the approved certificate or compiled identity")
    expected_components = [
        {"path": rel, "identifier": expected_id, "team_id": context["signing_identity"]["team_id"],
         "hardened_runtime": True, "entitlements": {}, "secure_timestamp": True}
        for _step, rel, expected_id, _explicit in macos_bundle.INSIDE_OUT_SIGNING_PLAN
    ]
    if signature.get("components") != expected_components:
        raise Error("Signing report nested Sparkle component signatures are incomplete or mismatched")
    if package is not None and (package.get("binary_sha256") != report["post_staple_executable_sha256"]
                               or not isinstance(package.get("compiled_identity"), dict)
                               or any(package["compiled_identity"].get(k) != v for k, v in expected_identity.items())):
        raise Error("Signed package and signing report identify different executables")


def signed_validator(report, context):
    def validate(package, binary, licenses):
        signing_report(report, context, package)
        if package.get("signing") != "developer-id-notarized":
            raise Error("Signed package does not declare its actual signing status")
        # Only the signature enum differs in the shared local package contract.
        # All final file digests, compiled identity and complete notices remain
        # subject to its ordinary validation; the signed contract is checked above.
        package_id.validate_manifest({**package, "signing": "ad-hoc"}, binary, licenses)
    return validate


def app_snapshot(app):
    return macos_bundle.snapshot_app(Path(app), Error, max_entries=packages.MAX_ENTRIES)


def verify_restored_modes(restored):
    """Require 0755/0644 modes and exact allowlisted Sparkle symlinks on restored archive."""
    if set(p.name for p in restored.iterdir()) != {"GitTurtle.app", "build-info.json"}:
        raise Error("Unexpected restored macOS archive root")
    info_mode = (restored / "build-info.json").lstat().st_mode
    if not stat.S_ISREG(info_mode) or stat.S_IMODE(info_mode) != 0o644:
        raise Error("Restored build-info.json does not have mode 0644")
    macos_bundle.verify_app_modes(
        restored / "GitTurtle.app", Error, max_entries=packages.MAX_ENTRIES, require_sparkle=False,
    )


def verify_signed_dmg_native(final_dmg, mountpoint, expected_app_snapshot, *, expected_background_sha256=None):
    """Verify stapled DMG signature, layout, symlink allowlist, and exact app parity with .zip."""
    packages.run(["codesign", "--verify", "--verbose=2", final_dmg])
    packages.run(["xcrun", "stapler", "validate", final_dmg])
    mountpoint.mkdir(mode=0o700)

    def _on_term(signum, _frame):
        raise Error(f"DMG verification interrupted by signal {signum}")

    prev_term = signal.signal(signal.SIGTERM, _on_term)
    attached = False
    detach_target = str(mountpoint)
    try:
        _, attach_out = packages.run([
            "/usr/bin/hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen",
            "-mountpoint", mountpoint, final_dmg,
        ], timeout=120)
        match = re.search(r"^(/dev/disk[0-9]+)\b", attach_out, re.MULTILINE)
        detach_target = match.group(1) if match else str(mountpoint)
        attached = True
        try:
            dmg_builder.verify_mounted_layout(
                mountpoint,
                expected_background_sha256=expected_background_sha256,
            )
        except (dmg_builder.DmgError, OSError) as error:
            raise Error(f"Signed DMG layout verification failed: {error}") from None
        mounted_app = mountpoint / "GitTurtle.app"
        if app_snapshot(mounted_app) != expected_app_snapshot:
            raise Error("Mounted DMG GitTurtle.app differs from verified notarized ZIP app bytes")
        packages.run(["codesign", "--verify", "--deep", "--strict", mounted_app])
        packages.run(["xcrun", "stapler", "validate", mounted_app])
    finally:
        detached = True
        try:
            if attached or os.path.ismount(mountpoint):
                previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
                detached = False
                try:
                    status, _ = packages.run(
                        ["/usr/bin/hdiutil", "detach", detach_target, "-quiet"],
                        allowed=tuple(range(256)),
                        timeout=20,
                    )
                    if status == 0:
                        detached = True
                    else:
                        status, _ = packages.run(
                            ["/usr/bin/hdiutil", "detach", "-force", detach_target, "-quiet"],
                            allowed=tuple(range(256)),
                            timeout=20,
                        )
                        detached = status == 0
                finally:
                    for sig, handler in previous.items():
                        signal.signal(sig, handler)
        finally:
            signal.signal(signal.SIGTERM, prev_term)
        if not detached:
            raise Error("Failed to detach verified DMG cleanly")


def verify_deb_archive(
    deb_path,
    *,
    target,
    version,
    expected_binary_sha256,
    work_dir,
    validate_desktop=True,
):
    """Verify .deb control metadata, safe payload entries, optional desktop file, and binary parity."""
    if target not in DEB_ARCHS:
        raise Error("Unsupported Linux target for .deb package")
    deb_path = Path(deb_path)
    deb_record = github.file_record(deb_path)

    _, deb_info = packages.run(["dpkg-deb", "-I", deb_path], timeout=60)
    control_fields = {}
    last_key = None
    for line in deb_info.splitlines():
        match = re.fullmatch(r" ([A-Za-z0-9-]+): (.*)", line)
        if match:
            key, val = match.groups()
            if key in control_fields:
                raise Error(f"Duplicate Debian control field: {key}")
            control_fields[key] = val
            last_key = key
        elif last_key is not None and line.startswith("  "):
            control_fields[last_key] = control_fields[last_key] + " " + line[2:]
        else:
            last_key = None
    if control_fields.get("Package") != "gitturtle":
        raise Error("Debian package control field Package must be gitturtle")
    if control_fields.get("Version") != version:
        raise Error("Debian package control Version does not match release version")
    if control_fields.get("Architecture") != DEB_ARCHS[target]:
        raise Error("Debian package control Architecture does not match target")
    if control_fields.get("Homepage") != "https://gitturtle.com":
        raise Error("Debian package control Homepage does not match https://gitturtle.com")
    depends = control_fields.get("Depends", "")
    if not re.search(r"\blibc6 \(>= [0-9]+(?:\.[0-9]+)+\)", depends):
        raise Error("Debian package is missing required libc6 versioned dependency")
    if "libdav1d" in depends:
        raise Error("Debian package must not declare a hard libdav1d dependency")

    _, deb_contents = packages.run(["dpkg-deb", "-c", deb_path], timeout=60)
    lines = deb_contents.splitlines()
    if not lines:
        raise Error("Debian package archive contains no entries")
    seen_paths = set()
    regular_files = set()
    entry_count = 0
    total_bytes = 0
    for line in lines:
        match = re.fullmatch(
            r"(\S{10})\s+(\S+)\s+([0-9]+)\s+[0-9]{4}-[0-9]{2}-[0-9]{2}\s+[0-9]{2}:[0-9]{2}(?::[0-9]{2})?\s+(.+)",
            line,
        )
        if not match:
            raise Error("Malformed dpkg-deb -c entry")
        perms, owner, size_str, entry_path = match.groups()
        size = int(size_str)
        if owner != "root/root":
            raise Error("Debian package entry must be owned by root/root")
        if " -> " in entry_path or " link to " in entry_path:
            raise Error("Debian package links are forbidden")
        if "\\" in entry_path or any(ord(ch) < 32 or ord(ch) == 127 for ch in entry_path):
            raise Error("Unsafe Debian package entry path")
        if not entry_path.startswith("./"):
            raise Error("Debian package entry path must start with ./")
        rel = entry_path[2:]
        if entry_path == "./":
            if perms != "drwxr-xr-x" or size != 0:
                raise Error("Debian package root directory has invalid mode or size")
            norm_key = "."
        elif perms.startswith("d"):
            if perms != "drwxr-xr-x" or size != 0:
                raise Error("Debian package directory has invalid mode or size")
            if "//" in rel:
                raise Error("Unsafe Debian package directory path")
            clean_rel = rel[:-1] if rel.endswith("/") else rel
            parts = clean_rel.split("/")
            if any(part in ("", ".", "..") for part in parts):
                raise Error("Unsafe Debian package directory path")
            norm_key = "./" + clean_rel
        elif perms.startswith("-"):
            if entry_path.endswith("/") or "//" in rel:
                raise Error("Unsafe Debian package file path")
            parts = rel.split("/")
            if any(part in ("", ".", "..") for part in parts):
                raise Error("Unsafe Debian package file path")
            if entry_path == "./usr/bin/gitturtle":
                if perms != "-rwxr-xr-x":
                    raise Error("Debian package executable must have mode 0755")
            elif perms != "-rw-r--r--":
                raise Error("Debian package non-binary file must have mode 0644")
            total_bytes += size
            if total_bytes > packages.MAX_TREE:
                raise Error("Debian package payload exceeds byte bound")
            regular_files.add(entry_path)
            norm_key = entry_path
        else:
            raise Error("Debian package links or special entries are forbidden")
        key = norm_key.casefold()
        if key in seen_paths:
            raise Error("Duplicate Debian package entry")
        seen_paths.add(key)
        entry_count += 1
        if entry_count > packages.MAX_ENTRIES:
            raise Error("Debian package entry count exceeds bound")

    required_files = {
        "./usr/bin/gitturtle",
        "./usr/share/applications/com.gitturtle.GitTurtle.desktop",
        "./usr/share/metainfo/com.gitturtle.GitTurtle.metainfo.xml",
        "./usr/share/doc/gitturtle/README.md",
        "./usr/share/doc/gitturtle/copyright",
        "./usr/share/doc/gitturtle/licenses/LICENSE",
        "./usr/share/doc/gitturtle/licenses/THIRD_PARTY_NOTICES.md",
        "./usr/share/doc/gitturtle/licenses/dependencies.json",
        *(
            f"./usr/share/icons/hicolor/{size}x{size}/apps/com.gitturtle.GitTurtle.png"
            for size in (16, 24, 32, 48, 64, 128, 256, 512)
        ),
    }
    if not required_files <= regular_files:
        raise Error("Debian package is missing required payload files")

    with tempfile.TemporaryDirectory(dir=work_dir, prefix="deb-extract-") as extract_dir:
        deb_extract = Path(extract_dir)
        packages.run(["dpkg-deb", "-x", deb_path, deb_extract], timeout=120)
        if validate_desktop:
            desktop_file = deb_extract / "usr/share/applications/com.gitturtle.GitTurtle.desktop"
            package_id.regular(desktop_file, package_id.MAX_JSON)
            packages.run(["desktop-file-validate", desktop_file], timeout=30)
        deb_binary = deb_extract / "usr/bin/gitturtle"
        if package_id.digest(deb_binary) != expected_binary_sha256:
            raise Error("Debian package executable differs from verified tarball binary")
    return deb_record


def verify_deb_sidecars(directory, deb_meta, tar_outer, expected_package_body, context):
    """Verify Linux .deb byte, checksum, and manifest provenance against the verified tarball."""
    deb_archive = deb_meta["archive"]
    if deb_archive != deb_name(context, expected_package_body["target"]):
        raise Error("Linux .deb is not named for its target and release identity")
    deb_path = directory / deb_archive
    record = github.file_record(deb_path)
    if record["sha256"] != deb_meta["archive_sha256"] or record["bytes"] != deb_meta["bytes"]:
        raise Error("Downloaded Linux .deb differs from its same-run receipt")
    checksum = Path(str(deb_path) + ".sha256")
    package_id.regular(checksum, 2048)
    if checksum.read_text() != f"{record['sha256']}  {deb_archive}\n":
        raise Error("Detached .deb checksum does not match the .deb package")
    manifest_path = Path(str(deb_path) + ".manifest.json")
    if package_id.digest(manifest_path) != deb_meta["manifest_sha256"]:
        raise Error("Downloaded .deb provenance differs from the prepared bytes")
    outer = package_id.read_json(manifest_path)
    if (outer.get("format") != 1 or outer.get("archive") != deb_archive
            or outer.get("archive_sha256") != record["sha256"]
            or outer.get("archive_bytes") != record["bytes"]
            or outer.get("package_manifest_sha256") != tar_outer.get("package_manifest_sha256")
            or outer.get("package") != expected_package_body):
        raise Error("Debian package archive manifest does not match its bytes or verified tarball package")


def verify_dmg_sidecars(directory, dmg_meta, zip_outer, expected_package_body, report, context):
    """Cross-platform DMG byte, checksum, manifest, and provenance verification (no mounting)."""
    dmg_name = dmg_meta["archive"]
    if dmg_name != notarized_dmg_name(context):
        raise Error("Signed macOS DMG is not named for its target and release identity")
    dmg_path = directory / dmg_name
    record = github.file_record(dmg_path)
    if record["sha256"] != dmg_meta["archive_sha256"] or record["bytes"] != dmg_meta["bytes"]:
        raise Error("Downloaded macOS DMG differs from its same-run receipt")
    if report.get("final_dmg") != record or report.get("release_dmg") != record:
        raise Error("Signing provenance identifies different final DMG bytes")
    checksum = Path(str(dmg_path) + ".sha256")
    package_id.regular(checksum, 2048)
    if checksum.read_text() != f"{record['sha256']}  {dmg_name}\n":
        raise Error("Detached DMG checksum does not match the DMG")
    manifest_path = Path(str(dmg_path) + ".manifest.json")
    if package_id.digest(manifest_path) != dmg_meta["manifest_sha256"]:
        raise Error("Downloaded DMG provenance differs from the prepared bytes")
    outer = package_id.read_json(manifest_path)
    if (outer.get("format") != 1 or outer.get("archive") != dmg_name
            or outer.get("archive_sha256") != record["sha256"]
            or outer.get("archive_bytes") != record["bytes"]
            or outer.get("package_manifest_sha256") != zip_outer.get("package_manifest_sha256")
            or outer.get("package") != expected_package_body):
        raise Error("DMG archive manifest does not match its bytes or verified app package")


def finish_signing(args, context):
    """Repack only after the signing helper has removed credentials. Add detached
    provenance outside the sealed app, preserve stapled DMG bytes untouched,
    and hash the actual final downloads.
    """
    local_identity(context)
    report = package_id.read_json(args.signing / "signing-result.json")
    signing_report(report, context)
    before = package_id.read_json(args.directory / "receipt.json")
    if before.get("context") != context or before.get("expected", {}).get("target") != MAC:
        raise Error("Signing input receipt has a different source")
    outer = package_id.read_json(args.directory / (before["expected"]["archive"] + ".manifest.json"))
    package = outer["package"]
    if report["pre_sign_executable_sha256"] != package["binary_sha256"]:
        raise Error("Signing input does not match the verified ad-hoc package")
    name = report.get("final_archive", {}).get("name")
    if not isinstance(name, str) or not re.fullmatch(r"GitTurtle-[A-Za-z0-9._+-]+\.zip", name):
        raise Error("Invalid signed archive filename")
    archive = args.signing / name
    if github.file_record(archive) != {"name": name, "sha256": report["final_archive"].get("sha256"),
                                    "bytes": report["final_archive"].get("bytes")}:
        raise Error("Signing helper archive bytes have changed")
    dmg_name = report["final_dmg"]["name"]
    if dmg_name != notarized_dmg_name(context):
        raise Error("Invalid signed DMG filename")
    helper_dmg = args.signing / dmg_name
    if github.file_record(helper_dmg) != report["final_dmg"]:
        raise Error("Signing helper DMG bytes are missing or have changed")
    stage = args.signing / "verified"
    packages.verify_macos_zip(archive, roots=("GitTurtle.app",))
    packages.extract(archive, stage)
    if set(p.name for p in stage.iterdir()) != {"GitTurtle.app"} or not (stage / "GitTurtle.app").is_dir():
        raise Error("Unexpected signed archive root")
    app = stage / "GitTurtle.app"
    binary = app / "Contents/MacOS/gitturtle"
    final_package = {**package, "signing": "developer-id-notarized",
                     "binary_sha256": report["post_staple_executable_sha256"]}
    signed_validator(report, context)(final_package, binary, app / "Contents/Resources/licenses")
    if package_id.probe(binary) != final_package["compiled_identity"]:
        raise Error("Signed executable does not report the expected compiled identity")
    info_path = stage / "build-info.json"
    write_json(info_path, final_package)
    args.output.mkdir(mode=0o700)
    final = args.output / name
    # Preserve every signed app entry and stapled ticket from the helper's ZIP.
    # Add only detached provenance with 0644 mode; never rebuild the sealed app.
    shutil.copyfile(archive, final)
    zip_entry = zipfile.ZipInfo.from_file(info_path, "build-info.json")
    zip_entry.create_system = 3
    zip_entry.compress_type = zipfile.ZIP_DEFLATED
    zip_entry.external_attr = (stat.S_IFREG | 0o644) << 16
    with zipfile.ZipFile(final, "a", compression=zipfile.ZIP_DEFLATED) as output:
        output.writestr(zip_entry, info_path.read_bytes())
    write_json(Path(str(final) + ".manifest.json"), package_id.archive_manifest(final, info_path))
    Path(str(final) + ".sha256").write_text(f"{package_id.digest(final)}  {final.name}\n")

    # Preserve the signed, notarized, stapled .dmg byte-for-byte with detached sidecars only.
    final_dmg = args.output / dmg_name
    shutil.copyfile(helper_dmg, final_dmg)
    dmg_record = github.file_record(final_dmg)
    if dmg_record != report["final_dmg"]:
        raise Error("Copied final DMG bytes differ from the verified signing output")
    dmg_manifest_path = Path(str(final_dmg) + ".manifest.json")
    write_json(dmg_manifest_path, package_id.archive_manifest(final_dmg, info_path))
    Path(str(final_dmg) + ".sha256").write_text(f"{dmg_record['sha256']}  {final_dmg.name}\n")

    report = {**report, "helper_final_archive_role": "stapled-app-before-detached-package-provenance",
              "release_archive": github.file_record(final),
              "release_dmg": dmg_record}
    write_json(args.output / "signing-result.json", report)
    expected = expected_package(args.output, context, MAC)
    payload, _, _ = packages.verify_payload(args.output, expected, complete=True,
                                            manifest_validator=signed_validator(report, context))
    # The bounded parser establishes safe ordinary entries first. ditto then
    # extracts into a separate private tree for Apple validation.
    # Compare the actual app's regular bytes/executable intent and modes before use.
    restored = args.signing / "restored-final"
    restored.mkdir(mode=0o700)
    packages.run(["/usr/bin/ditto", "-x", "-k", final, restored])
    restored_snapshot = app_snapshot(restored / "GitTurtle.app")
    if restored_snapshot != app_snapshot(payload):
        raise Error("Native archive extraction differs from the verified app bytes")
    verify_restored_modes(restored)
    packages.run(["codesign", "--verify", "--deep", "--strict", restored / "GitTurtle.app"])
    packages.run(["xcrun", "stapler", "validate", restored / "GitTurtle.app"])
    committed_bg = ROOT / "assets/dmg/background.tiff"
    expected_bg_sha = package_id.digest(committed_bg)
    if report["dmg_background_sha256"] != expected_bg_sha:
        raise Error("Signing report DMG background digest differs from the verified checkout")
    verify_signed_dmg_native(
        final_dmg,
        args.signing / "mounted-final-dmg",
        restored_snapshot,
        expected_background_sha256=expected_bg_sha,
    )
    shutil.rmtree(args.output / "extracted")
    dmg_meta = {"archive": dmg_name, "archive_sha256": dmg_record["sha256"],
                "manifest_sha256": package_id.digest(dmg_manifest_path), "bytes": dmg_record["bytes"]}
    write_json(args.output / "receipt.json", {"format": 1, "context": context, "expected": expected,
        "dmg": dmg_meta, "producer": "signed-release-build", "platform_checks": "passed",
        "native_interaction": "pending-user-verification", "signing": "developer-id-notarized",
        "signing_report_sha256": package_id.digest(args.output / "signing-result.json")})


def sign_sparkle_input(args, context):
    """Verify post-staple, post-build-info.json macOS archive before exposing Sparkle EdDSA key."""
    local_identity(context)
    if not context.get("sign_updates") or context["macos_signing"] != "notarized" or MAC not in context["identity"]["platforms"]:
        raise Error("Signed macOS update feed generation was not selected")
    github.remote_identity(api(), context["identity"])
    github.verify_checks(api(), context)
    record = receipt(args.directory, context, MAC, signed=True)
    report_file = args.directory / "signing-result.json"
    if package_id.digest(report_file) != record.get("signing_report_sha256"):
        raise Error("Signing record differs from its same-run receipt")
    report = package_id.read_json(report_file)
    signing_report(report, context)
    zip_path = args.directory / record["expected"]["archive"]
    dmg_path = args.directory / record["dmg"]["archive"]
    zip_rec = github.file_record(zip_path)
    if report.get("release_archive") != zip_rec:
        raise Error("macOS ZIP differs from verified post-staple release_archive")
    helper_archive = report.get("final_archive")
    if (not isinstance(helper_archive, dict)
            or not isinstance(helper_archive.get("sha256"), str)
            or not re.fullmatch(r"[0-9a-f]{64}", helper_archive["sha256"])):
        raise Error("Signing record is missing valid pre-append final_archive SHA-256")
    if helper_archive["sha256"] == zip_rec["sha256"]:
        raise Error("macOS ZIP lacks detached build-info.json append; refusing pre-append EdDSA signing")
    if report.get("release_dmg") != github.file_record(dmg_path):
        raise Error("macOS DMG differs from verified stapled release_dmg")
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        output.write(f"zip={zip_path}\n")
        output.write(f"dmg={dmg_path}\n")
        output.write(f"signing_result={report_file}\n")
        output.write(f"zip_sha256={zip_rec['sha256']}\n")
        output.write(f"notes_name={macos_notes_asset_name(context)}\n")


def finish_sparkle_signing(args, context):
    """Independently verify generated appcast.xml, notes, and optional deltas against final post-staple ZIP (zero secrets)."""
    local_identity(context)
    record = receipt(args.directory, context, MAC, signed=True)
    zip_path = args.directory / record["expected"]["archive"]
    cfg = update_feed.load_config(ROOT / "scripts/release/updater-config.json", require_keys=False)
    pub_key = cfg["macos"]["sparkle_public_ed_key"]
    notes_name = macos_notes_asset_name(context)
    expected_files = {"appcast.xml", notes_name, "macos-update-signing-result.json"}
    if {p.name for p in args.signing.iterdir()} != expected_files:
        raise Error("macOS update signing output contains missing or unexpected files")

    signing_receipt = package_id.read_json(args.signing / "macos-update-signing-result.json")
    raw_deltas = signing_receipt.get("deltas", [])
    if not isinstance(raw_deltas, list) or len(raw_deltas) > update_feed.MAX_DELTAS_PER_ITEM:
        raise Error("macOS update signing receipt has malformed deltas list")
    delta_names: list[str] = []
    for entry in raw_deltas:
        name = entry.get("name") if isinstance(entry, dict) else None
        if not isinstance(name, str) or not update_feed.DELTA_NAME_RE.fullmatch(name) or ".." in name:
            raise Error("macOS update signing receipt contains invalid delta filename")
        if name in delta_names or name in expected_files:
            raise Error("macOS update signing receipt contains duplicate or colliding delta filename")
        delta_names.append(name)

    delta_map: dict[str, Path] | None = None
    deltas_dir = getattr(args, "deltas_dir", None)
    if delta_names:
        if deltas_dir is None or not deltas_dir.is_dir():
            raise Error("Signed appcast declares deltas but --deltas-dir is missing")
        delta_map = {}
        for name in delta_names:
            candidate = deltas_dir / name
            if candidate.is_symlink() or not candidate.is_file():
                raise Error(f"Declared macOS delta file is missing or symlinked: {name}")
            delta_map[name] = candidate
    verified = update_feed.verify_macos_feed(
        args.signing / "appcast.xml",
        [pub_key],
        zip_path=zip_path,
        notes_file=args.signing / notes_name,
        delta_paths=delta_map,
        expected_version=context["identity"]["version"],
        expected_build=context_build_number(context),
        expected_commit=context["identity"]["commit"],
    )
    if len(verified["items"][0].deltas) != len(delta_names):
        raise Error("appcast.xml latest item deltas disagree with macos-update-signing-result.json")
    args.output.mkdir(mode=0o700)
    records = {}
    for name in sorted(expected_files):
        shutil.copyfile(args.signing / name, args.output / name)
        records[name] = github.file_record(args.output / name)
    for name in sorted(delta_names):
        shutil.copyfile(delta_map[name], args.output / name)
        records[name] = github.file_record(args.output / name)
    receipt_body = {
        "format": 1,
        "producer": "signed-macos-update-feed",
        "context": context,
        "files": records,
    }
    if delta_names:
        receipt_body["deltas"] = sorted(delta_names)
    write_json(args.output / "receipt.json", receipt_body)


def sign_linux_input(args, context):
    """Verify both same-run Linux archives before exposing the Linux minisign secret key."""
    local_identity(context)
    if not context.get("sign_updates") or not set(LINUX_TARGETS) <= set(context["identity"]["platforms"]):
        raise Error("Signed Linux update manifest generation was not selected")
    github.remote_identity(api(), context["identity"])
    github.verify_checks(api(), context)
    outputs = {}
    for target in LINUX_TARGETS:
        directory = args.directory / f"release-package-{target}-{context['run_id']}-{context['run_attempt']}"
        record = receipt(directory, context, target, signed=False)
        archive = record["expected"]["archive"]
        if archive != archive_name(context, target):
            raise Error("Linux archive is not named for its target")
        packages.verify_payload(directory, record["expected"], complete=True, probe=False)
        shutil.rmtree(directory / "extracted")
        key = "x86_64" if target == LINUX_X86 else "aarch64"
        outputs[f"{key}_archive"] = str(directory / archive)
        outputs[f"{key}_sha256"] = record["expected"]["archive_sha256"]
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        for key, value in outputs.items():
            output.write(f"{key}={value}\n")


def finish_linux_signing(args, context):
    """Independently verify generated linux.json and all three .minisig files (zero secrets)."""
    local_identity(context)
    cfg = update_feed.load_config(ROOT / "scripts/release/updater-config.json", require_keys=False)
    pub_keys = cfg["linux"]["minisign_public_keys"]
    archives = {}
    sig_names = []
    for target in LINUX_TARGETS:
        directory = args.directory / f"release-package-{target}-{context['run_id']}-{context['run_attempt']}"
        record = receipt(directory, context, target, signed=False)
        tar_name = record["expected"]["archive"]
        sig_name = tar_name + ".minisig"
        archives[target] = (directory / tar_name, args.signing / sig_name)
        sig_names.append(sig_name)
    expected_files = {"linux.json", "linux.json.minisig", "linux-update-signing-result.json", *sig_names}
    if {p.name for p in args.signing.iterdir()} != expected_files:
        raise Error("Linux update signing output contains missing or unexpected files")
    update_feed.verify_linux_feed(
        args.signing / "linux.json",
        args.signing / "linux.json.minisig",
        pub_keys,
        archives=archives,
        expected_version=context["identity"]["version"],
        expected_build=context_build_number(context),
        expected_commit=context["identity"]["commit"],
    )
    args.output.mkdir(mode=0o700)
    records = {}
    for name in sorted(expected_files):
        shutil.copyfile(args.signing / name, args.output / name)
        records[name] = github.file_record(args.output / name)
    write_json(args.output / "receipt.json", {
        "format": 1,
        "producer": "signed-linux-update-feed",
        "context": context,
        "files": records,
    })


def sign_apt_input(args, context):
    """Verify both same-run Linux .deb packages before exposing the APT OpenPGP signing subkey."""
    local_identity(context)
    if not context.get("sign_updates") or not set(LINUX_TARGETS) <= set(context["identity"]["platforms"]):
        raise Error("Signed APT repository generation was not selected")
    github.remote_identity(api(), context["identity"])
    github.verify_checks(api(), context)
    outputs = {}
    with tempfile.TemporaryDirectory(prefix="gitturtle-apt-deb-verify-") as tmp_dir:
        verify_dir = Path(tmp_dir)
        for target in LINUX_TARGETS:
            directory = args.directory / f"release-package-{target}-{context['run_id']}-{context['run_attempt']}"
            record = receipt(directory, context, target, signed=False)
            archive = record["expected"]["archive"]
            if archive != archive_name(context, target):
                raise Error("Linux archive is not named for its target")
            _, _, package = packages.verify_payload(directory, record["expected"], complete=True, probe=False)
            tar_outer = package_id.read_json(directory / (archive + ".manifest.json"))
            verify_deb_sidecars(directory, record["deb"], tar_outer, package, context)
            deb_path = directory / record["deb"]["archive"]
            verify_deb_archive(
                deb_path,
                target=target,
                version=context["identity"]["version"],
                expected_binary_sha256=package["binary_sha256"],
                work_dir=verify_dir,
                validate_desktop=False,
            )
            shutil.rmtree(directory / "extracted")
            arch = DEB_ARCHS[target]
            outputs[f"{arch}_deb"] = str(deb_path)
            outputs[f"{arch}_sha256"] = record["deb"]["archive_sha256"]
    with Path(os.environ["GITHUB_OUTPUT"]).open("a") as output:
        for key, value in outputs.items():
            output.write(f"{key}={value}\n")


def _snapshot_tree_records(root: Path, *, exclude: set[str] | None = None) -> dict[str, dict[str, object]]:
    records: dict[str, dict[str, object]] = {}
    skip = exclude or set()
    for directory, folders, files in os.walk(root, topdown=True, followlinks=False):
        folders.sort()
        for dname in folders:
            dpath = Path(directory) / dname
            if dpath.is_symlink():
                raise Error("Signed APT artifact contains symlinked directory")
        for fname in sorted(files):
            fpath = Path(directory) / fname
            rel = fpath.relative_to(root).as_posix()
            if rel in skip:
                continue
            if fpath.is_symlink() or not fpath.is_file():
                raise Error(f"Signed APT artifact contains non-regular file: {rel}")
            rec = github.file_record(fpath)
            records[rel] = {"bytes": rec["bytes"], "sha256": rec["sha256"]}
    return records


def finish_apt_signing(args, context):
    """Independently verify generated static APT repository and _redirects.apt (zero secrets)."""
    local_identity(context)
    apt_cfg = apt_repo.load_apt_config(ROOT / "scripts/release/updater-config.json", require_keys=True)
    debs = {}
    for target in LINUX_TARGETS:
        directory = args.directory / f"release-package-{target}-{context['run_id']}-{context['run_attempt']}"
        record = receipt(directory, context, target, signed=False)
        debs[DEB_ARCHS[target]] = directory / record["deb"]["archive"]
    expected_top = {"apt", "_redirects.apt", "apt-signing-result.json"}
    if {p.name for p in args.signing.iterdir()} != expected_top:
        raise Error("APT repository signing output contains missing or unexpected entries")
    verified = apt_repo.verify_apt_repo(
        args.signing / "apt",
        primary_fingerprint=apt_cfg["primary_fingerprint"],
        signing_subkey_fingerprints=apt_cfg["signing_subkey_fingerprints"],
        expected_public_key_sha256=apt_cfg["public_key_sha256"],
        redirects_path=args.signing / "_redirects.apt",
        deb_paths=debs,
        expected_version=context["identity"]["version"],
        expected_commit=context["identity"]["commit"],
        retain_versions=apt_cfg["retain_versions"],
    )
    signing_result = package_id.read_json(args.signing / "apt-signing-result.json")
    _verify_apt_signing_result(signing_result, verified, apt_cfg, context)

    args.output.mkdir(mode=0o700)
    shutil.copytree(args.signing / "apt", args.output / "apt", symlinks=False)
    shutil.copyfile(args.signing / "_redirects.apt", args.output / "_redirects.apt")
    shutil.copyfile(args.signing / "apt-signing-result.json", args.output / "apt-signing-result.json")
    records = _snapshot_tree_records(args.output)
    write_json(args.output / "receipt.json", {
        "format": 1,
        "producer": "signed-apt-repo",
        "context": context,
        "files": records,
    })


def _verify_apt_signing_result(signing_result: dict, verified: dict, apt_cfg: dict, context: dict) -> None:
    if (
        signing_result.get("schema_version") != 1
        or signing_result.get("version") != context["identity"]["version"]
        or signing_result.get("source_revision") != context["identity"]["commit"]
        or signing_result.get("primary_fingerprint") != apt_cfg["primary_fingerprint"]
        or signing_result.get("signing_subkey_fingerprint") != verified["signature"]["signing_subkey_fingerprint"]
        or signing_result.get("public_key_sha256") != apt_cfg["public_key_sha256"]
        or signing_result.get("retained_versions") != verified["versions"]
        or signing_result.get("inrelease", {}).get("sha256") != verified["inrelease_sha256"]
        or signing_result.get("self_verification") != "passed"
    ):
        raise Error("apt-signing-result.json disagrees with independently verified APT repository")


def _verify_apt_artifact_receipt(directory: Path, context: dict) -> dict[str, dict[str, object]]:
    expected_top = {"apt", "_redirects.apt", "apt-signing-result.json", "receipt.json"}
    if {p.name for p in directory.iterdir()} != expected_top:
        raise Error("APT repository artifact contains missing or unexpected top-level entries")
    value = package_id.read_json(directory / "receipt.json")
    if value.get("format") != 1 or value.get("producer") != "signed-apt-repo" or value.get("context") != context:
        raise Error("APT repository artifact receipt is not the expected same-run producer")
    files = value.get("files")
    if not isinstance(files, dict) or not files:
        raise Error("APT repository receipt file inventory is missing")
    actual = _snapshot_tree_records(directory, exclude={"receipt.json"})
    if actual != files:
        raise Error("APT repository artifact contents differ from its same-run receipt")
    return files


def _verify_update_receipt(directory, context, producer, expected_names):
    value = package_id.read_json(directory / "receipt.json")
    if value.get("format") != 1 or value.get("producer") != producer or value.get("context") != context:
        raise Error("Update feed artifact receipt is not the expected same-run producer")
    files = value.get("files")
    if not isinstance(files, dict) or set(files) != set(expected_names):
        raise Error("Update feed receipt file inventory mismatch")
    if {p.name for p in directory.iterdir()} != (set(expected_names) | {"receipt.json"}):
        raise Error("Update feed artifact contains missing or unexpected files")
    for name in expected_names:
        if github.file_record(directory / name) != files[name]:
            raise Error(f"Update feed artifact file changed from its receipt: {name}")
    return files


def assemble(args, context):
    local_identity(context)
    args.output.mkdir(mode=0o700)
    actual = []
    platform_records = []
    with tempfile.TemporaryDirectory(prefix="gitturtle-deb-verify-") as deb_verify_tmp:
        deb_verify_dir = Path(deb_verify_tmp)
        for target in context["identity"]["platforms"]:
            signed = target == MAC and context["macos_signing"] == "notarized"
            artifact = ("release-signed-" if signed else "release-package-") + target
            directory = args.directory / f"{artifact}-{context['run_id']}-{context['run_attempt']}"
            record = receipt(directory, context, target, signed=signed)
            archive = record["expected"]["archive"]
            # A fresh package carries exactly its own target's name. The notarized one
            # keeps the signing helper's name, which its report binds below, and may
            # never carry the name of another target's package.
            if archive != archive_name(context, target) and (not signed or archive in {
                    archive_name(context, other) for other in (MAC, *LINUX_TARGETS)}):
                raise Error("Platform archive is not named for its target")
            validator = None
            if signed:
                report_file = directory / "signing-result.json"
                if package_id.digest(report_file) != record.get("signing_report_sha256"):
                    raise Error("Signing record differs from its same-run receipt")
                report = package_id.read_json(report_file)
                if report.get("release_archive") != github.file_record(directory / record["expected"]["archive"]):
                    raise Error("Signing provenance identifies different final release archive bytes")
                validator = signed_validator(report, context)
            _, _, package = packages.verify_payload(directory, record["expected"], complete=True,
                                                     probe=False, manifest_validator=validator)
            actual.append(package["target"])
            names = [record["expected"]["archive"] + suffix for suffix in ("", ".sha256", ".manifest.json")]
            platform_entry = {"target": target, "signing": package["signing"],
                              "expected": record["expected"],
                              "native_interaction": record["native_interaction"]}
            if target in LINUX_TARGETS:
                tar_outer = package_id.read_json(directory / (record["expected"]["archive"] + ".manifest.json"))
                verify_deb_sidecars(directory, record["deb"], tar_outer, package, context)
                verify_deb_archive(
                    directory / record["deb"]["archive"],
                    target=target,
                    version=context["identity"]["version"],
                    expected_binary_sha256=package["binary_sha256"],
                    work_dir=deb_verify_dir,
                    validate_desktop=False,
                )
                platform_entry["deb"] = record["deb"]
                names.extend(record["deb"]["archive"] + suffix for suffix in ("", ".sha256", ".manifest.json"))
            if signed:
                zip_outer = package_id.read_json(directory / (record["expected"]["archive"] + ".manifest.json"))
                verify_dmg_sidecars(directory, record["dmg"], zip_outer, package, report, context)
                platform_entry["dmg"] = record["dmg"]
                names.extend(record["dmg"]["archive"] + suffix for suffix in ("", ".sha256", ".manifest.json"))
            platform_records.append(platform_entry)
            for name in names:
                if (args.output / name).exists():
                    raise Error("Two platform packages produce the same release asset name")
                shutil.copyfile(directory / name, args.output / name)
            if signed:
                shutil.copyfile(directory / "signing-result.json", args.output / "macos-signing-result.json")
    identity.require_complete_platforms(context["identity"]["platforms"], actual)
    required_artifacts = {f"{'release-signed-' if target == MAC and context['macos_signing'] == 'notarized' else 'release-package-'}{target}-{context['run_id']}-{context['run_attempt']}"
                          for target in context["identity"]["platforms"]}
    # The original Mac package may be present beside its signed transformation.
    allowed = required_artifacts | ({f"release-package-{MAC}-{context['run_id']}-{context['run_attempt']}"}
                                    if MAC in actual and context["macos_signing"] == "notarized" else set())
    sign_updates = bool(context.get("sign_updates", False))
    update_records = {}
    if sign_updates:
        cfg = update_feed.load_config(ROOT / "scripts/release/updater-config.json", require_keys=False)
        if MAC in actual:
            if context["macos_signing"] != "notarized":
                raise Error("Signed macOS update feeds require notarized macOS signing")
            mac_upd_name = f"release-update-macos-{context['run_id']}-{context['run_attempt']}"
            allowed.add(mac_upd_name)
            mac_upd_dir = args.directory / mac_upd_name
            notes_name = macos_notes_asset_name(context)
            mac_receipt = package_id.read_json(mac_upd_dir / "receipt.json")
            raw_delta_names = mac_receipt.get("deltas", [])
            if not isinstance(raw_delta_names, list) or len(raw_delta_names) > update_feed.MAX_DELTAS_PER_ITEM:
                raise Error("macOS update feed receipt has invalid deltas list")
            delta_names = []
            for dname in raw_delta_names:
                if not isinstance(dname, str) or not update_feed.DELTA_NAME_RE.fullmatch(dname) or ".." in dname:
                    raise Error("macOS update feed receipt contains invalid delta filename")
                if dname in delta_names:
                    raise Error("macOS update feed receipt contains duplicate delta filename")
                delta_names.append(dname)
            mac_upd_files = {"appcast.xml", notes_name, "macos-update-signing-result.json", *delta_names}
            update_records["macos"] = _verify_update_receipt(
                mac_upd_dir, context, "signed-macos-update-feed", mac_upd_files,
            )
            mac_entry = next(item for item in platform_records if item["target"] == MAC)
            zip_in_output = args.output / mac_entry["expected"]["archive"]
            delta_map = {n: mac_upd_dir / n for n in delta_names} if delta_names else None
            verified_mac = update_feed.verify_macos_feed(
                mac_upd_dir / "appcast.xml",
                [cfg["macos"]["sparkle_public_ed_key"]],
                zip_path=zip_in_output,
                notes_file=mac_upd_dir / notes_name,
                delta_paths=delta_map,
                expected_version=context["identity"]["version"],
                expected_build=context_build_number(context),
                expected_commit=context["identity"]["commit"],
            )
            if len(verified_mac["items"][0].deltas) != len(delta_names):
                raise Error("appcast.xml latest item deltas disagree with signed macOS feed artifact")
            for name in sorted(mac_upd_files):
                if (args.output / name).exists():
                    raise Error("Update feed asset collides with platform package asset")
                shutil.copyfile(mac_upd_dir / name, args.output / name)
        if set(LINUX_TARGETS) <= set(actual):
            lin_upd_name = f"release-update-linux-{context['run_id']}-{context['run_attempt']}"
            allowed.add(lin_upd_name)
            lin_upd_dir = args.directory / lin_upd_name
            sig_names = {archive_name(context, target) + ".minisig" for target in LINUX_TARGETS}
            lin_upd_files = {"linux.json", "linux.json.minisig", "linux-update-signing-result.json", *sig_names}
            update_records["linux"] = _verify_update_receipt(
                lin_upd_dir, context, "signed-linux-update-feed", lin_upd_files,
            )
            archives_map = {
                target: (args.output / archive_name(context, target), lin_upd_dir / (archive_name(context, target) + ".minisig"))
                for target in LINUX_TARGETS
            }
            update_feed.verify_linux_feed(
                lin_upd_dir / "linux.json",
                lin_upd_dir / "linux.json.minisig",
                cfg["linux"]["minisign_public_keys"],
                archives=archives_map,
                expected_version=context["identity"]["version"],
                expected_build=context_build_number(context),
                expected_commit=context["identity"]["commit"],
            )
            for name in sorted(lin_upd_files):
                if (args.output / name).exists():
                    raise Error("Update feed asset collides with platform package asset")
                shutil.copyfile(lin_upd_dir / name, args.output / name)

            apt_upd_name = f"release-apt-{context['run_id']}-{context['run_attempt']}"
            allowed.add(apt_upd_name)
            apt_upd_dir = args.directory / apt_upd_name
            apt_files = _verify_apt_artifact_receipt(apt_upd_dir, context)
            apt_cfg = apt_repo.load_apt_config(ROOT / "scripts/release/updater-config.json", require_keys=True)
            debs_in_output = {
                DEB_ARCHS[target]: args.output / deb_name(context, target)
                for target in LINUX_TARGETS
            }
            verified_apt = apt_repo.verify_apt_repo(
                apt_upd_dir / "apt",
                primary_fingerprint=apt_cfg["primary_fingerprint"],
                signing_subkey_fingerprints=apt_cfg["signing_subkey_fingerprints"],
                expected_public_key_sha256=apt_cfg["public_key_sha256"],
                redirects_path=apt_upd_dir / "_redirects.apt",
                deb_paths=debs_in_output,
                expected_version=context["identity"]["version"],
                expected_commit=context["identity"]["commit"],
                retain_versions=apt_cfg["retain_versions"],
            )
            apt_signing_result = package_id.read_json(apt_upd_dir / "apt-signing-result.json")
            _verify_apt_signing_result(apt_signing_result, verified_apt, apt_cfg, context)
            # Keep raw APT metadata in the verified `release-apt-*` workflow artifact
            # (not uploaded to GitHub Releases) while recording its verified digests here.
            update_records["apt"] = {
                "artifact": apt_upd_name,
                "receipt_sha256": package_id.digest(apt_upd_dir / "receipt.json"),
                "inrelease_sha256": verified_apt["inrelease_sha256"],
                "signing_subkey_fingerprint": verified_apt["signature"]["signing_subkey_fingerprint"],
                "retained_versions": verified_apt["versions"],
                "files": apt_files,
            }
    if not set(p.name for p in args.directory.iterdir()) <= allowed:
        raise Error("Unexpected platform artifacts were downloaded")
    source = context["identity"]
    notes = [f"# GitTurtle {source['version']}", "", f"Source: `{source['commit']}`",
             f"Tag object: `{source['tag_object']}`", f"Release context: `{context['approval_sha256']}`", "",
             "## Downloads", ""]
    for item in platform_records:
        if "dmg" in item:
            notes.append(f"- `{item['dmg']['archive']}` — `{item['target']}`, {item['signing']} (installer disk image).")
            notes.append(f"- `{item['expected']['archive']}` — `{item['target']}`, {item['signing']} (application archive).")
        elif "deb" in item:
            notes.append(f"- `{item['deb']['archive']}` — `{item['target']}`, {item['signing']} (Debian/Ubuntu package).")
            notes.append(f"- `{item['expected']['archive']}` — `{item['target']}`, {item['signing']} (application archive).")
        else:
            notes.append(f"- `{item['expected']['archive']}` — `{item['target']}`, {item['signing']}.")
    notes += ["", "Every archive includes complete target-specific license notices. Verify its SHA-256 before extraction.",
              "Provenance and checksums identify these exact bytes; automated package checks do not establish a desktop launch."]
    if update_records:
        notes += ["", "## Signed update metadata", ""]
        if "macos" in update_records:
            mac_delta_files = sorted(name for name in update_records["macos"] if name.endswith(".delta"))
            if mac_delta_files:
                joined_deltas = ", ".join(f"`{name}`" for name in mac_delta_files)
                notes.append(f"- macOS Sparkle feed: `appcast.xml`, `{macos_notes_asset_name(context)}`, and binary delta patch(es) {joined_deltas} (EdDSA signed over the exact final post-staple archive).")
            else:
                notes.append(f"- macOS Sparkle feed: `appcast.xml` and `{macos_notes_asset_name(context)}` (EdDSA signed over the exact final post-staple archive).")
        if "linux" in update_records:
            notes.append("- Linux update manifest: `linux.json`, `linux.json.minisig`, and detached `.tar.gz.minisig` prehashed Ed25519 signatures.")
        if "apt" in update_records:
            notes.append("- Debian/Ubuntu APT repository metadata: Ed25519-signed `InRelease` + `Packages` (`Acquire-By-Hash: yes`, retained in the verified `release-apt-*` workflow artifact for `https://gitturtle.com/apt/`).")
    if MAC in actual:
        notes += ["", "macOS Gatekeeper, quarantine and native launch evidence remains a separate release-owner requirement.",
                  "Ad-hoc packages are developer test builds and are not Developer ID signed or notarized."]
    (args.output / "RELEASE_NOTES.md").write_text("\n".join(notes) + "\n")
    sbom_script = ROOT / "scripts" / "generate-sbom.py"
    if sbom_script.is_file() and (ROOT / "Cargo.lock").is_file():
        import importlib.util as _importlib_util
        sbom_spec = _importlib_util.spec_from_file_location("generate_sbom", sbom_script)
        sbom_mod = _importlib_util.module_from_spec(sbom_spec)
        sbom_spec.loader.exec_module(sbom_mod)
        sbom_name = f"GitTurtle-{source['version']}-{source['commit'][:12]}-sbom.cdx.json"
        sbom_mod.write_sbom(
            args.output / sbom_name,
            ROOT,
            version=source["version"],
            commit=source["commit"],
        )
    assets = [github.file_record(p) for p in sorted(args.output.iterdir())]
    (args.output / "SHA256SUMS").write_text("".join(f"{item['sha256']}  {item['name']}\n" for item in assets))
    assets.append(github.file_record(args.output / "SHA256SUMS"))
    manifest_payload = {"format": 1, "context": context, "platforms": platform_records, "assets": assets}
    if update_records:
        manifest_payload["update_feeds"] = update_records
    write_json(args.output / "release-manifest.json", manifest_payload)
    print("Assembled release manifest SHA-256: " + package_id.digest(args.output / "release-manifest.json"))
    print("Assembly is ready for review; publication and downloaded native verification are separate actions.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    sub.add_parser("preflight")
    sub.add_parser("select-xcode")
    p = sub.add_parser("prepare")
    p.add_argument("--target", choices=(MAC, *LINUX_TARGETS), required=True)
    p.add_argument("--directory", type=Path, required=True)
    p = sub.add_parser("signing-input")
    p.add_argument("--directory", type=Path, required=True)
    p = sub.add_parser("finish-signing")
    for name in ("directory", "signing", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    p = sub.add_parser("assemble")
    p.add_argument("--directory", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    p = sub.add_parser("activate-signing")
    p = sub.add_parser("activate-sparkle-signing")
    p = sub.add_parser("activate-linux-signing")
    p = sub.add_parser("activate-apt-signing")
    p = sub.add_parser("sign-sparkle-input")
    p.add_argument("--directory", type=Path, required=True)
    p = sub.add_parser("finish-sparkle-signing")
    for name in ("directory", "signing", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    p.add_argument("--deltas-dir", type=Path)
    p = sub.add_parser("sign-linux-input")
    p.add_argument("--directory", type=Path, required=True)
    p = sub.add_parser("finish-linux-signing")
    for name in ("directory", "signing", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    p = sub.add_parser("sign-apt-input")
    p.add_argument("--directory", type=Path, required=True)
    p = sub.add_parser("finish-apt-signing")
    for name in ("directory", "signing", "output"):
        p.add_argument("--" + name, type=Path, required=True)
    p = sub.add_parser("publish")
    p.add_argument("--directory", type=Path, required=True)
    p.add_argument("--report", type=Path, required=True)
    args = parser.parse_args()
    os.umask(0o077)
    try:
        if args.command == "preflight":
            preflight(args)
        elif args.command == "select-xcode":
            # Tool selection has no release authority or credentials. Quality
            # uses this same bounded selector before constructing cache identity.
            select_xcode()
        else:
            context = context_from_env()
            if args.command == "activate-signing":
                github.require_activation(context, os.environ, "GITTURTLE_SIGNING_CONTEXT")
            elif args.command == "activate-sparkle-signing":
                github.require_activation(context, os.environ, "GITTURTLE_SPARKLE_SIGNING_CONTEXT")
            elif args.command == "activate-linux-signing":
                github.require_activation(context, os.environ, "GITTURTLE_LINUX_SIGNING_CONTEXT")
            elif args.command == "activate-apt-signing":
                github.require_activation(context, os.environ, "GITTURTLE_APT_SIGNING_CONTEXT")
            elif args.command == "publish":
                if os.environ.get("RELEASE_PUBLISH") != "true":
                    raise Error("Publication was not explicitly requested")
                github.require_activation(context, os.environ, "GITTURTLE_RELEASE_CONTEXT")
                local_identity(context)
                result = github.publish(api(), context, args.directory, args.report)
                print("Release publication status: " + result["status"])
            else:
                globals()[args.command.replace("-", "_")](args, context)
    except (Error, identity.IdentityError, package_id.PackageError, update_feed.FeedError, apt_repo.AptRepoError, OSError, ValueError, KeyError) as error:
        # Never print raw network response bodies, filesystem paths, or environment values.
        reason = (
            str(error)
            if isinstance(error, (Error, identity.IdentityError, package_id.PackageError, update_feed.FeedError, apt_repo.AptRepoError))
            else f"Malformed or unavailable release input ({type(error).__name__})"
        )
        print("Release operation refused: " + reason, file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
