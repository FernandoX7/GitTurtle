//! Linux update checking, `O_NOFOLLOW` ancestor walking, exclusive `flock` locking,
//! single-fd streaming verification + extraction, ELF/`--build-info` verification,
//! transactional atomic binary + `$XDG_DATA_HOME` swap, rollback, relaunch, and
//! verified-startup backup pruning (`docs/updater.md` Section 7.2).

#![cfg(unix)]

use std::ffi::OsStr;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::fs::{
    AtFlags, CWD, Dir, FileType, FlockOperation, Mode, OFlags, Stat, StatVfsMountFlags, fchmod,
    flock, fstat, fstatvfs, fsync, linkat, mkdirat, openat, renameat, statat, unlinkat,
};
use rustix::io::Errno;

use crate::archive::{
    ExtractedBundle, MAX_BUILD_INFO_BYTES, extract_tar_gz_to_dir, inspect_elf64_file,
    verify_build_info_json,
};
use crate::error::UpdaterError;
use crate::keys::{
    APPLICATION_ID, KeyNum, KeyRing, LINUX_MANIFEST_SIG_URL, LINUX_MANIFEST_URL, ParsedSignature,
    VerifiedStream, encode_hex_lower,
};
use crate::manifest::{
    LinuxManifest, TargetAsset, expected_linux_bundle_stem, verify_and_parse_manifest,
};
use crate::proc::run_bounded_command;
use crate::transport::{HttpTransport, ProgressCallback};
use crate::url::{
    MANIFEST_TIMEOUT_SECS, MAX_MANIFEST_BYTES, MAX_MINISIG_BYTES, PAYLOAD_TIMEOUT_SECS, RequestKind,
};
use crate::version::{
    InstalledIdentity, SemVer, check_candidate_upgrade, is_manifest_older_than_build,
    validate_build_number,
};

const UPDATE_LOCK_FILENAME: &str = ".gitturtle-update.lock";
const BACKUP_PREFIX: &str = ".gitturtle-prev-";
const STAGE_DIR_PREFIX: &str = ".gitturtle-update-";
const DATA_STAGE_DIR_PREFIX: &str = ".gitturtle-data-stage-";
const ARCHIVE_STAGE_NAME: &str = "archive.tar.gz";
const PROBE_TIMEOUT_SECS: u64 = 5;
const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const MAX_ETC_ACCOUNT_BYTES: usize = 1024 * 1024;
const MAX_ETC_NSSWITCH_BYTES: usize = 64 * 1024;
const STALE_FEED_MESSAGE: &str =
    "The signed update manifest timestamp predates this build's timestamp.";

/// Outcome of fetching and cryptographically verifying the Linux update feed.
#[expect(clippy::large_enum_variant)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CheckOutcome {
    UpToDate {
        manifest_version: String,
        manifest_build: u64,
        stale_feed_note: Option<String>,
    },
    UpdateAvailable {
        manifest: LinuxManifest,
        keynum: KeyNum,
        asset: TargetAsset,
        stale_feed_note: Option<String>,
    },
}

/// Fetches `linux.json` + `linux.json.minisig`, verifies Ed25519 signature BEFORE JSON
/// parsing, enforces exact canonical trusted-comment equality, and applies unconditional
/// anti-rollback rules against `installed` and `highest_seen_build`.
pub fn check_for_linux_update(
    transport: &dyn HttpTransport,
    keyring: &KeyRing,
    installed: &InstalledIdentity,
    highest_seen_build: u64,
    cancel: &AtomicBool,
) -> Result<CheckOutcome, UpdaterError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(UpdaterError::Cancelled);
    }
    let installed_ver = SemVer::parse_strict(&installed.version)?;
    validate_build_number(installed.build)?;

    let manifest_bytes = transport.fetch_bytes(
        LINUX_MANIFEST_URL,
        RequestKind::LinuxManifest,
        MAX_MANIFEST_BYTES,
        MANIFEST_TIMEOUT_SECS,
        cancel,
    )?;
    let sig_bytes = transport.fetch_bytes(
        LINUX_MANIFEST_SIG_URL,
        RequestKind::LinuxManifestSignature,
        MAX_MINISIG_BYTES,
        MANIFEST_TIMEOUT_SECS,
        cancel,
    )?;

    let (manifest, keynum) = verify_and_parse_manifest(keyring, &manifest_bytes, &sig_bytes)?;
    let stale_feed_note =
        is_manifest_older_than_build(manifest.published_at_unix, installed.build_unix_seconds)
            .then(|| STALE_FEED_MESSAGE.to_owned());

    let asset = manifest.target_asset(&installed.target)?.clone();

    if manifest.build == installed.build
        && manifest.semver == installed_ver
        && installed.build >= highest_seen_build
    {
        return Ok(CheckOutcome::UpToDate {
            manifest_version: manifest.version,
            manifest_build: manifest.build,
            stale_feed_note,
        });
    }

    check_candidate_upgrade(
        installed_ver,
        installed.build,
        highest_seen_build,
        manifest.semver,
        manifest.build,
    )?;

    Ok(CheckOutcome::UpdateAvailable {
        manifest,
        keynum,
        asset,
        stale_feed_note,
    })
}

/// Target installation roots for a user-local Linux self-update.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstallPaths {
    pub home: PathBuf,
    pub xdg_data_home: PathBuf,
    #[cfg(any(test, feature = "test-support"))]
    pub skip_elf_and_probe_for_test: bool,
}

impl InstallPaths {
    /// Constructs production install paths with full ELF and `--build-info` verification enabled.
    #[must_use]
    pub fn new(home: PathBuf, xdg_data_home: PathBuf) -> Self {
        Self {
            home,
            xdg_data_home,
            #[cfg(any(test, feature = "test-support"))]
            skip_elf_and_probe_for_test: false,
        }
    }
}

/// Fault-injection hook used solely in tests (`test-support`) to verify transactional rollback.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwapFailPoint {
    AfterBinaryRename,
    AfterLicensesSwap,
    AfterBuildInfoSwap,
}

/// Resolves `$XDG_DATA_HOME` strictly matching `scripts/install-linux.py:59-63`:
/// when unset or empty defaults to `<home>/.local/share`; otherwise requires an
/// absolute canonical path without `.` or `..` components.
pub fn resolve_xdg_data_home(
    home: &Path,
    xdg_env: Option<&OsStr>,
) -> Result<PathBuf, UpdaterError> {
    validate_canonical_abs_path(home, "HOME must be a canonical absolute path")?;
    match xdg_env {
        Some(value) if !value.is_empty() => {
            let path = PathBuf::from(value);
            validate_canonical_abs_path(&path, "XDG_DATA_HOME must be a canonical absolute path")?;
            Ok(path)
        }
        _ => Ok(home.join(".local/share")),
    }
}

/// Walks `path` component-by-component from `/` using
/// `openat(..., O_RDONLY | O_DIRECTORY | O_NOFOLLOW | O_CLOEXEC)` and returns
/// `(dir_fd, confined_to_euid)`.
///
/// Ancestors strictly above `expected_owner_from` must be owned by `root` (`0`) or `euid`.
/// `expected_owner_from` and every descendant through `path` must be owned by `euid`.
/// Symlinks at any segment are rejected.
///
/// Once an `euid`-owned ancestor is strictly confined to `euid` (`(mode & 0o077) == 0`,
/// e.g. `0700`, or `(mode & 0o007) == 0` with a proven single-user private group), `euid`-owned
/// non-symlink child directories beneath it are permitted regardless of group/other mode bits
/// (such as `~/.local/share/icons` `0777` beneath `0700` `~/.local/share`). Outside a confined
/// ancestor, world-write (`0o002`) is always rejected and group-write (`0o020`) is allowed on
/// `euid`-owned directories solely when bounded root-owned `/etc/nsswitch.conf`, `/etc/passwd`,
/// and `/etc/group` reads prove a strict single-user private group.
pub fn walk_dir_nofollow(
    path: &Path,
    expected_owner_from: &Path,
    euid: u32,
) -> Result<(OwnedFd, bool), UpdaterError> {
    walk_dir_nofollow_with_upg(path, expected_owner_from, euid, is_strict_upg)
}

pub(crate) fn walk_dir_nofollow_with_upg<F>(
    path: &Path,
    expected_owner_from: &Path,
    euid: u32,
    is_upg: F,
) -> Result<(OwnedFd, bool), UpdaterError>
where
    F: FnMut(u32, u32) -> bool,
{
    let path_segs = split_canonical_abs(path, "path must be canonical and absolute")?;
    let owner_segs = split_canonical_abs(
        expected_owner_from,
        "owner boundary path must be canonical and absolute",
    )?;
    if !path_segs.starts_with(&owner_segs) {
        return Err(UpdaterError::UnsafePath(
            "expected owner boundary is not an ancestor of target path",
        ));
    }

    let mut upg = UpgMemo::new(is_upg);
    let mut current = openat(
        CWD,
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::UnsafePath("failed opening root directory"))?;
    let root_st =
        fstat(&current).map_err(|_| UpdaterError::UnsafePath("failed stating root directory"))?;
    let mut confined = check_dir_stat_with(
        current.as_fd(),
        &root_st,
        owner_segs.is_empty(),
        euid,
        false,
        |u, g| upg.is_strict_upg(u, g),
    )?;

    for (idx, &seg) in path_segs.iter().enumerate() {
        let next = openat(
            &current,
            seg,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::UnsafePath("directory component missing or symlinked"))?;
        let st = fstat(&next)
            .map_err(|_| UpdaterError::UnsafePath("failed stating directory component"))?;
        let must_be_user_owned = (idx + 1) >= owner_segs.len();
        confined = check_dir_stat_with(
            next.as_fd(),
            &st,
            must_be_user_owned,
            euid,
            confined,
            |u, g| upg.is_strict_upg(u, g),
        )?;
        current = next;
    }

    Ok((current, confined))
}

