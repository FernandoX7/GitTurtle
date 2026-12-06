#!/usr/bin/env python3
"""Build a verified local ad-hoc Apple Silicon package; never notarize or install it."""
from __future__ import annotations

import argparse
import ctypes
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time
import zipfile

_spec = importlib.util.spec_from_file_location("package_identity", Path(__file__).with_name("package-identity.py"))
identity = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(identity)
_mb_spec = importlib.util.spec_from_file_location(
    "gitturtle_macos_bundle", Path(__file__).resolve().parent / "release/macos_bundle.py",
)
macos_bundle = importlib.util.module_from_spec(_mb_spec)
_mb_spec.loader.exec_module(macos_bundle)
PackageError = identity.PackageError
TARGET = "aarch64-apple-darwin"
MIN_MACOS_VERSION = macos_bundle.MIN_MACOS_VERSION
MAX_TREE = 2 * 1024**3
MAX_FILES = 30000
MAX_TOOL_OUTPUT = 8 * 1024**2
DITTO_NO_METADATA = ("--norsrc", "--noextattr", "--noqtn", "--noacl")


def _chmod_nofollow(path, mode):
    macos_bundle.chmod_nofollow(Path(path), mode)


def normalize_bundle_modes(bundle, *, require_sparkle=False):
    """Set 0755/0644 multi-user modes inside .app, skipping allowlisted Sparkle symlinks."""
    macos_bundle.normalize_app_modes(
        Path(bundle), PackageError, max_entries=MAX_FILES, require_sparkle=require_sparkle,
    )


def verify_bundle_modes(bundle, *, require_sparkle=False):
    """Require 0755 on dirs & allowlisted executables, 0644 on regular files, exact symlinks."""
    macos_bundle.verify_app_modes(
        Path(bundle), PackageError, max_entries=MAX_FILES, require_sparkle=require_sparkle,
    )


def diagnostic_excerpt(text):
    if len(text) <= 8192:
        return text
    notice = "\n... [diagnostic output truncated] ...\n"
    head = (8192 - len(notice)) // 2
    tail = 8192 - len(notice) - head
    return text[:head] + notice + text[-tail:]


def run(command, *, cwd=None, timeout=120, stdout_only=False, terminate_grace=0.0):
    """Bound tools; structured stdout keeps stderr in separate diagnostics."""
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        child = subprocess.Popen([str(item) for item in command], cwd=cwd,
                                 stdin=subprocess.DEVNULL, stdout=out, stderr=err,
                                 start_new_session=True)
        try:
            deadline = time.monotonic() + timeout
            while child.poll() is None:
                if time.monotonic() >= deadline:
                    raise PackageError(f"{command[0]} timed out")
                if os.fstat(out.fileno()).st_size + os.fstat(err.fileno()).st_size > MAX_TOOL_OUTPUT:
                    raise PackageError(f"{command[0]} exceeded the diagnostic limit")
                time.sleep(0.05)
            if os.fstat(out.fileno()).st_size + os.fstat(err.fileno()).st_size > MAX_TOOL_OUTPUT:
                raise PackageError(f"{command[0]} exceeded the diagnostic limit")
            out.seek(0)
            err.seek(0)
            stdout = out.read().decode("utf-8", errors="replace")
            stderr = err.read().decode("utf-8", errors="replace")
            if child.returncode:
                detail = diagnostic_excerpt(stderr or stdout)
                raise PackageError(f"{command[0]} failed ({child.returncode}): {detail}")
            if stdout_only:
                sys.stderr.write(diagnostic_excerpt(stderr))
                return stdout
            return stdout + stderr
        finally:
            previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
            try:
                if terminate_grace > 0 and child.poll() is None:
                    try:
                        os.killpg(child.pid, signal.SIGTERM)
                        child.wait(timeout=terminate_grace)
                    except (ProcessLookupError, PermissionError, subprocess.TimeoutExpired):
                        pass
                try:
                    os.killpg(child.pid, signal.SIGKILL)
                except (ProcessLookupError, PermissionError):
                    pass
                child.wait()
            finally:
                for sig, handler in previous.items():
                    signal.signal(sig, handler)


