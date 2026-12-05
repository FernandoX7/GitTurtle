#!/usr/bin/env python3
"""Build and verify GitTurtle's headless custom-window macOS `.dmg` installer.

Zero AppleScript and zero live Finder session are used: the `.DS_Store`
icon-view layout (`bwsp`, `icvp`, `icvl`, `vSrn`, `Iloc`) and background-image
alias are written programmatically with hash-pinned pure-Python `ds-store` and
`mac-alias` wheels (see `scripts/release/requirements-dmg.txt`) while copying
`GitTurtle.app` with `ditto --norsrc --noextattr --noqtn --noacl` and enforcing
strict `0755`/`0644` permissions even under `umask 077`.

Mounted images are always detached inside signal-guarded `finally` blocks on
error, `SIGINT`, or `SIGTERM`.
"""
from __future__ import annotations

import argparse
from contextlib import contextmanager
import ctypes
import hashlib
import os
from pathlib import Path
import plistlib
import re
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[2]
DEFAULT_BACKGROUND = ROOT / "assets/dmg/background.tiff"
VOLUME_NAME = "GitTurtle"
DEFAULT_FORMAT = "ULFO"
SUPPORTED_FORMATS = ("ULFO", "UDZO")
DITTO_NO_METADATA = ("--norsrc", "--noextattr", "--noqtn", "--noacl")
MAX_BACKGROUND_BYTES = 4 * 1024 * 1024
MAX_DS_STORE_BYTES = 8 * 1024 * 1024
MAX_VOLUME_ICON_BYTES = 16 * 1024 * 1024
MAX_DMG_BYTES = 1024**3
MAX_BUNDLE_ENTRIES = 30000
TIFF_MAGIC = (b"II*\x00", b"MM\x00*")
DISK_DEV_RE = re.compile(r"/dev/disk[0-9]+(?:s[0-9]+)*")

# Finder window geometry (logical points). Keep aligned with render-dmg-background.py.
# WindowBounds includes Finder's ~28 pt standard titlebar when toolbar/statusbar are hidden.
WINDOW_ORIGIN = (200, 140)
CANVAS_WIDTH = 660
CANVAS_HEIGHT = 400
TITLEBAR_HEIGHT = 28
WINDOW_WIDTH = CANVAS_WIDTH
WINDOW_HEIGHT = CANVAS_HEIGHT + TITLEBAR_HEIGHT
ICON_SIZE = 128
TEXT_SIZE = 13
ICON_LOCATIONS = {
    "GitTurtle.app": (180, 166),
    "Applications": (480, 166),
}
# Matches GitTurtle Braden (`Daylight`) canvas `#F4F6FA` so resized window edges blend cleanly.
BACKGROUND_RGB = (0xF4 / 255.0, 0xF6 / 255.0, 0xFA / 255.0)

# Only these hidden metadata names may appear at a mounted HFS+ DMG root.
ALLOWED_HIDDEN_ROOT = frozenset({
    ".background",
    ".DS_Store",
    ".VolumeIcon.icns",
    ".fseventsd",
    ".Trashes",
    ".HFS+ Private Directory Data\r",
    "\x00\x00\x00\x00HFS+ Private Data",
})
REQUIRED_HIDDEN_ROOT = frozenset({".background", ".DS_Store", ".VolumeIcon.icns"})
VISIBLE_ROOT = frozenset({"GitTurtle.app", "Applications"})


class DmgError(ValueError):
    """Raised when DMG creation, validation, or cleanup cannot satisfy invariants."""


class DmgCancelled(DmgError):
    """Raised on SIGINT/SIGTERM so signal-guarded cleanup executes deterministically."""


FORBIDDEN_APP_XATTRS = frozenset({
    "com.apple.FinderInfo",
    "com.apple.ResourceFork",
    "com.apple.quarantine",
})