struct UpgMemo<F> {
    check: F,
    cached: Option<(u32, bool)>,
}

impl<F: FnMut(u32, u32) -> bool> UpgMemo<F> {
    fn new(check: F) -> Self {
        Self {
            check,
            cached: None,
        }
    }

    fn is_strict_upg(&mut self, euid: u32, gid: u32) -> bool {
        if let Some((cached_gid, result)) = self.cached
            && cached_gid == gid
        {
            return result;
        }
        let result = (self.check)(euid, gid);
        self.cached = Some((gid, result));
        result
    }
}

fn check_dir_stat_with<F>(
    fd: BorrowedFd<'_>,
    st: &Stat,
    must_be_user_owned: bool,
    euid: u32,
    confined_to_euid: bool,
    is_upg: F,
) -> Result<bool, UpdaterError>
where
    F: FnMut(u32, u32) -> bool,
{
    if FileType::from_raw_mode(st.st_mode) != FileType::Directory {
        return Err(UpdaterError::UnsafePath(
            "path component is not a directory",
        ));
    }
    check_dir_policy(
        st.st_uid,
        st.st_gid,
        raw_mode(st),
        must_be_user_owned,
        euid,
        confined_to_euid,
        is_upg,
        || dir_has_no_posix_acl(fd),
    )
}

/// Returns `true` strictly when the opened directory fd is confirmed to carry no
/// extended POSIX.1e access ACL (`system.posix_acl_access`). Fails closed (`false`)
/// if an ACL is present or on any unexpected xattr error, because extended POSIX ACLs
/// map `ACL_MASK` onto the `0o070` group mode bits while keeping `st_gid == euid`'s UPG.
fn dir_has_no_posix_acl(fd: BorrowedFd<'_>) -> bool {
    #[cfg(target_os = "linux")]
    {
        matches!(
            rustix::fs::fgetxattr_query(fd, "system.posix_acl_access"),
            Err(Errno::NODATA | Errno::OPNOTSUPP | Errno::NOSYS)
        )
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = fd;
        true
    }
}

#[expect(clippy::too_many_arguments)]
pub(crate) fn check_dir_policy<F, A>(
    st_uid: u32,
    st_gid: u32,
    mode: u32,
    must_be_user_owned: bool,
    euid: u32,
    confined_to_euid: bool,
    mut is_upg: F,
    mut has_no_posix_acl: A,
) -> Result<bool, UpdaterError>
where
    F: FnMut(u32, u32) -> bool,
    A: FnMut() -> bool,
{
    let owner_ok = if must_be_user_owned {
        st_uid == euid
    } else {
        st_uid == 0 || st_uid == euid
    };
    if !owner_ok {
        return Err(UpdaterError::UnsafePath(
            "directory component has unexpected owner",
        ));
    }

    if st_uid == euid {
        if confined_to_euid {
            // Beneath an `euid`-confined ancestor (`0700` or `07x0` with strict UPG and
            // no extended POSIX ACL), `euid`-owned non-symlink child directories (for
            // example `~/.local/share/icons` 0777 or `~/.local/share/gitturtle` 0775)
            // cannot be traversed by other local users.
            return Ok(true);
        }

        // Outside a confined ancestor, world-write (`0o002`) is never permitted.
        if (mode & 0o002) != 0 {
            return Err(UpdaterError::UnsafePath(
                "directory component is group- or world-writable",
            ));
        }

        let mut cached_upg_and_acl: Option<bool> = None;
        let mut check_upg_without_acl = || {
            *cached_upg_and_acl.get_or_insert_with(|| is_upg(euid, st_gid) && has_no_posix_acl())
        };

        // Permit group-write (`0o020`, e.g. 0775 under `umask 0002`) on `euid`-owned dirs
        // only when `st_gid` is proven to be a strict single-user private group AND no
        // extended POSIX ACL is present on the directory.
        if (mode & 0o020) != 0 && !check_upg_without_acl() {
            return Err(UpdaterError::UnsafePath(
                "directory component is group- or world-writable",
            ));
        }

        // Pure `0700` (`(mode & 0o077) == 0`) zeroes `ACL_MASK`, masking all extended ACL
        // entries; `07x0` confinement additionally requires strict UPG and no POSIX ACL.
        let now_confined = (mode & 0o077) == 0 || ((mode & 0o007) == 0 && check_upg_without_acl());
        Ok(now_confined)
    } else {
        // Root-owned ancestor (`st_uid == 0`, reachable only when `!must_be_user_owned`).
        if (mode & 0o022) != 0 {
            return Err(UpdaterError::UnsafePath(
                "directory component is group- or world-writable",
            ));
        }
        Ok(confined_to_euid)
    }
}

/// Proves via bounded `O_NOFOLLOW` root-owned regular-file reads of `/etc/nsswitch.conf`,
/// `/etc/passwd`, and `/etc/group` (zero `unsafe`) that `gid` is a strict single-user
/// private group belonging solely to `euid`. Fails closed on any error, remote NSS,
/// shared group, duplicate UID/GID/name, symlink, or unexpected file permissions.
fn is_strict_upg(euid: u32, gid: u32) -> bool {
    if euid == 0 || gid == 0 {
        return false;
    }
    let Ok(root_fd) = openat(
        CWD,
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) else {
        return false;
    };
    let Ok(root_st) = fstat(&root_fd) else {
        return false;
    };
    if FileType::from_raw_mode(root_st.st_mode) != FileType::Directory
        || root_st.st_uid != 0
        || (raw_mode(&root_st) & 0o022) != 0
    {
        return false;
    }
    let Ok(etc_fd) = openat(
        &root_fd,
        "etc",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) else {
        return false;
    };
    let Ok(etc_st) = fstat(&etc_fd) else {
        return false;
    };
    if FileType::from_raw_mode(etc_st.st_mode) != FileType::Directory
        || etc_st.st_uid != 0
        || (raw_mode(&etc_st) & 0o022) != 0
    {
        return false;
    }

    let Some(nsswitch) =
        read_root_etc_file(etc_fd.as_fd(), "nsswitch.conf", MAX_ETC_NSSWITCH_BYTES)
    else {
        return false;
    };
    let Some(passwd) = read_root_etc_file(etc_fd.as_fd(), "passwd", MAX_ETC_ACCOUNT_BYTES) else {
        return false;
    };
    let Some(group) = read_root_etc_file(etc_fd.as_fd(), "group", MAX_ETC_ACCOUNT_BYTES) else {
        return false;
    };

    is_strict_upg_from_tables(euid, gid, &nsswitch, &passwd, &group)
}