def exists(path):
    return path.exists() or path.is_symlink()


def tree_digest(root, *, allow_sparkle_symlinks=True):
    """Hash a directory tree without following symlinks; permit only allowlisted Sparkle links."""
    return macos_bundle.tree_digest(
        Path(root),
        PackageError,
        max_entries=MAX_FILES,
        max_bytes=MAX_TREE,
        allow_sparkle_symlinks=allow_sparkle_symlinks,
    )


def load_plist(path):
    identity.regular(path, identity.MAX_JSON)
    value = plistlib.loads(path.read_bytes())
    if not isinstance(value, dict):
        raise PackageError("Expected an Info.plist dictionary")
    return value


def verify_bundle(bundle, version=None, *, build_number=None, public_ed_key=None, require_sparkle=False):
    bundle = Path(bundle)
    sparkle_present = macos_bundle.validate_app_structure(
        bundle, PackageError, max_entries=MAX_FILES, require_sparkle=require_sparkle,
    )
    tree_digest(bundle, allow_sparkle_symlinks=sparkle_present)
    contents = bundle / "Contents"
    info = load_plist(contents / "Info.plist")
    binary = contents / "MacOS/gitturtle"
    identity.verify_architecture(binary, TARGET)
    if not os.access(binary, os.X_OK):
        raise PackageError("Packaged executable is not executable")
    macos_bundle.validate_info_plist(
        info,
        PackageError,
        version=version,
        build_number=build_number,
        expected_public_ed_key=public_ed_key,
        require_updater_keys=(version is not None and sparkle_present),
    )
    if version is not None:
        if info.get("CFBundleIconName") != "AppIcon" or info.get("CFBundleIconFile") not in ("AppIcon", "AppIcon.icns"):
            raise PackageError("Generated icon names are missing or unexpected")
        for resource in ("Assets.car", "AppIcon.icns"):
            path = contents / "Resources" / resource
            identity.regular(path, identity.MAX_BINARY)
            if path.stat().st_size == 0:
                raise PackageError("Compiled icon resource is empty")
    return info


def output_snapshot(bundle, sidecar):
    old = {}
    if exists(bundle):
        verify_bundle(bundle)
        old[bundle] = tree_digest(bundle)
    if exists(sidecar):
        if bundle not in old:
            raise PackageError("Refusing an unrelated existing package manifest")
        value = identity.read_json(sidecar)
        identity.validate_manifest(value, bundle / "Contents/MacOS/gitturtle",
                                   bundle / "Contents/Resources/licenses")
        old[sidecar] = identity.digest(sidecar)
    return old


def prerequisite_versions():
    xcode = run(["xcodebuild", "-version"])
    match = re.search(r"^Xcode (\d+)(?:\.[0-9]+)*$", xcode, re.MULTILINE)
    if match is None or int(match[1]) < 26:
        raise PackageError("Select full Xcode 26 or later for Icon Composer assets")
    tools = {"xcode": xcode.strip(), "developer_directory": run(["xcode-select", "-p"]).strip()}
    for name in ("actool", "metal", "assetutil"):
        tools[name + "_path"] = run(["xcrun", "--find", name]).strip()
    tools["metal"] = run(["xcrun", "metal", "--version"]).strip()
    tools["actool"] = run(["xcrun", "actool", "--version"]).strip()
    if not tools["metal"] or not tools["actool"]:
        raise PackageError("Xcode Metal/actool version information is missing")
    return tools


def inspect_catalog(path):
    value = json.loads(run(["xcrun", "assetutil", "--info", path], stdout_only=True))
    if not isinstance(value, list) or not value or not all(isinstance(item, dict) for item in value):
        raise PackageError("Compiled icon catalog could not be inspected")
    # Apple changes rendition schemas between Xcode releases. Retain the actual
    # decoded catalog, and verify appearance visually on the target macOS host.
    return value