def _list_xattrs_nofollow(path: Path) -> set[str]:
    """Return extended attribute names on `path` without following symlinks."""
    if hasattr(os, "listxattr"):
        try:
            return set(os.listxattr(path, follow_symlinks=False))
        except OSError:
            return set()
    if sys.platform == "darwin":
        try:
            libc = ctypes.CDLL(None)
            libc.listxattr.argtypes = (ctypes.c_char_p, ctypes.c_char_p, ctypes.c_size_t, ctypes.c_int)
            libc.listxattr.restype = ctypes.c_ssize_t
            raw_path = os.fsencode(path)
            size = libc.listxattr(raw_path, None, 0, 1)  # XATTR_NOFOLLOW = 1
            if size <= 0 or size > 65536:
                return set()
            buf = ctypes.create_string_buffer(size)
            got = libc.listxattr(raw_path, buf, size, 1)
            if got <= 0:
                return set()
            return {name.decode("utf-8", errors="replace") for name in buf.raw[:got].split(b"\x00") if name}
        except OSError:
            return set()
    return set()


def _chmod_nofollow(path: Path, mode: int) -> None:
    if os.chmod in os.supports_follow_symlinks:
        os.chmod(path, mode, follow_symlinks=False)
    else:
        os.chmod(path, mode)


def file_sha256(path: Path) -> str:
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def no_symlink_components(path: Path) -> None:
    for component in (path, *path.parents):
        if component.is_symlink():
            raise DmgError(f"Symlinked path component is unsupported: {component.name}")


def validate_background_tiff(path: Path) -> None:
    """Require a bounded regular TIFF file with no symlink path components."""
    if not path.is_absolute():
        raise DmgError("Background TIFF path must be absolute")
    no_symlink_components(path)
    info = path.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size == 0 or info.st_size > MAX_BACKGROUND_BYTES:
        raise DmgError("Background TIFF must be a non-empty bounded regular file")
    with path.open("rb") as stream:
        magic = stream.read(4)
    if magic not in TIFF_MAGIC:
        raise DmgError("Background file is not a valid TIFF image")


DEVELOPER_DIR_RE = re.compile(r"/Applications/Xcode[^/\x00\r\n]*\.app/Contents/Developer")


def _safe_developer_dir() -> str | None:
    value = os.environ.get("DEVELOPER_DIR", "")
    if not DEVELOPER_DIR_RE.fullmatch(value):
        return None
    candidate = Path(value)
    if any(part.is_symlink() for part in (candidate, *candidate.parents)) or not candidate.is_dir():
        return None
    return value


def default_runner(argv: list[str], *, timeout: int = 300) -> tuple[int, bytes, bytes]:
    """Run a subprocess with fixed narrow PATH, stdin closed, and stdout separate from stderr."""
    env = {"PATH": "/usr/bin:/bin:/usr/sbin:/sbin", "LANG": "C", "LC_ALL": "C"}
    dev_dir = _safe_developer_dir()
    if dev_dir is not None:
        env["DEVELOPER_DIR"] = dev_dir
    proc = subprocess.Popen(
        [str(item) for item in argv],
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=env,
        start_new_session=True,
    )
    try:
        stdout, stderr = proc.communicate(timeout=timeout)
        return proc.returncode, stdout, stderr
    except subprocess.TimeoutExpired:
        raise DmgError(f"{Path(argv[0]).name} timed out after {timeout}s") from None
    finally:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            pass


def _run_checked(runner, argv: list[str], *, label: str, timeout: int = 300) -> bytes:
    code, stdout, stderr = runner(argv, timeout=timeout)
    if code != 0:
        detail = (stderr or stdout).decode("utf-8", errors="replace").strip()
        if len(detail) > 2048:
            detail = detail[:1000] + " ... " + detail[-1000:]
        raise DmgError(f"{label} failed (exit {code}): {detail}")
    return stdout


def _parse_attach_plist(raw: bytes) -> str | None:
    try:
        parsed = plistlib.loads(raw)
    except (ValueError, plistlib.InvalidFileException):
        return None
    if not isinstance(parsed, dict):
        return None
    for entity in parsed.get("system-entities", ()):
        if isinstance(entity, dict) and isinstance(entity.get("dev-entry"), str):
            dev = entity["dev-entry"]
            if DISK_DEV_RE.fullmatch(dev):
                return dev
    return None