fn read_root_etc_file(etc_fd: BorrowedFd<'_>, name: &str, max_bytes: usize) -> Option<String> {
    let fd = openat(
        etc_fd,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .ok()?;
    let st = fstat(&fd).ok()?;
    if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
        || st.st_uid != 0
        || (raw_mode(&st) & 0o022) != 0
    {
        return None;
    }
    let size = file_size(&st).ok()?;
    if size > max_bytes as u64 {
        return None;
    }

    let file = std::fs::File::from(fd);
    let cap_plus_one = (max_bytes as u64).saturating_add(1);
    let mut bytes = Vec::with_capacity(usize::try_from(size).unwrap_or(0).min(max_bytes));
    file.take(cap_plus_one).read_to_end(&mut bytes).ok()?;
    if bytes.len() > max_bytes {
        return None;
    }
    String::from_utf8(bytes).ok()
}

pub(crate) fn is_strict_upg_from_tables(
    euid: u32,
    gid: u32,
    nsswitch: &str,
    passwd: &str,
    group: &str,
) -> bool {
    if euid == 0 || gid == 0 {
        return false;
    }
    if !nsswitch_is_strictly_local(nsswitch) {
        return false;
    }

    // Parse `/etc/passwd` strictly: exactly 7 fields per line, no NIS +/- lines,
    // unique `uid == euid` with `primary_gid == gid`, no other user sharing `gid`,
    // and unique username matching `target_user`.
    let mut matched_user: Option<&str> = None;
    for line in passwd.lines() {
        if line.is_empty()
            || line.starts_with('+')
            || line.starts_with('-')
            || line.starts_with('#')
        {
            return false;
        }
        let mut fields = line.split(':');
        let Some(name) = fields.next() else {
            return false;
        };
        let Some(_pw) = fields.next() else {
            return false;
        };
        let Some(uid_str) = fields.next() else {
            return false;
        };
        let Some(gid_str) = fields.next() else {
            return false;
        };
        let Some(_gecos) = fields.next() else {
            return false;
        };
        let Some(_home) = fields.next() else {
            return false;
        };
        let Some(_shell) = fields.next() else {
            return false;
        };
        if fields.next().is_some() {
            return false;
        }
        if name.is_empty() || name.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
            return false;
        }
        let Some(entry_uid) = parse_strict_u32(uid_str) else {
            return false;
        };
        let Some(entry_gid) = parse_strict_u32(gid_str) else {
            return false;
        };

        if entry_uid == euid {
            if matched_user.is_some() || entry_gid != gid {
                return false;
            }
            matched_user = Some(name);
        } else if entry_gid == gid {
            // Another account shares this primary GID.
            return false;
        }
    }
    let Some(target_user) = matched_user else {
        return false;
    };

    // Second pass over `/etc/passwd` to fail closed on duplicate usernames with distinct UIDs.
    let mut name_matches = 0usize;
    for line in passwd.lines() {
        if let Some((name, _)) = line.split_once(':')
            && name == target_user
        {
            name_matches += 1;
        }
    }
    if name_matches != 1 {
        return false;
    }

    // Parse `/etc/group` strictly: exactly 4 fields per line, no NIS +/- lines,
    // unique `gid` whose name equals `target_user`, no duplicate group name, and
    // zero supplementary members other than `target_user`.
    let mut matched_group = false;
    for line in group.lines() {
        if line.is_empty()
            || line.starts_with('+')
            || line.starts_with('-')
            || line.starts_with('#')
        {
            return false;
        }
        let mut fields = line.split(':');
        let Some(group_name) = fields.next() else {
            return false;
        };
        let Some(_pw) = fields.next() else {
            return false;
        };
        let Some(gid_str) = fields.next() else {
            return false;
        };
        let Some(members_str) = fields.next() else {
            return false;
        };
        if fields.next().is_some() {
            return false;
        }
        if group_name.is_empty() || group_name.bytes().any(|b| b <= 0x20 || b >= 0x7f) {
            return false;
        }
        let Some(entry_gid) = parse_strict_u32(gid_str) else {
            return false;
        };

        if entry_gid == gid {
            if matched_group || group_name != target_user {
                return false;
            }
            if !members_str.is_empty() {
                for member in members_str.split(',') {
                    if member.is_empty() || member != target_user {
                        return false;
                    }
                }
            }
            matched_group = true;
        } else if group_name == target_user {
            // Duplicate group name with a different GID.
            return false;
        }
    }

    matched_group
}

fn parse_strict_u32(raw: &str) -> Option<u32> {
    if raw.is_empty() || !raw.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    raw.parse::<u32>().ok()
}

fn nsswitch_is_strictly_local(nsswitch: &str) -> bool {
    let mut logical_lines = Vec::new();
    let mut current = String::new();
    for raw_line in nsswitch.lines() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        let without_comment = match line.split_once('#') {
            Some((before, _)) => before,
            None => line,
        };
        if let Some(prefix) = without_comment.strip_suffix('\\') {
            current.push_str(prefix);
            current.push(' ');
        } else {
            current.push_str(without_comment);
            logical_lines.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        logical_lines.push(current);
    }

    let mut passwd_ok = false;
    let mut group_ok = false;
    let mut initgroups_seen = false;

    for logical in logical_lines {
        let trimmed = logical.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Some((db, rest)) = trimmed.split_once(':') else {
            return false;
        };
        let db_lower = db.trim().to_ascii_lowercase();
        match db_lower.as_str() {
            "passwd" => {
                if passwd_ok || !nss_sources_local_only(rest, false) {
                    return false;
                }
                passwd_ok = true;
            }
            "group" => {
                if group_ok || !nss_sources_local_only(rest, true) {
                    return false;
                }
                group_ok = true;
            }
            "initgroups" => {
                if initgroups_seen || !nss_sources_local_only(rest, false) {
                    return false;
                }
                initgroups_seen = true;
            }
            _ => {}
        }
    }

    passwd_ok && group_ok
}

fn nss_sources_local_only(spec: &str, allow_merge: bool) -> bool {
    let mut sources = Vec::new();
    let mut rest = spec.trim();
    while !rest.is_empty() {
        if rest.starts_with('[') {
            if sources.is_empty() {
                return false;
            }
            let Some(end) = rest.find(']') else {
                return false;
            };
            let inside = &rest[1..end];
            if !nss_action_allowed(inside, allow_merge) {
                return false;
            }
            rest = rest[end + 1..].trim_start();
        } else {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '[')
                .unwrap_or(rest.len());
            let token = &rest[..end];
            if token.is_empty() {
                return false;
            }
            sources.push(token);
            rest = rest[end..].trim_start();
        }
    }

    matches!(sources.as_slice(), ["files"] | ["files", "systemd"])
}

fn nss_action_allowed(inside: &str, allow_merge: bool) -> bool {
    let mut count = 0usize;
    for item in inside.split_ascii_whitespace() {
        count += 1;
        let (negated, expr) = match item.strip_prefix('!') {
            Some(stripped) => (true, stripped),
            None => (false, item),
        };
        let Some((status, action)) = expr.split_once('=') else {
            return false;
        };
        let is_success = status.eq_ignore_ascii_case("success");
        let is_non_success = status.eq_ignore_ascii_case("notfound")
            || status.eq_ignore_ascii_case("unavail")
            || status.eq_ignore_ascii_case("tryagain");
        if !is_success && !is_non_success {
            return false;
        }
        let action_ok = if negated {
            // Negating `SUCCESS` (`[!SUCCESS=return]`) would continue past a match in `files`.
            is_non_success && action.eq_ignore_ascii_case("return")
        } else {
            action.eq_ignore_ascii_case("return")
                || (allow_merge && is_success && action.eq_ignore_ascii_case("merge"))
        };
        if !action_ok {
            return false;
        }
    }
    count > 0
}