def archive_name(version, revision, profile):
    return f"GitTurtle-{version}-{revision[:12]}-macos-arm64-{profile}.zip"


def dmg_archive_name(version, revision, profile):
    return f"GitTurtle-{version}-{revision[:12]}-macos-arm64-{profile}.dmg"


def inspect_zip(path, *, require_sparkle=False):
    macos_bundle.verify_zip_entries(
        Path(path),
        PackageError,
        roots=("GitTurtle.app", "build-info.json"),
        max_entries=MAX_FILES,
        max_expanded=MAX_TREE,
        require_sparkle=require_sparkle,
        require_build_info=True,
        check_crc=True,
    )


def fingerprint(path):
    return tree_digest(path) if path.is_dir() and not path.is_symlink() else identity.digest(path)


def rename_exclusive(source, destination):
    """Never replace an output created after preflight, including empty folders."""
    libc = ctypes.CDLL(None, use_errno=True)
    if sys.platform == "darwin":
        function = libc.renamex_np
        function.argtypes = (ctypes.c_char_p, ctypes.c_char_p, ctypes.c_uint)
        result = function(os.fsencode(source), os.fsencode(destination), 0x00000004)  # RENAME_EXCL
    elif sys.platform.startswith("linux"):
        # Linux is used only by disposable source fixtures, not Mac packaging.
        function = libc.renameat2
        function.argtypes = (ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint)
        result = function(-100, os.fsencode(source), -100, os.fsencode(destination), 1)  # RENAME_NOREPLACE
    else:
        raise PackageError("Exclusive rename is unsupported on this platform")
    if result:
        error = ctypes.get_errno()
        raise OSError(error, os.strerror(error), str(destination))


def publish(outputs, old, stage):
    """Rollback ordinary failures; retain backups if another process changed output."""
    for destination in outputs:
        if exists(destination):
            if destination not in old or fingerprint(destination) != old[destination]:
                raise PackageError(f"Output appeared or changed during packaging: {destination}")
        elif destination in old:
            raise PackageError(f"Existing output disappeared during packaging: {destination}")
    write_json(stage / "publication.json", {
        "format": 1,
        "outputs": [{"destination": str(destination), "prepared": str(source),
                     "prepared_sha256": fingerprint(source)} for destination, source in outputs.items()],
        "previous": [{"destination": str(destination), "backup": str(stage / f"previous-{number}"),
                      "sha256": old[destination]} for number, destination in enumerate(old)],
    })
    backups = {}
    published = {}
    try:
        for number, destination in enumerate(old):
            backup = stage / f"previous-{number}"
            rename_exclusive(destination, backup)
            backups[destination] = backup
            if fingerprint(backup) != old[destination]:
                raise PackageError(f"Prior output changed during backup capture: {destination}")
        for destination, source in outputs.items():
            expected = fingerprint(source)
            if source.is_dir():
                if exists(destination):
                    raise PackageError(f"Output appeared during packaging: {destination}")
                rename_exclusive(source, destination)
            else:
                # link is atomic and fails rather than replacing a concurrent file.
                os.link(source, destination)
                source.unlink()
            published[destination] = expected
        # A process with an open handle can still change captured files. Check
        # again after publication before successful staging cleanup discards them.
        for destination, backup in backups.items():
            if fingerprint(backup) != old[destination]:
                raise PackageError(f"Prior output changed after backup capture: {destination}")
    except BaseException as original:
        errors = []
        for destination, expected in reversed(list(published.items())):
            try:
                if fingerprint(destination) != expected:
                    raise PackageError("new output was changed externally")
                if destination.is_dir():
                    shutil.rmtree(destination)
                else:
                    destination.unlink()
            except (OSError, ValueError) as error:
                errors.append(f"{destination}: {error}")
        for destination, backup in backups.items():
            try:
                if exists(destination):
                    raise PackageError("destination occupied; prior version retained")
                rename_exclusive(backup, destination)
            except (OSError, ValueError) as error:
                errors.append(f"{destination}: {error}")
        if errors:
            raise PackageError(f"Publication failed; recovery files retained at {stage}: {'; '.join(errors)}") from original
        raise