def _detach_target(runner, target: str, *, retries: int = 4) -> None:
    """Detach a mounted disk image with bounded retries (<= ~2.5s total sleep) and `-force`."""
    delay = 0.25
    last_code = 0
    for attempt in range(retries):
        code, _out, _err = runner(["/usr/bin/hdiutil", "detach", target, "-quiet"], timeout=15)
        if code == 0:
            return
        last_code = code
        if attempt + 1 < retries:
            time.sleep(delay)
            delay = min(delay * 2.0, 1.0)
    code, _out, _err = runner(["/usr/bin/hdiutil", "detach", "-force", target, "-quiet"], timeout=15)
    if code != 0:
        raise DmgError(f"Unable to detach disk image cleanly (exit {last_code}, force exit {code})")


@contextmanager
def attached_dmg(image: Path, mountpoint: Path, *, readwrite: bool, runner=default_runner):
    """Attach `image` at private `mountpoint` and guarantee detach on any exit or signal."""
    mountpoint.mkdir(mode=0o700, exist_ok=False)
    mode_flag = "-readwrite" if readwrite else "-readonly"
    argv = [
        "/usr/bin/hdiutil", "attach",
        mode_flag, "-nobrowse", "-noautoopen", "-plist",
        "-mountpoint", str(mountpoint),
    ]
    if readwrite:
        argv.append("-noverify")
    argv.append(str(image))
    attached = False
    target = str(mountpoint)
    try:
        stdout = _run_checked(runner, argv, label="hdiutil-attach", timeout=120)
        device = _parse_attach_plist(stdout)
        target = device or str(mountpoint)
        attached = True
        yield mountpoint, target
    finally:
        if attached or os.path.ismount(mountpoint):
            previous = {sig: signal.signal(sig, signal.SIG_IGN) for sig in (signal.SIGINT, signal.SIGTERM)}
            try:
                if readwrite and attached:
                    # Best-effort short flush before unmount; failures still proceed to detach.
                    try:
                        runner(["/bin/sync"], timeout=4)
                    except DmgError:
                        pass
                _detach_target(runner, target)
            finally:
                for sig, handler in previous.items():
                    signal.signal(sig, handler)


def app_snapshot(app: Path) -> dict[str, tuple[str, int]]:
    """Capture regular/dir relative paths, SHA-256 digests, and exact POSIX modes."""
    root_info = app.lstat()
    if not stat.S_ISDIR(root_info.st_mode):
        raise DmgError("Expected a regular GitTurtle.app directory")
    result: dict[str, tuple[str, int]] = {".": ("dir", stat.S_IMODE(root_info.st_mode))}
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            path = Path(directory) / name
            info = path.lstat()
            count += 1
            if count > MAX_BUNDLE_ENTRIES:
                raise DmgError("Bundle exceeds entry limit")
            if name.startswith("._") or name == "__MACOSX":
                raise DmgError(f"Bundle contains AppleDouble entry: {name}")
            rel = path.relative_to(app).as_posix()
            mode = stat.S_IMODE(info.st_mode)
            if stat.S_ISDIR(info.st_mode):
                result[rel] = ("dir", mode)
            elif stat.S_ISREG(info.st_mode):
                result[rel] = (file_sha256(path), mode)
            else:
                raise DmgError(f"Bundle contains forbidden link or special file: {rel}")
    return result


def normalize_app_modes(app: Path) -> None:
    """Ensure 0755 on dirs + Contents/MacOS/gitturtle and 0644 on all other regular files."""
    executable = app / "Contents/MacOS/gitturtle"
    _chmod_nofollow(app, 0o755)
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            path = Path(directory) / name
            info = path.lstat()
            count += 1
            if count > MAX_BUNDLE_ENTRIES:
                raise DmgError("Bundle exceeds entry limit")
            if stat.S_ISDIR(info.st_mode):
                _chmod_nofollow(path, 0o755)
            elif stat.S_ISREG(info.st_mode):
                if info.st_mode & 0o7000:
                    raise DmgError("Unexpected special mode bits on bundle file")
                if path == executable:
                    if not (info.st_mode & 0o111):
                        raise DmgError("Main executable is not executable")
                    _chmod_nofollow(path, 0o755)
                else:
                    if info.st_mode & 0o111:
                        raise DmgError(f"Unexpected executable bundle file: {path.relative_to(app).as_posix()}")
                    _chmod_nofollow(path, 0o644)
            else:
                raise DmgError("Bundle contains forbidden link or special file")