/// Stages, verifies, extracts, and probes a signed Linux update inside a private `0700`
/// same-filesystem staging directory under `<home>/.local/bin`, holding an exclusive
/// non-blocking `flock` until the returned [`StagedUpdate`] is applied or cleaned up.
#[expect(clippy::too_many_arguments)]
pub fn stage_linux_update(
    transport: &dyn HttpTransport,
    keyring: &KeyRing,
    installed: &InstalledIdentity,
    highest_seen_build: u64,
    manifest: &LinuxManifest,
    manifest_keynum: KeyNum,
    paths: &InstallPaths,
    expected_exe_identity: Option<(u64, u64)>,
    cancel: &AtomicBool,
    on_progress: Option<ProgressCallback<'_>>,
) -> Result<StagedUpdate, UpdaterError> {
    if cancel.load(Ordering::Relaxed) {
        return Err(UpdaterError::Cancelled);
    }

    let installed_ver = SemVer::parse_strict(&installed.version)?;
    validate_build_number(installed.build)?;
    check_candidate_upgrade(
        installed_ver,
        installed.build,
        highest_seen_build,
        manifest.semver,
        manifest.build,
    )?;

    let asset = manifest.target_asset(&installed.target)?;
    let bundle_stem = expected_linux_bundle_stem(
        &manifest.version,
        &manifest.source_revision,
        &installed.target,
    )?;

    let uid = rustix::process::getuid().as_raw();
    let euid = rustix::process::geteuid().as_raw();
    let gid = rustix::process::getgid().as_raw();
    let egid = rustix::process::getegid().as_raw();
    if euid == 0 || uid != euid || gid != egid {
        return Err(UpdaterError::NotSelfUpdatable(
            "refusing self-update under root or elevated privileges",
        ));
    }

    validate_canonical_abs_path(&paths.home, "HOME must be a canonical absolute path")?;
    validate_canonical_abs_path(
        &paths.xdg_data_home,
        "XDG_DATA_HOME must be a canonical absolute path",
    )?;

    let bin_dir = paths.home.join(".local/bin");
    let (bin_dir_fd, _) = walk_dir_nofollow(&bin_dir, &paths.home, euid)?;
    check_mount_flags(bin_dir_fd.as_fd())?;

    let expected_bin_dev_ino =
        verify_installed_binary(bin_dir_fd.as_fd(), euid, expected_exe_identity)?;

    let lock_fd = acquire_update_lock(bin_dir_fd.as_fd(), euid)?;
    let (stage_dir_name, stage_dir_fd) =
        create_private_stage_dir(bin_dir_fd.as_fd(), STAGE_DIR_PREFIX, euid)?;

    let mut stage = StagedUpdate {
        _lock_fd: lock_fd,
        bin_dir_fd,
        bin_dir_path: bin_dir,
        stage_dir_name,
        stage_dir_fd,
        home: paths.home.clone(),
        xdg_data_home: paths.xdg_data_home.clone(),
        xdg_root_confined: false,
        installed_build: installed.build,
        expected_bin_dev_ino,
        extracted: ExtractedBundle::default(),
        euid,
        cleaned: false,
        #[cfg(any(test, feature = "test-support"))]
        fail_point: None,
    };

    // Fetch and strictly parse detached archive signature; require same keynum as manifest.
    let sig_bytes = transport.fetch_bytes(
        &asset.signature_url,
        RequestKind::PayloadInitial,
        MAX_MINISIG_BYTES,
        MANIFEST_TIMEOUT_SECS,
        cancel,
    )?;
    let parsed_sig = ParsedSignature::decode_strict(&sig_bytes)?;
    if parsed_sig.keynum() != manifest_keynum {
        return Err(UpdaterError::KeyMismatch);
    }

    // Stream archive into an exclusive 0600 O_NOFOLLOW fd and keep it open across verify + extract.
    let archive_fd = openat(
        &stage.stage_dir_fd,
        ARCHIVE_STAGE_NAME,
        OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        mode_0600(),
    )
    .map_err(|_| UpdaterError::Io("failed creating staged archive file"))?;
    let mut archive_file = std::fs::File::from(archive_fd);

    let downloaded = transport.download_to_file(
        &asset.url,
        RequestKind::PayloadInitial,
        &mut archive_file,
        asset.size,
        PAYLOAD_TIMEOUT_SECS,
        cancel,
        on_progress,
    )?;
    if downloaded != asset.size {
        return Err(UpdaterError::TransportFailed(
            "downloaded archive size differs from signed manifest",
        ));
    }

    let archive_st =
        fstat(&archive_file).map_err(|_| UpdaterError::Io("failed stating staged archive file"))?;
    if FileType::from_raw_mode(archive_st.st_mode) != FileType::RegularFile
        || nlink(&archive_st) != 1
        || file_size(&archive_st)? != asset.size
    {
        return Err(UpdaterError::UnsafePath(
            "staged archive file failed inode or size check",
        ));
    }

    // Rewind the exact open fd to verify BLAKE2b+Ed25519 and SHA-256 simultaneously.
    archive_file
        .seek(SeekFrom::Start(0))
        .map_err(|_| UpdaterError::Io("failed rewinding staged archive for verification"))?;
    let mut verifier = VerifiedStream::new(keyring, &parsed_sig, Some(manifest_keynum))?;
    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdaterError::Cancelled);
        }
        match archive_file.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => {
                verifier.update(&buf[..n]);
                if verifier.bytes_hashed() > asset.size {
                    return Err(UpdaterError::SizeCapExceeded(
                        "staged archive exceeded manifest size during verification",
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => {
                return Err(UpdaterError::Io(
                    "failed reading staged archive during verification",
                ));
            }
        }
    }
    if verifier.bytes_hashed() != asset.size {
        return Err(UpdaterError::InvalidSignature(
            "staged archive byte count changed during verification",
        ));
    }
    let expected_comment = manifest.canonical_archive_comment(&installed.target, asset);
    verifier.finalize(&asset.sha256, &expected_comment)?;

    // Rewind the SAME open verified fd for extraction — never reopen by path.
    archive_file
        .seek(SeekFrom::Start(0))
        .map_err(|_| UpdaterError::Io("failed rewinding verified archive for extraction"))?;
    stage.extracted =
        extract_tar_gz_to_dir(&mut archive_file, stage.stage_dir_fd.as_fd(), &bundle_stem)?;
    drop(archive_file);
    let _ = unlinkat(&stage.stage_dir_fd, ARCHIVE_STAGE_NAME, AtFlags::empty());

    // Validate staged bin/gitturtle regular file, nlink == 1, chmod 0755.
    let staged_bin_dir = openat(
        &stage.stage_dir_fd,
        "bin",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::InvalidArchive("staged bin directory missing or symlinked"))?;
    let staged_bin_fd = openat(
        &staged_bin_dir,
        "gitturtle",
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::InvalidArchive("staged bin/gitturtle missing or symlinked"))?;
    let staged_bin_st = fstat(&staged_bin_fd)
        .map_err(|_| UpdaterError::Io("failed stating staged bin/gitturtle"))?;
    if FileType::from_raw_mode(staged_bin_st.st_mode) != FileType::RegularFile
        || nlink(&staged_bin_st) != 1
        || staged_bin_st.st_uid != euid
    {
        return Err(UpdaterError::UnsafePath(
            "staged bin/gitturtle failed regular-file, nlink, or ownership check",
        ));
    }
    fchmod(&staged_bin_fd, mode_0755())
        .map_err(|_| UpdaterError::Io("failed setting 0755 mode on staged bin/gitturtle"))?;

    #[cfg(any(test, feature = "test-support"))]
    let run_elf_and_probe = !paths.skip_elf_and_probe_for_test;
    #[cfg(not(any(test, feature = "test-support")))]
    let run_elf_and_probe = true;

    if run_elf_and_probe {
        let mut staged_bin_file = std::fs::File::from(staged_bin_fd);
        inspect_elf64_file(&mut staged_bin_file, &installed.target)?;
        drop(staged_bin_file);

        let probe_path = stage
            .bin_dir_path
            .join(&stage.stage_dir_name)
            .join("bin/gitturtle");
        let mut cmd = Command::new(&probe_path);
        cmd.env_clear().current_dir("/").arg("--build-info");
        let output = run_bounded_command(
            &mut cmd,
            MAX_BUILD_INFO_BYTES,
            Duration::from_secs(PROBE_TIMEOUT_SECS),
            cancel,
            "staged binary --build-info probe timed out",
            "staged binary --build-info output exceeded 16 KiB",
        )?;
        if !output.status.success() {
            return Err(UpdaterError::IdentityMismatch(
                "staged binary --build-info probe exited non-zero",
            ));
        }
        verify_build_info_json(&output.stdout, manifest, &installed.target)?;
    }

    Ok(stage)
}

/// Verified, extracted update waiting for active Git writes to drain before atomic swap.
///
/// Dropping without calling [`Self::apply`] or [`Self::cleanup`] automatically deletes
/// the private staging directory (call [`Self::cleanup`] explicitly before `process::exit`).
pub struct StagedUpdate {
    _lock_fd: OwnedFd,
    bin_dir_fd: OwnedFd,
    bin_dir_path: PathBuf,
    stage_dir_name: String,
    stage_dir_fd: OwnedFd,
    home: PathBuf,
    xdg_data_home: PathBuf,
    xdg_root_confined: bool,
    installed_build: u64,
    expected_bin_dev_ino: (u64, u64),
    extracted: ExtractedBundle,
    euid: u32,
    cleaned: bool,
    #[cfg(any(test, feature = "test-support"))]
    fail_point: Option<SwapFailPoint>,
}

impl StagedUpdate {
    /// Returns the extracted bundle summary.
    #[must_use]
    pub fn extracted(&self) -> &ExtractedBundle {
        &self.extracted
    }

    /// Injects a deterministic failure point during [`Self::apply`] to test rollback.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_fail_point(&mut self, point: SwapFailPoint) {
        self.fail_point = Some(point);
    }

    /// Explicitly removes the private staging directory and releases the update lock.
    pub fn cleanup(mut self) {
        self.remove_stage_dir();
    }

    fn remove_stage_dir(&mut self) {
        if !self.cleaned {
            let _ = remove_dir_tree_at(self.bin_dir_fd.as_fd(), &self.stage_dir_name);
            self.cleaned = true;
        }
    }

    /// Performs the transactional atomic swap of `bin/gitturtle` and `$XDG_DATA_HOME`
    /// metadata (`licenses/`, `build-info.json`, `README.md`, `icons/`).
    ///
    /// On any error after replacing the binary, rolls back both `gitturtle` (from
    /// `.gitturtle-prev-*`) and every swapped `$XDG_DATA_HOME` entry before returning
    /// [`UpdaterError::SwapRolledBack`] (or [`UpdaterError::SwapFailed`] if rollback
    /// itself could not finish).
    pub fn apply(mut self) -> Result<AppliedSwap, UpdaterError> {
        let (xdg_root_fd, xdg_root_confined) =
            open_or_create_xdg_root(&self.home, &self.xdg_data_home, self.euid)?;
        self.xdg_root_confined = xdg_root_confined;
        let (data_gitturtle_fd, _) = ensure_dir_nofollow(
            xdg_root_fd.as_fd(),
            &["gitturtle"],
            self.euid,
            mode_0755(),
            self.xdg_root_confined,
        )?;

        // Stage updated metadata/licenses/icons inside a same-FS 0700 dir under $XDG_DATA_HOME/gitturtle.
        let (data_stage_name, data_stage_fd) =
            create_private_stage_dir(data_gitturtle_fd.as_fd(), DATA_STAGE_DIR_PREFIX, self.euid)?;

        let prep_result = self.stage_data_files(data_stage_fd.as_fd());
        let staged_icons = match prep_result {
            Ok(icons) => icons,
            Err(err) => {
                let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
                self.remove_stage_dir();
                return Err(err);
            }
        };

        // Recheck `(st_dev, st_ino)` and regular-file mode of `bin/gitturtle` without following symlinks.
        let Ok(current_bin_st) = statat(&self.bin_dir_fd, "gitturtle", AtFlags::SYMLINK_NOFOLLOW)
        else {
            let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
            self.remove_stage_dir();
            return Err(UpdaterError::UnsafePath(
                "installed bin/gitturtle disappeared before swap",
            ));
        };
        if FileType::from_raw_mode(current_bin_st.st_mode) != FileType::RegularFile
            || current_bin_st.st_uid != self.euid
            || (raw_mode(&current_bin_st) & 0o7022) != 0
            || dev_ino(&current_bin_st) != self.expected_bin_dev_ino
        {
            let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
            self.remove_stage_dir();
            return Err(UpdaterError::UnsafePath(
                "installed bin/gitturtle changed on disk before swap",
            ));
        }

        let backup_suffix = match random_hex(4) {
            Ok(hex) => hex,
            Err(err) => {
                let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
                self.remove_stage_dir();
                return Err(err);
            }
        };
        let backup_name = format!("{BACKUP_PREFIX}{}-{backup_suffix}", self.installed_build);

        // Duplicate lock and directory descriptors BEFORE mutating disk so no fallible
        // fd duplication occurs after `renameat`.
        let applied_bin_dir_fd = match dup_dir_fd(self.bin_dir_fd.as_fd()) {
            Ok(fd) => fd,
            Err(err) => {
                let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
                self.remove_stage_dir();
                return Err(err);
            }
        };
        let applied_lock_fd = match dup_fd(self._lock_fd.as_fd()) {
            Ok(fd) => fd,
            Err(err) => {
                let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
                self.remove_stage_dir();
                return Err(err);
            }
        };

        // Create hardlink backup with explicit `AtFlags::empty()` (no symlink following).
        if linkat(
            &self.bin_dir_fd,
            "gitturtle",
            &self.bin_dir_fd,
            &backup_name,
            AtFlags::empty(),
        )
        .is_err()
        {
            let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
            self.remove_stage_dir();
            return Err(UpdaterError::SwapFailed(
                "failed creating hardlink backup of installed executable",
            ));
        }
        if fsync(&self.bin_dir_fd).is_err() {
            let _ = unlinkat(&self.bin_dir_fd, &backup_name, AtFlags::empty());
            let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
            self.remove_stage_dir();
            return Err(UpdaterError::SwapFailed(
                "failed syncing backup hardlink in ~/.local/bin",
            ));
        }

        let Ok(stage_bin_dir) = openat(
            &self.stage_dir_fd,
            "bin",
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) else {
            let _ = unlinkat(&self.bin_dir_fd, &backup_name, AtFlags::empty());
            let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
            self.remove_stage_dir();
            return Err(UpdaterError::SwapFailed("staged bin directory unavailable"));
        };

        // Atomically replace ~/.local/bin/gitturtle.
        if renameat(&stage_bin_dir, "gitturtle", &self.bin_dir_fd, "gitturtle").is_err() {
            let _ = unlinkat(&self.bin_dir_fd, &backup_name, AtFlags::empty());
            let _ = remove_dir_tree_at(data_gitturtle_fd.as_fd(), &data_stage_name);
            self.remove_stage_dir();
            return Err(UpdaterError::SwapFailed(
                "failed atomically renaming new executable into place",
            ));
        }
        drop(stage_bin_dir);
        let bin_sync_err = fsync(&self.bin_dir_fd).is_err();

        // Transfer ownership of lock and staging handles into `AppliedSwap` so `Drop` on `self`
        // does not tear them down prematurely.
        self.cleaned = true;
        let has_licenses = !self.extracted.license_files.is_empty();
        #[cfg(any(test, feature = "test-support"))]
        let fail_point = self.fail_point;

        let executable_path = self.bin_dir_path.join("gitturtle");
        let bin_stage_name = std::mem::take(&mut self.stage_dir_name);
        let euid = self.euid;
        let xdg_root_confined = self.xdg_root_confined;

        let mut applied = AppliedSwap {
            _lock_fd: applied_lock_fd,
            bin_dir_fd: applied_bin_dir_fd,
            executable_path,
            bin_stage_name,
            backup_name,
            xdg_root_fd,
            xdg_root_confined,
            data_gitturtle_fd,
            data_stage_name,
            data_stage_fd,
            undo: Vec::new(),
            euid,
            cleaned: false,
        };

        let swap_step: Result<(), &'static str> = (|| {
            if bin_sync_err {
                return Err("failed syncing ~/.local/bin after executable swap");
            }
            #[cfg(any(test, feature = "test-support"))]
            if fail_point == Some(SwapFailPoint::AfterBinaryRename) {
                return Err("injected failure after binary rename");
            }

            // 1. Atomically swap `licenses/` (pruning removed files via backup dir rename).
            applied.swap_licenses_dir(has_licenses)?;
            #[cfg(any(test, feature = "test-support"))]
            if fail_point == Some(SwapFailPoint::AfterLicensesSwap) {
                return Err("injected failure after licenses swap");
            }

            // 2. Atomically swap `build-info.json`.
            applied.swap_data_file(
                &["gitturtle"],
                "build-info.json",
                "new-build-info.json",
                "bak-build-info.json",
            )?;
            #[cfg(any(test, feature = "test-support"))]
            if fail_point == Some(SwapFailPoint::AfterBuildInfoSwap) {
                return Err("injected failure after build-info swap");
            }

            // 3. Atomically swap `README.md`.
            applied.swap_data_file(
                &["gitturtle"],
                "README.md",
                "new-README.md",
                "bak-README.md",
            )?;

            // 4. Atomically swap allowlisted icon files under `$XDG_DATA_HOME/icons/`.
            for (idx, icon) in staged_icons.iter().enumerate() {
                let bak_name = format!("bak-icon-{idx}");
                let parents: Vec<&str> = icon.dest_parents.iter().map(String::as_str).collect();
                applied.swap_data_file(&parents, &icon.dest_leaf, &icon.staged_name, &bak_name)?;
            }

            Ok(())
        })();

        if let Err(reason) = swap_step {
            return match applied.rollback_inner() {
                Ok(()) => Err(UpdaterError::SwapRolledBack(reason)),
                Err(_) => Err(UpdaterError::SwapFailed(reason)),
            };
        }

        Ok(applied)
    }

    fn stage_data_files(
        &self,
        data_stage_fd: BorrowedFd<'_>,
    ) -> Result<Vec<StagedIcon>, UpdaterError> {
        copy_rel_file_nofollow(
            self.stage_dir_fd.as_fd(),
            "build-info.json",
            data_stage_fd,
            "new-build-info.json",
            mode_0644(),
        )?;
        copy_rel_file_nofollow(
            self.stage_dir_fd.as_fd(),
            "README.md",
            data_stage_fd,
            "new-README.md",
            mode_0644(),
        )?;

        if !self.extracted.license_files.is_empty() {
            for rel in &self.extracted.license_files {
                let parts: Vec<&str> = rel.split('/').collect();
                let Some((leaf, parents)) = parts.split_last() else {
                    continue;
                };
                let (dst_parent, _) =
                    ensure_dir_nofollow(data_stage_fd, parents, self.euid, mode_0755(), true)?;
                copy_rel_file_nofollow(
                    self.stage_dir_fd.as_fd(),
                    rel,
                    dst_parent.as_fd(),
                    leaf,
                    mode_0644(),
                )?;
            }
        }

        let mut icons = Vec::new();
        for (idx, rel) in self.extracted.icon_files.iter().enumerate() {
            let Some((dest_parents, dest_leaf)) = map_icon_destination(rel) else {
                continue;
            };
            let staged_name = format!("new-icon-{idx}");
            copy_rel_file_nofollow(
                self.stage_dir_fd.as_fd(),
                rel,
                data_stage_fd,
                &staged_name,
                mode_0644(),
            )?;
            icons.push(StagedIcon {
                staged_name,
                dest_parents,
                dest_leaf,
            });
        }

        fsync(data_stage_fd)
            .map_err(|_| UpdaterError::Io("failed syncing metadata staging directory"))?;
        Ok(icons)
    }
}

