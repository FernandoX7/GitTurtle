#!/usr/bin/env bash
set -euo pipefail

usage() {
  cat <<'EOF'
Usage: scripts/package-deb.sh --bundle <linux-bundle-dir> [--output <path.deb>]

Repackages a verified GitTurtle Linux release bundle (produced by
scripts/package-linux.sh) into a Debian/Ubuntu .deb package using dpkg-deb.
EOF
}

bundle=""
output=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    --bundle)
      [[ $# -ge 2 ]] || { echo "--bundle requires a directory path." >&2; exit 1; }
      bundle="$2"
      shift 2
      ;;
    --output)
      [[ $# -ge 2 ]] || { echo "--output requires a file path." >&2; exit 1; }
      output="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      echo "Unknown option: $1" >&2
      usage >&2
      exit 1
      ;;
  esac
done

if [[ -z "$bundle" ]]; then
  echo "Missing --bundle <linux-bundle-dir>." >&2
  usage >&2
  exit 1
fi

if ! command -v dpkg-deb >/dev/null 2>&1; then
  echo "Missing dpkg-deb. Install dpkg on Ubuntu/Debian (or dpkg on Arch) before building a .deb." >&2
  exit 1
fi

if [[ ! -d "$bundle" ]]; then
  echo "Bundle directory does not exist: $bundle" >&2
  exit 1
fi
bundle="$(cd "$bundle" && pwd)"

for required in "bin/gitturtle" "build-info.json" "README.md" "licenses/LICENSE"; do
  if [[ ! -f "$bundle/$required" || -L "$bundle/$required" ]]; then
    echo "Bundle is missing required regular file: $required" >&2
    exit 1
  fi
done

if [[ ! -d "$bundle/icons/hicolor" ]]; then
  echo "Bundle is missing icons/hicolor directory." >&2
  exit 1
fi

meta_out="$(python3 - "$bundle/build-info.json" "$bundle/bin/gitturtle" <<'PY'
import json, os, re, shutil, subprocess, sys

def read_str(obj, key, label):
    if key not in obj or obj[key] is None:
        return ""
    value = obj[key]
    if not isinstance(value, str):
        raise SystemExit(f"build-info.json {label} must be a string")
    return value.strip()

def parse_ver_tuple(ver):
    return tuple(int(part) for part in ver.split("."))

data = json.load(open(sys.argv[1], encoding="utf-8"))
if not isinstance(data, dict):
    raise SystemExit("build-info.json must be a JSON object")

top_version = read_str(data, "version", "version")
top_target = read_str(data, "target", "target")
compiled = data.get("compiled_identity")
if data.get("format") == 2 and not isinstance(compiled, dict):
    raise SystemExit("format-2 build-info.json must include compiled_identity object")
if isinstance(compiled, dict):
    compiled_version = read_str(compiled, "version", "compiled_identity.version")
    compiled_target = read_str(compiled, "target", "compiled_identity.target")
elif compiled is not None:
    raise SystemExit("build-info.json compiled_identity must be a JSON object")
else:
    compiled_version = ""
    compiled_target = ""

if top_version and compiled_version and top_version != compiled_version:
    raise SystemExit(
        f"build-info.json version mismatch: {top_version!r} != {compiled_version!r}"
    )
if top_target and compiled_target and top_target != compiled_target:
    raise SystemExit(
        f"build-info.json target mismatch: {top_target!r} != {compiled_target!r}"
    )

version = compiled_version or top_version
target = top_target or compiled_target
if not version or not target:
    raise SystemExit("build-info.json is missing version or target")
if not re.fullmatch(r"[0-9][A-Za-z0-9.+~:-]*", version):
    raise SystemExit(f"Invalid Debian package version: {version!r}")
arch_map = {
    "x86_64-unknown-linux-gnu": "amd64",
    "aarch64-unknown-linux-gnu": "arm64",
}
if target not in arch_map:
    raise SystemExit(f"Unsupported Linux target for .deb packaging: {target}")

libc_min = "2.39"
readelf = shutil.which("readelf")
if readelf:
    env = {**os.environ, "LC_ALL": "C"}
    probe = subprocess.run(
        [readelf, "-W", "-V", sys.argv[2]],
        capture_output=True,
        text=True,
        env=env,
        check=False,
    )
    if probe.returncode == 0:
        found = re.findall(r"Name:\s+GLIBC_([0-9]+(?:\.[0-9]+)+)\b", probe.stdout)
        best = max(
            (parse_ver_tuple(ver) for ver in found),
            default=parse_ver_tuple(libc_min),
        )
        if best > parse_ver_tuple(libc_min):
            libc_min = ".".join(str(part) for part in best)

print(version)
print(arch_map[target])
print(libc_min)
PY
)"
mapfile -t meta_lines <<< "$meta_out"
if [[ ${#meta_lines[@]} -ne 3 ]]; then
  echo "Failed to parse version, architecture, and libc floor from build-info.json." >&2
  exit 1
fi
version="${meta_lines[0]}"
deb_arch="${meta_lines[1]}"
libc_min="${meta_lines[2]}"
if [[ -z "$version" || -z "$deb_arch" || -z "$libc_min" ]]; then
  echo "Failed to parse version, architecture, and libc floor from build-info.json." >&2
  exit 1
fi

if [[ -z "$output" ]]; then
  output="$(dirname "$bundle")/gitturtle_${version}_${deb_arch}.deb"
fi

if [[ -e "$output" || -L "$output" ]]; then
  echo "Output already exists: $output" >&2
  exit 1
fi

out_parent="$(dirname "$output")"
mkdir -p "$out_parent"
out_parent="$(cd "$out_parent" && pwd)"
output="$out_parent/$(basename "$output")"

staging="$(mktemp -d "$out_parent/.gitturtle-deb.XXXXXX")"
trap 'rm -rf "$staging"' EXIT

pkg="$staging/pkg"
app_id="com.gitturtle.GitTurtle"
repo_root="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
metainfo_src="$repo_root/packaging/flatpak/${app_id}.metainfo.xml"
if [[ ! -f "$metainfo_src" || -L "$metainfo_src" ]]; then
  echo "Missing regular AppStream metainfo file: $metainfo_src" >&2
  exit 1
fi

# Normalize packaged directory permissions to 0755 (Debian Policy 10.9) even on
# hosts using UPG umask 0002; mktemp staging itself stays 0700.
umask 022

mkdir -p \
  "$pkg/DEBIAN" \
  "$pkg/usr/bin" \
  "$pkg/usr/share/applications" \
  "$pkg/usr/share/metainfo" \
  "$pkg/usr/share/doc/gitturtle/licenses"

install -m755 "$bundle/bin/gitturtle" "$pkg/usr/bin/gitturtle"
install -m644 "$bundle/README.md" "$pkg/usr/share/doc/gitturtle/README.md"
install -m644 "$bundle/licenses/LICENSE" "$pkg/usr/share/doc/gitturtle/copyright"
install -m644 "$metainfo_src" "$pkg/usr/share/metainfo/${app_id}.metainfo.xml"

while IFS= read -r -d '' rel; do
  rel="${rel#./}"
  dest="$pkg/usr/share/doc/gitturtle/licenses/$rel"
  mkdir -p "$(dirname "$dest")"
  install -m644 "$bundle/licenses/$rel" "$dest"
done < <(cd "$bundle/licenses" && find . -type f -print0)

for size in 16 24 32 48 64 128 256 512; do
  icon_src="$bundle/icons/hicolor/${size}x${size}/apps/${app_id}.png"
  if [[ ! -f "$icon_src" || -L "$icon_src" ]]; then
    echo "Bundle is missing regular icon file: icons/hicolor/${size}x${size}/apps/${app_id}.png" >&2
    exit 1
  fi
  mkdir -p "$pkg/usr/share/icons/hicolor/${size}x${size}/apps"
  install -m644 "$icon_src" "$pkg/usr/share/icons/hicolor/${size}x${size}/apps/${app_id}.png"
done

cat > "$pkg/usr/share/applications/${app_id}.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=GitTurtle
Comment=Browse Git history and manage local repositories
Exec=gitturtle %f
Icon=${app_id}
Terminal=false
Categories=Development;RevisionControl;
Keywords=Git;VersionControl;VCS;Repository;Commit;Diff;Branch;PR;Merge;
SingleMainWindow=true
StartupWMClass=${app_id}
EOF
chmod 644 "$pkg/usr/share/applications/${app_id}.desktop"

if command -v desktop-file-validate >/dev/null 2>&1; then
  desktop-file-validate "$pkg/usr/share/applications/${app_id}.desktop"
fi

installed_kb="$(du -sk "$pkg/usr" | awk '{print $1}')"

cat > "$pkg/DEBIAN/control" <<EOF
Package: gitturtle
Version: ${version}
Section: vcs
Priority: optional
Architecture: ${deb_arch}
Installed-Size: ${installed_kb}
Maintainer: GitTurtle Contributors <gitturtle@users.noreply.github.com>
Homepage: https://gitturtle.com
Depends: libc6 (>= ${libc_min}), libgcc-s1, libxcb1, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, libvulkan1, libegl1, git, hicolor-icon-theme
Recommends: libdav1d7, curl, mesa-vulkan-drivers, libwayland-cursor0, gnome-keyring | kwallet6 | keepassxc, xdg-desktop-portal, xdg-utils, libglib2.0-0t64 | libglib2.0-0, fontconfig, openssh-client
Suggests: git-lfs, gh
Description: Fast native Git client for history inspection and everyday Git work
 GitTurtle is a fast native Rust/GPUI Git client built for clear history
 inspection, diff review, and everyday repository work.
EOF
chmod 644 "$pkg/DEBIAN/control"

cat > "$pkg/DEBIAN/postinst" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
EOF
chmod 755 "$pkg/DEBIAN/postinst"

cat > "$pkg/DEBIAN/postrm" <<'EOF'
#!/bin/sh
set -e
if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database -q /usr/share/applications || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -q -t -f /usr/share/icons/hicolor || true
fi
EOF
chmod 755 "$pkg/DEBIAN/postrm"

staged_deb="$staging/gitturtle.deb"
dpkg-deb --build --root-owner-group "$pkg" "$staged_deb"
mv "$staged_deb" "$output"
echo "Packaged $output"