def verify_app_modes(app: Path) -> None:
    """Require strict 0755/0644 modes across a staged or mounted GitTurtle.app."""
    root_info = app.lstat()
    if not stat.S_ISDIR(root_info.st_mode) or stat.S_IMODE(root_info.st_mode) != 0o755:
        raise DmgError("GitTurtle.app directory does not have mode 0755")
    executable = app / "Contents/MacOS/gitturtle"
    count = 0
    for directory, folders, files in os.walk(app, followlinks=False):
        folders.sort()
        for name in sorted(folders + files):
            path = Path(directory) / name
            info = path.lstat()
            count += 1
            if count > MAX_BUNDLE_ENTRIES:
                raise DmgError("Bundle exceeds entry limit")
            mode = stat.S_IMODE(info.st_mode)
            if stat.S_ISDIR(info.st_mode):
                if mode != 0o755:
                    raise DmgError(f"Bundle directory has unexpected mode {oct(mode)}")
            elif stat.S_ISREG(info.st_mode):
                expected = 0o755 if path == executable else 0o644
                if mode != expected:
                    raise DmgError(f"Bundle file has unexpected mode {oct(mode)}")
            else:
                raise DmgError("Bundle contains forbidden link or special file")


def verify_mounted_layout(
    mountpoint: Path,
    *,
    expected_app: dict[str, tuple[str, int]] | None = None,
    expected_background_sha256: str | None = None,
    expected_volume_icon_sha256: str | None = None,
) -> dict[str, tuple[str, int]]:
    """Inspect a mounted DMG root strictly: allow only GitTurtle.app, Applications -> /Applications, and hidden metadata."""
    entries = {entry.name: entry for entry in mountpoint.iterdir()}
    visible = {name for name in entries if not name.startswith(".") and not name.startswith("\x00")}
    hidden = set(entries) - visible
    if visible != VISIBLE_ROOT:
        raise DmgError(f"Unexpected visible DMG root entries: {sorted(visible)}")
    unexpected_hidden = hidden - ALLOWED_HIDDEN_ROOT
    if unexpected_hidden:
        raise DmgError(f"Unexpected hidden DMG root entries: {sorted(unexpected_hidden)}")
    missing_hidden = REQUIRED_HIDDEN_ROOT - hidden
    if missing_hidden:
        raise DmgError(f"Missing required DMG metadata entries: {sorted(missing_hidden)}")
    if any(name.startswith("._") or name == "__MACOSX" for name in entries):
        raise DmgError("DMG root contains AppleDouble sidecar entry")

    # Never permit symlinks on any optional HFS+ system/hidden entry either.
    for hidden_name in hidden:
        h_info = entries[hidden_name].lstat()
        if stat.S_ISLNK(h_info.st_mode) or not (stat.S_ISDIR(h_info.st_mode) or stat.S_ISREG(h_info.st_mode)):
            raise DmgError(f"Hidden DMG root entry is a link or special file: {hidden_name!r}")

    apps_link = mountpoint / "Applications"
    apps_info = apps_link.lstat()
    if not stat.S_ISLNK(apps_info.st_mode):
        raise DmgError("Applications entry in DMG must be a symlink")
    target = os.readlink(apps_link)
    if target != "/Applications":
        raise DmgError(f"Applications symlink points to disallowed target: {target!r}")

    bg_dir = mountpoint / ".background"
    bg_dir_info = bg_dir.lstat()
    if not stat.S_ISDIR(bg_dir_info.st_mode) or stat.S_IMODE(bg_dir_info.st_mode) != 0o755:
        raise DmgError(".background in DMG must be a 0755 directory")
    bg_children = sorted(p.name for p in bg_dir.iterdir())
    if bg_children != ["background.tiff"]:
        raise DmgError(f"Unexpected .background entries in DMG: {bg_children}")
    bg_file = bg_dir / "background.tiff"
    bg_info = bg_file.lstat()
    if (not stat.S_ISREG(bg_info.st_mode) or stat.S_IMODE(bg_info.st_mode) != 0o644
            or bg_info.st_size == 0 or bg_info.st_size > MAX_BACKGROUND_BYTES):
        raise DmgError("DMG background TIFF is missing, non-regular, has unexpected mode, or is oversized")
    with bg_file.open("rb") as stream:
        if stream.read(4) not in TIFF_MAGIC:
            raise DmgError("DMG background file is not a valid TIFF image")
    if expected_background_sha256 is not None and file_sha256(bg_file) != expected_background_sha256:
        raise DmgError("DMG background TIFF digest mismatch")

    ds_store_file = mountpoint / ".DS_Store"
    ds_info = ds_store_file.lstat()
    if (not stat.S_ISREG(ds_info.st_mode) or stat.S_IMODE(ds_info.st_mode) != 0o644
            or ds_info.st_size == 0 or ds_info.st_size > MAX_DS_STORE_BYTES):
        raise DmgError("DMG .DS_Store is missing, non-regular, has unexpected mode, or is oversized")

    vol_icon = mountpoint / ".VolumeIcon.icns"
    vol_info = vol_icon.lstat()
    if (not stat.S_ISREG(vol_info.st_mode) or stat.S_IMODE(vol_info.st_mode) != 0o644
            or vol_info.st_size == 0 or vol_info.st_size > MAX_VOLUME_ICON_BYTES):
        raise DmgError("DMG .VolumeIcon.icns is missing, non-regular, has unexpected mode, or is oversized")

    app = mountpoint / "GitTurtle.app"
    # Apple QA1940: FinderInfo / ResourceFork detritus on a signed .app breaks
    # `codesign --verify --deep --strict` and Apple notarization (e.g. SetFile -a E).
    # Note: macOS kernel `com.apple.provenance` is expected and permitted by codesign.
    forbidden_xattrs = _list_xattrs_nofollow(app) & FORBIDDEN_APP_XATTRS
    if forbidden_xattrs:
        raise DmgError(f"Mounted GitTurtle.app carries disallowed xattrs: {sorted(forbidden_xattrs)}")
    mounted_snapshot = app_snapshot(app)
    verify_app_modes(app)
    app_icon = app / "Contents/Resources/AppIcon.icns"
    if expected_volume_icon_sha256 is not None:
        if file_sha256(vol_icon) != expected_volume_icon_sha256:
            raise DmgError("DMG .VolumeIcon.icns digest mismatch")
    elif app_icon.is_file() and file_sha256(vol_icon) != file_sha256(app_icon):
        raise DmgError("DMG .VolumeIcon.icns does not match bundled AppIcon.icns")

    if expected_app is not None and mounted_snapshot != expected_app:
        raise DmgError("Mounted GitTurtle.app differs from verified staged bundle")
    return mounted_snapshot