impl Drop for StagedUpdate {
    fn drop(&mut self) {
        self.remove_stage_dir();
    }
}

struct StagedIcon {
    staged_name: String,
    dest_parents: Vec<String>,
    dest_leaf: String,
}

enum UndoAction {
    File {
        dest_parents: Vec<String>,
        dest_leaf: String,
        backup_name: Option<String>,
    },
    LicensesDir {
        had_previous: bool,
        installed_new: bool,
        backup_name: String,
    },
}

/// Handle representing a completed transactional swap.
///
/// Call [`Self::rollback`] if relaunch fails, or call [`Self::cleanup_staging`]
/// explicitly **before** `std::process::exit(0)` so staging directories are removed
/// while keeping `.gitturtle-prev-*` for clean-startup pruning via [`prune_previous_backups`].
pub struct AppliedSwap {
    _lock_fd: OwnedFd,
    bin_dir_fd: OwnedFd,
    executable_path: PathBuf,
    bin_stage_name: String,
    backup_name: String,
    xdg_root_fd: OwnedFd,
    xdg_root_confined: bool,
    data_gitturtle_fd: OwnedFd,
    data_stage_name: String,
    data_stage_fd: OwnedFd,
    undo: Vec<UndoAction>,
    euid: u32,
    cleaned: bool,
}

impl AppliedSwap {
    /// Returns the path to the newly swapped `~/.local/bin/gitturtle` binary.
    #[must_use]
    pub fn executable_path(&self) -> &Path {
        &self.executable_path
    }

    /// Returns the `.gitturtle-prev-*` backup filename inside `~/.local/bin`.
    #[must_use]
    pub fn backup_filename(&self) -> &str {
        &self.backup_name
    }

    /// Rolls back both `~/.local/bin/gitturtle` and all swapped `$XDG_DATA_HOME` metadata,
    /// then cleans up both staging directories.
    pub fn rollback(mut self) -> Result<(), UpdaterError> {
        self.rollback_inner()
    }

    /// Explicitly deletes both private staging directories without removing `.gitturtle-prev-*`.
    /// Must be called before `std::process::exit(0)`.
    pub fn cleanup_staging(mut self) {
        self.remove_staging_dirs();
    }

