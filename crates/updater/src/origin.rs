//! 8-tier Linux package-manager and install-origin detection matrix
//! (`docs/updater.md` Section 7.1) plus macOS bundle origin classification.

use std::path::{Component, Path, PathBuf};

use crate::error::UpdaterError;
use crate::keys::{APPLICATION_ID, GITHUB_RELEASES_URL, WEBSITE_URL};

const MAX_PACKAGE_NAME_LEN: usize = 128;
#[cfg(unix)]
const FLATPAK_MAPPED_NOBODY_UID: u32 = 65_534;
#[cfg(target_os = "linux")]
const PKG_PROBE_MAX_BYTES: usize = 4 * 1024;
#[cfg(target_os = "linux")]
const PKG_PROBE_TIMEOUT_SECS: u64 = 2;
#[cfg(target_os = "linux")]
const APT_SOURCE_MAX_FILES: usize = 64;
#[cfg(target_os = "linux")]
const APT_SOURCE_MAX_BYTES: usize = 64 * 1024;

const SYSTEM_PREFIXES: &[&[u8]] = &[
    b"/usr/", b"/opt/", b"/bin/", b"/sbin/", b"/lib/", b"/lib64/",
];

/// Classification of how the currently running GitTurtle binary was installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOrigin {
    Flatpak,
    Snap,
    Nix,
    Pacman {
        package: String,
    },
    Dpkg {
        package: String,
        apt_repo_configured: bool,
    },
    SystemReadOnly {
        reason: String,
    },
    UserLocal {
        executable: PathBuf,
    },
    CustomOrDev {
        reason: String,
    },
    MacosBundle,
    MacosDevBuild,
}

impl InstallOrigin {
    /// Returns `true` only when the current installation is eligible for in-app self-update.
    #[must_use]
    pub const fn can_self_update(&self) -> bool {
        matches!(self, Self::UserLocal { .. } | Self::MacosBundle)
    }

    /// Short plain-text label describing the install source.
    #[must_use]
    pub const fn label(&self) -> &'static str {
        match self {
            Self::Flatpak => "Flatpak",
            Self::Snap => "Snap",
            Self::Nix => "Nix",
            Self::Pacman { .. } => "Arch / pacman",
            Self::Dpkg { .. } => "Debian / Ubuntu (dpkg)",
            Self::SystemReadOnly { .. } => "System install (read-only)",
            Self::UserLocal { .. } => "User-local install",
            Self::CustomOrDev { .. } => "Custom or development build",
            Self::MacosBundle => "macOS application bundle",
            Self::MacosDevBuild => "macOS development build",
        }
    }

    /// Exact shell command to copy for package-managed updates when one applies.
    #[must_use]
    pub const fn update_command(&self) -> Option<&'static str> {
        match self {
            Self::Flatpak => Some("flatpak update com.gitturtle.GitTurtle"),
            Self::Snap => Some("snap refresh gitturtle"),
            Self::Pacman { .. } => Some("paru -Syu"),
            Self::Dpkg {
                apt_repo_configured: true,
                ..
            } => Some("sudo apt update && sudo apt upgrade"),
            Self::Nix
            | Self::Dpkg {
                apt_repo_configured: false,
                ..
            }
            | Self::SystemReadOnly { .. }
            | Self::UserLocal { .. }
            | Self::CustomOrDev { .. }
            | Self::MacosBundle
            | Self::MacosDevBuild => None,
        }
    }

    /// User-facing guidance text explaining how to update this installation.
    #[must_use]
    pub fn guidance(&self) -> String {
        match self {
            Self::Flatpak => format!(
                "Updates are managed by Flatpak. Run `flatpak update {APPLICATION_ID}` to install the latest release."
            ),
            Self::Snap => {
                "Updates are managed by Snap. Run `snap refresh gitturtle` to update.".to_owned()
            }
            Self::Nix => {
                "Updates are managed by Nix. Update your Nix profile, flake, or system configuration."
                    .to_owned()
            }
            Self::Pacman { package } => format!(
                "Installed via pacman package `{package}`. Update using your AUR helper (for example `paru -Syu` or `yay -Syu`)."
            ),
            Self::Dpkg {
                package,
                apt_repo_configured: true,
            } => format!(
                "Installed via Debian package `{package}` (GitTurtle APT repository). Run `sudo apt update && sudo apt upgrade` to install the latest release."
            ),
            Self::Dpkg {
                package,
                apt_repo_configured: false,
            } => format!(
                "Installed via Debian package `{package}`. Set up the GitTurtle APT repository at {WEBSITE_URL}/install/ubuntu/ or download the updated `.deb` from {GITHUB_RELEASES_URL}."
            ),
            Self::SystemReadOnly { reason } => format!(
                "In-app updates are disabled ({reason}). Download updates from {GITHUB_RELEASES_URL} or contact your system administrator."
            ),
            Self::UserLocal { .. } => {
                "Eligible for verified in-app updates inside ~/.local/bin/gitturtle.".to_owned()
            }
            Self::CustomOrDev { reason } => format!(
                "In-app updates are disabled for custom or development builds ({reason}). See {WEBSITE_URL} for packaged releases."
            ),
            Self::MacosBundle => "Eligible for signed in-app updates via Sparkle.".to_owned(),
            Self::MacosDevBuild => {
                "In-app updates are disabled for unbundled macOS development builds.".to_owned()
            }
        }
    }
}