def _estimate_rw_bytes(app: Path, background: Path) -> int:
    total = 0
    for directory, _folders, files in os.walk(app, followlinks=False):
        for name in files:
            size = (Path(directory) / name).lstat().st_size
            total += (size + 4095) & ~4095
    total += (background.lstat().st_size + 4095) & ~4095
    # Generous headroom for HFS+ catalog, journal, .VolumeIcon.icns, .DS_Store, and resize.
    return max(64 * 1024 * 1024, total + 48 * 1024 * 1024)


def _write_ds_store(mountpoint: Path, background_in_image: Path) -> None:
    try:
        from ds_store import DSStore
        from mac_alias import Alias
    except ImportError as error:
        raise DmgError(
            "Missing pinned ds-store/mac-alias packages; install scripts/release/requirements-dmg.txt"
        ) from error

    alias = Alias.for_file(str(background_in_image))
    # Replace private staging mountpoint with canonical /Volumes/<name> so no
    # host temporary directory leaks into the shipped .DS_Store alias record.
    vol_name = alias.volume.name
    if isinstance(alias.volume.posix_path, bytes):
        name_bytes = vol_name if isinstance(vol_name, bytes) else vol_name.encode("utf-8")
        alias.volume.posix_path = b"/Volumes/" + name_bytes
    else:
        name_str = vol_name.decode("utf-8") if isinstance(vol_name, bytes) else vol_name
        alias.volume.posix_path = f"/Volumes/{name_str}"
    bounds = f"{{{{{WINDOW_ORIGIN[0]}, {WINDOW_ORIGIN[1]}}}, {{{WINDOW_WIDTH}, {WINDOW_HEIGHT}}}}}"
    bwsp = {
        "ShowStatusBar": False,
        "WindowBounds": bounds,
        "ContainerShowSidebar": False,
        "PreviewPaneVisibility": False,
        "SidebarWidth": 0,
        "ShowTabView": False,
        "ShowToolbar": False,
        "ShowPathbar": False,
        "ShowSidebar": False,
    }
    icvp = {
        "viewOptionsVersion": 1,
        "backgroundType": 2,
        "backgroundColorRed": BACKGROUND_RGB[0],
        "backgroundColorGreen": BACKGROUND_RGB[1],
        "backgroundColorBlue": BACKGROUND_RGB[2],
        "backgroundImageAlias": alias.to_bytes(),
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "gridSpacing": 100.0,
        "arrangeBy": "none",
        "showIconPreview": True,
        "showItemInfo": False,
        "labelOnBottom": True,
        "textSize": float(TEXT_SIZE),
        "iconSize": float(ICON_SIZE),
        "scrollPositionX": 0.0,
        "scrollPositionY": 0.0,
    }
    ds_path = mountpoint / ".DS_Store"
    with DSStore.open(str(ds_path), "w+") as store:
        store["."]["vSrn"] = ("long", 1)
        store["."]["bwsp"] = bwsp
        store["."]["icvp"] = icvp
        store["."]["icvl"] = (b"type", b"icnv")
        for name, coords in ICON_LOCATIONS.items():
            store[name]["Iloc"] = coords
    _chmod_nofollow(ds_path, 0o644)