    fn remove_staging_dirs(&mut self) {
        if !self.cleaned {
            if !self.bin_stage_name.is_empty() {
                let _ = remove_dir_tree_at(self.bin_dir_fd.as_fd(), &self.bin_stage_name);
            }
            if !self.data_stage_name.is_empty() {
                let _ = remove_dir_tree_at(self.data_gitturtle_fd.as_fd(), &self.data_stage_name);
            }
            self.cleaned = true;
        }
    }

    fn swap_licenses_dir(&mut self, has_new_licenses: bool) -> Result<(), &'static str> {
        const BACKUP_DIR_NAME: &str = "bak-licenses";
        let had_previous = match statat(
            &self.data_gitturtle_fd,
            "licenses",
            AtFlags::SYMLINK_NOFOLLOW,
        ) {
            Ok(st) => {
                if FileType::from_raw_mode(st.st_mode) != FileType::Directory
                    || st.st_uid != self.euid
                {
                    return Err("existing licenses path is not a user-owned directory");
                }
                true
            }
            Err(Errno::NOENT) => false,
            Err(_) => return Err("failed stating existing licenses directory"),
        };

        if !had_previous && !has_new_licenses {
            return Ok(());
        }

        if had_previous {
            renameat(
                &self.data_gitturtle_fd,
                "licenses",
                &self.data_stage_fd,
                BACKUP_DIR_NAME,
            )
            .map_err(|_| "failed moving previous licenses directory to backup")?;
            self.undo.push(UndoAction::LicensesDir {
                had_previous: true,
                installed_new: false,
                backup_name: BACKUP_DIR_NAME.to_owned(),
            });
        }

        if has_new_licenses {
            renameat(
                &self.data_stage_fd,
                "licenses",
                &self.data_gitturtle_fd,
                "licenses",
            )
            .map_err(|_| "failed moving new licenses directory into place")?;
            if had_previous {
                if let Some(UndoAction::LicensesDir { installed_new, .. }) = self.undo.last_mut() {
                    *installed_new = true;
                }
            } else {
                self.undo.push(UndoAction::LicensesDir {
                    had_previous: false,
                    installed_new: true,
                    backup_name: BACKUP_DIR_NAME.to_owned(),
                });
            }
        }

        fsync(&self.data_gitturtle_fd).map_err(|_| "failed syncing licenses parent directory")?;
        Ok(())
    }

    fn swap_data_file(
        &mut self,
        dest_parents: &[&str],
        dest_leaf: &str,
        staged_name: &str,
        backup_name: &str,
    ) -> Result<(), &'static str> {
        let (parent_fd, _) = ensure_dir_nofollow(
            self.xdg_root_fd.as_fd(),
            dest_parents,
            self.euid,
            mode_0755(),
            self.xdg_root_confined,
        )
        .map_err(|_| "failed opening metadata destination directory safely")?;

        let existing_backup = match statat(&parent_fd, dest_leaf, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(st) => {
                if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile
                    || st.st_uid != self.euid
                {
                    return Err("existing metadata target is not a user-owned regular file");
                }
                linkat(
                    &parent_fd,
                    dest_leaf,
                    &self.data_stage_fd,
                    backup_name,
                    AtFlags::empty(),
                )
                .map_err(|_| "failed creating backup hardlink for metadata file")?;
                Some(backup_name.to_owned())
            }
            Err(Errno::NOENT) => None,
            Err(_) => return Err("failed stating existing metadata file"),
        };

        renameat(&self.data_stage_fd, staged_name, &parent_fd, dest_leaf)
            .map_err(|_| "failed atomically replacing metadata file")?;

        self.undo.push(UndoAction::File {
            dest_parents: dest_parents.iter().map(|&s| s.to_owned()).collect(),
            dest_leaf: dest_leaf.to_owned(),
            backup_name: existing_backup,
        });

        fsync(&parent_fd).map_err(|_| "failed syncing metadata destination directory")?;
        Ok(())
    }

    fn rollback_inner(&mut self) -> Result<(), UpdaterError> {
        let mut had_error = false;
        let mut preserve_data_stage = false;

        while let Some(action) = self.undo.pop() {
            match action {
                UndoAction::File {
                    dest_parents,
                    dest_leaf,
                    backup_name,
                } => {
                    let parent_refs: Vec<&str> = dest_parents.iter().map(String::as_str).collect();
                    match open_existing_dir_nofollow(
                        self.xdg_root_fd.as_fd(),
                        &parent_refs,
                        self.euid,
                        self.xdg_root_confined,
                    ) {
                        Ok(parent_fd) => {
                            let has_backup = backup_name.is_some();
                            let step_ok = match backup_name {
                                Some(bak) => {
                                    renameat(&self.data_stage_fd, &bak, &parent_fd, &dest_leaf)
                                        .is_ok()
                                }
                                None => matches!(
                                    unlinkat(&parent_fd, &dest_leaf, AtFlags::empty()),
                                    Ok(()) | Err(Errno::NOENT)
                                ),
                            };
                            if !step_ok {
                                had_error = true;
                                if has_backup {
                                    preserve_data_stage = true;
                                }
                            } else if fsync(&parent_fd).is_err() {
                                had_error = true;
                            }
                        }
                        Err(_) => {
                            had_error = true;
                            if backup_name.is_some() {
                                preserve_data_stage = true;
                            }
                        }
                    }
                }
                UndoAction::LicensesDir {
                    had_previous,
                    installed_new,
                    backup_name,
                } => {
                    if installed_new
                        && remove_dir_tree_at(self.data_gitturtle_fd.as_fd(), "licenses").is_err()
                    {
                        had_error = true;
                    }
                    if had_previous
                        && renameat(
                            &self.data_stage_fd,
                            &backup_name,
                            &self.data_gitturtle_fd,
                            "licenses",
                        )
                        .is_err()
                    {
                        had_error = true;
                        preserve_data_stage = true;
                    }
                    if fsync(&self.data_gitturtle_fd).is_err() {
                        had_error = true;
                    }
                }
            }
        }

        if renameat(
            &self.bin_dir_fd,
            &self.backup_name,
            &self.bin_dir_fd,
            "gitturtle",
        )
        .is_err()
            || fsync(&self.bin_dir_fd).is_err()
        {
            had_error = true;
        }

        if preserve_data_stage {
            // Preserve `data_stage_name` (holding un-restored backups such as `bak-licenses`)
            // so neither rollback cleanup nor `Drop` deletes them after a failed restore.
            self.data_stage_name.clear();
        }
        self.remove_staging_dirs();

        if had_error {
            Err(UpdaterError::SwapFailed(
                "rollback could not restore every replaced file",
            ))
        } else {
            Ok(())
        }
    }
}

impl Drop for AppliedSwap {
    fn drop(&mut self) {
        self.remove_staging_dirs();
    }
}

/// Relaunches the newly installed executable with **zero CLI arguments** so saved
/// session state restores open tabs cleanly. Callers must call
/// `single_instance::ListenerGuard::shutdown()` before invoking this helper.
pub fn spawn_relaunch(executable: &Path) -> Result<(), UpdaterError> {
    validate_canonical_abs_path(executable, "relaunch executable path must be absolute")?;
    let mut cmd = Command::new(executable);
    cmd.stdin(Stdio::null());
    cmd.spawn()
        .map(|_| ())
        .map_err(|_| UpdaterError::RelaunchFailed("failed spawning updated executable"))
}