/// Result of verifying Tier-7 `~/.local/bin/gitturtle` self-update preconditions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UserLocalCheck {
    pub is_expected_path: bool,
    pub binary_valid_and_owned: bool,
    pub ancestors_valid: bool,
    pub fs_writable_and_exec: bool,
    pub inode_matches_proc_self: bool,
}

impl UserLocalCheck {
    /// Returns `true` iff every Tier-7 safety invariant passed.
    #[must_use]
    pub const fn all_passed(&self) -> bool {
        self.is_expected_path
            && self.binary_valid_and_owned
            && self.ancestors_valid
            && self.fs_writable_and_exec
            && self.inode_matches_proc_self
    }
}

/// Injectable probe interface for deterministic testing of the 8-tier Linux matrix.
pub trait OriginProbe {
    /// Returns raw `/proc/self/exe` target bytes, or `None` if unavailable.
    fn exe_path_bytes(&self) -> Option<Vec<u8>>;
    /// Returns `true` when `/.flatpak-info` exists.
    fn flatpak_info_exists(&self) -> bool;
    /// Returns `true` when environment variable `name` is set and non-empty.
    fn env_non_empty(&self, name: &str) -> bool;
    /// Queries `/usr/bin/pacman -Qoq -- <exe>` and returns a validated package name.
    fn query_pacman_owner(&self, exe: &[u8]) -> Option<String>;
    /// Queries `/usr/bin/dpkg-query -S -- <escaped-exe>` and returns a validated package name.
    fn query_dpkg_owner(&self, exe: &[u8]) -> Option<String>;
    /// Returns `true` when `/etc/apt/sources.list.d/` (or `/etc/apt/sources.list`) configures
    /// an active `https://gitturtle.com/apt` APT repository source.
    fn has_gitturtle_apt_source(&self) -> bool;
    fn uid(&self) -> u32;
    fn euid(&self) -> u32;
    fn gid(&self) -> u32;
    fn egid(&self) -> u32;
    /// Returns `true` when the executable's parent directory is owned by `euid` and writable.
    fn parent_owned_and_writable(&self, exe: &[u8]) -> bool;
    /// Evaluates Tier-7 `~/.local/bin/gitturtle` preconditions.
    fn check_user_local(&self, exe: &[u8]) -> UserLocalCheck;
}