def build_dmg(
    app: Path,
    output: Path,
    *,
    background: Path = DEFAULT_BACKGROUND,
    volume_name: str = VOLUME_NAME,
    image_format: str = DEFAULT_FORMAT,
    runner=default_runner,
    ds_store_writer=_write_ds_store,
    verify: bool = True,
) -> dict:
    """Create a read-only custom-window macOS `.dmg` containing `app` and `/Applications` symlink."""
    if image_format not in SUPPORTED_FORMATS:
        raise DmgError(f"Unsupported DMG format: {image_format}")
    if not app.is_absolute() or not output.is_absolute():
        raise DmgError("Input app and output DMG paths must be absolute")
    no_symlink_components(app)
    no_symlink_components(output.parent)
    if app.suffix != ".app" or not app.is_dir():
        raise DmgError("Input app must be an existing .app directory")
    if os.path.lexists(output):
        raise DmgError("Output DMG already exists; refusing to overwrite")
    if output.suffix != ".dmg":
        raise DmgError("Output path must end in .dmg")
    if not volume_name or "/" in volume_name or "\x00" in volume_name:
        raise DmgError("Invalid DMG volume name")

    validate_background_tiff(background)
    expected_bg_sha = file_sha256(background)
    icon_src = app / "Contents/Resources/AppIcon.icns"
    icon_info = icon_src.lstat()
    if not stat.S_ISREG(icon_info.st_mode) or icon_info.st_size == 0:
        raise DmgError("Input app is missing compiled Contents/Resources/AppIcon.icns")
    expected_icon_sha = file_sha256(icon_src)
    verify_app_modes(app)
    expected_snapshot = app_snapshot(app)

    rw_bytes = _estimate_rw_bytes(app, background)
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix="gt-dmg-work-") as tmp_str:
        # Resolve macOS /var -> /private/var and /tmp -> /private/tmp on our own fresh temp root.
        tmp = Path(tmp_str).resolve(strict=True)
        rw_dmg = tmp / "staging.rw.dmg"
        rw_mount = tmp / "rw-mount"
        converted = tmp / "converted.dmg"
        _run_checked(
            runner,
            [
                "/usr/bin/hdiutil", "create",
                "-size", str(rw_bytes),
                "-fs", "HFS+",
                "-fsargs", "-c c=64,a=16,e=16",
                "-volname", volume_name,
                "-type", "UDIF",
                "-ov",
                str(rw_dmg),
            ],
            label="hdiutil-create",
            timeout=180,
        )
        with attached_dmg(rw_dmg, rw_mount, readwrite=True, runner=runner) as (mnt, _dev):
            bg_dir = mnt / ".background"
            bg_dir.mkdir(mode=0o755)
            _chmod_nofollow(bg_dir, 0o755)
            bg_dest = bg_dir / "background.tiff"
            shutil.copyfile(background, bg_dest)
            _chmod_nofollow(bg_dest, 0o644)

            vol_icon = mnt / ".VolumeIcon.icns"
            shutil.copyfile(icon_src, vol_icon)
            _chmod_nofollow(vol_icon, 0o644)
            _run_checked(runner, ["/usr/bin/SetFile", "-a", "C", str(mnt)], label="setfile-volume-icon", timeout=30)

            staged_app = mnt / "GitTurtle.app"
            _run_checked(
                runner,
                ["/usr/bin/ditto", *DITTO_NO_METADATA, str(app), str(staged_app)],
                label="ditto-copy-app",
                timeout=300,
            )
            normalize_app_modes(staged_app)
            if app_snapshot(staged_app) != expected_snapshot:
                raise DmgError("Copied GitTurtle.app inside staging DMG differs from input app")

            apps_link = mnt / "Applications"
            os.symlink("/Applications", apps_link)
            if os.chmod in os.supports_follow_symlinks:
                os.chmod(apps_link, 0o755, follow_symlinks=False)

            # Mark hidden metadata invisible. Never run `SetFile -a E` on GitTurtle.app:
            # that writes `com.apple.FinderInfo` onto the signed bundle, failing strict
            # `codesign --verify --deep --strict` (Apple QA1940). Finder hides `.app`
            # bundle extensions automatically without FinderInfo xattrs.
            _run_checked(
                runner,
                ["/usr/bin/SetFile", "-a", "V", str(bg_dir), str(vol_icon)],
                label="setfile-hide-meta",
                timeout=30,
            )

            ds_store_writer(mnt, bg_dest)
            shutil.rmtree(mnt / ".Trashes", ignore_errors=True)
            _chmod_nofollow(mnt, 0o755)

        _run_checked(
            runner,
            [
                "/usr/bin/hdiutil", "convert",
                str(rw_dmg),
                "-format", image_format,
                "-o", str(converted),
            ],
            label="hdiutil-convert",
            timeout=300,
        )
        # hdiutil convert creates the exact path when it ends with .dmg.
        if not converted.is_file() or converted.lstat().st_size > MAX_DMG_BYTES:
            raise DmgError("Converted DMG is missing or exceeds size limit")

        if verify:
            verify_dmg(
                converted,
                expected_app=expected_snapshot,
                expected_background_sha256=expected_bg_sha,
                expected_volume_icon_sha256=expected_icon_sha,
                runner=runner,
            )

        partial = None
        try:
            with tempfile.NamedTemporaryFile(
                dir=output.parent,
                prefix=f".{output.name}.partial-",
                delete=False,
            ) as handle:
                partial = Path(handle.name)
                with converted.open("rb") as src:
                    shutil.copyfileobj(src, handle)
            os.link(partial, output)
            partial.unlink()
            partial = None
        finally:
            if partial is not None:
                partial.unlink(missing_ok=True)

    return {
        "name": output.name,
        "format": image_format,
        "volume_name": volume_name,
        "bytes": output.lstat().st_size,
        "sha256": file_sha256(output),
        "background_sha256": expected_bg_sha,
        "volume_icon_sha256": expected_icon_sha,
    }