/// Acquires the exclusive non-blocking update lock and unlinks stale `.gitturtle-prev-*`
/// regular backup files inside `<home>/.local/bin` via fd-relative `unlinkat` (never
/// following symlinks). Returns the number of backup files removed.
pub fn prune_previous_backups(home: &Path) -> Result<usize, UpdaterError> {
    let euid = rustix::process::geteuid().as_raw();
    let bin_dir = home.join(".local/bin");
    let (bin_dir_fd, _) = walk_dir_nofollow(&bin_dir, home, euid)?;
    let _lock_fd = acquire_update_lock(bin_dir_fd.as_fd(), euid)?;

    let list_fd = dup_dir_fd(bin_dir_fd.as_fd())?;
    let mut dir = Dir::new(list_fd)
        .map_err(|_| UpdaterError::Io("failed enumerating ~/.local/bin for backup pruning"))?;

    let mut candidates = Vec::new();
    for entry in &mut dir {
        let entry = entry.map_err(|_| UpdaterError::Io("failed reading directory entry"))?;
        let name_bytes = entry.file_name().to_bytes();
        if !name_bytes.starts_with(BACKUP_PREFIX.as_bytes())
            || name_bytes.contains(&b'/')
            || name_bytes.contains(&0)
        {
            continue;
        }
        if let Ok(name) = std::str::from_utf8(name_bytes) {
            candidates.push(name.to_owned());
        }
    }
    drop(dir);

    let mut removed = 0usize;
    for name in candidates {
        let Ok(st) = statat(&bin_dir_fd, &name, AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile || st.st_uid != euid {
            continue;
        }
        if unlinkat(&bin_dir_fd, &name, AtFlags::empty()).is_ok() {
            removed += 1;
        }
    }

    if removed > 0 {
        fsync(&bin_dir_fd)
            .map_err(|_| UpdaterError::Io("failed syncing ~/.local/bin after pruning backups"))?;
    }
    Ok(removed)
}

fn map_icon_destination(rel: &str) -> Option<(Vec<String>, String)> {
    if rel == "icons/app-icon.png" {
        return Some((vec!["icons".to_owned()], format!("{APPLICATION_ID}.png")));
    }
    let rest = rel.strip_prefix("icons/hicolor/")?;
    let expected_suffix = format!("/apps/{APPLICATION_ID}.png");
    let size_dir = rest.strip_suffix(&expected_suffix)?;
    let (w, h) = size_dir.split_once('x')?;
    if w.is_empty()
        || w.len() > 4
        || w != h
        || !w.bytes().all(|b| b.is_ascii_digit())
        || w.starts_with('0')
    {
        return None;
    }
    Some((
        vec![
            "icons".to_owned(),
            "hicolor".to_owned(),
            size_dir.to_owned(),
            "apps".to_owned(),
        ],
        format!("{APPLICATION_ID}.png"),
    ))
}

fn verify_installed_binary(
    bin_dir_fd: BorrowedFd<'_>,
    euid: u32,
    expected_identity: Option<(u64, u64)>,
) -> Result<(u64, u64), UpdaterError> {
    let bin_fd = openat(
        bin_dir_fd,
        "gitturtle",
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| {
        UpdaterError::UnsafePath("installed ~/.local/bin/gitturtle missing or symlinked")
    })?;
    let bin_st = fstat(&bin_fd)
        .map_err(|_| UpdaterError::UnsafePath("failed stating installed bin/gitturtle"))?;
    if FileType::from_raw_mode(bin_st.st_mode) != FileType::RegularFile {
        return Err(UpdaterError::UnsafePath(
            "installed bin/gitturtle is not a regular file",
        ));
    }
    if bin_st.st_uid != euid {
        return Err(UpdaterError::UnsafePath(
            "installed bin/gitturtle is not owned by the current user",
        ));
    }
    if (raw_mode(&bin_st) & 0o7022) != 0 {
        return Err(UpdaterError::UnsafePath(
            "installed bin/gitturtle has unsafe write or special permission bits",
        ));
    }

    let actual = dev_ino(&bin_st);
    if let Some(expected) = expected_identity {
        if actual != expected {
            return Err(UpdaterError::UnsafePath(
                "installed bin/gitturtle inode does not match running process",
            ));
        }
    } else {
        #[cfg(target_os = "linux")]
        {
            let proc_st = statat(CWD, "/proc/self/exe", AtFlags::empty()).map_err(|_| {
                UpdaterError::UnsafePath("unable to stat /proc/self/exe for inode check")
            })?;
            if dev_ino(&proc_st) != actual {
                return Err(UpdaterError::UnsafePath(
                    "installed bin/gitturtle inode does not match /proc/self/exe",
                ));
            }
        }
    }

    Ok(actual)
}

fn acquire_update_lock(bin_dir_fd: BorrowedFd<'_>, euid: u32) -> Result<OwnedFd, UpdaterError> {
    let fd = openat(
        bin_dir_fd,
        UPDATE_LOCK_FILENAME,
        OFlags::RDWR | OFlags::CREATE | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        mode_0600(),
    )
    .map_err(|_| UpdaterError::UnsafePath("failed opening update lock file safely"))?;
    let st = fstat(&fd).map_err(|_| UpdaterError::Io("failed stating update lock file"))?;
    if FileType::from_raw_mode(st.st_mode) != FileType::RegularFile || st.st_uid != euid {
        return Err(UpdaterError::UnsafePath(
            "update lock file is not a user-owned regular file",
        ));
    }
    if (raw_mode(&st) & 0o077) != 0 {
        fchmod(&fd, mode_0600())
            .map_err(|_| UpdaterError::UnsafePath("failed restricting update lock file mode"))?;
    }
    match flock(&fd, FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(fd),
        Err(Errno::WOULDBLOCK) => Err(UpdaterError::AlreadyLocked),
        Err(_) => Err(UpdaterError::Io("failed acquiring exclusive update lock")),
    }
}

fn create_private_stage_dir(
    parent_fd: BorrowedFd<'_>,
    prefix: &str,
    euid: u32,
) -> Result<(String, OwnedFd), UpdaterError> {
    for _ in 0..8 {
        let name = format!("{prefix}{}", random_hex(8)?);
        match mkdirat(parent_fd, &name, mode_0700()) {
            Ok(()) => {}
            Err(Errno::EXIST) => continue,
            Err(_) => {
                return Err(UpdaterError::Io(
                    "failed creating private staging directory",
                ));
            }
        }
        let Ok(fd) = openat(
            parent_fd,
            &name,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        ) else {
            let _ = unlinkat(parent_fd, &name, AtFlags::REMOVEDIR);
            return Err(UpdaterError::UnsafePath(
                "private staging directory could not be opened safely",
            ));
        };
        let st = fstat(&fd).map_err(|_| UpdaterError::Io("failed stating staging directory"))?;
        if FileType::from_raw_mode(st.st_mode) != FileType::Directory
            || st.st_uid != euid
            || (raw_mode(&st) & 0o077) != 0
        {
            drop(fd);
            let _ = unlinkat(parent_fd, &name, AtFlags::REMOVEDIR);
            return Err(UpdaterError::UnsafePath(
                "private staging directory permissions are unsafe",
            ));
        }
        return Ok((name, fd));
    }
    Err(UpdaterError::Io(
        "exhausted retries creating unique private staging directory",
    ))
}

fn open_or_create_xdg_root(
    home: &Path,
    xdg_data_home: &Path,
    euid: u32,
) -> Result<(OwnedFd, bool), UpdaterError> {
    if let Ok(rel) = xdg_data_home.strip_prefix(home) {
        let (home_fd, home_confined) = walk_dir_nofollow(home, home, euid)?;
        let mut parts = Vec::new();
        for comp in rel.components() {
            match comp {
                Component::Normal(seg) => {
                    let s = seg.to_str().ok_or(UpdaterError::UnsafePath(
                        "XDG_DATA_HOME contains non-UTF-8 segment",
                    ))?;
                    parts.push(s);
                }
                _ => {
                    return Err(UpdaterError::UnsafePath(
                        "XDG_DATA_HOME relative path is non-canonical",
                    ));
                }
            }
        }
        if parts.is_empty() {
            Ok((home_fd, home_confined))
        } else {
            ensure_dir_nofollow(home_fd.as_fd(), &parts, euid, mode_0755(), home_confined)
        }
    } else {
        walk_dir_nofollow(xdg_data_home, xdg_data_home, euid)
    }
}

fn ensure_dir_nofollow(
    base_fd: BorrowedFd<'_>,
    segments: &[&str],
    euid: u32,
    mode: Mode,
    confined_to_euid: bool,
) -> Result<(OwnedFd, bool), UpdaterError> {
    ensure_dir_nofollow_with_upg(
        base_fd,
        segments,
        euid,
        mode,
        confined_to_euid,
        is_strict_upg,
    )
}

pub(crate) fn ensure_dir_nofollow_with_upg<F>(
    base_fd: BorrowedFd<'_>,
    segments: &[&str],
    euid: u32,
    mode: Mode,
    mut confined_to_euid: bool,
    is_upg: F,
) -> Result<(OwnedFd, bool), UpdaterError>
where
    F: FnMut(u32, u32) -> bool,
{
    let mut upg = UpgMemo::new(is_upg);
    let mut current = dup_dir_fd(base_fd)?;
    for &seg in segments {
        match mkdirat(&current, seg, mode) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(_) => return Err(UpdaterError::Io("failed creating destination directory")),
        }
        let next = openat(
            &current,
            seg,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::UnsafePath("destination directory missing or symlinked"))?;
        let st = fstat(&next)
            .map_err(|_| UpdaterError::UnsafePath("failed stating destination directory"))?;
        confined_to_euid =
            check_dir_stat_with(next.as_fd(), &st, true, euid, confined_to_euid, |u, g| {
                upg.is_strict_upg(u, g)
            })?;
        current = next;
    }
    Ok((current, confined_to_euid))
}

fn open_existing_dir_nofollow(
    base_fd: BorrowedFd<'_>,
    segments: &[&str],
    euid: u32,
    confined_to_euid: bool,
) -> Result<OwnedFd, UpdaterError> {
    open_existing_dir_nofollow_with_upg(base_fd, segments, euid, confined_to_euid, is_strict_upg)
}

pub(crate) fn open_existing_dir_nofollow_with_upg<F>(
    base_fd: BorrowedFd<'_>,
    segments: &[&str],
    euid: u32,
    mut confined_to_euid: bool,
    is_upg: F,
) -> Result<OwnedFd, UpdaterError>
where
    F: FnMut(u32, u32) -> bool,
{
    let mut upg = UpgMemo::new(is_upg);
    let mut current = dup_dir_fd(base_fd)?;
    for &seg in segments {
        let next = openat(
            &current,
            seg,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::UnsafePath("rollback directory missing or symlinked"))?;
        let st = fstat(&next)
            .map_err(|_| UpdaterError::UnsafePath("failed stating rollback directory"))?;
        confined_to_euid =
            check_dir_stat_with(next.as_fd(), &st, true, euid, confined_to_euid, |u, g| {
                upg.is_strict_upg(u, g)
            })?;
        current = next;
    }
    Ok(current)
}