/// Classifies a Linux installation strictly according to the 8-tier matrix in
/// `docs/updater.md` Section 7.1.
#[must_use]
pub fn classify_with_probes(probe: &impl OriginProbe) -> InstallOrigin {
    let exe = probe.exe_path_bytes();

    // Tier 1: Flatpak
    if probe.flatpak_info_exists()
        || probe.env_non_empty("FLATPAK_ID")
        || exe.as_deref().is_some_and(|p| p.starts_with(b"/app/"))
    {
        return InstallOrigin::Flatpak;
    }

    // Tier 2: Snap
    if probe.env_non_empty("SNAP") || exe.as_deref().is_some_and(|p| p.starts_with(b"/snap/")) {
        return InstallOrigin::Snap;
    }

    let Some(exe) = exe else {
        return InstallOrigin::CustomOrDev {
            reason: "unable to resolve running executable path".to_owned(),
        };
    };

    if exe.is_empty() || !exe.starts_with(b"/") {
        return InstallOrigin::CustomOrDev {
            reason: "running executable path is not absolute".to_owned(),
        };
    }

    if exe.ends_with(b" (deleted)") {
        return InstallOrigin::CustomOrDev {
            reason: "running executable has been replaced or unlinked on disk".to_owned(),
        };
    }

    // Tier 3: Nix
    if exe.starts_with(b"/nix/store/") {
        return InstallOrigin::Nix;
    }

    // Tier 4: Arch / pacman / AUR
    if let Some(package) = probe.query_pacman_owner(&exe)
        && is_valid_package_name(&package)
    {
        return InstallOrigin::Pacman { package };
    }

    // Tier 5: Debian / Ubuntu (dpkg)
    if let Some(package) = probe.query_dpkg_owner(&exe)
        && is_valid_package_name(&package)
    {
        let apt_repo_configured = probe.has_gitturtle_apt_source();
        return InstallOrigin::Dpkg {
            package,
            apt_repo_configured,
        };
    }

    // Tier 6: System / privileged / read-only install
    if SYSTEM_PREFIXES.iter().any(|prefix| exe.starts_with(prefix)) {
        return InstallOrigin::SystemReadOnly {
            reason: "executable resides in a system directory".to_owned(),
        };
    }
    if probe.euid() == 0 {
        return InstallOrigin::SystemReadOnly {
            reason: "running with root privileges".to_owned(),
        };
    }
    if probe.uid() != probe.euid() || probe.gid() != probe.egid() {
        return InstallOrigin::SystemReadOnly {
            reason: "running with elevated setuid or setgid privileges".to_owned(),
        };
    }
    if !probe.parent_owned_and_writable(&exe) {
        return InstallOrigin::SystemReadOnly {
            reason: "installation directory is not owned by the current user or is read-only"
                .to_owned(),
        };
    }

    // Tier 7: User-local `~/.local/bin/gitturtle`
    let local = probe.check_user_local(&exe);
    if local.all_passed() {
        return InstallOrigin::UserLocal {
            executable: path_from_bytes(&exe),
        };
    }
    if local.is_expected_path && !local.fs_writable_and_exec {
        return InstallOrigin::SystemReadOnly {
            reason: "filesystem hosting ~/.local/bin is mounted read-only or noexec".to_owned(),
        };
    }
    if local.is_expected_path {
        return InstallOrigin::CustomOrDev {
            reason: "user-local path failed ownership, mode, symlink, or inode checks".to_owned(),
        };
    }

    // Tier 8: Custom / development binary
    InstallOrigin::CustomOrDev {
        reason: "executable is outside ~/.local/bin/gitturtle".to_owned(),
    }
}

/// Escapes `dpkg-query -S` glob metacharacters (`\`, `*`, `?`, `[`, `]`) on raw path bytes.
#[must_use]
pub fn escape_dpkg_glob(raw: &[u8]) -> Vec<u8> {
    let mut escaped = Vec::with_capacity(raw.len());
    for &byte in raw {
        if matches!(byte, b'\\' | b'*' | b'?' | b'[' | b']') {
            escaped.push(b'\\');
        }
        escaped.push(byte);
    }
    escaped
}

/// Returns `true` iff `name` matches `^[a-z0-9@._+-]+$` and is at most 128 bytes.
#[must_use]
pub fn is_valid_package_name(name: &str) -> bool {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > MAX_PACKAGE_NAME_LEN {
        return false;
    }
    bytes.iter().all(|byte| {
        byte.is_ascii_lowercase()
            || byte.is_ascii_digit()
            || matches!(byte, b'@' | b'.' | b'_' | b'+' | b'-')
    })
}

/// Parses stdout from `pacman -Qoq -- <exe>` requiring a single valid package name line.
#[must_use]
pub fn parse_pacman_owner(stdout: &str) -> Option<String> {
    let mut lines = stdout
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty());
    let first = lines.next()?;
    if lines.next().is_some() {
        return None;
    }
    is_valid_package_name(first).then(|| first.to_owned())
}

/// Parses stdout from `dpkg-query -S -- <escaped-exe>`, handling `<pkg>: <path>`,
/// multi-arch `<pkg>:<arch>: <path>`, and comma-separated shared owners.
#[must_use]
pub fn parse_dpkg_query_owner(stdout: &str) -> Option<String> {
    for raw_line in stdout.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("diversion ") || line.starts_with("local diversion ")
        {
            continue;
        }
        let (owners, _path) = line.split_once(": ")?;
        let first_owner = owners.split(',').next()?.trim();
        let pkg = match first_owner.split_once(':') {
            Some((name, arch)) => {
                if arch.is_empty()
                    || !arch
                        .bytes()
                        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                {
                    return None;
                }
                name
            }
            None => first_owner,
        };
        if is_valid_package_name(pkg) {
            return Some(pkg.to_owned());
        }
        return None;
    }
    None
}