def verify_dmg(
    image: Path,
    *,
    expected_app: dict[str, tuple[str, int]] | None = None,
    expected_background_sha256: str | None = None,
    expected_volume_icon_sha256: str | None = None,
    runner=default_runner,
) -> dict[str, tuple[str, int]]:
    """Attach `image` read-only at a private mountpoint, validate layout + app snapshot, and detach."""
    if not image.is_absolute():
        raise DmgError("DMG path must be absolute")
    no_symlink_components(image)
    info = image.lstat()
    if not stat.S_ISREG(info.st_mode) or info.st_size == 0 or info.st_size > MAX_DMG_BYTES:
        raise DmgError("DMG must be a non-empty bounded regular file")
    with tempfile.TemporaryDirectory(prefix="gt-dmg-verify-") as tmp_str:
        tmp = Path(tmp_str).resolve(strict=True)
        mnt = tmp / "mnt"
        with attached_dmg(image, mnt, readwrite=False, runner=runner) as (mounted, _dev):
            return verify_mounted_layout(
                mounted,
                expected_app=expected_app,
                expected_background_sha256=expected_background_sha256,
                expected_volume_icon_sha256=expected_volume_icon_sha256,
            )


@contextmanager
def cancellation_handler():
    def cancel(signum, _frame):
        raise DmgCancelled(f"Cancelled by signal {signum}")

    previous = {sig: signal.signal(sig, cancel) for sig in (signal.SIGINT, signal.SIGTERM)}
    try:
        yield
    finally:
        for sig, handler in previous.items():
            signal.signal(sig, handler)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    b = sub.add_parser("build", help="Create and verify a read-only custom-window .dmg")
    b.add_argument("--app", type=Path, required=True, help="Absolute path to GitTurtle.app")
    b.add_argument("--output", type=Path, required=True, help="Absolute path to new .dmg")
    b.add_argument("--background", type=Path, default=DEFAULT_BACKGROUND, help="Absolute path to Retina TIFF background")
    b.add_argument("--volume-name", default=VOLUME_NAME)
    b.add_argument("--format", choices=SUPPORTED_FORMATS, default=DEFAULT_FORMAT)
    b.add_argument("--no-verify", action="store_true", help="Skip post-convert mount verification")
    v = sub.add_parser("verify", help="Verify an existing .dmg layout and optional app snapshot")
    v.add_argument("--dmg", type=Path, required=True)
    v.add_argument("--expected-app", type=Path, help="Optional GitTurtle.app directory to require byte/mode parity")
    v.add_argument("--background", type=Path, help="Optional expected background TIFF file")
    args = parser.parse_args()
    os.umask(0o077)
    if sys.platform != "darwin":
        print("DMG tooling requires macOS.", file=sys.stderr)
        return 1
    try:
        with cancellation_handler():
            if args.command == "build":
                result = build_dmg(
                    args.app,
                    args.output,
                    background=args.background,
                    volume_name=args.volume_name,
                    image_format=args.format,
                    verify=not args.no_verify,
                )
                print(f"Built {result['name']} ({result['format']}, {result['bytes']} bytes, sha256 {result['sha256']})")
            else:
                if args.expected_app is not None:
                    if not args.expected_app.is_absolute():
                        raise DmgError("Expected app path must be absolute")
                    no_symlink_components(args.expected_app)
                    expected = app_snapshot(args.expected_app)
                else:
                    expected = None
                if args.background is not None:
                    validate_background_tiff(args.background)
                    bg_sha = file_sha256(args.background)
                else:
                    bg_sha = None
                verify_dmg(args.dmg, expected_app=expected, expected_background_sha256=bg_sha)
                print(f"Verified DMG layout: {args.dmg.name}")
    except (DmgError, OSError, ValueError) as error:
        print(f"DMG operation failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