def write_json(path, value):
    with path.open("x") as stream:
        json.dump(value, stream, indent=2)
        stream.write("\n")


def package(args, root):
    profile = "debug" if args.debug else "release"
    if args.binary and not args.no_build:
        raise PackageError("--binary requires --no-build")
    if args.distribution and (args.debug or not args.archive_dir):
        raise PackageError("Distribution requires release profile and --archive-dir")
    if getattr(args, "dmg", False) and not args.archive_dir:
        raise PackageError("--dmg requires --archive-dir")
    revision, version, _lock, tree = identity.expectations(root, args.expected_revision, args.expected_version)
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise PackageError("macOS plist versions require three numeric components; prerelease mapping is not configured")
    updater_config = macos_bundle.read_updater_config(root, PackageError)
    build_number = updater_config["build_number"]
    if getattr(args, "build_number", None) is not None:
        override_build = macos_bundle.validate_build_number(args.build_number, PackageError)
        if override_build != build_number:
            raise PackageError("Expected --build-number differs from scripts/release/updater-config.json")
        build_number = override_build
    configured_pub = updater_config.get("macos", {}).get("sparkle_public_ed_key", "")
    public_ed_key = getattr(args, "sparkle_public_key", None) or configured_pub
    macos_bundle.validate_public_ed_key(public_ed_key, PackageError)
    if args.distribution and tree != "clean":
        raise PackageError("Distribution requires a clean packaging checkout")
    if args.expected_sha256 is not None and not re.fullmatch(r"[0-9a-f]{64}", args.expected_sha256):
        raise PackageError("Expected SHA-256 must contain 64 lowercase hex digits")
    bundle = Path(os.path.abspath(args.bundle or root / "dist/GitTurtle.app"))
    if bundle.suffix != ".app":
        raise PackageError("The output path must end in .app")
    bundle.parent.mkdir(parents=True, exist_ok=True)
    # Resolve the explicitly selected parent (macOS /tmp itself is a symlink),
    # but never resolve or follow an existing bundle/sidecar.
    bundle = bundle.parent.resolve() / bundle.name
    sidecar = bundle.with_name(bundle.name + ".build-info.json")
    lock = bundle.with_name("." + bundle.name + ".package-lock")
    try:
        lock.mkdir(mode=0o700)
    except FileExistsError as error:
        raise PackageError(f"Package output is locked: {lock}; inspect any interrupted run before removing its lock") from error
    stage = None
    archive_stage = None
    try:
        old = output_snapshot(bundle, sidecar)
        archive_dir = Path(args.archive_dir).absolute() if args.archive_dir else None
        archive_paths = []
        dmg_paths = []
        if archive_dir is not None:
            archive_dir.mkdir(parents=True, exist_ok=True)
            archive_dir = archive_dir.resolve()
            archive = archive_dir / archive_name(version, revision, profile)
            archive_paths = [archive, Path(str(archive) + ".sha256"), Path(str(archive) + ".manifest.json")]
            if getattr(args, "dmg", False):
                dmg_file = archive_dir / dmg_archive_name(version, revision, profile)
                dmg_paths = [dmg_file, Path(str(dmg_file) + ".sha256"), Path(str(dmg_file) + ".manifest.json")]
            if any(exists(path) for path in (*archive_paths, *dmg_paths)):
                raise PackageError("Archive or archive sidecar exists; choose a new archive directory")
        tools = prerequisite_versions()
        binary = Path(args.binary).absolute() if args.binary else root / f"target/{TARGET}/{profile}/gitturtle"
        if not args.no_build:
            command = ["cargo", "build", "--locked", "-p", "gitturtle", "--target", TARGET, "--target-dir", root / "target"]
            if profile == "release":
                command.append("--release")
            run(command, cwd=root, timeout=3600)
        identity.verify_architecture(binary, TARGET)
        input_hash = identity.digest(binary)
        if args.expected_sha256 is not None and input_hash != args.expected_sha256:
            raise PackageError("Executable SHA-256 differs from the expected input")
        compiled = identity.probe(binary)
        identity.validate_identity(compiled, revision=revision, version=version, target=TARGET,
                                   profile=profile, distribution=args.distribution,
                                   build_number=build_number)
        if args.no_build and (tree != "clean" or compiled["source_tree"] != "clean") and args.expected_sha256 is None:
            raise PackageError("Reusing modified source requires an explicit --expected-sha256 for the reviewed executable")
        rpath_info = run(["otool", "-l", binary], stdout_only=True)
        macos_bundle.verify_macho_rpaths(rpath_info, PackageError)
        sparkle_archive_opt = getattr(args, "sparkle_archive", None) or os.environ.get("GITTURTLE_SPARKLE_ARCHIVE")
        if sparkle_archive_opt:
            sparkle_archive = macos_bundle.verify_sparkle_archive_file(
                Path(os.path.abspath(sparkle_archive_opt)), PackageError,
            )
        else:
            cache_dir = Path(os.path.abspath(getattr(args, "sparkle_cache", None) or (root / ".local/cache/sparkle")))
            sparkle_archive = macos_bundle.fetch_or_load_sparkle_archive(
                cache_dir, PackageError, offline=bool(getattr(args, "offline", False)),
            )
        stage = Path(tempfile.mkdtemp(prefix=".gitturtle-package-", dir=bundle.parent))
        app = stage / "GitTurtle.app"
        resources = app / "Contents/Resources"
        resources.mkdir(parents=True)
        (app / "Contents/MacOS").mkdir()
        (app / "Contents/Frameworks").mkdir()
        final_binary = app / "Contents/MacOS/gitturtle"
        shutil.copyfile(binary, final_binary)
        final_binary.chmod(0o755)
        if identity.digest(final_binary) != input_hash or identity.digest(binary) != input_hash:
            raise PackageError("Executable changed while packaging inputs were captured")
        sparkle_meta = macos_bundle.stage_sparkle_framework(
            sparkle_archive,
            app / macos_bundle.SPARKLE_ROOT,
            PackageError,
            lipo_runner=lambda argv: run(argv, timeout=120),
        )
        command = [sys.executable, root / "scripts/collect-third-party-licenses.py", "--target", TARGET]
        if args.distribution:
            command.append("--require-complete")
        run(command + [resources / "licenses"], cwd=root, timeout=600)
        # Before icon/signature work, validate the actual notices and staged
        # executable. Signing status below records the package's intended mode;
        # this temporary manifest is never published as completed output.
        identity.create_manifest(binary=final_binary, licenses=resources / "licenses", root=root,
                                 target=TARGET, profile=profile, revision=revision, version=version,
                                 expected_build=build_number,
                                 expected_sha256=input_hash, distribution=args.distribution, signing="ad-hoc")
        icon_source = root / "assets/AppIcon.icon"
        tree_digest(icon_source, allow_sparkle_symlinks=False)
        identity.regular(icon_source / "icon.json", identity.MAX_JSON)
        icon_dir = stage / "icon"
        icon_dir.mkdir(mode=0o700)
        run(["xcrun", "actool", icon_source, "--compile", icon_dir, "--platform", "macosx",
             "--minimum-deployment-target", MIN_MACOS_VERSION, "--app-icon", "AppIcon",
             "--output-partial-info-plist", icon_dir / "icon-info.plist",
             "--output-format", "human-readable-text", "--warnings", "--notices"])
        generated = load_plist(icon_dir / "icon-info.plist")
        # Do not let generated tool output override executable, identity/version,
        # document handlers or runtime permissions.
        icon_keys = {"CFBundleIconFile", "CFBundleIconName"}
        if set(generated) - icon_keys:
            raise PackageError("actool emitted unexpected bundle metadata; review it before packaging")
        if generated.get("CFBundleIconName") != "AppIcon" or generated.get("CFBundleIconFile") not in ("AppIcon", "AppIcon.icns"):
            raise PackageError("actool did not produce the expected AppIcon names")
        for name in ("AppIcon.icns", "Assets.car"):
            identity.regular(icon_dir / name, identity.MAX_BINARY)
            shutil.copyfile(icon_dir / name, resources / name)
            (resources / name).chmod(0o644)
        tools["icon_catalog"] = inspect_catalog(resources / "Assets.car")
        info = dict(
            CFBundleName="GitTurtle",
            CFBundleDisplayName="GitTurtle",
            CFBundleExecutable="gitturtle",
            CFBundleIdentifier=identity.APP_ID,
            CFBundlePackageType="APPL",
            CFBundleShortVersionString=version,
            CFBundleVersion=str(build_number),
            LSApplicationCategoryType="public.app-category.developer-tools",
            CFBundleDocumentTypes=[
                dict(
                    CFBundleTypeName="Folder",
                    CFBundleTypeRole="Viewer",
                    LSHandlerRank="Alternate",
                    LSItemContentTypes=["public.folder"],
                ),
            ],
            CFBundleURLTypes=[
                dict(
                    CFBundleURLName=identity.APP_ID,
                    CFBundleTypeRole="Viewer",
                    CFBundleURLSchemes=["gitturtle"],
                ),
            ],
            NSPrincipalClass="NSApplication",
            NSHighResolutionCapable=True,
            NSSupportsAutomaticGraphicsSwitching=True,
            SUPublicEDKey=public_ed_key,
            **macos_bundle.REQUIRED_UPDATER_PLIST_VALUES,
            **generated,
        )
        (app / "Contents/Info.plist").write_bytes(plistlib.dumps(info))
        normalize_bundle_modes(app, require_sparkle=True)
        verify_bundle(app, version, build_number=build_number, public_ed_key=public_ed_key, require_sparkle=True)
        verify_bundle_modes(app, require_sparkle=True)
        run(["plutil", "-lint", app / "Contents/Info.plist"])
        # Explicit inside-out ad-hoc signing for embedded Sparkle 2.10.1 (never `--deep`).
        for _step, rel, expected_id, explicit_id in macos_bundle.INSIDE_OUT_SIGNING_PLAN:
            target_path = app if rel == "." else app / rel
            sign_cmd = ["codesign", "--force", "--sign", "-"]
            if explicit_id:
                sign_cmd.extend(["--identifier", expected_id])
            sign_cmd.append(target_path)
            run(sign_cmd)
        normalize_bundle_modes(app, require_sparkle=True)
        run(["codesign", "--verify", "--deep", "--strict", app])
        for _step, rel, _expected_id, _explicit_id in macos_bundle.INSIDE_OUT_SIGNING_PLAN[:-1]:
            run(["codesign", "--verify", "--strict", app / rel])
        signature = run(["codesign", "--display", "--verbose=4", app])
        if not re.search(r"^Signature=adhoc$", signature, re.MULTILINE):
            raise PackageError("Final bundle does not report an ad-hoc signature")
        verify_bundle(app, version, build_number=build_number, public_ed_key=public_ed_key, require_sparkle=True)
        verify_bundle_modes(app, require_sparkle=True)
        manifest = identity.create_manifest(binary=final_binary, licenses=resources / "licenses", root=root,
                                            target=TARGET, profile=profile, revision=revision, version=version,
                                            expected_build=build_number,
                                            input_sha256=input_hash, distribution=args.distribution,
                                            signing="ad-hoc", built=not args.no_build)
        if manifest["compiled_identity"] != compiled:
            raise PackageError("Compiled identity changed after bundle signing")
        manifest["macos_package"] = dict(minimum_deployment_target=MIN_MACOS_VERSION,
                                          build_number=build_number,
                                          rpath=macos_bundle.EXPECTED_RPATH,
                                          sparkle=sparkle_meta,
                                          sparkle_public_ed_key=public_ed_key,
                                          toolchain=tools,
                                          signature="\n".join(line for line in signature.splitlines() if line.startswith(("Identifier=", "Format=", "CodeDirectory ", "Signature=", "CDHash=", "TeamIdentifier="))),
                                          notarization="not-performed",
                                          icon_sha256={name: identity.digest(resources / name) for name in ("Assets.car", "AppIcon.icns")})
        package_info = stage / "build-info.json"
        write_json(package_info, manifest)
        outputs = {bundle: app, sidecar: package_info}
        if archive_dir is not None:
            archive_stage = Path(tempfile.mkdtemp(prefix=".gitturtle-archive-", dir=archive_dir))
            archive_root = archive_stage / "payload"
            archive_root.mkdir(mode=0o700)
            run(["ditto", *DITTO_NO_METADATA, app, archive_root / "GitTurtle.app"])
            verify_bundle_modes(archive_root / "GitTurtle.app", require_sparkle=True)
            archived_info = archive_root / "build-info.json"
            shutil.copyfile(package_info, archived_info)
            _chmod_nofollow(archived_info, 0o644)
            zipped = archive_stage / archive_paths[0].name
            run(["ditto", "-c", "-k", *DITTO_NO_METADATA, archive_root, zipped])
            inspect_zip(zipped, require_sparkle=True)
            extracted = archive_stage / "extracted"
            extracted.mkdir(mode=0o700)
            run(["ditto", "-x", "-k", zipped, extracted])
            extracted_app = extracted / "GitTurtle.app"
            verify_bundle(extracted_app, version, build_number=build_number, public_ed_key=public_ed_key, require_sparkle=True)
            verify_bundle_modes(extracted_app, require_sparkle=True)
            if stat.S_IMODE((extracted / "build-info.json").lstat().st_mode) != 0o644:
                raise PackageError("Extracted build-info.json does not have mode 0644")
            if tree_digest(extracted_app) != tree_digest(app) or identity.digest(extracted / "build-info.json") != identity.digest(package_info):
                raise PackageError("Extracted archive differs from the verified bundle")
            identity.validate_manifest(identity.read_json(extracted / "build-info.json"),
                                       extracted_app / "Contents/MacOS/gitturtle", extracted_app / "Contents/Resources/licenses")
            run(["codesign", "--verify", "--deep", "--strict", extracted_app])
            checksum = archive_stage / archive_paths[1].name
            checksum.write_text(f"{identity.digest(zipped)}  {zipped.name}\n")
            archive_info = archive_stage / archive_paths[2].name
            write_json(archive_info, identity.archive_manifest(zipped, package_info))
            outputs.update(zip(archive_paths, (zipped, checksum, archive_info)))
            if dmg_paths:
                dmg_python = Path(os.path.abspath(args.dmg_python)) if getattr(args, "dmg_python", None) else Path(sys.executable)
                dmg_bg = Path(os.path.abspath(args.dmg_background)) if getattr(args, "dmg_background", None) else Path(os.path.abspath(root / "assets/dmg/background.tiff"))
                staged_dmg = archive_stage / dmg_paths[0].name
                run(
                    [dmg_python, "-E", "-s", root / "scripts/release/build-dmg.py", "build",
                     "--app", app, "--output", staged_dmg, "--background", dmg_bg,
                     "--volume-name", "GitTurtle", "--format", "ULFO"],
                    cwd=root,
                    timeout=300,
                    terminate_grace=10.0,
                )
                run(["codesign", "--force", "--sign", "-", "--identifier", f"{identity.APP_ID}.dmg", staged_dmg])
                run(["codesign", "--verify", "--verbose=2", staged_dmg])
                dmg_checksum = archive_stage / dmg_paths[1].name
                dmg_checksum.write_text(f"{identity.digest(staged_dmg)}  {staged_dmg.name}\n")
                dmg_info = archive_stage / dmg_paths[2].name
                write_json(dmg_info, identity.archive_manifest(staged_dmg, package_info))
                outputs.update(zip(dmg_paths, (staged_dmg, dmg_checksum, dmg_info)))
        publish(outputs, old, stage)
        for completed_stage in (stage, archive_stage):
            if completed_stage:
                try:
                    shutil.rmtree(completed_stage)
                except OSError as error:
                    print(f"Verified output was published; staging cleanup needs attention at {completed_stage}: {error}", file=sys.stderr)
        return outputs
    except BaseException as error:
        if stage and stage.exists():
            (stage / "failure.txt").write_text(f"Incomplete package; not verified output.\n{type(error).__name__}: {error}\n")
            print(f"Failed-package diagnostics retained at {stage}", file=sys.stderr)
        if archive_stage and archive_stage.exists():
            print(f"Incomplete archive retained at {archive_stage}", file=sys.stderr)
        raise
    finally:
        lock.rmdir()