/// Returns `true` iff `uri` is the canonical GitTurtle APT HTTPS repository URI
/// (`https://gitturtle.com/apt` or `https://gitturtle.com/apt/`).
#[must_use]
fn is_gitturtle_apt_uri(uri: &str) -> bool {
    let Some(rest) = uri
        .strip_prefix("https://")
        .or_else(|| uri.strip_prefix("HTTPS://"))
    else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    host.eq_ignore_ascii_case("gitturtle.com") && matches!(path, "apt" | "apt/")
}

/// Parses an APT `.sources` (`deb822`) or `.list` file and returns `true` iff it
/// declares an enabled `deb` source pointing to `https://gitturtle.com/apt`.
#[must_use]
pub fn apt_sources_has_gitturtle_repo(filename: &str, contents: &str) -> bool {
    if filename.ends_with(".sources") {
        return deb822_has_gitturtle_repo(contents);
    }
    if filename.ends_with(".list") || filename == "sources.list" {
        return one_line_list_has_gitturtle_repo(contents);
    }
    false
}

fn deb822_has_gitturtle_repo(contents: &str) -> bool {
    let mut enabled = true;
    let mut has_deb_type = false;
    let mut has_apt_uri = false;
    let mut current_field: Option<&'static str> = None;

    let finalize_stanza = |enabled: bool, has_deb_type: bool, has_apt_uri: bool| -> bool {
        enabled && has_deb_type && has_apt_uri
    };

    for raw_line in contents.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if line.trim().is_empty() {
            if finalize_stanza(enabled, has_deb_type, has_apt_uri) {
                return true;
            }
            enabled = true;
            has_deb_type = false;
            has_apt_uri = false;
            current_field = None;
            continue;
        }
        if line.starts_with('#') {
            continue;
        }
        let value = if line.starts_with([' ', '\t']) {
            match current_field {
                Some(field) => (field, line.trim()),
                None => continue,
            }
        } else if let Some((key, val)) = line.split_once(':') {
            let key = key.trim();
            let field = if key.eq_ignore_ascii_case("Enabled") {
                Some("enabled")
            } else if key.eq_ignore_ascii_case("Types") {
                Some("types")
            } else if key.eq_ignore_ascii_case("URIs") {
                Some("uris")
            } else {
                None
            };
            current_field = field;
            match field {
                Some(name) => (name, val.trim()),
                None => continue,
            }
        } else {
            current_field = None;
            continue;
        };

        match value.0 {
            "enabled" => {
                let v = value.1;
                if !v.is_empty() {
                    enabled =
                        v.eq_ignore_ascii_case("yes") || v.eq_ignore_ascii_case("true") || v == "1";
                }
            }
            "types" if value.1.split_whitespace().any(|tok| tok == "deb") => {
                has_deb_type = true;
            }
            "uris" if value.1.split_whitespace().any(is_gitturtle_apt_uri) => {
                has_apt_uri = true;
            }
            _ => {}
        }
    }
    finalize_stanza(enabled, has_deb_type, has_apt_uri)
}

fn one_line_list_has_gitturtle_repo(contents: &str) -> bool {
    for raw_line in contents.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let before_comment = line.split('#').next().unwrap_or("");
        let trimmed = before_comment.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some(after_type) = trimmed
            .strip_prefix("deb")
            .filter(|rest| rest.starts_with(char::is_whitespace))
        else {
            continue;
        };
        let mut rest = after_type.trim_start();
        while let Some(after_open) = rest.strip_prefix('[') {
            let Some((_, after_close)) = after_open.split_once(']') else {
                rest = "";
                break;
            };
            rest = after_close.trim_start();
        }
        if let Some(uri) = rest.split_whitespace().next()
            && is_gitturtle_apt_uri(uri)
        {
            return true;
        }
    }
    false
}

/// Walks a trusted root-owned APT directory via `O_NOFOLLOW` and scans bounded
/// regular `.sources`/`.list` files for an active `https://gitturtle.com/apt` entry.
#[cfg(target_os = "linux")]
fn probe_root_etc_apt_for_gitturtle_source() -> bool {
    use rustix::fs::CWD;
    let Some(root_fd) = open_trusted_apt_dir(CWD, "/", 0) else {
        return false;
    };
    let Some(etc_fd) = open_trusted_apt_dir(&root_fd, "etc", 0) else {
        return false;
    };
    let Some(apt_fd) = open_trusted_apt_dir(&etc_fd, "apt", 0) else {
        return false;
    };
    probe_apt_root_fd(&apt_fd, 0)
}