fn copy_rel_file_nofollow(
    src_root_fd: BorrowedFd<'_>,
    src_rel: &str,
    dst_dir_fd: BorrowedFd<'_>,
    dst_name: &str,
    mode: Mode,
) -> Result<(), UpdaterError> {
    let parts: Vec<&str> = src_rel.split('/').collect();
    let Some((leaf, parents)) = parts.split_last() else {
        return Err(UpdaterError::UnsafePath("empty source relative path"));
    };
    let mut src_dir = dup_dir_fd(src_root_fd)?;
    for &seg in parents {
        src_dir = openat(
            &src_dir,
            seg,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::UnsafePath("staged source directory missing or symlinked"))?;
    }
    let src_fd = openat(
        &src_dir,
        *leaf,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::UnsafePath("staged source file missing or symlinked"))?;
    let src_st =
        fstat(&src_fd).map_err(|_| UpdaterError::Io("failed stating staged source file"))?;
    if FileType::from_raw_mode(src_st.st_mode) != FileType::RegularFile {
        return Err(UpdaterError::UnsafePath(
            "staged source entry is not a regular file",
        ));
    }

    let dst_fd = openat(
        dst_dir_fd,
        dst_name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        mode,
    )
    .map_err(|_| UpdaterError::Io("failed creating staged metadata destination file"))?;

    let mut reader = std::fs::File::from(src_fd);
    let mut writer = std::fs::File::from(dst_fd);
    let mut buf = [0u8; STREAM_CHUNK_BYTES];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => writer
                .write_all(&buf[..n])
                .map_err(|_| UpdaterError::Io("failed writing staged metadata file"))?,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return Err(UpdaterError::Io("failed reading staged source file")),
        }
    }
    fchmod(&writer, mode).map_err(|_| UpdaterError::Io("failed setting mode on metadata file"))?;
    fsync(&writer).map_err(|_| UpdaterError::Io("failed syncing staged metadata file"))?;
    Ok(())
}

/// Recursively deletes a directory subtree strictly via `O_NOFOLLOW` fds without following symlinks.
fn remove_dir_tree_at(parent_fd: BorrowedFd<'_>, name: &str) -> Result<(), UpdaterError> {
    let dir_fd = match openat(
        parent_fd,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(Errno::NOENT) => return Ok(()),
        Err(Errno::NOTDIR | Errno::LOOP) => {
            return match unlinkat(parent_fd, name, AtFlags::empty()) {
                Ok(()) | Err(Errno::NOENT) => Ok(()),
                Err(_) => Err(UpdaterError::Io("failed unlinking non-directory entry")),
            };
        }
        Err(_) => return Err(UpdaterError::Io("failed opening directory for cleanup")),
    };

    let list_fd = dup_dir_fd(dir_fd.as_fd())?;
    let mut dir = Dir::new(list_fd)
        .map_err(|_| UpdaterError::Io("failed iterating directory for cleanup"))?;
    let mut children = Vec::new();
    for entry in &mut dir {
        let entry = entry.map_err(|_| UpdaterError::Io("failed reading entry during cleanup"))?;
        let raw = entry.file_name().to_bytes();
        if raw == b"." || raw == b".." {
            continue;
        }
        children.push(raw.to_vec());
    }
    drop(dir);

    for raw in children {
        use std::os::unix::ffi::OsStrExt;
        let child_os = OsStr::from_bytes(&raw);
        let Ok(st) = statat(&dir_fd, child_os, AtFlags::SYMLINK_NOFOLLOW) else {
            continue;
        };
        if FileType::from_raw_mode(st.st_mode) == FileType::Directory {
            if let Some(child_str) = child_os.to_str() {
                remove_dir_tree_at(dir_fd.as_fd(), child_str)?;
            } else {
                remove_dir_tree_os_at(dir_fd.as_fd(), child_os)?;
            }
        } else {
            let _ = unlinkat(&dir_fd, child_os, AtFlags::empty());
        }
    }
    drop(dir_fd);
    match unlinkat(parent_fd, name, AtFlags::REMOVEDIR) {
        Ok(()) | Err(Errno::NOENT) => Ok(()),
        Err(_) => Err(UpdaterError::Io("failed removing directory during cleanup")),
    }
}

fn remove_dir_tree_os_at(parent_fd: BorrowedFd<'_>, name: &OsStr) -> Result<(), UpdaterError> {
    let dir_fd = openat(
        parent_fd,
        name,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::Io("failed opening directory for cleanup"))?;
    let list_fd = dup_dir_fd(dir_fd.as_fd())?;
    let mut dir = Dir::new(list_fd)
        .map_err(|_| UpdaterError::Io("failed iterating directory for cleanup"))?;
    let mut children = Vec::new();
    for entry in &mut dir {
        let entry = entry.map_err(|_| UpdaterError::Io("failed reading entry during cleanup"))?;
        let raw = entry.file_name().to_bytes();
        if raw == b"." || raw == b".." {
            continue;
        }
        children.push(raw.to_vec());
    }
    drop(dir);

    use std::os::unix::ffi::OsStrExt;
    for raw in children {
        let child = OsStr::from_bytes(&raw);
        if let Ok(st) = statat(&dir_fd, child, AtFlags::SYMLINK_NOFOLLOW) {
            if FileType::from_raw_mode(st.st_mode) == FileType::Directory {
                remove_dir_tree_os_at(dir_fd.as_fd(), child)?;
            } else {
                let _ = unlinkat(&dir_fd, child, AtFlags::empty());
            }
        }
    }
    drop(dir_fd);
    unlinkat(parent_fd, name, AtFlags::REMOVEDIR)
        .map_err(|_| UpdaterError::Io("failed removing directory during cleanup"))
}

fn dup_dir_fd(fd: BorrowedFd<'_>) -> Result<OwnedFd, UpdaterError> {
    openat(
        fd,
        ".",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::Io("failed duplicating directory descriptor"))
}

fn dup_fd(fd: BorrowedFd<'_>) -> Result<OwnedFd, UpdaterError> {
    rustix::io::fcntl_dupfd_cloexec(fd, 0)
        .map_err(|_| UpdaterError::Io("failed duplicating file descriptor"))
}

fn check_mount_flags(fd: BorrowedFd<'_>) -> Result<(), UpdaterError> {
    let vfs =
        fstatvfs(fd).map_err(|_| UpdaterError::Io("failed querying filesystem mount flags"))?;
    #[cfg(target_os = "linux")]
    let forbidden = StatVfsMountFlags::RDONLY | StatVfsMountFlags::NOEXEC;
    #[cfg(not(target_os = "linux"))]
    let forbidden = StatVfsMountFlags::RDONLY;
    if vfs.f_flag.intersects(forbidden) {
        return Err(UpdaterError::NotSelfUpdatable(
            "installation filesystem is mounted read-only or noexec",
        ));
    }
    Ok(())
}

fn validate_canonical_abs_path(path: &Path, msg: &'static str) -> Result<(), UpdaterError> {
    let _ = split_canonical_abs(path, msg)?;
    Ok(())
}

fn split_canonical_abs<'a>(
    path: &'a Path,
    msg: &'static str,
) -> Result<Vec<&'a OsStr>, UpdaterError> {
    if !path.is_absolute() {
        return Err(UpdaterError::UnsafePath(msg));
    }
    let mut segments = Vec::new();
    for component in path.components() {
        match component {
            Component::RootDir => {}
            Component::Normal(seg) => segments.push(seg),
            Component::CurDir | Component::ParentDir | Component::Prefix(_) => {
                return Err(UpdaterError::UnsafePath(msg));
            }
        }
    }
    Ok(segments)
}

fn random_hex(byte_len: usize) -> Result<String, UpdaterError> {
    let mut bytes = vec![0u8; byte_len];
    getrandom::fill(&mut bytes)
        .map_err(|_| UpdaterError::Io("failed reading OS cryptographic randomness"))?;
    Ok(encode_hex_lower(&bytes))
}

fn raw_mode(st: &Stat) -> u32 {
    #[cfg(target_os = "macos")]
    {
        u32::from(st.st_mode)
    }
    #[cfg(not(target_os = "macos"))]
    {
        st.st_mode
    }
}

fn dev_ino(st: &Stat) -> (u64, u64) {
    #[cfg(target_os = "macos")]
    let dev = st.st_dev as u64;
    #[cfg(not(target_os = "macos"))]
    let dev = st.st_dev;
    (dev, st.st_ino)
}

fn nlink(st: &Stat) -> u64 {
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        st.st_nlink
    }
    #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
    {
        u64::from(st.st_nlink)
    }
}

fn file_size(st: &Stat) -> Result<u64, UpdaterError> {
    u64::try_from(st.st_size).map_err(|_| UpdaterError::Io("negative file size reported by fstat"))
}

fn mode_0755() -> Mode {
    Mode::RUSR | Mode::WUSR | Mode::XUSR | Mode::RGRP | Mode::XGRP | Mode::ROTH | Mode::XOTH
}

fn mode_0700() -> Mode {
    Mode::RUSR | Mode::WUSR | Mode::XUSR
}

fn mode_0644() -> Mode {
    Mode::RUSR | Mode::WUSR | Mode::RGRP | Mode::ROTH
}

fn mode_0600() -> Mode {
    Mode::RUSR | Mode::WUSR
}