def parser():
    result = argparse.ArgumentParser(description=__doc__)
    result.add_argument("--debug", action="store_true")
    result.add_argument("--no-build", action="store_true")
    result.add_argument("--binary", type=Path, help="Trusted executable to reuse; requires --no-build")
    result.add_argument("--expected-revision")
    result.add_argument("--expected-version")
    result.add_argument("--build-number", type=int, help="Expected monotonic positive integer CFBundleVersion")
    result.add_argument("--expected-sha256", help="SHA-256 of the executable before ad-hoc signing")
    result.add_argument("--sparkle-archive", type=Path, help="Local pinned Sparkle-2.10.1.tar.xz (verified by SHA-256)")
    result.add_argument("--sparkle-cache", type=Path, help="Cache directory for pinned Sparkle-2.10.1.tar.xz")
    result.add_argument("--sparkle-public-key", help="Override SUPublicEDKey base64 Ed25519 public key (rehearsals)")
    result.add_argument("--offline", action="store_true", help="Refuse network download when pinned Sparkle archive is absent")
    result.add_argument("--distribution", action="store_true", help="Require clean release identity and complete notices; still ad-hoc")
    result.add_argument("--archive-dir", type=Path, help="New versioned ZIP and checksum/manifest outputs")
    result.add_argument("--dmg", action="store_true", help="Also build a local ad-hoc ULFO .dmg preview alongside the ZIP (requires --archive-dir)")
    result.add_argument("--dmg-python", type=Path, help="Python executable with pinned ds-store and mac-alias for --dmg")
    result.add_argument("--dmg-background", type=Path, help="Combined 1x+2x Retina TIFF background for --dmg")
    result.add_argument("bundle", nargs="?", type=Path)
    return result


def interrupted(_signal, _frame):
    raise KeyboardInterrupt


def main():
    arguments = parser()
    args = arguments.parse_args()
    os.umask(0o077)
    if platform.system() != "Darwin" or platform.machine() != "arm64":
        arguments.exit(1, "macOS packages require an Apple Silicon macOS host; Intel/universal output is unsupported.\n")
    signal.signal(signal.SIGTERM, interrupted)
    try:
        outputs = package(args, Path(__file__).resolve().parent.parent)
    except (OSError, ValueError, KeyError, TypeError, subprocess.SubprocessError) as error:
        arguments.exit(1, f"macOS packaging failed: {error}\n")
    except KeyboardInterrupt:
        arguments.exit(130, "macOS packaging interrupted; inspect any retained staging diagnostics.\n")
    print("Prepared local ad-hoc package (not notarized):")
    for output in outputs:
        print(output)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