#[cfg(target_os = "linux")]
fn open_trusted_apt_dir(
    parent: impl rustix::fd::AsFd,
    name: &str,
    expected_uid: u32,
) -> Option<std::os::fd::OwnedFd> {
    use rustix::fs::{FileType, Mode, OFlags, fstat, openat};
    let fd = openat(
        parent,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .ok()?;
    let st = fstat(&fd).ok()?;
    if FileType::from_raw_mode(st.st_mode) != FileType::Directory
        || st.st_uid != expected_uid
        || (stat_mode_u32(&st) & 0o022) != 0
    {
        return None;
    }
    Some(fd)
}

#[cfg(target_os = "linux")]
pub(crate) fn probe_apt_root_fd(apt_fd: &std::os::fd::OwnedFd, expected_uid: u32) -> bool {
    use rustix::fs::{Dir, FileType, Mode, OFlags, fstat, openat};
    use std::io::Read;

    fn read_trusted_source_file(
        parent: &std::os::fd::OwnedFd,
        name: &str,
        filename_str: &str,
        expected_uid: u32,
    ) -> bool {
        let Ok(fd) = openat(
            parent,
            name,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        ) else {
            return false;
        };
        let Ok(st) = fstat(&fd) else {
            return false;
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
            || st.st_uid != expected_uid
            || (stat_mode_u32(&st) & 0o022) != 0
        {
            return false;
        }
        let Ok(size) = usize::try_from(st.st_size) else {
            return false;
        };
        if size == 0 || size > APT_SOURCE_MAX_BYTES {
            return false;
        }
        let mut file = std::fs::File::from(fd);
        let mut buf = Vec::with_capacity(size.min(4096));
        if (&mut file)
            .take((APT_SOURCE_MAX_BYTES + 1) as u64)
            .read_to_end(&mut buf)
            .is_err()
        {
            return false;
        }
        if buf.len() > APT_SOURCE_MAX_BYTES {
            return false;
        }
        let Ok(text) = std::str::from_utf8(&buf) else {
            return false;
        };
        apt_sources_has_gitturtle_repo(filename_str, text)
    }

    if let Some(parts_fd) = open_trusted_apt_dir(apt_fd, "sources.list.d", expected_uid)
        && let Ok(dir) = Dir::read_from(&parts_fd)
    {
        let mut scanned = 0usize;
        for entry_res in dir {
            let Ok(entry) = entry_res else {
                break;
            };
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if name == "."
                || name == ".."
                || !(name.ends_with(".sources") || name.ends_with(".list"))
            {
                continue;
            }
            scanned += 1;
            if scanned > APT_SOURCE_MAX_FILES {
                break;
            }
            if read_trusted_source_file(&parts_fd, name, name, expected_uid) {
                return true;
            }
        }
    }

    read_trusted_source_file(apt_fd, "sources.list", "sources.list", expected_uid)
}

/// Verifies via `O_NOFOLLOW` directory traversal and regular-file opening that a
/// fixed system tool binary (such as `/usr/bin/curl`, `/usr/bin/pacman`, or
/// `/usr/bin/dpkg-query`) is an executable regular file with no setuid/setgid/sticky
/// or group/world write bits (`mode & 0o7022 == 0`), located beneath non-writable
/// trusted directories.
///
/// On the host (`in_flatpak == false`), every directory and the executable leaf must
/// be owned by `root` (`uid == 0`). Inside a Flatpak sandbox (`in_flatpak == true`),
/// UID `65534` (`nobody`) is permitted, and for `--user` Flatpak sandboxes `st_uid == euid`
/// is additionally permitted on `/` (when `(mode & 0o022) == 0`) and on `/usr`,
/// `/usr/bin`, and the opened regular-file leaf (`O_RDONLY | O_NOFOLLOW | O_CLOEXEC`,
/// never `O_PATH`) solely when `fstatvfs` confirms `StatVfsMountFlags::RDONLY`.
#[cfg(unix)]
pub fn verify_system_tool(path: &Path, in_flatpak: bool) -> Result<(), UpdaterError> {
    use rustix::fs::{CWD, FileType, Mode, OFlags, StatVfsMountFlags, fstat, fstatvfs, openat};
    use std::ffi::OsStr;

    if !path.is_absolute() {
        return Err(UpdaterError::TransportUnavailable(
            "system tool path must be absolute",
        ));
    }

    let mut segments = Vec::new();
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(seg) => segments.push(seg),
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => {
                return Err(UpdaterError::TransportUnavailable(
                    "system tool path must be canonical",
                ));
            }
        }
    }
    let Some((leaf, parents)) = segments.split_last() else {
        return Err(UpdaterError::TransportUnavailable(
            "system tool path missing filename",
        ));
    };

    let euid = rustix::process::geteuid().as_raw();
    let in_usr_bin =
        matches!(parents, [p0, p1] if *p0 == OsStr::new("usr") && *p1 == OsStr::new("bin"));

    let mut dir_fd = openat(
        CWD,
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::TransportUnavailable("unable to open root directory"))?;
    let root_st = fstat(&dir_fd)
        .map_err(|_| UpdaterError::TransportUnavailable("unable to stat root directory"))?;
    if FileType::from_raw_mode(root_st.st_mode) != FileType::Directory
        || !system_tool_root_dir_allowed(root_st.st_uid, stat_mode_u32(&root_st), in_flatpak, euid)
    {
        return Err(UpdaterError::TransportUnavailable(
            "root directory has unsafe ownership or write permissions",
        ));
    }

    for &parent in parents {
        let next = openat(
            &dir_fd,
            parent,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| {
            UpdaterError::TransportUnavailable(
                "system tool parent directory is missing or symlinked",
            )
        })?;
        let st = fstat(&next).map_err(|_| {
            UpdaterError::TransportUnavailable("unable to stat system tool parent directory")
        })?;
        let is_rdonly = if in_flatpak && in_usr_bin && st.st_uid == euid && st.st_uid != 0 {
            fstatvfs(&next).is_ok_and(|vfs| vfs.f_flag.contains(StatVfsMountFlags::RDONLY))
        } else {
            false
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::Directory
            || !system_tool_parent_dir_allowed(
                st.st_uid,
                stat_mode_u32(&st),
                is_rdonly,
                in_flatpak,
                in_usr_bin,
                euid,
            )
        {
            return Err(UpdaterError::TransportUnavailable(
                "system tool parent directory has unsafe ownership or write permissions",
            ));
        }
        dir_fd = next;
    }

    let leaf_fd = openat(
        &dir_fd,
        *leaf,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|_| {
        UpdaterError::TransportUnavailable("system tool is missing, unreadable, or symlinked")
    })?;
    let st = fstat(&leaf_fd)
        .map_err(|_| UpdaterError::TransportUnavailable("unable to stat system tool"))?;
    if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile {
        return Err(UpdaterError::TransportUnavailable(
            "system tool must be a regular file (symlinks rejected)",
        ));
    }
    let leaf_mode = stat_mode_u32(&st);
    let is_rdonly = if in_flatpak && in_usr_bin && st.st_uid == euid && st.st_uid != 0 {
        fstatvfs(&leaf_fd).is_ok_and(|vfs| vfs.f_flag.contains(StatVfsMountFlags::RDONLY))
    } else {
        false
    };
    if !system_tool_leaf_owner_allowed(st.st_uid, is_rdonly, in_flatpak, in_usr_bin, euid) {
        return Err(UpdaterError::TransportUnavailable(
            "system tool is not owned by root",
        ));
    }
    if (leaf_mode & 0o7022) != 0 {
        return Err(UpdaterError::TransportUnavailable(
            "system tool has unsafe write or special permission bits",
        ));
    }
    if (leaf_mode & 0o111) == 0 {
        return Err(UpdaterError::TransportUnavailable(
            "system tool is not executable",
        ));
    }
    Ok(())
}

#[cfg(unix)]
pub(crate) fn system_tool_root_dir_allowed(
    uid: u32,
    mode: u32,
    in_flatpak: bool,
    euid: u32,
) -> bool {
    if (mode & 0o022) != 0 {
        return false;
    }
    uid == 0 || (in_flatpak && (uid == FLATPAK_MAPPED_NOBODY_UID || uid == euid))
}

#[cfg(unix)]
pub(crate) fn system_tool_parent_dir_allowed(
    uid: u32,
    mode: u32,
    is_rdonly_mount: bool,
    in_flatpak: bool,
    in_usr_bin: bool,
    euid: u32,
) -> bool {
    if (mode & 0o022) != 0 {
        return false;
    }
    if uid == 0 {
        return true;
    }
    in_flatpak
        && (uid == FLATPAK_MAPPED_NOBODY_UID || (in_usr_bin && uid == euid && is_rdonly_mount))
}

#[cfg(unix)]
pub(crate) fn system_tool_leaf_owner_allowed(
    uid: u32,
    is_rdonly_mount: bool,
    in_flatpak: bool,
    in_usr_bin: bool,
    euid: u32,
) -> bool {
    if uid == 0 {
        return true;
    }
    in_flatpak
        && (uid == FLATPAK_MAPPED_NOBODY_UID || (in_usr_bin && uid == euid && is_rdonly_mount))
}

#[cfg(unix)]
fn stat_mode_u32(st: &rustix::fs::Stat) -> u32 {
    #[cfg(target_os = "macos")]
    {
        u32::from(st.st_mode)
    }
    #[cfg(not(target_os = "macos"))]
    {
        st.st_mode
    }
}

fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        PathBuf::from(OsStr::from_bytes(bytes))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
    }
}

/// Detects the Linux install origin of the currently running process using live
/// kernel/filesystem probes and hardened `pacman` / `dpkg-query` queries.
#[cfg(target_os = "linux")]
#[must_use]
pub fn detect_linux_origin() -> InstallOrigin {
    classify_with_probes(&LiveLinuxProbe)
}

/// Detects whether the current macOS process is running inside a `.app` bundle.
#[cfg(target_os = "macos")]
#[must_use]
pub fn detect_macos_origin() -> InstallOrigin {
    let Ok(exe) = std::env::current_exe() else {
        return InstallOrigin::MacosDevBuild;
    };
    let Some(macos_dir) = exe.parent() else {
        return InstallOrigin::MacosDevBuild;
    };
    let Some(contents_dir) = macos_dir.parent() else {
        return InstallOrigin::MacosDevBuild;
    };
    let Some(bundle_dir) = contents_dir.parent() else {
        return InstallOrigin::MacosDevBuild;
    };
    let is_bundle = macos_dir.file_name() == Some(std::ffi::OsStr::new("MacOS"))
        && contents_dir.file_name() == Some(std::ffi::OsStr::new("Contents"))
        && bundle_dir.extension() == Some(std::ffi::OsStr::new("app"));
    if is_bundle {
        InstallOrigin::MacosBundle
    } else {
        InstallOrigin::MacosDevBuild
    }
}

#[cfg(target_os = "linux")]
struct LiveLinuxProbe;

#[cfg(target_os = "linux")]
impl OriginProbe for LiveLinuxProbe {
    fn exe_path_bytes(&self) -> Option<Vec<u8>> {
        let link = rustix::fs::readlinkat(rustix::fs::CWD, "/proc/self/exe", Vec::new()).ok()?;
        Some(link.into_bytes())
    }

    fn flatpak_info_exists(&self) -> bool {
        rustix::fs::statat(
            rustix::fs::CWD,
            "/.flatpak-info",
            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
        )
        .is_ok()
    }

    fn env_non_empty(&self, name: &str) -> bool {
        std::env::var_os(name).is_some_and(|value| !value.is_empty())
    }

    fn query_pacman_owner(&self, exe: &[u8]) -> Option<String> {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::process::Command;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        let tool = Path::new("/usr/bin/pacman");
        verify_system_tool(tool, false).ok()?;
        let mut cmd = Command::new(tool);
        cmd.env_clear()
            .env("LC_ALL", "C")
            .current_dir("/")
            .args(["-Qoq", "--"])
            .arg(OsStr::from_bytes(exe));
        let cancel = AtomicBool::new(false);
        let out = crate::proc::run_bounded_command(
            &mut cmd,
            PKG_PROBE_MAX_BYTES,
            Duration::from_secs(PKG_PROBE_TIMEOUT_SECS),
            &cancel,
            "pacman ownership probe timed out",
            "pacman ownership probe output exceeded 4 KiB",
        )
        .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = std::str::from_utf8(&out.stdout).ok()?;
        parse_pacman_owner(text)
    }

    fn query_dpkg_owner(&self, exe: &[u8]) -> Option<String> {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;
        use std::process::Command;
        use std::sync::atomic::AtomicBool;
        use std::time::Duration;

        let tool = Path::new("/usr/bin/dpkg-query");
        verify_system_tool(tool, false).ok()?;
        let escaped = escape_dpkg_glob(exe);
        let mut cmd = Command::new(tool);
        cmd.env_clear()
            .env("LC_ALL", "C")
            .current_dir("/")
            .args(["-S", "--"])
            .arg(OsStr::from_bytes(&escaped));
        let cancel = AtomicBool::new(false);
        let out = crate::proc::run_bounded_command(
            &mut cmd,
            PKG_PROBE_MAX_BYTES,
            Duration::from_secs(PKG_PROBE_TIMEOUT_SECS),
            &cancel,
            "dpkg-query ownership probe timed out",
            "dpkg-query ownership probe output exceeded 4 KiB",
        )
        .ok()?;
        if !out.status.success() {
            return None;
        }
        let text = std::str::from_utf8(&out.stdout).ok()?;
        parse_dpkg_query_owner(text)
    }

    fn has_gitturtle_apt_source(&self) -> bool {
        probe_root_etc_apt_for_gitturtle_source()
    }

    fn uid(&self) -> u32 {
        rustix::process::getuid().as_raw()
    }

    fn euid(&self) -> u32 {
        rustix::process::geteuid().as_raw()
    }

    fn gid(&self) -> u32 {
        rustix::process::getgid().as_raw()
    }

    fn egid(&self) -> u32 {
        rustix::process::getegid().as_raw()
    }

    fn parent_owned_and_writable(&self, exe: &[u8]) -> bool {
        let exe_path = path_from_bytes(exe);
        let Some(parent) = exe_path.parent() else {
            return false;
        };
        let Ok(st) = rustix::fs::statat(
            rustix::fs::CWD,
            parent,
            rustix::fs::AtFlags::SYMLINK_NOFOLLOW,
        ) else {
            return false;
        };
        if rustix::fs::FileType::from_raw_mode(st.st_mode) != rustix::fs::FileType::Directory {
            return false;
        }
        if st.st_uid != self.euid() {
            return false;
        }
        rustix::fs::accessat(
            rustix::fs::CWD,
            parent,
            rustix::fs::Access::WRITE_OK | rustix::fs::Access::EXEC_OK,
            rustix::fs::AtFlags::EACCESS,
        )
        .is_ok()
    }

    fn check_user_local(&self, exe: &[u8]) -> UserLocalCheck {
        use rustix::fs::{
            AtFlags, CWD, FileType, Mode, OFlags, StatVfsMountFlags, fstat, fstatvfs, openat,
            statat,
        };
        use std::os::unix::ffi::OsStrExt;

        let Some(home_os) = std::env::var_os("HOME") else {
            return UserLocalCheck::default();
        };
        let home = PathBuf::from(home_os);
        if !home.is_absolute() {
            return UserLocalCheck::default();
        }
        let bin_dir = home.join(".local/bin");
        let expected_exe = bin_dir.join("gitturtle");
        let is_expected_path = expected_exe.as_os_str().as_bytes() == exe;
        if !is_expected_path {
            return UserLocalCheck::default();
        }

        let euid = self.euid();
        let Ok((bin_dir_fd, _)) = crate::install::walk_dir_nofollow(&bin_dir, &home, euid) else {
            return UserLocalCheck {
                is_expected_path: true,
                ancestors_valid: false,
                ..UserLocalCheck::default()
            };
        };

        let fs_writable_and_exec = fstatvfs(&bin_dir_fd).is_ok_and(|vfs| {
            !vfs.f_flag
                .intersects(StatVfsMountFlags::RDONLY | StatVfsMountFlags::NOEXEC)
        });

        let Ok(bin_fd) = openat(
            &bin_dir_fd,
            "gitturtle",
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) else {
            return UserLocalCheck {
                is_expected_path: true,
                ancestors_valid: true,
                fs_writable_and_exec,
                ..UserLocalCheck::default()
            };
        };

        let Ok(bin_st) = fstat(&bin_fd) else {
            return UserLocalCheck {
                is_expected_path: true,
                ancestors_valid: true,
                fs_writable_and_exec,
                ..UserLocalCheck::default()
            };
        };

        let binary_valid_and_owned = FileType::from_raw_mode(bin_st.st_mode)
            == FileType::RegularFile
            && bin_st.st_uid == euid
            && (bin_st.st_mode & 0o7022) == 0;

        let inode_matches_proc_self =
            statat(CWD, "/proc/self/exe", AtFlags::empty()).is_ok_and(|proc_st| {
                proc_st.st_dev == bin_st.st_dev && proc_st.st_ino == bin_st.st_ino
            });

        UserLocalCheck {
            is_expected_path: true,
            binary_valid_and_owned,
            ancestors_valid: true,
            fs_writable_and_exec,
            inode_matches_proc_self,
        }
    }
}
