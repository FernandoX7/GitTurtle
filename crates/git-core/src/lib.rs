//! Git inspection and explicitly requested working-copy operations. Every command uses arguments, and
//! object reads never invoke external diff drivers, textconv, hooks, or fetch.
//!
//! Methods are blocking and belong on a worker thread, never a UI render thread.
//! Clones share a persistent `cat-file` process; its lock only protects the wire
//! protocol. Repository operations themselves do not take that lock.

#![forbid(unsafe_code)]
#![cfg_attr(not(test), deny(clippy::unwrap_used))]

mod blame;
mod case_fold;
mod conflict_blocks;
mod error;
mod history;
mod inspection;
mod local_watch;
mod platform_path;
mod preview_assets;
mod process_io;
#[cfg(any(test, feature = "test-support"))]
pub mod test_fixture;
mod work;
pub use blame::*;
pub use conflict_blocks::*;
pub use error::CoreError;
pub use history::*;
pub use inspection::*;
pub use local_watch::*;
pub use platform_path::*;
pub use preview_assets::*;
pub use work::*;

/// Encodes bytes (such as a SHA-256 digest) as lowercase hexadecimal.
pub fn lower_hex(bytes: impl AsRef<[u8]>) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let bytes = bytes.as_ref();
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(HEX[(byte >> 4) as usize] as char);
        out.push(HEX[(byte & 0x0f) as usize] as char);
    }
    out
}

use anyhow::{Context, Result, bail, ensure};
use process_io::{ChildPipes, ExitWatcher, PipeControl, StopPipe, WaitPart, WaitSeam, WaitStep};
use sha2::{Digest, Sha256};
use similar::{Algorithm, TextDiff};
use std::{
    ffi::{OsStr, OsString},
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, ChildStdout, Command, Output, Stdio},
    sync::{Arc, Condvar, Mutex, PoisonError, mpsc},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

/// Encoded blob limit. Image decoders should additionally limit decoded pixels.
pub const MAX_BLOB_BYTES: usize = 64 * 1024 * 1024;
/// A line diff is optional for larger files; the file list is always available.
pub const MAX_DIFF_BYTES: usize = 2 * 1024 * 1024;
pub const MAX_DIFF_LINES: usize = 100_000;
const GIT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_COMMAND_OUTPUT: usize = 128 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Commit {
    pub oid: String,
    pub parents: Vec<String>,
    pub author: String,
    pub timestamp: i64,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Branch {
    pub name: String,
    pub oid: String,
    pub remote: bool,
    pub current: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Worktree {
    pub path: PathBuf,
    pub branch: Option<String>,
    pub oid: String,
    pub detached: bool,
    pub locked: bool,
    pub prunable: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum DiffAlgorithm {
    #[default]
    Patience,
    Myers,
    Histogram,
}

impl DiffAlgorithm {
    pub(crate) fn to_similar(self) -> Algorithm {
        match self {
            Self::Patience => Algorithm::Patience,
            Self::Myers => Algorithm::Myers,
            Self::Histogram => Algorithm::Histogram,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeStatus {
    Added,
    Modified,
    Deleted,
    Renamed,
    TypeChanged,
}

impl ChangeStatus {
    pub fn label(self) -> &'static str {
        match self {
            Self::Added => "Added",
            Self::Modified => "Modified",
            Self::Deleted => "Deleted",
            Self::Renamed => "Renamed",
            Self::TypeChanged => "Type changed",
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Self::Added => "A",
            Self::Modified => "M",
            Self::Deleted => "D",
            Self::Renamed => "R",
            Self::TypeChanged => "T",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileChange {
    pub old_path: Option<PathBuf>,
    pub new_path: Option<PathBuf>,
    pub old_oid: Option<String>,
    pub new_oid: Option<String>,
    pub status: ChangeStatus,
    pub old_mode: String,
    pub new_mode: String,
}

impl FileChange {
    pub fn path(&self) -> &Path {
        self.new_path
            .as_deref()
            .or(self.old_path.as_deref())
            .unwrap_or_else(|| Path::new(""))
    }

    pub fn is_submodule(&self) -> bool {
        self.old_mode == "160000" || self.new_mode == "160000"
    }
}

/// Useful preview states are separate from operational errors (missing objects,
/// permissions, corrupt objects). `diff` offers a string convenience interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TextPreview {
    Patch(String),
    Binary,
    TooLarge {
        old_bytes: usize,
        new_bytes: usize,
    },
    Submodule {
        old_oid: Option<String>,
        new_oid: Option<String>,
    },
}

/// Source bytes are present only when they fit the text-preview budget. Reuse
/// these for split views instead of decompressing the same Git objects twice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextPreviewWithSources {
    pub preview: TextPreview,
    pub old: Vec<u8>,
    pub new: Vec<u8>,
}

/// Whether `error`, or anything that caused it, is [`CoreError::CouldNotCheck`].
pub fn could_not_check(error: &anyhow::Error) -> bool {
    matches!(
        CoreError::from_anyhow(error),
        Some(CoreError::CouldNotCheck { .. })
    )
}

/// Whether `error`, or anything that caused it, is [`CoreError::ReadCancelled`].
pub fn is_read_cancelled(error: &anyhow::Error) -> bool {
    matches!(
        CoreError::from_anyhow(error),
        Some(CoreError::ReadCancelled)
    )
}

/// Whether a failure to read a path's metadata says nothing is there: no
/// entry, or a path through something that is no folder, as Git takes one.
fn nothing_there(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
    )
}

/// Whether `path` is a folder that can be read now: `false` where nothing is
/// there or it is no folder, and [`CoreError::CouldNotCheck`] for any other failure. It
/// asks for the folder's own `.`, which needs search permission on the
/// folder as every read inside it does: a folder that denies it still has
/// metadata of its own, and past a check of that alone the failure came
/// later and raw, from `canonicalize`, the capture or Git's start. An empty
/// path is no folder: joined, it would read as the working directory's `.`.
fn is_folder(path: &Path) -> Result<bool> {
    if path.as_os_str().is_empty() {
        return Ok(false);
    }
    match std::fs::metadata(path.join(".")) {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(error) if nothing_there(&error) => Ok(false),
        Err(source) => Err(CoreError::CouldNotCheck {
            path: path.to_owned(),
            source,
        }
        .into()),
    }
}

/// What a test makes a directory's stat read ([`DIRECTORY_READ`]).
#[cfg(test)]
type DirectoryChange = fn(DirectoryIdentity) -> DirectoryIdentity;

#[cfg(test)]
thread_local! {
    /// Runs in [`GitRepository::open`] between the capture and Git's
    /// confirmation on this thread: a test re-points what the capture read.
    static OPEN_CHECKPOINT: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
    /// Runs in [`GitRepository::verify_at_path`] as it is about to ask Git
    /// on this thread: a test moves a link back under the check.
    static VERIFY_CHECKPOINT: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
    /// Changes what a stat of the directory at the path reads on this
    /// thread ([`DirectoryIdentity::read`]): a test gives a Git directory
    /// another device or birth time than its open captured.
    static DIRECTORY_READ: std::cell::RefCell<Option<(PathBuf, DirectoryChange)>> =
        const { std::cell::RefCell::new(None) };
    /// Runs in [`resolve_git_entry`] as it is about to open a gitfile, on
    /// this thread: a test swaps a FIFO in for it.
    static GITFILE_CHECKPOINT: std::cell::RefCell<Option<Box<dyn FnMut()>>> =
        const { std::cell::RefCell::new(None) };
    /// Fails every [`open_regular_file`] on this thread as a process out of
    /// file descriptors does: a test reaches the error only this process
    /// meets, Git's own open succeeding.
    static OPEN_REFUSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Fails every [`WorkTreeSettings::read`] on this thread as Git fails a
    /// read it could not finish: a test reaches the one failed read a guard
    /// has to survive, every other Git command still succeeding.
    #[cfg(unix)]
    static SETTINGS_READ_FAILS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What Git finds at an opened repository's path now
/// ([`GitRepository::found_at_path`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FoundAtPath {
    /// The repository as it was opened.
    Same,
    /// Another repository: the work tree enclosing the path, its own `.git`
    /// gone, by its work-tree root (a bare repository's Git directory); or,
    /// at the same root, another repository's Git directory, by that
    /// directory (its `.git` swapped for another repository's gitfile).
    Other(PathBuf),
    /// No repository, or no folder at the path.
    None,
}

#[derive(Clone)]
pub struct GitRepository {
    path: PathBuf,
    bare: bool,
    identity: Arc<Identity>,
    batch: Arc<BatchPool>,
}

/// What an opened repository is, captured once at open: the Git directory
/// Git reported and the `.git` entry Git discovery finds from the root. They
/// confine every later command ([`GitTarget`]) and let a check compare them
/// in-process, without starting Git ([`GitRepository::verify_at_path`]).
#[derive(Debug)]
struct Identity {
    /// The work-tree root (a bare repository's Git directory), canonical.
    root: PathBuf,
    /// The Git directory Git reported at open, canonical.
    git_dir: PathBuf,
    /// Its common directory (a linked worktree's main Git directory, whose
    /// refs and objects it uses), canonical; `git_dir` itself otherwise.
    common: PathBuf,
    /// `git_dir`'s inode, device and birth time at capture
    /// ([`GitRepository::git_dir_inode`], [`GitRepository::git_dir_device`],
    /// [`GitRepository::git_dir_birth`]), which every write compares with
    /// the directory at that path now ([`Identity::replaced`]).
    git_dir_identity: DirectoryIdentity,
    /// `common`'s ([`GitRepository::common_dir_inode`],
    /// [`GitRepository::common_dir_device`],
    /// [`GitRepository::common_dir_birth`]).
    common_identity: DirectoryIdentity,
    /// The folder holding the `.git` entry (a directory or a gitfile) that
    /// leads Git from the root to `git_dir`: the root itself, or a folder
    /// above it whose repository sets `core.worktree` to a folder inside.
    /// `None` for a bare repository, and where no such entry leads there.
    holder: Option<PathBuf>,
    /// The folder Git discovery must never enter from the repository's
    /// folders: the parent of the folder holding `.git` (of a bare
    /// repository's Git directory). `None` where there is none or where it
    /// cannot be named ([`Identity::confined`]).
    ceiling: Option<PathBuf>,
    /// Whether every command is confined: a ceiling placed, or nothing above
    /// to escape to. `false` where no `.git` entry leads to the Git
    /// directory, and where the ceiling's path holds the platform's list
    /// separator, which `GIT_CEILING_DIRECTORIES` would split into two paths
    /// that confine nothing; there, every write and Changes' read ask Git
    /// first ([`GitRepository::verify_at_path`]).
    confined: bool,
    /// The files that can move the work tree (`core.worktree`) or the
    /// repository without touching the `.git` entry: the Git directory's
    /// `config`, `config.worktree` and `commondir` (a linked worktree's
    /// refs and objects), and a linked worktree's common `config`.
    configs: Vec<PathBuf>,
    /// What those files say, as last confirmed: unchanged, the work tree
    /// and common directory have not moved; changed, Git is asked once
    /// and, the repository the same, they are confirmed again.
    confirmed: Mutex<Confirmed>,
}

/// What [`GitRepository::verify_at_path`] compares against, as last
/// confirmed.
#[derive(Debug)]
struct Confirmed {
    /// The file identities of [`Identity::configs`].
    stamps: Vec<Option<FileStamp>>,
    /// The paths those files store, which their stamps cannot speak for: a
    /// link on the way re-pointed touches none of the files, so each is
    /// resolved again at every check. Which paths they are is the files'
    /// to say, so a check takes them again only where a stamp changed
    /// ([`Identity::stored_paths`]).
    stored: Vec<StoredPath>,
}

/// A path Git keeps in a file and resolves itself ([`Confirmed::stored`]):
/// a `commondir` file's, the `core.worktree` Git reads.
#[derive(Debug)]
struct StoredPath {
    /// The stored path, joined to the Git directory as Git joins it.
    path: PathBuf,
    /// The captured folder it must lead to: the common directory or the
    /// root, never where it happened to lead when last confirmed, a value
    /// a link flipped back and forth could restore.
    leads_to: PathBuf,
}

impl StoredPath {
    /// Whether the stored path still leads where it must, by the filesystem
    /// alone: one path resolution, starting no process.
    fn holds(&self) -> bool {
        self.path
            .canonicalize()
            .is_ok_and(|now| now == self.leads_to)
    }
}

/// A file's identity, as the app's retained repository identity reads it:
/// device, inode and change time where the platform has them, size and
/// modification time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileStamp {
    #[cfg(unix)]
    device: u64,
    #[cfg(unix)]
    inode: u64,
    #[cfg(unix)]
    changed: (i64, i64),
    size: u64,
    modified: Option<std::time::SystemTime>,
}

impl FileStamp {
    fn read(path: &Path) -> Option<Self> {
        let metadata = std::fs::metadata(path).ok()?;
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        Some(Self {
            #[cfg(unix)]
            device: metadata.dev(),
            #[cfg(unix)]
            inode: metadata.ino(),
            #[cfg(unix)]
            changed: (metadata.ctime(), metadata.ctime_nsec()),
            size: metadata.len(),
            modified: metadata.modified().ok(),
        })
    }
}

/// `GIT_CEILING_DIRECTORIES`' list separator.
const LIST_SEPARATOR: &str = if cfg!(windows) { ";" } else { ":" };

impl Identity {
    /// What the repository is, and whether the `.git` entry at its root
    /// could not be read ([`GitEntry::Unread`]): the open then refuses a
    /// handle that nothing could confine.
    fn capture(root: &Path, git_dir: &Path, bare: bool) -> Result<(Self, bool)> {
        let root = root
            .canonicalize()
            .context("Resolve the repository's folder")?;
        let git_dir = git_dir
            .canonicalize()
            .context("Resolve the repository's Git directory")?;
        let entry = (!bare).then(|| git_entry_holder(&root)).flatten();
        let said = entry.map(read_git_entry);
        let unread = matches!(said, Some(GitEntry::Unread));
        let holder = match said {
            Some(GitEntry::Leads(found)) if found == git_dir => entry.map(Path::to_path_buf),
            _ => None,
        };
        let enclosing = if bare {
            Some(git_dir.as_path())
        } else {
            holder.as_deref()
        };
        let (ceiling, confined) = match enclosing.map(Path::parent) {
            None => (None, false),
            Some(None) => (None, true),
            // Skipped where the variable would split the path and silently
            // confine nothing: the per-operation check stays there.
            Some(Some(parent))
                if parent
                    .as_os_str()
                    .as_encoded_bytes()
                    .contains(&LIST_SEPARATOR.as_bytes()[0]) =>
            {
                (None, false)
            }
            Some(Some(parent)) => (Some(parent.to_path_buf()), true),
        };
        let mut configs = vec![
            git_dir.join("config"),
            git_dir.join("config.worktree"),
            git_dir.join("commondir"),
        ];
        let common = common_dir(&git_dir)
            .context("Read the repository's common directory")?
            .unwrap_or_else(|| git_dir.clone());
        if common != git_dir {
            configs.push(common.join("config"));
        }
        let git_dir_identity = DirectoryIdentity::read(&git_dir).unwrap_or_default();
        let common_identity = if common == git_dir {
            git_dir_identity
        } else {
            DirectoryIdentity::read(&common).unwrap_or_default()
        };
        // The stored paths after the stamps, as every check takes them: a
        // file edited after the stamps is a changed stamp at the next check.
        let stamps = configs.iter().map(|path| FileStamp::read(path)).collect();
        let stored = Self::stored_paths(&git_dir, &common, &root, bare)?;
        let identity = Self {
            root,
            git_dir,
            common,
            git_dir_identity,
            common_identity,
            holder,
            ceiling,
            confined,
            configs,
            confirmed: Mutex::new(Confirmed { stamps, stored }),
        };
        Ok((identity, unread))
    }

    /// The paths Git reads out of this repository's files and resolves
    /// itself, with the folder each must lead to: a `commondir` file's and,
    /// for a work tree, the one `core.worktree` Git reads here
    /// ([`work_tree_git_reads`]). The files choose them, never where a path
    /// leads as it is read: a link flipped during a check once dropped its
    /// `core.worktree` for the handle's life, and a `commondir` leading
    /// through a link to the repository's own Git directory kept no entry,
    /// so re-pointing either link went unseen and a write reached the other
    /// repository. A process is started only for a file that can name a
    /// work tree.
    fn stored_paths(
        git_dir: &Path,
        common: &Path,
        root: &Path,
        bare: bool,
    ) -> Result<Vec<StoredPath>> {
        let mut stored = Vec::new();
        let commondir = stored_common_dir(git_dir)
            .with_context(|| format!("Read {}", git_dir.join("commondir").display()))?;
        if let Some(path) = commondir {
            stored.push(StoredPath {
                path,
                leads_to: common.to_owned(),
            });
        }
        if !bare && let Some(value) = work_tree_git_reads(git_dir, common)? {
            stored.push(StoredPath {
                path: git_dir.join(value),
                leads_to: root.to_owned(),
            });
        }
        Ok(stored)
    }

    /// The Git directory, or else the common directory, that is another
    /// directory now than the one the open captured at its path: its inode,
    /// device or birth time differs where both reads have one
    /// ([`DirectoryIdentity::is`]), as a repository cloned again in place
    /// leaves it, whose root, `.git` entry and paths are the captured ones.
    /// One stat each, one for a repository whose common directory is its
    /// Git directory; a stat opens no file, so it never waits on a FIFO. A
    /// directory whose metadata cannot be read is an error, which refuses
    /// the write ([`GitRepository::ensure_found_at_path`]).
    fn replaced(&self) -> Result<Option<&Path>> {
        let directories = [
            (&self.git_dir, &self.git_dir_identity),
            (&self.common, &self.common_identity),
        ];
        let count = if self.common == self.git_dir { 1 } else { 2 };
        for (path, captured) in &directories[..count] {
            let now = DirectoryIdentity::read(path)
                .map_err(|error| CoreError::could_not_check_unless_absent(path, error))?;
            if !captured.is(&now) {
                return Ok(Some(path.as_path()));
            }
        }
        Ok(None)
    }

    fn config_stamps(&self) -> Vec<Option<FileStamp>> {
        self.configs
            .iter()
            .map(|path| FileStamp::read(path))
            .collect()
    }

    /// Whether the repository is still at `path` as captured, by the
    /// filesystem alone: the root resolves to the captured root (it was not
    /// turned into a link to another folder), the `.git` entry Git finds
    /// first from it is the captured one, and that entry still leads to the
    /// captured Git directory (not swapped for another repository's). The
    /// captured values are compared as they are, never resolved again.
    fn holds(&self, path: &Path, bare: bool) -> bool {
        if !path.canonicalize().is_ok_and(|now| now == self.root) {
            return false;
        }
        if bare {
            return true;
        }
        self.holder.as_deref().is_some_and(|holder| {
            git_entry_holder(path) == Some(holder)
                && resolve_git_entry(holder).as_ref() == Some(&self.git_dir)
        })
    }
}

/// A directory's identity as one stat reads it: its inode and device, where
/// the platform has them, and its birth time since the Unix epoch, where
/// the filesystem records one (`Metadata::created`: `statx` on Linux,
/// `st_birthtime` on macOS). An inode number can be taken again by a
/// directory created after another was deleted (ext4 and XFS reuse them),
/// which its birth time tells apart, and the same number on another
/// filesystem, or another btrfs subvolume or snapshot, is another
/// directory, which its device tells. Each is `None` where it cannot be
/// read: an open whose stat failed captured none.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DirectoryIdentity {
    inode: Option<u64>,
    device: Option<u64>,
    birth: Option<Duration>,
}

impl DirectoryIdentity {
    fn read(directory: &Path) -> std::io::Result<Self> {
        let metadata = std::fs::metadata(directory)?;
        #[cfg(unix)]
        let (inode, device) = {
            use std::os::unix::fs::MetadataExt;
            let inode = (!directory_has_unstable_inodes(directory)).then_some(metadata.ino());
            (inode, Some(metadata.dev()))
        };
        #[cfg(not(unix))]
        let (inode, device) = (None, None);
        let birth = (metadata.created().ok())
            .and_then(|created| created.duration_since(std::time::UNIX_EPOCH).ok());
        let identity = Self {
            inode,
            device,
            birth,
        };
        #[cfg(test)]
        let identity = DIRECTORY_READ.with_borrow(|read| {
            (read.as_ref())
                .filter(|(path, _)| path == directory)
                .map_or(identity, |(_, change)| change(identity))
        });
        Ok(identity)
    }

    /// Whether `now` is still this directory: its inode, device and birth
    /// time each the same where both reads have one.
    fn is(&self, now: &Self) -> bool {
        fn same<T: PartialEq>(captured: Option<T>, now: Option<T>) -> bool {
            captured
                .zip(now)
                .is_none_or(|(captured, now)| captured == now)
        }
        same(self.inode, now.inode) && same(self.device, now.device) && same(self.birth, now.birth)
    }
}

/// Filesystems whose kernel-synthesized inode numbers change across remounts
/// or VFS cache evictions (FAT/vfat, exFAT, FUSE, SMB/CIFS). Restored tabs on
/// these mounts omit the saved inode so intact repositories are not falsely
/// marked unavailable at launch.
#[cfg(unix)]
fn directory_has_unstable_inodes(directory: &Path) -> bool {
    let Ok(stat) = rustix::fs::statfs(directory) else {
        return false;
    };
    #[cfg(target_os = "linux")]
    {
        is_unstable_linux_fs_magic(stat.f_type)
    }
    #[cfg(target_os = "macos")]
    {
        let raw: Vec<u8> = stat
            .f_fstypename
            .iter()
            .take_while(|&&c| c != 0)
            .map(|&c| c as u8)
            .collect();
        let name = String::from_utf8_lossy(&raw).to_ascii_lowercase();
        is_unstable_macos_fs_name(&name)
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        let _ = stat;
        false
    }
}

#[cfg(any(target_os = "linux", test))]
fn is_unstable_linux_fs_magic(fs_type: i64) -> bool {
    matches!(
        fs_type,
        0x4d44          // MSDOS_SUPER_MAGIC (FAT / vfat)
        | 0x2011_BAB0   // EXFAT_SUPER_MAGIC
        | 0x6573_5546   // FUSE_SUPER_MAGIC (fuse / fuseblk / sshfs / ntfs-3g / exfat-fuse)
        | 0x6573_5543   // FUSE_CTL_SUPER_MAGIC
        | 0x517B        // SMB_SUPER_MAGIC
        | 0xFE53_4D42   // SMB2_SUPER_MAGIC
        | 0xFF53_4D42 // CIFS_SUPER_MAGIC
    )
}

#[cfg(any(target_os = "macos", test))]
fn is_unstable_macos_fs_name(fs_name: &str) -> bool {
    matches!(
        fs_name,
        "msdos"
            | "exfat"
            | "fuse"
            | "fusefs"
            | "macfuse"
            | "osxfuse"
            | "fuse-t"
            | "smbfs"
            | "webdav"
    )
}

/// A linked worktree's common Git directory, from its `commondir` file
/// (relative to `git_dir`), canonical; `None` where there is none.
fn common_dir(git_dir: &Path) -> std::io::Result<Option<PathBuf>> {
    Ok(stored_common_dir(git_dir)?.and_then(|path| path.canonicalize().ok()))
}

/// `path` opened for reading where it is a regular file; `None` where nothing
/// is there or it is anything else. Opening a FIFO waits for a writer with no
/// deadline, on the reader thread and at a check that holds the identity's
/// lock, so the open never waits and the file it opened is the one whose type
/// decides: a type read before the open left a moment for a swap to a FIFO
/// to block both. Anything but a regular file is left to Git, whose read has
/// a deadline. Nothing there includes a path through something that is no
/// folder, as Git takes one. Any other failure is an error, never "no such
/// file": a process out of file descriptors once took a stored path for one
/// that was not there, and the check it ran for kept no guard on it.
#[cfg(unix)]
fn open_regular_file(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    use rustix::fs::{FileType, Mode, OFlags, fstat, open};
    #[cfg(test)]
    if OPEN_REFUSED.get() {
        return Err(rustix::io::Errno::MFILE.into());
    }
    let flags = OFlags::RDONLY | OFlags::NONBLOCK | OFlags::NOCTTY | OFlags::CLOEXEC;
    let file = match rustix::io::retry_on_intr(|| open(path, flags, Mode::empty())) {
        Ok(file) => file,
        Err(rustix::io::Errno::NOENT | rustix::io::Errno::NOTDIR) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let regular = FileType::from_raw_mode(fstat(&file)?.st_mode) == FileType::RegularFile;
    Ok(regular.then(|| file.into()))
}

/// `path` opened for reading where it is a regular file, as on Unix.
#[cfg(not(unix))]
fn open_regular_file(path: &Path) -> std::io::Result<Option<std::fs::File>> {
    match std::fs::metadata(path) {
        Ok(metadata) if metadata.is_file() => std::fs::File::open(path).map(Some),
        Ok(_) => Ok(None),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory
            ) =>
        {
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

/// The path a linked worktree's `commondir` file stores, joined to `git_dir`
/// as Git joins it; `None` where there is none, or it is no regular file
/// ([`open_regular_file`]).
fn stored_common_dir(git_dir: &Path) -> std::io::Result<Option<PathBuf>> {
    let Some(file) = open_regular_file(&git_dir.join("commondir"))? else {
        return Ok(None);
    };
    let mut bytes = Vec::new();
    file.take(64 * 1024).read_to_end(&mut bytes)?;
    let end = bytes
        .iter()
        .rposition(|byte| *byte != b'\n' && *byte != b'\r')
        .map_or(0, |last| last + 1);
    Ok(Some(git_dir.join(path_from_bytes(&bytes[..end]))))
}

/// Whether the configuration `file` can hold a `core.worktree`: it names the
/// word in any case (a key is matched case-insensitively), or it is too
/// large to say. A missing file holds none, one that is no regular file
/// ([`open_regular_file`]) is left to Git, and one that cannot be opened is
/// an error. A key name never spans a line continuation, so the word is
/// whole.
fn may_name_a_work_tree(file: &Path) -> std::io::Result<bool> {
    const LIMIT: u64 = 1024 * 1024;
    let Some(file) = open_regular_file(file)? else {
        return Ok(false);
    };
    let mut bytes = Vec::new();
    Ok(match file.take(LIMIT + 1).read_to_end(&mut bytes) {
        Ok(_) => {
            bytes.len() as u64 > LIMIT
                || bytes
                    .windows(b"worktree".len())
                    .any(|word| word.eq_ignore_ascii_case(b"worktree"))
        }
        Err(_) => true,
    })
}

/// The `core.worktree` Git reads for the Git directory `git_dir`, as it reads
/// one when it sets up a repository (`check_repository_format_gently`). Under
/// `extensions.worktreeConfig`, in the common `config`, the Git directory's
/// own `config.worktree` is read and its value wins over the common
/// `config`'s. Otherwise the common `config`'s is read, unless a `commondir`
/// file exists: a linked worktree does not take its main worktree's. A
/// common `config` with no `core.repositoryformatversion`, or one Git reads
/// as -1, defines nothing, as Git clears what it read from one; a guard on a
/// value Git ignores once asked Git at every check. Negative versions below
/// -1 (such as `-2` or `-1k`) return before per-worktree configuration in
/// every Git version, while Git <= 2.55 ignores common `core.worktree` and
/// Git >= 2.56 keeps it; ask this Git binary directly for that rare case.
fn work_tree_git_reads(git_dir: &Path, common: &Path) -> Result<Option<PathBuf>> {
    let file = common.join("config");
    let shared = WorkTreeSettings::read(git_dir, &file)?;
    match shared.format_version(git_dir, &file)? {
        FormatVersion::Cleared => return Ok(None),
        FormatVersion::NegativeOther => {
            if shared.value.is_none() || !git_reads_negative_format_work_tree(git_dir)? {
                return Ok(None);
            }
            return Ok(shared.value);
        }
        FormatVersion::Active => {}
    }
    if shared.reads_per_worktree(git_dir, &file)? {
        let own = WorkTreeSettings::read(git_dir, &git_dir.join("config.worktree"))?;
        return Ok(own.value.or(shared.value));
    }
    // By the entry, as Git tests for the file: reading it can wait.
    let has_common = std::fs::symlink_metadata(git_dir.join("commondir")).is_ok();
    Ok(shared.value.filter(|_| !has_common))
}

/// How Git interprets `core.repositoryformatversion` during repository setup.
enum FormatVersion {
    /// Missing or `-1`: Git clears every setting read from the file.
    Cleared,
    /// Negative and less than `-1` (for example `-2` or `-1k`): Git returns
    /// before reading `config.worktree`, and whether common `core.worktree`
    /// still applies depends on the installed Git version.
    NegativeOther,
    /// Non-negative (`>= 0`): Git applies repository format settings normally.
    Active,
}

/// What a configuration file says of the work tree, by Git's own parser and
/// with no includes, as Git reads it when it sets up a repository.
#[derive(Default)]
struct WorkTreeSettings {
    /// Its `core.worktree`, the last where it sets several, as Git takes it.
    value: Option<PathBuf>,
    /// Its `extensions.worktreeConfig` as it spells it, the last where it
    /// sets several, with no value at all as `Some(None)`.
    per_worktree: Option<Option<Vec<u8>>>,
    /// Its `core.repositoryformatversion` as it spells it, the last where
    /// it sets several, with no value at all as `Some(None)`.
    version: Option<Option<Vec<u8>>>,
}

impl WorkTreeSettings {
    /// What `file` says: nothing where it cannot name either setting
    /// ([`may_name_a_work_tree`]), starting no process, or where Git says it
    /// sets none of them ([`sets_none_of_the_keys`]). Any other failure of
    /// Git's read is an error, so a guard is never built from it: one failed
    /// read taken for "no keys" once stored no `core.worktree` guard, the
    /// handle answered that it was the repository at its path for its whole
    /// life, and a link re-pointed later took a write to the other work
    /// tree. One process reads a file's settings.
    fn read(git_dir: &Path, file: &Path) -> Result<Self> {
        let mut settings = Self::default();
        if !may_name_a_work_tree(file).with_context(|| format!("Read {}", file.display()))? {
            return Ok(settings);
        }
        let mut command = git_command(GitTarget::unconfined(git_dir));
        command
            .args(["config", "--null", "--file"])
            .arg(file)
            .args([
                "--get-regexp",
                r"^(core\.repositoryformatversion|core\.worktree|extensions\.worktreeconfig)$",
            ]);
        let output = bounded_output(command, GIT_TIMEOUT)?;
        #[cfg(all(test, unix))]
        let output = if SETTINGS_READ_FAILS.get() {
            use std::os::unix::process::ExitStatusExt;
            Output {
                status: std::process::ExitStatus::from_raw(128 << 8),
                stdout: Vec::new(),
                stderr: b"fatal: unable to read config file\n".to_vec(),
            }
        } else {
            output
        };
        if !output.status.success() {
            ensure!(
                sets_none_of_the_keys(&output),
                "Git could not read {}: {}",
                file.display(),
                reported(&output.stderr).trim()
            );
            return Ok(settings);
        }
        // Each entry is its key, then a line feed and its value if it has
        // one. The last of several is the one Git goes by.
        for entry in output.stdout.split(|byte| *byte == 0) {
            let (key, value) = match entry.iter().position(|byte| *byte == b'\n') {
                Some(end) => (&entry[..end], Some(&entry[end + 1..])),
                None => (entry, None),
            };
            match key {
                b"core.worktree" => {
                    settings.value = value.filter(|value| !value.is_empty()).map(path_from_bytes);
                }
                b"core.repositoryformatversion" => {
                    settings.version = Some(value.map(<[u8]>::to_vec));
                }
                b"extensions.worktreeconfig" => {
                    settings.per_worktree = Some(value.map(<[u8]>::to_vec));
                }
                _ => {}
            }
        }
        Ok(settings)
    }

    /// Whether its `extensions.worktreeConfig` is on, read from `file` by
    /// Git where only Git can say ([`git_boolean`]).
    fn reads_per_worktree(&self, git_dir: &Path, file: &Path) -> Result<bool> {
        match &self.per_worktree {
            None => Ok(false),
            Some(value) => match git_boolean(value.as_deref()) {
                Some(on) => Ok(on),
                None => {
                    Ok(
                        config_by_git(git_dir, file, "--type=bool", "extensions.worktreeconfig")?
                            == b"true",
                    )
                }
            },
        }
    }

    /// How Git interprets this `config`'s `core.repositoryformatversion`:
    /// missing or `-1` clears settings; any unsigned string of digits is
    /// non-negative (`Active`); any other spelling (a sign, prefix, or unit)
    /// is parsed by Git ([`config_by_git`]), distinguishing `-1` (`Cleared`),
    /// values `< -1` (`NegativeOther`), and `>= 0` (`Active`).
    fn format_version(&self, git_dir: &Path, file: &Path) -> Result<FormatVersion> {
        match &self.version {
            None => Ok(FormatVersion::Cleared),
            Some(Some(value)) if !value.is_empty() && value.iter().all(u8::is_ascii_digit) => {
                Ok(FormatVersion::Active)
            }
            Some(_) => {
                let parsed =
                    config_by_git(git_dir, file, "--type=int", "core.repositoryformatversion")?;
                if parsed == b"-1" {
                    Ok(FormatVersion::Cleared)
                } else if parsed.starts_with(b"-") {
                    Ok(FormatVersion::NegativeOther)
                } else {
                    Ok(FormatVersion::Active)
                }
            }
        }
    }
}

/// Whether the installed Git binary still applies common `core.worktree` when
/// `core.repositoryformatversion < -1`. With `GIT_IMPLICIT_WORK_TREE=0` and
/// explicit `--git-dir=.`, `rev-parse --show-toplevel` succeeds only if Git
/// accepted `core.worktree`, and fails with `"fatal: this operation must be run
/// in a work tree"` when Git ignored it (as Git <= 2.55 does). Any other failure
/// returns an error so a guard is never dropped silently.
fn git_reads_negative_format_work_tree(git_dir: &Path) -> Result<bool> {
    let mut command = git_command(GitTarget::unconfined(git_dir));
    command.env("GIT_IMPLICIT_WORK_TREE", "0").args([
        "--git-dir=.",
        "rev-parse",
        "--show-toplevel",
    ]);
    let output = bounded_output(command, GIT_TIMEOUT)?;
    if output.status.success() {
        return Ok(true);
    }
    if is_not_in_work_tree_error(&output.stderr) {
        return Ok(false);
    }
    bail!(
        "Git could not inspect work tree for {}: {}",
        git_dir.display(),
        reported(&output.stderr).trim()
    );
}

/// Whether `stderr` consists solely of Git's `fatal: this operation must be run
/// in a work tree` error (optionally preceded by `warning: ` lines). Matching
/// whole lines rather than a substring prevents a directory path containing
/// `"must be run in a work tree"` in an unrelated fatal error (such as
/// `Permission denied` or `dubious ownership`) from dropping a work-tree guard.
fn is_not_in_work_tree_error(stderr: &[u8]) -> bool {
    let mut saw_not_in_work_tree = false;
    for raw in stderr.split(|&byte| byte == b'\n') {
        let line = raw.strip_suffix(b"\r").unwrap_or(raw);
        if line.is_empty() || line.starts_with(b"warning: ") {
            continue;
        }
        if line == b"fatal: this operation must be run in a work tree" {
            saw_not_in_work_tree = true;
        } else {
            return false;
        }
    }
    saw_not_in_work_tree
}

/// Whether a failed `git config --get-regexp` said only that the file sets
/// none of the keys: exit 1 with nothing on its error stream. Git also exits
/// 1 for a file it could not read, with `warning: unable to access …`, and
/// 128 for one it could not parse, and neither says what the file sets.
/// Silence means no keys only as far as Git can tell: a read fault after a
/// successful open, which Git does not report, is out of reach here.
fn sets_none_of_the_keys(output: &Output) -> bool {
    output.status.code() == Some(1) && output.stderr.is_empty()
}

/// A configuration boolean Git spells plainly, as Git reads it: no value at
/// all is true and an empty one false, `true`, `yes`, `on`, `false`, `no` and
/// `off` go by their word in any case, and a string of decimal digits is true
/// unless every digit is zero (one Git refuses to read, as `08`, it refuses
/// the repository for too, so that answer is never used). `None` for anything
/// else, a sign, a prefix or a unit, which only Git can say
/// ([`config_by_git`]): which of those it takes, and as what, is its C
/// library's, and `0b0`, zero to a C23 `strtoimax`, once read here as true
/// put the guard on a file Git did not read.
fn git_boolean(value: Option<&[u8]>) -> Option<bool> {
    let Some(value) = value else {
        return Some(true);
    };
    let is = |word: &str| value.eq_ignore_ascii_case(word.as_bytes());
    if is("true") || is("yes") || is("on") {
        return Some(true);
    }
    if value.is_empty() || is("false") || is("no") || is("off") {
        return Some(false);
    }
    value
        .iter()
        .all(u8::is_ascii_digit)
        .then(|| value.iter().any(|digit| *digit != b'0'))
}

/// The last `key` in `file` as the parser Git itself reads it with gives it
/// (`kind`, `--type=bool` or `--type=int`), for a spelling only Git can say.
/// An error where Git refuses the value: the paths are then not taken again,
/// what was confirmed stays, and the next check asks once more.
fn config_by_git(git_dir: &Path, file: &Path, kind: &str, key: &str) -> Result<Vec<u8>> {
    let mut command = git_command(GitTarget::unconfined(git_dir));
    command
        .args(["config", "--file"])
        .arg(file)
        .args([kind, "--get", key]);
    let output = bounded_output(command, GIT_TIMEOUT)?;
    ensure!(
        output.status.success(),
        "Git could not read {key} in {}.",
        file.display()
    );
    Ok(trim_line(&output.stdout).to_vec())
}

/// The nearest folder at or above `root` with a `.git` entry, where Git
/// discovery from `root` stops.
fn git_entry_holder(root: &Path) -> Option<&Path> {
    root.ancestors()
        .find(|folder| std::fs::symlink_metadata(folder.join(".git")).is_ok())
}

/// What a folder's `.git` entry says ([`read_git_entry`]).
enum GitEntry {
    /// It leads to this Git directory, canonical.
    Leads(PathBuf),
    /// A gitfile that could not be read or followed, or something no `.git`
    /// can be, as a FIFO swapped in for one.
    Unread,
    /// Nothing to say: it is gone, or a link that leads nowhere.
    Unknown,
}

/// What the `.git` entry in `holder` says: the directory itself, or a
/// gitfile's `gitdir:` path, relative to `holder`. A gitfile that is no
/// regular file as it is opened, swapped for a FIFO, is unread
/// ([`open_regular_file`]): every check opens it.
fn read_git_entry(holder: &Path) -> GitEntry {
    let entry = holder.join(".git");
    let Ok(metadata) = std::fs::symlink_metadata(&entry) else {
        return GitEntry::Unknown;
    };
    let kind = metadata.file_type();
    if kind.is_dir() || kind.is_symlink() {
        return entry
            .canonicalize()
            .map_or(GitEntry::Unknown, GitEntry::Leads);
    }
    if !kind.is_file() {
        return GitEntry::Unread;
    }
    #[cfg(test)]
    GITFILE_CHECKPOINT.with_borrow_mut(|hook| {
        if let Some(hook) = hook {
            hook();
        }
    });
    read_gitfile(&entry, holder).map_or(GitEntry::Unread, GitEntry::Leads)
}

/// The Git directory the `.git` entry in `holder` leads to, canonical, where
/// it can be said ([`read_git_entry`]).
fn resolve_git_entry(holder: &Path) -> Option<PathBuf> {
    match read_git_entry(holder) {
        GitEntry::Leads(found) => Some(found),
        GitEntry::Unread | GitEntry::Unknown => None,
    }
}

/// The Git directory the gitfile `entry` in `holder` names, canonical.
fn read_gitfile(entry: &Path, holder: &Path) -> Option<PathBuf> {
    let mut bytes = Vec::new();
    open_regular_file(entry)
        .ok()??
        .take(64 * 1024)
        .read_to_end(&mut bytes)
        .ok()?;
    let target = bytes.strip_prefix(b"gitdir: ")?;
    // Git strips only trailing line ends, so a path ending in a space is
    // another folder, then reads the rest as a C string: what follows a NUL
    // is not part of the path.
    let end = target
        .iter()
        .rposition(|byte| *byte != b'\n' && *byte != b'\r')
        .map_or(0, |last| last + 1);
    let target = target[..end].split(|byte| *byte == 0).next()?;
    holder.join(path_from_bytes(target)).canonicalize().ok()
}

/// Where Git found the repository at `git_dir` from `requested`: the folder
/// holding the `.git` entry that leads to it, or the Git directory itself
/// where no entry does, as for a Git directory opened as it is.
fn folder_found_in(requested: &Path, git_dir: &Path) -> PathBuf {
    let requested = requested.canonicalize().ok();
    requested
        .as_deref()
        .and_then(git_entry_holder)
        .filter(|holder| resolve_git_entry(holder).as_deref() == Some(git_dir))
        .unwrap_or(git_dir)
        .to_path_buf()
}

/// What Git reports a folder's repository to be ([`GitRepository::open`]).
#[derive(PartialEq, Eq)]
struct Reported {
    bare: bool,
    git_dir: PathBuf,
    /// The work-tree root (a bare repository's Git directory).
    root: PathBuf,
}

impl Reported {
    /// Git's answer from `requested`, unconfined; a folder inside a work
    /// tree reports that work tree.
    fn by_git(requested: &Path) -> Result<Self> {
        let args = [
            "rev-parse",
            "--is-bare-repository",
            "--absolute-git-dir",
            "--show-toplevel",
        ];
        let output = run_git_output(GitTarget::unconfined(requested), &args)?;
        if output.status.success() {
            let trimmed = output.stdout.strip_suffix(b"\n").unwrap_or(&output.stdout);
            let mut parts = trimmed.split(|byte| *byte == b'\n');
            if let (Some(bare_raw), Some(git_dir_raw), Some(root_raw), None) =
                (parts.next(), parts.next(), parts.next(), parts.next())
                && bare_raw == b"false"
            {
                return Ok(Self {
                    bare: false,
                    git_dir: path_from_bytes(trim_line(git_dir_raw)),
                    root: path_from_bytes(trim_line(root_raw)),
                });
            }
            return Self::by_git_separate(requested);
        }
        if let Some(rest) = output.stdout.strip_prefix(b"true\n") {
            let git_dir_raw = trim_line(rest);
            if !git_dir_raw.is_empty()
                && !git_dir_raw.contains(&b'\n')
                && reported(&output.stderr).contains("must be run in a work tree")
            {
                let git_dir = path_from_bytes(git_dir_raw);
                return Ok(Self {
                    bare: true,
                    root: git_dir.clone(),
                    git_dir,
                });
            }
            return Self::by_git_separate(requested);
        }
        checked_git_output(&args, output)?;
        bail!("Git did not report the repository's Git directory")
    }

    /// Two-spawn fallback for paths containing embedded newlines.
    fn by_git_separate(requested: &Path) -> Result<Self> {
        let reported = run_git(
            GitTarget::unconfined(requested),
            &["rev-parse", "--is-bare-repository", "--absolute-git-dir"],
        )?;
        let split = reported
            .iter()
            .position(|byte| *byte == b'\n')
            .context("Git did not report the repository's Git directory")?;
        let bare = &reported[..split] == b"true";
        let git_dir = path_from_bytes(trim_line(&reported[split + 1..]));
        let root = if bare {
            git_dir.clone()
        } else {
            path_from_bytes(trim_line(&run_git(
                GitTarget::unconfined(requested),
                &["rev-parse", "--show-toplevel"],
            )?))
        };
        Ok(Self {
            bare,
            git_dir,
            root,
        })
    }
}

/// Whether a command failed because Git found no repository: how every
/// command of an opened repository fails once its `.git` is gone. Decided by
/// the type its failure carries ([`NotARepository`]), from Git's own words,
/// before the message, which shows them as a terminal leaves them; the
/// message is read only for a failure that carries none. A folder that could
/// not be checked found out nothing, whatever its name says.
pub fn finds_no_repository(error: &anyhow::Error) -> bool {
    !could_not_check(error)
        && (matches!(
            CoreError::from_anyhow(error),
            Some(CoreError::NotARepository { .. })
        ) || says_no_repository(&format!("{error:#}")))
}

/// Git's words for a folder it finds no repository at: its usual "not a git
/// repository", and since Git 2.56 what it says of a `.git` file whose target
/// is no repository, as a linked worktree's is once its administration
/// directory is gone (2.55 printed "not a git repository: (null)" there).
const NO_REPOSITORY_WORDS: [&str; 2] = [
    "not a git repository",
    "gitfile does not point to a valid repository",
];

/// Whether `message` holds Git's words for finding no repository, for a
/// failure that carries no [`NotARepository`] type.
pub fn says_no_repository(message: &str) -> bool {
    NO_REPOSITORY_WORDS
        .iter()
        .any(|words| message.contains(words))
}

/// Where one Git process runs, and the folder Git discovery must not enter
/// from there. Every command an opened repository starts takes its target
/// from it ([`GitRepository::target`]); only open, init, clone and
/// [`GitRepository::found_at_path`]'s diagnosis run unconfined.
#[derive(Clone, Copy)]
pub(crate) struct GitTarget<'a> {
    directory: &'a Path,
    ceiling: Option<&'a Path>,
}

impl<'a> GitTarget<'a> {
    /// Discovery as Git does it with no repository opened yet.
    pub(crate) fn unconfined(directory: &'a Path) -> Self {
        Self {
            directory,
            ceiling: None,
        }
    }

    pub(crate) fn directory(&self) -> &'a Path {
        self.directory
    }

    /// Sets `GIT_CEILING_DIRECTORIES` to the person's own value, if any,
    /// followed by this target's ceiling: with the repository's `.git` gone,
    /// Git then stops with "not a git repository" instead of running on the
    /// work tree enclosing it. Hooks, filters and helpers inherit it; a
    /// hook's `git -C ..` still runs there, since Git never treats the folder
    /// it starts in as above a ceiling.
    fn confine(&self, command: &mut Command) {
        if let Some(ceiling) = self.ceiling {
            command.env(
                "GIT_CEILING_DIRECTORIES",
                ceiling_directories(std::env::var_os("GIT_CEILING_DIRECTORIES"), ceiling),
            );
        }
    }
}

/// The person's `GIT_CEILING_DIRECTORIES` with `ceiling` appended, never
/// replacing it.
fn ceiling_directories(person: Option<OsString>, ceiling: &Path) -> OsString {
    match person.filter(|value| !value.is_empty()) {
        Some(mut value) => {
            value.push(LIST_SEPARATOR);
            value.push(ceiling);
            value
        }
        None => ceiling.as_os_str().to_owned(),
    }
}

impl std::fmt::Debug for GitRepository {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GitRepository")
            .field("path", &self.path)
            .field("bare", &self.bare)
            .finish_non_exhaustive()
    }
}

impl GitRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let requested = path.as_ref();
        ensure!(
            is_folder(requested)?,
            "Not a directory: {}",
            requested.display()
        );
        // Discovery from the requested folder, unconfined: a folder inside a
        // work tree opens that work tree.
        let reported = Reported::by_git(requested)?;
        ensure!(
            reported.root.is_absolute() && reported.git_dir.is_absolute(),
            "Git returned a non-absolute repository path"
        );
        let (identity, gitfile_unread) =
            Identity::capture(&reported.root, &reported.git_dir, reported.bare)?;
        let identity = Arc::new(identity);
        let repository = Self {
            path: reported.root.clone(),
            bare: reported.bare,
            identity,
            batch: Arc::new(BatchPool::default()),
        };
        // Stamp, then ask, as `verify_at_path` orders it: the files that can
        // move the work tree or the common directory were stamped after Git
        // reported the root and `commondir` was read, so a rename between
        // the two left a handle bound to another work tree or common
        // directory whose stamps verified as its own. Git is asked once
        // more, after the stamps (one `rev-parse` per fresh open).
        #[cfg(test)]
        OPEN_CHECKPOINT.with_borrow_mut(|hook| {
            if let Some(hook) = hook {
                hook();
            }
        });
        let found = match repository.found_at_path()? {
            // Git read the gitfile the capture could not, swapped under it:
            // captured so, the handle had no ceiling and asked Git at every
            // check for its whole life.
            FoundAtPath::Same if gitfile_unread => {
                return Err(CoreError::ChangedWhileOpening {
                    found: Some(repository.path.clone()),
                    path: repository.path,
                }
                .into());
            }
            // A decoy `.git` directory that Git skips, nearer the root than the real
            // one, leaves no holder either, so that handle asks Git at each
            // check. Accepted: it costs one process, lets no write through,
            // and refusing would risk a healthy layout.
            FoundAtPath::Same => return Ok(repository),
            FoundAtPath::Other(found) => Some(found),
            FoundAtPath::None => None,
        };
        // No `.git` entry leads from the work tree back to the Git directory
        // and Git, asked again, reports both as it did: the layout as it
        // stands, which the confinement refuses, with nothing to open again.
        if !reported.bare
            && repository.identity.holder.is_none()
            && Reported::by_git(requested).is_ok_and(|now| now == reported)
        {
            return Err(CoreError::WorkTreeOutside {
                path: folder_found_in(requested, &repository.identity.git_dir),
                work_tree: repository.path,
            }
            .into());
        }
        Err(CoreError::ChangedWhileOpening {
            path: repository.path,
            found,
        }
        .into())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The Git directory Git reported when the repository was opened,
    /// canonical.
    pub fn git_dir(&self) -> &Path {
        &self.identity.git_dir
    }

    /// The common directory of [`Self::git_dir`] when the repository was
    /// opened, canonical: a linked worktree's main Git directory, whose refs
    /// and objects it uses, and the Git directory itself otherwise.
    pub fn common_dir(&self) -> &Path {
        &self.identity.common
    }

    /// The inode of [`Self::git_dir`] when the repository was opened, where
    /// the platform has one: read once by the open, so asking starts no
    /// filesystem access, and a session can save it beside the path.
    pub fn git_dir_inode(&self) -> Option<u64> {
        self.identity.git_dir_identity.inode
    }

    /// The inode of [`Self::common_dir`] when the repository was opened
    /// ([`Self::git_dir_inode`]).
    pub fn common_dir_inode(&self) -> Option<u64> {
        self.identity.common_identity.inode
    }

    /// The device of [`Self::git_dir`] when the repository was opened, where
    /// the platform has one, read by the same stat as
    /// [`Self::git_dir_inode`]: the same inode number on another filesystem
    /// is another directory. It can change across boots and rollbacks, so a
    /// session never saves it.
    pub fn git_dir_device(&self) -> Option<u64> {
        self.identity.git_dir_identity.device
    }

    /// The device of [`Self::common_dir`] when the repository was opened
    /// ([`Self::git_dir_device`]).
    pub fn common_dir_device(&self) -> Option<u64> {
        self.identity.common_identity.device
    }

    /// When [`Self::git_dir`] was created, since the Unix epoch, where the
    /// filesystem records it (`statx` on Linux, `st_birthtime` on macOS):
    /// read once by the open, with [`Self::git_dir_inode`], which it tells
    /// apart from a directory deleted and created again that took the same
    /// inode number. `None` where the filesystem gives none; the inode is
    /// then all a comparison has.
    pub fn git_dir_birth(&self) -> Option<Duration> {
        self.identity.git_dir_identity.birth
    }

    /// When [`Self::common_dir`] was created ([`Self::git_dir_birth`]).
    pub fn common_dir_birth(&self) -> Option<Duration> {
        self.identity.common_identity.birth
    }

    /// Where this repository's commands run: at its root, confined to it.
    pub(crate) fn target(&self) -> GitTarget<'_> {
        GitTarget {
            directory: &self.path,
            ceiling: self.identity.ceiling.as_deref(),
        }
    }

    pub fn name(&self) -> String {
        self.path
            .file_name()
            .unwrap_or(self.path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }

    pub fn is_bare(&self) -> bool {
        self.bare
    }

    /// What Git discovery finds at this repository's path now, unconfined:
    /// Git looks for a repository in each folder above one that has none, so
    /// a work tree whose `.git` is gone (deleted, moved, a failed clone
    /// cleaned up) is found as the work tree enclosing it, if any. Every
    /// command of the repository itself is confined to it
    /// ([`GitTarget::confine`]) and fails there instead; this diagnosis words
    /// that failure. A passive read, which never fetches or writes; it
    /// starts one Git process, one per path where a path holds a line
    /// break.
    ///
    /// A path whose metadata cannot be read finds nothing out, and is
    /// [`CouldNotCheck`]: no answer here is "gone", or lets a write through
    /// ([`Self::verify_at_path`]).
    pub fn found_at_path(&self) -> Result<FoundAtPath> {
        if !is_folder(&self.path)? {
            return Ok(FoundAtPath::None);
        }
        let mut args = vec![
            "rev-parse",
            "--absolute-git-dir",
            "--path-format=absolute",
            "--git-common-dir",
        ];
        if !self.bare {
            args.push("--show-toplevel");
        }
        let output = run_git_output(GitTarget::unconfined(&self.path), &args)?;
        if !output.status.success() && no_repository_found(&output.stderr) {
            return Ok(FoundAtPath::None);
        }
        let output = checked_git_output(&args, output)?;
        // The Git directory's line, its common directory's, and a work
        // tree's root. A path holding a line break splits into more lines:
        // each is then asked for alone, its whole output one path, since an
        // open confirms what it captured here and such a repository once
        // could not be opened at all.
        let mut lines: Vec<_> = trim_line(&output)
            .split(|byte| *byte == b'\n')
            .map(path_from_bytes)
            .collect();
        let alone: &[&[&str]] = &[
            &["rev-parse", "--absolute-git-dir"],
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
            &["rev-parse", "--show-toplevel"],
        ];
        let alone = &alone[..if self.bare { 2 } else { 3 }];
        if lines.len() != alone.len() {
            lines = alone
                .iter()
                .map(|args| {
                    run_git(GitTarget::unconfined(&self.path), args)
                        .map(|output| path_from_bytes(trim_line(&output)))
                })
                .collect::<Result<_>>()?;
        }
        let (git_dir, common, found) = match (lines.as_slice(), self.bare) {
            ([git_dir, common, root], false) => (git_dir, common, root.clone()),
            ([git_dir, common], true) => (git_dir, common, git_dir.clone()),
            _ => return Ok(FoundAtPath::Other(path_from_bytes(&output))),
        };
        let same_root = found == self.path
            || found
                .canonicalize()
                .is_ok_and(|found| found == self.identity.root);
        if !same_root {
            return Ok(FoundAtPath::Other(found));
        }
        if !git_dir
            .canonicalize()
            .is_ok_and(|git_dir| git_dir == self.identity.git_dir)
        {
            return Ok(FoundAtPath::Other(git_dir.clone()));
        }
        // A linked worktree's `commondir` re-pointed: another repository's
        // refs and objects.
        Ok(
            if common
                .canonicalize()
                .is_ok_and(|common| common == self.identity.common)
            {
                FoundAtPath::Same
            } else {
                FoundAtPath::Other(common.clone())
            },
        )
    }

    /// Whether this repository is still the one at its path, as Git would
    /// find it there. Where every command is confined and the `.git` entry
    /// and root still match what was captured at open, it answers from the
    /// filesystem alone, starting no process; otherwise (an entry changed,
    /// or a repository whose commands cannot be confined) it asks Git
    /// ([`Self::found_at_path`]). A path that could not be checked is an
    /// error ([`CouldNotCheck`]), so it is never taken for the repository:
    /// every write's identity check ([`Self::ensure_found_at_path`]) refuses
    /// it.
    ///
    /// A configuration edit also asks Git, once (`core.worktree` re-pointed
    /// after open moves the work tree with no `.git` entry changed): the
    /// repository the same, the edited files are confirmed again. So does a
    /// path those files store no longer leading where it must, a link on
    /// the way to the common directory or the work tree re-pointed; the
    /// paths stay as they were while no file changed, whatever Git answers.
    /// Paths that cannot be read after a file changed are an error, what
    /// was confirmed stays, and the next check asks again.
    pub fn verify_at_path(&self) -> Result<FoundAtPath> {
        if !(self.identity.confined && self.identity.holds(&self.path, self.bare)) {
            return self.found_at_path();
        }
        let stamps = self.identity.config_stamps();
        let mut confirmed = self
            .identity
            .confirmed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let changed = confirmed.stamps != stamps;
        if !changed && confirmed.stored.iter().all(StoredPath::holds) {
            return Ok(FoundAtPath::Same);
        }
        let identity = &self.identity;
        let stored = changed
            .then(|| {
                Identity::stored_paths(
                    &identity.git_dir,
                    &identity.common,
                    &identity.root,
                    self.bare,
                )
            })
            .transpose()?;
        #[cfg(test)]
        VERIFY_CHECKPOINT.with_borrow_mut(|hook| {
            if let Some(hook) = hook {
                hook();
            }
        });
        let found = self.found_at_path()?;
        if found == FoundAtPath::Same
            && let Some(stored) = stored
        {
            *confirmed = Confirmed { stamps, stored };
        }
        Ok(found)
    }

    /// Refuses, before Git starts, a write whose repository is no longer
    /// the one at its path ([`Self::verify_at_path`]): run there, it would
    /// act on the repository enclosing that path, or fail part way. The
    /// paths the same, it also refuses one whose Git or common directory is
    /// another directory than the open captured, by its inode, device or
    /// birth time ([`Identity::replaced`]), naming it as a marked tab does:
    /// a repository cloned again in place keeps every path, so until a
    /// read had seen it, a write through the handle of the one replaced
    /// went to it (security re-check R1, FU44-C). Writes only: reads keep
    /// [`Self::verify_at_path`], and a window captures a re-clone afresh
    /// at its next read.
    fn ensure_found_at_path(&self) -> Result<()> {
        let found = match self.verify_at_path()? {
            FoundAtPath::Same => (self.identity.replaced()?)
                .map_or(FoundAtPath::Same, |replaced| {
                    FoundAtPath::Other(replaced.to_owned())
                }),
            found => found,
        };
        let refusal = match found {
            FoundAtPath::Same => return Ok(()),
            // Its own `.git` gone, or its work tree redirected elsewhere.
            FoundAtPath::Other(other) => format!(
                "The repository changed: at {} Git now finds the repository at {}. Git was not started.",
                self.path.display(),
                other.display()
            ),
            FoundAtPath::None => format!(
                "The repository at {} is gone: Git finds no repository there. Git was not started.",
                self.path.display()
            ),
        };
        Err(CoreError::WriteRefused(refusal).into())
    }

    /// A failed command's error, worded as the repository gone where Git
    /// stopped at its confinement: a confined command that finds no
    /// repository, as the type its failure carries says, or for a failure
    /// that carries none its message ([`finds_no_repository`]), means the
    /// repository's `.git` went away while it ran or just before, so the
    /// diagnosis ([`Self::found_at_path`]) says what Git finds there now.
    /// The command's own error stays beneath it, uncertain
    /// outcome included. Any other failure is returned as it is, with no
    /// process started.
    pub fn word_gone(&self, error: anyhow::Error) -> anyhow::Error {
        if !finds_no_repository(&error) {
            return error;
        }
        match self.found_at_path() {
            Ok(FoundAtPath::Other(other)) => error.context(format!(
                "The repository changed: at {} Git now finds the repository at {}",
                self.path.display(),
                other.display()
            )),
            Ok(FoundAtPath::None) => error.context(format!(
                "The repository at {} is gone: Git finds no repository there",
                self.path.display()
            )),
            Ok(FoundAtPath::Same) | Err(_) => error,
        }
    }

    /// Resolve actual administration directories for local notifications.
    /// Linked worktrees have a private HEAD/index but share refs and objects.
    /// These passive reads never create or update Git metadata.
    pub fn git_directories(&self) -> Result<(PathBuf, PathBuf)> {
        let combined = run_git(
            self.target(),
            &[
                "rev-parse",
                "--absolute-git-dir",
                "--path-format=absolute",
                "--git-common-dir",
            ],
        )?;
        let trimmed = combined.strip_suffix(b"\n").unwrap_or(&combined);
        let mut lines = trimmed.split(|byte| *byte == b'\n');
        let (private, common) = match (lines.next(), lines.next(), lines.next()) {
            (Some(private), Some(common), None) => (
                path_from_bytes(trim_line(private)),
                path_from_bytes(trim_line(common)),
            ),
            _ => (
                path_from_bytes(trim_line(&run_git(
                    self.target(),
                    &["rev-parse", "--absolute-git-dir"],
                )?)),
                path_from_bytes(trim_line(&run_git(
                    self.target(),
                    &["rev-parse", "--git-common-dir"],
                )?)),
            ),
        };
        let absolute = |path: PathBuf| -> Result<PathBuf> {
            let path = if path.is_absolute() {
                path
            } else {
                self.path.join(path)
            };
            path.canonicalize()
                .context("Resolve Git administration directory")
        };
        Ok((absolute(private)?, absolute(common)?))
    }

    /// Whether the repository is shallow, its history cut at grafted
    /// boundaries that a fetch can deepen without moving any reference.
    pub fn is_shallow(&self) -> Result<bool> {
        let bytes = run_git(self.target(), &["rev-parse", "--is-shallow-repository"])?;
        Ok(trim_line(&bytes) == b"true")
    }

    pub fn branches(&self) -> Result<Vec<Branch>> {
        let bytes = run_git(
            self.target(),
            &[
                "for-each-ref",
                "--sort=-committerdate",
                "--format=%(refname)%00%(objectname)%00%(HEAD)%00%(symref)",
                "refs/heads/",
                "refs/remotes/",
            ],
        )?;
        let mut branches = Vec::new();
        for record in bytes.split(|b| *b == b'\n').filter(|r| !r.is_empty()) {
            let fields: Vec<_> = record.split(|b| *b == 0).collect();
            ensure!(fields.len() == 4, "Malformed branch record from Git");
            if !fields[3].is_empty() {
                continue;
            } // remote HEAD is an alias, not a branch
            let refname = text(fields[0]);
            let (remote, name) = if let Some(name) = refname.strip_prefix("refs/heads/") {
                (false, name)
            } else if let Some(name) = refname.strip_prefix("refs/remotes/") {
                (true, name)
            } else {
                continue;
            };
            branches.push(Branch {
                name: name.into(),
                oid: text(fields[1]),
                remote,
                current: fields[2] == b"*",
            });
        }
        Ok(branches)
    }

    pub fn worktrees(&self) -> Result<Vec<Worktree>> {
        let bytes = run_git(self.target(), &["worktree", "list", "--porcelain", "-z"])?;
        let mut trees = Vec::new();
        let mut current: Option<Worktree> = None;
        for line in bytes.split(|b| *b == 0) {
            if let Some(path) = line.strip_prefix(b"worktree ") {
                if let Some(tree) = current.take() {
                    trees.push(tree);
                }
                current = Some(Worktree {
                    path: path_from_bytes(path),
                    branch: None,
                    oid: String::new(),
                    detached: false,
                    locked: false,
                    prunable: false,
                });
            } else if let Some(tree) = current.as_mut() {
                if let Some(oid) = line.strip_prefix(b"HEAD ") {
                    tree.oid = text(oid);
                } else if let Some(branch) = line.strip_prefix(b"branch refs/heads/") {
                    tree.branch = Some(text(branch));
                } else if line == b"detached" {
                    tree.detached = true;
                } else if line == b"locked" || line.starts_with(b"locked ") {
                    tree.locked = true;
                } else if line == b"prunable" || line.starts_with(b"prunable ") {
                    tree.prunable = true;
                }
            }
        }
        if let Some(tree) = current {
            trees.push(tree);
        }
        Ok(trees)
    }

    /// Returns the blob OID currently staged in the index for `path`, or `None`
    /// if `path` is not present at stage 0 of the index. Passive read only.
    pub fn index_blob_oid(&self, path: &Path) -> Result<Option<String>> {
        let mut spec = std::ffi::OsString::from(":0:");
        spec.push(path.as_os_str());
        let mut command = git_command(self.target());
        command
            .args(["rev-parse", "--verify", "--quiet"])
            .arg(&spec);
        let output = bounded_output(command, GIT_TIMEOUT)?;
        if !output.status.success() {
            return Ok(None);
        }
        let oid = text(&output.stdout).trim().to_owned();
        if oid.is_empty() {
            return Ok(None);
        }
        validate_oid(&oid)?;
        Ok(Some(oid))
    }

    pub fn history(&self, limit: usize) -> Result<Vec<Commit>> {
        self.history_impl(None, 0, limit)
    }

    /// Paging across moving refs may shift rows; refresh/reset paging when refs
    /// change. `history_from_page` uses a fixed commit anchor for stable paging.
    pub fn history_page(&self, offset: usize, limit: usize) -> Result<Vec<Commit>> {
        self.history_impl(None, offset, limit)
    }

    /// A full object ID from a branch/worktree/commit, never an untrusted revision
    /// expression. Keeps range parsing and option injection out of the API.
    pub fn history_from(&self, oid: &str, limit: usize) -> Result<Vec<Commit>> {
        validate_oid(oid)?;
        self.history_impl(Some(oid), 0, limit)
    }

    pub fn history_from_page(&self, oid: &str, offset: usize, limit: usize) -> Result<Vec<Commit>> {
        validate_oid(oid)?;
        self.history_impl(Some(oid), offset, limit)
    }

    fn history_impl(&self, oid: Option<&str>, offset: usize, limit: usize) -> Result<Vec<Commit>> {
        if limit == 0 {
            return Ok(Vec::new());
        }
        let count = format!("--max-count={limit}");
        let skip = format!("--skip={offset}");
        let mut args = vec![
            "log",
            "--topo-order",
            "--no-show-signature",
            "--no-decorate",
            "--encoding=UTF-8",
            "-z",
            "--format=%H%x00%P%x00%an%x00%at%x00%s%x00%b",
            &count,
            &skip,
        ];
        if let Some(oid) = oid {
            args.push(oid);
        } else {
            args.push("--exclude=refs/stash");
            args.push("--all");
        }
        args.push("--");
        let bytes = run_git(self.target(), &args)?;
        if bytes.is_empty() {
            return Ok(Vec::new());
        }
        let fields: Vec<_> = bytes
            .strip_suffix(&[0])
            .unwrap_or(&bytes)
            .split(|b| *b == 0)
            .collect();
        ensure!(fields.len() % 6 == 0, "Malformed commit metadata from Git");
        fields
            .as_chunks::<6>()
            .0
            .iter()
            .map(|f| {
                Ok(Commit {
                    oid: text(f[0]),
                    parents: text(f[1]).split_whitespace().map(str::to_owned).collect(),
                    author: text(f[2]),
                    timestamp: std::str::from_utf8(f[3])?
                        .parse()
                        .context("Invalid commit timestamp")?,
                    subject: text(f[4]),
                    body: text(f[5]).trim_end_matches('\n').to_owned(),
                })
            })
            .collect()
    }

    /// Changed files compared with one selected parent. For root commits the
    /// baseline is the empty tree. Rename detection is intentionally optional.
    pub fn changes(&self, commit_oid: &str, parent_index: usize) -> Result<Vec<FileChange>> {
        self.changes_impl(commit_oid, parent_index, false)
    }

    /// Run bounded rename detection only when requested, off the initial click.
    pub fn changes_with_renames(
        &self,
        commit_oid: &str,
        parent_index: usize,
    ) -> Result<Vec<FileChange>> {
        self.changes_impl(commit_oid, parent_index, true)
    }

    fn changes_impl(
        &self,
        oid: &str,
        parent_index: usize,
        renames: bool,
    ) -> Result<Vec<FileChange>> {
        validate_oid(oid)?;
        let commit = self.read_object(oid, "commit")?;
        let mut parents = Vec::new();
        for line in commit
            .split(|b| *b == b'\n')
            .take_while(|line| !line.is_empty())
        {
            if let Some(parent) = line.strip_prefix(b"parent ") {
                let parent = std::str::from_utf8(parent).context("Invalid commit parent")?;
                validate_oid(parent)?;
                parents.push(parent);
            }
        }
        ensure!(
            (parents.is_empty() && parent_index == 0) || parent_index < parents.len(),
            "Commit has no parent at index {parent_index}"
        );
        let mut args = vec![
            "diff-tree",
            "--no-commit-id",
            "--raw",
            "--no-abbrev",
            "-z",
            "-r",
            "--no-ext-diff",
            "--no-textconv",
            if renames {
                "--find-renames=50%"
            } else {
                "--no-renames"
            },
            "-l1000",
        ];
        if parents.is_empty() {
            args.push("--root");
            args.push(oid);
        } else {
            args.push(parents[parent_index]);
            args.push(oid);
        }
        args.push("--");
        parse_changes(&run_git(self.target(), &args)?)
    }

    /// Whether the repository's common object store has a Git commit-graph
    /// file (`objects/info/commit-graph` or `objects/info/commit-graphs/commit-graph-chain`).
    /// Zero subprocess spawns; checks the common directory so linked worktrees
    /// share the main repository's commit-graph.
    pub fn has_commit_graph(&self) -> bool {
        let info = self.common_dir().join("objects").join("info");
        std::fs::symlink_metadata(info.join("commit-graph")).is_ok()
            || std::fs::symlink_metadata(info.join("commit-graphs").join("commit-graph-chain"))
                .is_ok()
    }

    pub fn blob(&self, oid: &str) -> Result<Vec<u8>> {
        self.read_object(oid, "blob")
    }

    /// Reads `oid` as a blob if its encoded size is at most `max_bytes`,
    /// returning `BoundedBlob::TooLarge(size)` without inflating the body when
    /// it exceeds the bound. Keeps the pooled reader warm on clean size refusals.
    pub fn blob_bounded(
        &self,
        oid: &str,
        max_bytes: usize,
        cancellation: Option<&HistoryCancellation>,
    ) -> Result<BoundedBlob> {
        validate_oid(oid)?;
        if let Some(cancel) = cancellation {
            cancel.check()?;
        }
        let mut lease = self.batch.checkout(self.target(), cancellation)?;
        let (result, clean) = lease.reader().read_object_bounded(
            oid,
            "blob",
            max_bytes.min(MAX_BLOB_BYTES),
            cancellation,
        );
        if clean {
            lease.mark_clean();
        }
        result
    }

    /// Pipelines independent bounded blob reads for up to two sides (`[old, new]`)
    /// over a single pooled `cat-file --batch-command --buffer` lease.
    ///
    /// A missing, wrong-type, or over-limit side fails independently without
    /// blocking the other side. Passing `Some(known_size)` skips the `info`
    /// round-trip for that side.
    pub fn blobs_bounded_independent(
        &self,
        sides: [Option<(&str, Option<usize>)>; 2],
        max_bytes: usize,
    ) -> [Option<Result<BoundedBlob>>; 2] {
        let limit = max_bytes.min(MAX_BLOB_BYTES);
        let mut out: [Option<Result<BoundedBlob>>; 2] = [None, None];
        let mut requests: [Option<(String, Option<usize>)>; 2] = [None, None];
        let mut retry_oids: [Option<&str>; 2] = [None, None];
        for (idx, side) in sides.into_iter().enumerate() {
            let Some((oid, known_size)) = side else {
                continue;
            };
            if let Err(err) = validate_oid(oid) {
                out[idx] = Some(Err(err));
                continue;
            }
            if let Some(size) = known_size
                && size > limit
            {
                out[idx] = Some(Ok(BoundedBlob::TooLarge(size)));
                continue;
            }
            requests[idx] = Some((oid.to_owned(), known_size));
            retry_oids[idx] = Some(oid);
        }
        let requested = [requests[0].is_some(), requests[1].is_some()];
        if !requested[0] && !requested[1] {
            return out;
        }
        let mut lease = match self.batch.checkout(self.target(), None) {
            Ok(lease) => lease,
            Err(err) => {
                let message = format!("{err:#}");
                for idx in 0..2 {
                    if requested[idx] {
                        out[idx] = Some(Err(anyhow::anyhow!("{message}")));
                    }
                }
                return out;
            }
        };
        let (results, clean) = lease.reader().read_blobs_independent(requests, limit);
        if clean {
            lease.mark_clean();
        }
        drop(lease);
        let [r0, r1] = results;
        if requested[0]
            && let Some(r0) = r0
        {
            out[0] = Some(r0);
        }
        if requested[1]
            && let Some(r1) = r1
        {
            out[1] = Some(r1);
        }
        // If one side broke the wire (for example, an older Git exiting on a
        // missing promisor object) before the other side received its own
        // independent answer, retry any unanswered side on a fresh lease.
        for idx in 0..2 {
            if requested[idx]
                && out[idx].is_none()
                && let Some(oid) = retry_oids[idx]
            {
                out[idx] = Some(self.blob_bounded(oid, limit, None));
            }
        }
        out
    }

    fn read_object(&self, oid: &str, kind: &str) -> Result<Vec<u8>> {
        validate_oid(oid)?;
        let mut lease = self.batch.checkout(self.target(), None)?;
        let (result, clean) = lease.reader().read_object_checked(oid, kind, None);
        if clean {
            lease.mark_clean();
        }
        result
    }

    pub(crate) fn object_header(
        &self,
        oid: &str,
        kind: &str,
        cancellation: Option<&HistoryCancellation>,
    ) -> Result<usize> {
        validate_oid(oid)?;
        if let Some(cancel) = cancellation {
            cancel.check()?;
        }
        let mut lease = self.batch.checkout(self.target(), cancellation)?;
        let (result, clean) = lease
            .reader()
            .request_header_checked(oid, kind, cancellation);
        if clean {
            lease.mark_clean();
        }
        result
    }

    /// Read the encoded object size without inflating or transferring its body.
    pub fn blob_size(&self, oid: &str) -> Result<usize> {
        self.object_header(oid, "blob", None)
    }

    /// Pipelines `contents` for up to two blob sides in one flush (used by
    /// Staged `worktree_preview` when both sides are repository blobs).
    pub(crate) fn read_blob_pair(
        &self,
        old: Option<&str>,
        new: Option<&str>,
    ) -> Result<(Vec<u8>, Vec<u8>)> {
        if let Some(oid) = old {
            validate_oid(oid)?;
        }
        if let Some(oid) = new {
            validate_oid(oid)?;
        }
        if old.is_none() && new.is_none() {
            return Ok((Vec::new(), Vec::new()));
        }
        let mut lease = self.batch.checkout(self.target(), None)?;
        let (result, clean) = lease.reader().read_blob_pair(
            old.map(str::to_owned),
            new.map(str::to_owned),
            MAX_BLOB_BYTES,
        );
        if clean {
            lease.mark_clean();
        }
        result
    }

    pub fn text_preview(&self, file: &FileChange) -> Result<TextPreview> {
        Ok(self.text_preview_with_sources(file)?.preview)
    }

    pub fn text_preview_with_sources(&self, file: &FileChange) -> Result<TextPreviewWithSources> {
        self.text_preview_with_algorithm(file, DiffAlgorithm::Patience)
    }

    pub fn text_preview_with_algorithm(
        &self,
        file: &FileChange,
        algorithm: DiffAlgorithm,
    ) -> Result<TextPreviewWithSources> {
        let only_submodule_sides = file.is_submodule()
            && (file.old_oid.is_none() || file.old_mode == "160000")
            && (file.new_oid.is_none() || file.new_mode == "160000");
        if only_submodule_sides {
            return Ok(TextPreviewWithSources {
                preview: TextPreview::Submodule {
                    old_oid: file.old_oid.clone(),
                    new_oid: file.new_oid.clone(),
                },
                old: Vec::new(),
                new: Vec::new(),
            });
        }
        let old_is_blob = file.old_oid.is_some() && file.old_mode != "160000";
        let new_is_blob = file.new_oid.is_some() && file.new_mode != "160000";
        let (old, new) = if old_is_blob || new_is_blob {
            let old_sub_bytes = if !old_is_blob {
                file.old_oid
                    .as_deref()
                    .map(|oid| format!("Subproject commit {oid}\n").into_bytes())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let new_sub_bytes = if !new_is_blob {
                file.new_oid
                    .as_deref()
                    .map(|oid| format!("Subproject commit {oid}\n").into_bytes())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let old_blob_oid = old_is_blob.then_some(file.old_oid.as_deref()).flatten();
            let new_blob_oid = new_is_blob.then_some(file.new_oid.as_deref()).flatten();
            if let Some(oid) = old_blob_oid {
                validate_oid(oid)?;
            }
            if let Some(oid) = new_blob_oid {
                validate_oid(oid)?;
            }
            let mut lease = self.batch.checkout(self.target(), None)?;
            let (pair, clean) = lease.reader().read_diff_pair(
                old_blob_oid.map(str::to_owned),
                new_blob_oid.map(str::to_owned),
                MAX_DIFF_BYTES,
            );
            if clean {
                lease.mark_clean();
            }
            match pair? {
                DiffPair::TooLarge {
                    old_bytes,
                    new_bytes,
                } => {
                    return Ok(TextPreviewWithSources {
                        preview: TextPreview::TooLarge {
                            old_bytes: if old_is_blob {
                                old_bytes
                            } else {
                                old_sub_bytes.len()
                            },
                            new_bytes: if new_is_blob {
                                new_bytes
                            } else {
                                new_sub_bytes.len()
                            },
                        },
                        old: Vec::new(),
                        new: Vec::new(),
                    });
                }
                DiffPair::Bodies { old, new } => (
                    if old_is_blob { old } else { old_sub_bytes },
                    if new_is_blob { new } else { new_sub_bytes },
                ),
            }
        } else {
            let old = file
                .old_oid
                .as_deref()
                .map(|oid| self.preview_side_bytes(oid, &file.old_mode))
                .transpose()?
                .unwrap_or_default();
            let new = file
                .new_oid
                .as_deref()
                .map(|oid| self.preview_side_bytes(oid, &file.new_mode))
                .transpose()?
                .unwrap_or_default();
            (old, new)
        };
        if old.contains(&0) || new.contains(&0) {
            return Ok(TextPreviewWithSources {
                preview: TextPreview::Binary,
                old,
                new,
            });
        }
        let (Ok(old_text), Ok(new_text)) = (std::str::from_utf8(&old), std::str::from_utf8(&new))
        else {
            return Ok(TextPreviewWithSources {
                preview: TextPreview::Binary,
                old,
                new,
            });
        };
        if old.iter().filter(|b| **b == b'\n').count() > MAX_DIFF_LINES
            || new.iter().filter(|b| **b == b'\n').count() > MAX_DIFF_LINES
        {
            return Ok(TextPreviewWithSources {
                preview: TextPreview::TooLarge {
                    old_bytes: old.len(),
                    new_bytes: new.len(),
                },
                old: Vec::new(),
                new: Vec::new(),
            });
        }
        let old_label = file
            .old_path
            .as_ref()
            .map(|p| patch_label("a", p))
            .unwrap_or_else(|| "/dev/null".into());
        let new_label = file
            .new_path
            .as_ref()
            .map(|p| patch_label("b", p))
            .unwrap_or_else(|| "/dev/null".into());
        let diff = TextDiff::configure()
            .algorithm(algorithm.to_similar())
            .timeout(Duration::from_millis(250))
            .diff_lines(old_text, new_text);
        let mut patch = diff
            .unified_diff()
            .context_radius(3)
            .header(&old_label, &new_label)
            .to_string();
        if file.old_mode != file.new_mode {
            patch = if file.old_mode == "000000" {
                format!("new file mode {}\n{patch}", file.new_mode)
            } else if file.new_mode == "000000" {
                format!("deleted file mode {}\n{patch}", file.old_mode)
            } else {
                format!(
                    "old mode {}\nnew mode {}\n{patch}",
                    file.old_mode, file.new_mode
                )
            };
        }
        if patch.is_empty() {
            patch = "File contents are identical.\n".into();
        }
        Ok(TextPreviewWithSources {
            preview: TextPreview::Patch(patch),
            old,
            new,
        })
    }

    fn preview_side_bytes(&self, oid: &str, mode: &str) -> Result<Vec<u8>> {
        if mode == "160000" {
            Ok(format!("Subproject commit {oid}\n").into_bytes())
        } else {
            self.blob(oid)
        }
    }

    /// Resolve only a verified object already present in the local LFS store.
    /// No Git LFS executable, smudge/extension helper, or network is invoked.
    /// Missing objects return `None`; corrupt/oversized/unsafe objects are errors.
    /// A local LFS store is mutable, so callers should not cache misses forever.
    pub fn local_lfs_object(
        &self,
        oid: &str,
        expected_size: u64,
        max_bytes: usize,
    ) -> Result<Option<Vec<u8>>> {
        match self.local_lfs_read(oid, expected_size, max_bytes)? {
            LocalLfsObject::Verified(bytes) => Ok(Some(bytes)),
            LocalLfsObject::Absent => Ok(None),
            LocalLfsObject::Failed(_, error) => Err(error),
        }
    }

    /// [`Self::local_lfs_object`], keeping what is wrong with this one object
    /// apart from a failure of the repository it is read through: only the
    /// second is still an error, so one side of a comparison can fail alone.
    pub fn local_lfs_read(
        &self,
        oid: &str,
        expected_size: u64,
        max_bytes: usize,
    ) -> Result<LocalLfsObject> {
        ensure!(
            oid.len() == 64 && oid.bytes().all(|b| b.is_ascii_hexdigit()),
            "Expected an LFS SHA-256 object ID"
        );
        let limit = max_bytes.min(MAX_BLOB_BYTES);
        if expected_size > limit as u64 {
            return Ok(LocalLfsObject::Failed(
                LfsObjectFailure::TooLarge,
                anyhow::anyhow!(
                    "LFS object is {expected_size} bytes; preview limit is {limit} bytes"
                ),
            ));
        }
        let oid = oid.to_ascii_lowercase();
        if expected_size == 0 && oid == crate::lower_hex(Sha256::digest([])) {
            return Ok(LocalLfsObject::Verified(Vec::new()));
        }
        let storage = self.preview_lfs_storage()?;
        Ok(Self::verified_local_lfs(&storage, &oid, expected_size))
    }

    /// The object `oid` in the local store `storage`, read without following
    /// links and checked against its size and digest. Only what the read
    /// found wrong with the object's own bytes is corrupt: a link the read
    /// will not follow, or a read the system refused or failed, is the
    /// store's failure and says nothing about the object.
    fn verified_local_lfs(storage: &Path, oid: &str, expected_size: u64) -> LocalLfsObject {
        let unreadable = |error| LocalLfsObject::Failed(LfsObjectFailure::StoreUnreadable, error);
        let corrupt = |error| LocalLfsObject::Failed(LfsObjectFailure::Corrupt, error);
        let mut file = match open_local_lfs(storage, oid) {
            Ok(Some(file)) => file,
            Ok(None) => return LocalLfsObject::Absent,
            Err(error) => return unreadable(error),
        };
        let metadata = match file
            .metadata()
            .context("Unable to inspect local LFS object")
        {
            Ok(metadata) => metadata,
            Err(error) => return unreadable(error),
        };
        if !metadata.is_file() {
            return corrupt(anyhow::anyhow!("Local LFS object is not a regular file"));
        }
        if metadata.len() != expected_size {
            return corrupt(anyhow::anyhow!(
                "Local LFS object size mismatch: expected {expected_size}, found {}",
                metadata.len()
            ));
        }
        let mut bytes = Vec::with_capacity(expected_size as usize);
        if let Err(error) = (&mut file)
            .take(expected_size.saturating_add(1))
            .read_to_end(&mut bytes)
            .context("Unable to read local LFS object")
        {
            return unreadable(error);
        }
        if bytes.len() as u64 != expected_size {
            return corrupt(anyhow::anyhow!("Local LFS object changed while being read"));
        }
        if crate::lower_hex(Sha256::digest(&bytes)) != oid {
            return corrupt(anyhow::anyhow!(
                "Local LFS object failed SHA-256 verification"
            ));
        }
        LocalLfsObject::Verified(bytes)
    }

    fn preview_lfs_storage(&self) -> Result<PathBuf> {
        let common = run_git(
            self.target(),
            &["rev-parse", "--path-format=absolute", "--git-common-dir"],
        )?;
        let common = path_from_bytes(trim_line(&common));
        let configured = work::lfs_storage_config(self.target())?;
        Self::lfs_storage_from(common, &configured)
    }

    /// Where `lfs.storage`, as `git config` answered, puts local LFS objects.
    /// A failure is typed as any configuration read's is ([`git_failure`]).
    pub(crate) fn lfs_storage_from(common: PathBuf, configured: &Output) -> Result<PathBuf> {
        let storage = if configured.status.success() {
            let value = configured
                .stdout
                .strip_suffix(&[0])
                .unwrap_or(&configured.stdout);
            if value.is_empty() {
                common.join("lfs")
            } else {
                let path = path_from_bytes(value);
                if path.is_absolute() {
                    path
                } else {
                    common.join(path)
                }
            }
        } else if configured.status.code() == Some(1) {
            common.join("lfs")
        } else {
            return Err(git_failure(
                &configured.stderr,
                format!(
                    "Unable to read local LFS storage configuration: {}",
                    reported(&configured.stderr).trim()
                ),
            ));
        };
        Ok(storage)
    }

    pub fn diff(&self, file: &FileChange) -> Result<String> {
        Ok(match self.text_preview(file)? {
            TextPreview::Patch(patch) => patch,
            TextPreview::Binary => "Binary or non-UTF-8 file.\n".into(),
            TextPreview::TooLarge {
                old_bytes,
                new_bytes,
            } => format!(
                "Text preview is limited to 2 MiB and 100,000 lines per side.\nBefore: {}\nAfter: {}\n",
                counted(old_bytes, "byte", "bytes"),
                counted(new_bytes, "byte", "bytes")
            ),
            TextPreview::Submodule { old_oid, new_oid } => format!(
                "Submodule commit\n- {}\n+ {}\n",
                old_oid.as_deref().unwrap_or("(absent)"),
                new_oid.as_deref().unwrap_or("(absent)")
            ),
        })
    }
}

fn parse_changes(bytes: &[u8]) -> Result<Vec<FileChange>> {
    let mut fields = bytes.split(|b| *b == 0);
    let mut changes = Vec::new();
    while let Some(header) = fields.next() {
        if header.is_empty() {
            continue;
        }
        ensure!(header.starts_with(b":"), "Malformed raw diff header");
        let parts: Vec<_> = header[1..].split(|b| *b == b' ').collect();
        ensure!(parts.len() == 5, "Malformed raw diff fields");
        let status = match parts[4].first() {
            Some(b'A') => ChangeStatus::Added,
            Some(b'M') => ChangeStatus::Modified,
            Some(b'D') => ChangeStatus::Deleted,
            Some(b'R') => ChangeStatus::Renamed,
            Some(b'T') => ChangeStatus::TypeChanged,
            _ => bail!("Unsupported tree change status: {}", text(parts[4])),
        };
        let first_path = path_from_bytes(fields.next().context("Missing path in raw diff")?);
        let (old_path, new_path) = match status {
            ChangeStatus::Added => (None, Some(first_path)),
            ChangeStatus::Deleted => (Some(first_path), None),
            ChangeStatus::Renamed => (
                Some(first_path),
                Some(path_from_bytes(
                    fields.next().context("Missing renamed path")?,
                )),
            ),
            _ => (Some(first_path.clone()), Some(first_path)),
        };
        let object_id = |id: &[u8]| {
            if id.iter().all(|b| *b == b'0') {
                None
            } else {
                Some(text(id))
            }
        };
        changes.push(FileChange {
            old_path,
            new_path,
            old_oid: object_id(parts[2]),
            new_oid: object_id(parts[3]),
            status,
            old_mode: text(parts[0]),
            new_mode: text(parts[1]),
        });
    }
    Ok(changes)
}

fn git_command(target: GitTarget<'_>) -> Command {
    let mut cmd = Command::new("git");
    apply_platform_path(&mut cmd);
    target.confine(&mut cmd);
    isolate_process_group(&mut cmd);
    cmd.arg("--no-pager")
        .arg("--no-optional-locks")
        .args([
            "-c",
            "core.fsmonitor=false",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "protocol.allow=never",
            "-c",
            "credential.helper=",
        ])
        .arg("-C")
        .arg(target.directory)
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_NO_REPLACE_OBJECTS", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", null_device())
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_EXTERNAL_DIFF",
        "GIT_DIFF_OPTS",
        "GIT_NAMESPACE",
        "GIT_SHALLOW_FILE",
        "GIT_REPLACE_REF_BASE",
    ] {
        cmd.env_remove(name);
    }
    cmd
}

fn run_git(target: GitTarget<'_>, args: &[&str]) -> Result<Vec<u8>> {
    checked_git_output(args, run_git_output(target, args)?)
}

/// The stdout of `git <args>`, which wrote `output`, once it succeeded;
/// otherwise its failure, "Git <command> failed: …" with Git's stderr as a
/// terminal leaves it, typed where Git found no repository
/// ([`git_failure`]).
fn checked_git_output(args: &[&str], output: Output) -> Result<Vec<u8>> {
    if !output.status.success() {
        return Err(git_failure(
            &output.stderr,
            format!(
                "Git {} failed: {}",
                args.first().unwrap_or(&"command"),
                reported(&output.stderr).trim()
            ),
        ));
    }
    Ok(output.stdout)
}

fn run_git_output(target: GitTarget<'_>, args: &[&str]) -> Result<Output> {
    let mut command = git_command(target);
    command.args(args);
    bounded_output(command, GIT_TIMEOUT)
}

/// How often the passive wait wakes to look, while it has something to look
/// for: a cancellation where a token is installed, the exit where nothing
/// reports it.
const PASSIVE_WAIT_TICK: Duration = Duration::from_millis(1);

fn bounded_output(command: Command, timeout: Duration) -> Result<Output> {
    bounded_output_with(command, timeout, WaitSeam::new(PASSIVE_WAIT_TICK))
}

/// The passive wait's own order, judged after every wake whatever woke it: a
/// cancelled read is cancelled even where it had completed, a failed wait
/// comes before completion, and the deadline ends only a read that is not
/// complete.
fn passive_wait_step(
    cancelled: bool,
    wait_failed: bool,
    complete: bool,
    timed_out: bool,
) -> WaitStep {
    if cancelled {
        WaitStep::Cancelled
    } else if wait_failed {
        WaitStep::WaitFailed
    } else if complete {
        WaitStep::Complete
    } else if timed_out {
        WaitStep::TimedOut
    } else {
        WaitStep::Wait
    }
}

/// [`bounded_output`], run with `seam`'s tick and way of seeing the exit.
///
/// The calling thread blocks in one timed wait, which a reader's end and the
/// reported exit end at once. Its timeout is the time left to the deadline,
/// and no more than a tick only while there is something to look for: a
/// cancellation, where a token is installed, or the exit, where nothing
/// reports it.
fn bounded_output_with(mut command: Command, timeout: Duration, seam: WaitSeam) -> Result<Output> {
    ensure!(
        !work::inspection_cancelled(),
        "Repository inspection cancelled"
    );
    // Sampled once, on the calling thread: the token is its thread-local, and
    // no thread this wait owns reads one.
    let cancellation = work::inspection_cancellation();
    isolate_process_group(&mut command);
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = process_io::spawn_child(&mut command)
        .context("Unable to start Git; install Git and ensure it is on PATH")?;
    // Where this fails it has killed and reaped the child itself. From here to
    // the last join nothing returns early: every ending takes the one
    // clean-up path below.
    let pipes = ChildPipes::take(&mut child)?;
    let (signals, mut events) = process_io::wait_events(&seam);
    let _cancel = cancellation.as_ref().map(|token| {
        let sender = signals.cancel_sender();
        token.on_cancel(move || {
            let _ = sender.send(WaitPart::Cancelled);
        })
    });
    let read = |part, pipe: Option<Box<dyn Read + Send>>, limit: usize| {
        let pipe = pipe.ok_or_else(|| std::io::Error::other("its pipe is missing"))?;
        signals.start(part, move || -> std::io::Result<Vec<u8>> {
            let mut bytes = Vec::new();
            pipe.take(limit as u64 + 1).read_to_end(&mut bytes)?;
            Ok(bytes)
        })
    };
    let stdout = read(
        WaitPart::Output,
        Some(Box::new(pipes.output)),
        MAX_COMMAND_OUTPUT,
    );
    let stderr = read(
        WaitPart::Error,
        pipes
            .error
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
        128 * 1024,
    );
    // A reader that cannot start must not leave the child running: the read
    // fails through the same clean-up as a deadline.
    let unstarted = [&stdout, &stderr]
        .into_iter()
        .find_map(|reader| reader.as_ref().err())
        .map(|error| anyhow::anyhow!("Unable to start a Git pipe reader: {error}"));
    let mut exit = ExitWatcher::start(&child, signals, &seam);
    let start = Instant::now();
    let mut status = None;
    let result = if let Some(error) = unstarted {
        Err(error)
    } else {
        loop {
            let cancelled = work::inspection_cancelled();
            let streams_ended = events.ended(WaitPart::Output) && events.ended(WaitPart::Error);
            // A cancelled read asks for no status, so that its kill comes
            // before the reap.
            let waited = if cancelled || status.is_some() {
                Ok(())
            } else {
                exit.try_status(&mut child, &events, streams_ended)
                    .map(|taken| status = taken)
            };
            let left = timeout.saturating_sub(start.elapsed());
            let step = passive_wait_step(
                cancelled,
                waited.is_err(),
                status.is_some() && streams_ended,
                left.is_zero(),
            );
            match (step, status, waited) {
                (WaitStep::Wait, ..) => {}
                (WaitStep::Complete, Some(status), _) => break Ok(status),
                (WaitStep::Cancelled, ..) => {
                    break Err(anyhow::anyhow!("Repository inspection cancelled"));
                }
                (WaitStep::TimedOut, ..) => {
                    break Err(anyhow::anyhow!(
                        "Git read exceeded its {} second time limit",
                        timeout.as_secs()
                    ));
                }
                (_, _, Err(error)) => break Err(error.into()),
                _ => break Err(anyhow::anyhow!("Git ended without an exit status")),
            }
            let looking = exit.polling();
            events.next(if looking { left.min(seam.tick) } else { left });
        }
    };
    drop(_cancel);
    if result.is_err() {
        // No status was taken on the way here, whether a helper watched or
        // the wait polled, so the reap is the last thing done to the child or
        // to its group: it comes after both kills and after the helper has
        // ended, and no signal goes to a process ID that the reap has freed.
        pipes.control.stop();
        terminate_process_group(&child);
        let _ = child.kill();
        exit.join();
        let _ = child.wait();
    }
    // Join both before propagating an error from either pipe, and retain the
    // deadline/cancellation error instead of the resulting stopped-pipe error.
    let stdout = stdout.ok().map(JoinHandle::join);
    let stderr = stderr.ok().map(JoinHandle::join);
    let status = result?;
    let joined = |reader: Option<thread::Result<std::io::Result<Vec<u8>>>>,
                  stopped: &'static str|
     -> Result<Vec<u8>> {
        Ok(reader
            .context(stopped)?
            .map_err(|_| anyhow::anyhow!(stopped))??)
    };
    let stdout = joined(stdout, "Git output reader stopped")?;
    let stderr = joined(stderr, "Git error reader stopped")?;
    ensure!(
        stdout.len() <= MAX_COMMAND_OUTPUT && stderr.len() <= 128 * 1024,
        "Git command output exceeded its memory limit"
    );
    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// Result of a bounded blob read (`info` + optional `contents`) on the shared
/// object-reader pool.
#[derive(Debug, PartialEq, Eq)]
pub enum BoundedBlob {
    Bytes(Vec<u8>),
    TooLarge(usize),
}

enum DiffPair {
    TooLarge { old_bytes: usize, new_bytes: usize },
    Bodies { old: Vec<u8>, new: Vec<u8> },
}

/// Bounded pool of persistent `git cat-file --batch-command --buffer` readers.
/// Lazy: uncontended callers spawn at most 1 reader; concurrent metadata +
/// preview lanes spawn at most `BATCH_POOL_LIMIT` (2) readers without mutex
/// contention. Poisoned readers are killed and reaped outside the pool lock.
const BATCH_POOL_LIMIT: usize = 2;

#[derive(Default)]
struct BatchPool {
    state: Mutex<BatchPoolState>,
    available: Condvar,
}

#[derive(Default)]
struct BatchPoolState {
    idle: Vec<BatchReader>,
    in_use: usize,
}

struct BatchLease<'a> {
    pool: &'a BatchPool,
    reader: Option<BatchReader>,
    /// Defaults to `false` (poisoned) so unwinding/panicking while holding a
    /// lease can never return a half-consumed reader to the pool.
    clean: bool,
}

impl BatchLease<'_> {
    fn reader(&self) -> &BatchReader {
        self.reader.as_ref().expect("active batch lease")
    }

    fn mark_clean(&mut self) {
        self.clean = true;
    }
}

impl Drop for BatchLease<'_> {
    fn drop(&mut self) {
        let reader = self.reader.take();
        let reusable = self.clean && !std::thread::panicking();
        let to_drop = {
            let mut state = self
                .pool
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state.in_use = state.in_use.saturating_sub(1);
            let discarded = if reusable && state.idle.len() < BATCH_POOL_LIMIT {
                if let Some(r) = reader {
                    state.idle.push(r);
                }
                None
            } else {
                reader
            };
            self.pool.available.notify_all();
            discarded
        };
        // Kill, wait, and join any poisoned reader completely outside the pool lock.
        drop(to_drop);
    }
}

struct InUseGuard<'a> {
    pool: &'a BatchPool,
    armed: bool,
}

impl Drop for InUseGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            let mut state = self
                .pool
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            state.in_use = state.in_use.saturating_sub(1);
            self.pool.available.notify_all();
        }
    }
}

impl BatchPool {
    fn checkout(
        self: &Arc<Self>,
        target: GitTarget<'_>,
        cancellation: Option<&HistoryCancellation>,
    ) -> Result<BatchLease<'_>> {
        if let Some(cancel) = cancellation {
            cancel.check()?;
        }
        let _cancel_guard = cancellation.map(|cancel| {
            let pool = Arc::clone(self);
            cancel.on_cancel(move || {
                let _guard = pool.state.lock().unwrap_or_else(PoisonError::into_inner);
                pool.available.notify_all();
            })
        });
        let existing = {
            let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
            while state.idle.is_empty() && state.in_use >= BATCH_POOL_LIMIT {
                if let Some(cancel) = cancellation
                    && cancel.is_cancelled()
                {
                    return Err(CoreError::ReadCancelled.into());
                }
                state = self
                    .available
                    .wait(state)
                    .unwrap_or_else(PoisonError::into_inner);
            }
            if let Some(cancel) = cancellation
                && cancel.is_cancelled()
            {
                return Err(CoreError::ReadCancelled.into());
            }
            state.in_use += 1;
            state.idle.pop()
        };
        if let Some(reader) = existing {
            return Ok(BatchLease {
                pool: self,
                reader: Some(reader),
                clean: false,
            });
        }
        let mut guard = InUseGuard {
            pool: self,
            armed: true,
        };
        let reader = BatchReader::spawn(target)?;
        guard.armed = false;
        Ok(BatchLease {
            pool: self,
            reader: Some(reader),
            clean: false,
        })
    }

    #[cfg(test)]
    fn idle_count(&self) -> usize {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .idle
            .len()
    }
}

struct BatchReply {
    outcome: Mutex<Option<(Result<BatchValue>, bool)>>,
    ready: Condvar,
}

impl BatchReply {
    fn new() -> Arc<Self> {
        Arc::new(Self {
            outcome: Mutex::new(None),
            ready: Condvar::new(),
        })
    }

    fn complete(&self, value: Result<BatchValue>, protocol_clean: bool) {
        let mut guard = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        *guard = Some((value, protocol_clean));
        self.ready.notify_all();
    }

    fn wait_arc(
        self: &Arc<Self>,
        timeout: Duration,
        cancellation: Option<&HistoryCancellation>,
    ) -> (Result<BatchValue>, bool) {
        let _cancel_guard = cancellation.map(|cancel| {
            let reply = Arc::clone(self);
            cancel.on_cancel(move || {
                let _guard = reply.outcome.lock().unwrap_or_else(PoisonError::into_inner);
                reply.ready.notify_all();
            })
        });
        let deadline = Instant::now() + timeout;
        let mut guard = self.outcome.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(done) = guard.take() {
                return done;
            }
            if let Some(cancel) = cancellation
                && cancel.is_cancelled()
            {
                return (Err(CoreError::ReadCancelled.into()), false);
            }
            let now = Instant::now();
            if now >= deadline {
                return (
                    Err(anyhow::anyhow!(
                        "Git object read exceeded its time limit or disconnected"
                    )),
                    false,
                );
            }
            let (next, _) = self
                .ready
                .wait_timeout(guard, deadline - now)
                .unwrap_or_else(PoisonError::into_inner);
            guard = next;
        }
    }
}

struct BatchReader {
    child: Child,
    requests: mpsc::Sender<BatchRequest>,
    worker: Option<JoinHandle<()>>,
    timeout: Duration,
    pipes: PipeControl,
}

enum BatchRequest {
    ReadHeader {
        oid: String,
        kind: String,
        reply: Arc<BatchReply>,
    },
    ReadObject {
        oid: String,
        kind: String,
        reply: Arc<BatchReply>,
    },
    ReadBounded {
        oid: String,
        kind: String,
        max_bytes: usize,
        reply: Arc<BatchReply>,
    },
    ReadDiffPair {
        old: Option<String>,
        new: Option<String>,
        max_bytes: usize,
        reply: Arc<BatchReply>,
    },
    ReadBlobPair {
        old: Option<String>,
        new: Option<String>,
        max_bytes: usize,
        reply: Arc<BatchReply>,
    },
    ReadBlobsIndependent {
        sides: [Option<(String, Option<usize>)>; 2],
        max_bytes: usize,
        reply: Arc<BatchReply>,
    },
    Stop,
}

enum BatchValue {
    Body(Vec<u8>),
    Size(usize),
    Bounded(BoundedBlob),
    DiffPair(DiffPair),
    BlobPair(Vec<u8>, Vec<u8>),
    Independent([Option<Result<BoundedBlob>>; 2]),
}

type BlobPairResult = (Result<(Vec<u8>, Vec<u8>)>, bool);

struct BatchWire {
    input: StopPipe<ChildStdin>,
    output: BufReader<StopPipe<ChildStdout>>,
}

impl BatchReader {
    fn spawn(target: GitTarget<'_>) -> Result<Self> {
        let mut command = git_command(target);
        command.args(["cat-file", "--batch-command", "--buffer"]);
        Self::spawn_command(command, GIT_TIMEOUT)
    }

    fn spawn_command(mut command: Command, timeout: Duration) -> Result<Self> {
        isolate_process_group(&mut command);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child =
            process_io::spawn_child(&mut command).context("Unable to start Git object reader")?;
        let pipes = ChildPipes::take(&mut child)?;
        let input = pipes.input.expect("Requested Git object input pipe");
        let output = BufReader::new(pipes.output);
        let (requests, receiver) = mpsc::channel();
        let worker = thread::spawn(move || {
            /// Ensures `wait_arc` wakes immediately if the wire worker unwinds
            /// before answering an in-flight request.
            struct ReplyGuard(Option<Arc<BatchReply>>);
            impl ReplyGuard {
                fn finish(&mut self, value: Result<BatchValue>, clean: bool) {
                    if let Some(reply) = self.0.take() {
                        reply.complete(value, clean);
                    }
                }
            }
            impl Drop for ReplyGuard {
                fn drop(&mut self) {
                    if let Some(reply) = self.0.take() {
                        reply.complete(
                            Err(anyhow::anyhow!(
                                "Git object reader worker stopped unexpectedly"
                            )),
                            false,
                        );
                    }
                }
            }
            let mut wire = BatchWire { input, output };
            while let Ok(request) = receiver.recv() {
                match request {
                    BatchRequest::ReadHeader { oid, kind, reply } => {
                        let mut guard = ReplyGuard(Some(reply));
                        let (res, clean) = wire.read_header(&oid, &kind);
                        guard.finish(res.map(BatchValue::Size), clean);
                        if !clean {
                            break;
                        }
                    }
                    BatchRequest::ReadObject { oid, kind, reply } => {
                        let mut guard = ReplyGuard(Some(reply));
                        let (res, clean) = wire.read_object(&oid, &kind);
                        guard.finish(res.map(BatchValue::Body), clean);
                        if !clean {
                            break;
                        }
                    }
                    BatchRequest::ReadBounded {
                        oid,
                        kind,
                        max_bytes,
                        reply,
                    } => {
                        let mut guard = ReplyGuard(Some(reply));
                        let (res, clean) = wire.read_bounded(&oid, &kind, max_bytes);
                        guard.finish(res.map(BatchValue::Bounded), clean);
                        if !clean {
                            break;
                        }
                    }
                    BatchRequest::ReadDiffPair {
                        old,
                        new,
                        max_bytes,
                        reply,
                    } => {
                        let mut guard = ReplyGuard(Some(reply));
                        let (res, clean) =
                            wire.read_diff_pair(old.as_deref(), new.as_deref(), max_bytes);
                        guard.finish(res.map(BatchValue::DiffPair), clean);
                        if !clean {
                            break;
                        }
                    }
                    BatchRequest::ReadBlobPair {
                        old,
                        new,
                        max_bytes,
                        reply,
                    } => {
                        let mut guard = ReplyGuard(Some(reply));
                        let (res, clean) =
                            wire.read_blob_pair(old.as_deref(), new.as_deref(), max_bytes);
                        guard.finish(res.map(|(a, b)| BatchValue::BlobPair(a, b)), clean);
                        if !clean {
                            break;
                        }
                    }
                    BatchRequest::ReadBlobsIndependent {
                        sides,
                        max_bytes,
                        reply,
                    } => {
                        let mut guard = ReplyGuard(Some(reply));
                        let (res, clean) = wire.read_blobs_independent(&sides, max_bytes);
                        guard.finish(Ok(BatchValue::Independent(res)), clean);
                        if !clean {
                            break;
                        }
                    }
                    BatchRequest::Stop => break,
                }
            }
        });
        Ok(Self {
            child,
            requests,
            worker: Some(worker),
            timeout,
            pipes: pipes.control,
        })
    }

    fn send_and_wait(
        &self,
        request: BatchRequest,
        reply: Arc<BatchReply>,
        cancellation: Option<&HistoryCancellation>,
    ) -> (Result<BatchValue>, bool) {
        if self.requests.send(request).is_err() {
            return (
                Err(anyhow::anyhow!("Git object reader disconnected")),
                false,
            );
        }
        reply.wait_arc(self.timeout, cancellation)
    }

    fn read_object_checked(
        &self,
        oid: &str,
        kind: &str,
        cancellation: Option<&HistoryCancellation>,
    ) -> (Result<Vec<u8>>, bool) {
        let reply = BatchReply::new();
        let (res, clean) = self.send_and_wait(
            BatchRequest::ReadObject {
                oid: oid.into(),
                kind: kind.into(),
                reply: Arc::clone(&reply),
            },
            reply,
            cancellation,
        );
        let mapped = res.and_then(|val| match val {
            BatchValue::Body(bytes) => Ok(bytes),
            _ => bail!("Unexpected object response"),
        });
        (mapped, clean)
    }

    #[cfg(test)]
    fn read_object(&self, oid: &str, kind: &str) -> Result<Vec<u8>> {
        self.read_object_checked(oid, kind, None).0
    }

    fn request_header_checked(
        &self,
        oid: &str,
        kind: &str,
        cancellation: Option<&HistoryCancellation>,
    ) -> (Result<usize>, bool) {
        let reply = BatchReply::new();
        let (res, clean) = self.send_and_wait(
            BatchRequest::ReadHeader {
                oid: oid.into(),
                kind: kind.into(),
                reply: Arc::clone(&reply),
            },
            reply,
            cancellation,
        );
        let mapped = res.and_then(|val| match val {
            BatchValue::Size(size) => Ok(size),
            _ => bail!("Unexpected object size response"),
        });
        (mapped, clean)
    }

    fn read_object_bounded(
        &self,
        oid: &str,
        kind: &str,
        max_bytes: usize,
        cancellation: Option<&HistoryCancellation>,
    ) -> (Result<BoundedBlob>, bool) {
        let reply = BatchReply::new();
        let (res, clean) = self.send_and_wait(
            BatchRequest::ReadBounded {
                oid: oid.into(),
                kind: kind.into(),
                max_bytes,
                reply: Arc::clone(&reply),
            },
            reply,
            cancellation,
        );
        let mapped = res.and_then(|val| match val {
            BatchValue::Bounded(bounded) => Ok(bounded),
            _ => bail!("Unexpected bounded object response"),
        });
        (mapped, clean)
    }

    fn read_diff_pair(
        &self,
        old: Option<String>,
        new: Option<String>,
        max_bytes: usize,
    ) -> (Result<DiffPair>, bool) {
        let reply = BatchReply::new();
        let (res, clean) = self.send_and_wait(
            BatchRequest::ReadDiffPair {
                old,
                new,
                max_bytes,
                reply: Arc::clone(&reply),
            },
            reply,
            None,
        );
        let mapped = res.and_then(|val| match val {
            BatchValue::DiffPair(pair) => Ok(pair),
            _ => bail!("Unexpected diff-pair response"),
        });
        (mapped, clean)
    }

    fn read_blob_pair(
        &self,
        old: Option<String>,
        new: Option<String>,
        max_bytes: usize,
    ) -> BlobPairResult {
        let reply = BatchReply::new();
        let (res, clean) = self.send_and_wait(
            BatchRequest::ReadBlobPair {
                old,
                new,
                max_bytes,
                reply: Arc::clone(&reply),
            },
            reply,
            None,
        );
        let mapped = res.and_then(|val| match val {
            BatchValue::BlobPair(a, b) => Ok((a, b)),
            _ => bail!("Unexpected blob-pair response"),
        });
        (mapped, clean)
    }

    fn read_blobs_independent(
        &self,
        sides: [Option<(String, Option<usize>)>; 2],
        max_bytes: usize,
    ) -> ([Option<Result<BoundedBlob>>; 2], bool) {
        let reply = BatchReply::new();
        let (res, clean) = self.send_and_wait(
            BatchRequest::ReadBlobsIndependent {
                sides,
                max_bytes,
                reply: Arc::clone(&reply),
            },
            reply,
            None,
        );
        match res {
            Ok(BatchValue::Independent(arr)) => (arr, clean),
            Ok(_) => (
                [
                    Some(Err(anyhow::anyhow!("Unexpected independent blob response"))),
                    Some(Err(anyhow::anyhow!("Unexpected independent blob response"))),
                ],
                false,
            ),
            Err(err) => {
                let message = format!("{err:#}");
                (
                    [
                        Some(Err(anyhow::anyhow!("{message}"))),
                        Some(Err(anyhow::anyhow!("{message}"))),
                    ],
                    false,
                )
            }
        }
    }
}

enum HeaderStatus {
    Found { kind: String, size: usize },
    Missing,
}

impl BatchWire {
    fn write_batch(&mut self, commands: &str) -> Result<()> {
        self.input
            .write_all(commands.as_bytes())
            .context("Git object reader disconnected")?;
        self.input.flush().context("Git object reader disconnected")
    }

    /// Reads one `cat-file --batch-command` response header line.
    /// Returns `Ok(HeaderStatus)` when the protocol framing is intact, or
    /// `Err(_)` when EOF/I/O/malformed output indicates a broken wire.
    fn read_header_line(&mut self, oid: &str) -> Result<HeaderStatus> {
        let mut header = String::new();
        let received = self.output.read_line(&mut header)?;
        // Older Git releases exit for a missing promisor object when lazy
        // fetching is disabled instead of returning a batch `missing` record.
        // EOF can also mean another reader failure, so retain that uncertainty.
        ensure!(
            received != 0,
            "Git object reader ended before responding for {oid}. The object is either not available locally or the reader failed (automatic fetching is disabled)."
        );
        let fields: Vec<_> = header.split_whitespace().collect();
        if fields.len() == 2 && fields[1] == "missing" && fields[0].eq_ignore_ascii_case(oid) {
            return Ok(HeaderStatus::Missing);
        }
        ensure!(
            fields.len() == 3 && fields[0].eq_ignore_ascii_case(oid),
            "Invalid object response for {oid}: {}",
            header.trim()
        );
        let size: usize = fields[2].parse().context("Invalid Git object size")?;
        Ok(HeaderStatus::Found {
            kind: fields[1].to_owned(),
            size,
        })
    }

    fn validate_header_kind(oid: &str, expected: &str, status: HeaderStatus) -> Result<usize> {
        match status {
            HeaderStatus::Missing => {
                bail!("Object {oid} is not available locally (automatic fetching is disabled)")
            }
            HeaderStatus::Found { kind, size } => {
                ensure!(
                    kind == expected,
                    "Object {oid} is a {kind}, not a {}",
                    if expected == "blob" {
                        "file blob"
                    } else {
                        expected
                    }
                );
                Ok(size)
            }
        }
    }

    fn read_body(&mut self, size: usize) -> Result<Vec<u8>> {
        let mut bytes = vec![0; size];
        self.output
            .read_exact(&mut bytes)
            .context("Truncated Git object")?;
        let mut delimiter = [0];
        self.output.read_exact(&mut delimiter)?;
        ensure!(delimiter == *b"\n", "Invalid Git object delimiter");
        Ok(bytes)
    }

    fn read_header(&mut self, oid: &str, expected_kind: &str) -> (Result<usize>, bool) {
        let cmd = format!("info {oid}\nflush\n");
        if let Err(err) = self.write_batch(&cmd) {
            return (Err(err), false);
        }
        let status = match self.read_header_line(oid) {
            Ok(status) => status,
            Err(err) => return (Err(err), false),
        };
        // `info` emits no body bytes, so `missing` or wrong kind leaves the
        // wire completely clean and reusable.
        (Self::validate_header_kind(oid, expected_kind, status), true)
    }

    fn read_object(&mut self, oid: &str, expected_kind: &str) -> (Result<Vec<u8>>, bool) {
        let cmd = format!("contents {oid}\nflush\n");
        if let Err(err) = self.write_batch(&cmd) {
            return (Err(err), false);
        }
        let status = match self.read_header_line(oid) {
            Ok(status) => status,
            Err(err) => return (Err(err), false),
        };
        let is_missing = matches!(status, HeaderStatus::Missing);
        let size = match Self::validate_header_kind(oid, expected_kind, status) {
            Ok(size) => size,
            // If `contents` returned `missing`, no body follows (clean);
            // if wrong kind, Git WILL send the object's body bytes (poison!).
            Err(err) => return (Err(err), is_missing),
        };
        if size > MAX_BLOB_BYTES {
            return (
                Err(anyhow::anyhow!(
                    "Object is {size} bytes; preview limit is {MAX_BLOB_BYTES} bytes"
                )),
                false,
            );
        }
        match self.read_body(size) {
            Ok(bytes) => (Ok(bytes), true),
            Err(err) => (Err(err), false),
        }
    }

    fn read_bounded(
        &mut self,
        oid: &str,
        expected_kind: &str,
        max_bytes: usize,
    ) -> (Result<BoundedBlob>, bool) {
        let (size, clean) = self.read_header(oid, expected_kind);
        let size = match size {
            Ok(size) => size,
            Err(err) => return (Err(err), clean),
        };
        if size > max_bytes {
            return (Ok(BoundedBlob::TooLarge(size)), true);
        }
        let (bytes, clean) = self.read_object(oid, expected_kind);
        match bytes {
            Ok(bytes) if bytes.len() <= max_bytes => (Ok(BoundedBlob::Bytes(bytes)), clean),
            Ok(bytes) => (Ok(BoundedBlob::TooLarge(bytes.len())), clean),
            Err(err) => (Err(err), clean),
        }
    }

    fn read_diff_pair(
        &mut self,
        old: Option<&str>,
        new: Option<&str>,
        max_bytes: usize,
    ) -> (Result<DiffPair>, bool) {
        // Phase 1: pipeline `info` for all present sides in one write + flush.
        let mut info_cmd = String::new();
        if let Some(oid) = old {
            info_cmd.push_str("info ");
            info_cmd.push_str(oid);
            info_cmd.push('\n');
        }
        if let Some(oid) = new {
            info_cmd.push_str("info ");
            info_cmd.push_str(oid);
            info_cmd.push('\n');
        }
        info_cmd.push_str("flush\n");
        if let Err(err) = self.write_batch(&info_cmd) {
            return (Err(err), false);
        }
        let old_status = match old {
            Some(oid) => match self.read_header_line(oid) {
                Ok(status) => Some(status),
                Err(err) => return (Err(err), false),
            },
            None => None,
        };
        let new_status = match new {
            Some(oid) => match self.read_header_line(oid) {
                Ok(status) => Some(status),
                Err(err) => return (Err(err), false),
            },
            None => None,
        };
        // Both `info` lines have been consumed cleanly from stdout.
        let old_bytes = match (old, old_status) {
            (Some(oid), Some(status)) => match Self::validate_header_kind(oid, "blob", status) {
                Ok(size) => size,
                Err(err) => return (Err(err), true),
            },
            _ => 0,
        };
        let new_bytes = match (new, new_status) {
            (Some(oid), Some(status)) => match Self::validate_header_kind(oid, "blob", status) {
                Ok(size) => size,
                Err(err) => return (Err(err), true),
            },
            _ => 0,
        };
        if old_bytes > max_bytes || new_bytes > max_bytes {
            return (
                Ok(DiffPair::TooLarge {
                    old_bytes,
                    new_bytes,
                }),
                true,
            );
        }
        // Phase 2: pipeline `contents` for all present sides in one write + flush.
        let (bodies, clean) = self.read_blob_pair(old, new, max_bytes);
        match bodies {
            Ok((old_body, new_body)) => (
                Ok(DiffPair::Bodies {
                    old: old_body,
                    new: new_body,
                }),
                clean,
            ),
            Err(err) => (Err(err), clean),
        }
    }

    fn read_blob_pair(
        &mut self,
        old: Option<&str>,
        new: Option<&str>,
        max_bytes: usize,
    ) -> BlobPairResult {
        let mut cmd = String::new();
        if let Some(oid) = old {
            cmd.push_str("contents ");
            cmd.push_str(oid);
            cmd.push('\n');
        }
        if let Some(oid) = new {
            cmd.push_str("contents ");
            cmd.push_str(oid);
            cmd.push('\n');
        }
        cmd.push_str("flush\n");
        if let Err(err) = self.write_batch(&cmd) {
            return (Err(err), false);
        }
        let read_one = |wire: &mut BatchWire, oid: &str| -> Result<Vec<u8>> {
            let status = wire.read_header_line(oid)?;
            let size = Self::validate_header_kind(oid, "blob", status)?;
            ensure!(
                size <= max_bytes,
                "Object is {size} bytes; preview limit is {max_bytes} bytes"
            );
            wire.read_body(size)
        };
        let old_body = match old {
            Some(oid) => match read_one(self, oid) {
                Ok(bytes) => bytes,
                Err(err) => return (Err(err), false),
            },
            None => Vec::new(),
        };
        let new_body = match new {
            Some(oid) => match read_one(self, oid) {
                Ok(bytes) => bytes,
                Err(err) => return (Err(err), false),
            },
            None => Vec::new(),
        };
        (Ok((old_body, new_body)), true)
    }

    fn read_blobs_independent(
        &mut self,
        sides: &[Option<(String, Option<usize>)>; 2],
        max_bytes: usize,
    ) -> ([Option<Result<BoundedBlob>>; 2], bool) {
        let mut out: [Option<Result<BoundedBlob>>; 2] = [None, None];
        let mut need_info: [bool; 2] = [false, false];
        let mut info_cmd = String::new();
        for (idx, side) in sides.iter().enumerate() {
            if let Some((oid, None)) = side {
                need_info[idx] = true;
                info_cmd.push_str("info ");
                info_cmd.push_str(oid);
                info_cmd.push('\n');
            }
        }
        let mut fetch_oid: [Option<&str>; 2] = [None, None];
        if need_info[0] || need_info[1] {
            info_cmd.push_str("flush\n");
            if let Err(err) = self.write_batch(&info_cmd) {
                let message = format!("{err:#}");
                for idx in 0..2 {
                    if sides[idx].is_some() {
                        out[idx] = Some(Err(anyhow::anyhow!("{message}")));
                    }
                }
                return (out, false);
            }
            for idx in 0..2 {
                if !need_info[idx] {
                    continue;
                }
                let Some((oid, _)) = sides[idx].as_ref() else {
                    continue;
                };
                match self.read_header_line(oid) {
                    Ok(status) => match Self::validate_header_kind(oid, "blob", status) {
                        Ok(size) if size > max_bytes => {
                            out[idx] = Some(Ok(BoundedBlob::TooLarge(size)));
                        }
                        Ok(_) => {
                            fetch_oid[idx] = Some(oid.as_str());
                        }
                        Err(err) => {
                            out[idx] = Some(Err(err));
                        }
                    },
                    Err(err) => {
                        out[idx] = Some(Err(err));
                        return (out, false);
                    }
                }
            }
        }
        for idx in 0..2 {
            if let Some((oid, Some(size))) = sides[idx].as_ref() {
                if *size > max_bytes {
                    out[idx] = Some(Ok(BoundedBlob::TooLarge(*size)));
                } else {
                    fetch_oid[idx] = Some(oid.as_str());
                }
            }
        }
        if fetch_oid[0].is_none() && fetch_oid[1].is_none() {
            return (out, true);
        }
        let mut contents_cmd = String::new();
        for oid in fetch_oid.into_iter().flatten() {
            contents_cmd.push_str("contents ");
            contents_cmd.push_str(oid);
            contents_cmd.push('\n');
        }
        contents_cmd.push_str("flush\n");
        if let Err(err) = self.write_batch(&contents_cmd) {
            let message = format!("{err:#}");
            for idx in 0..2 {
                if fetch_oid[idx].is_some() {
                    out[idx] = Some(Err(anyhow::anyhow!("{message}")));
                }
            }
            return (out, false);
        }
        let mut clean = true;
        for (idx, maybe_oid) in fetch_oid.into_iter().enumerate() {
            let Some(oid) = maybe_oid else {
                continue;
            };
            match self.read_header_line(oid) {
                Ok(HeaderStatus::Missing) => {
                    out[idx] = Some(Err(anyhow::anyhow!(
                        "Object {oid} is not available locally (automatic fetching is disabled)"
                    )));
                }
                Ok(status) => match Self::validate_header_kind(oid, "blob", status) {
                    Ok(size) if size <= max_bytes => match self.read_body(size) {
                        Ok(bytes) => out[idx] = Some(Ok(BoundedBlob::Bytes(bytes))),
                        Err(err) => {
                            out[idx] = Some(Err(err));
                            return (out, false);
                        }
                    },
                    Ok(size) => {
                        out[idx] = Some(Ok(BoundedBlob::TooLarge(size)));
                        clean = false;
                        // Unread body bytes remain on stdout; caller retries any remaining side.
                        break;
                    }
                    Err(err) => {
                        out[idx] = Some(Err(err));
                        clean = false;
                        break;
                    }
                },
                Err(err) => {
                    out[idx] = Some(Err(err));
                    return (out, false);
                }
            }
        }
        (out, clean)
    }
}

impl Drop for BatchReader {
    fn drop(&mut self) {
        self.pipes.stop();
        let _ = self.requests.send(BatchRequest::Stop);
        terminate_process_group(&self.child);
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[cfg(unix)]
fn isolate_process_group(command: &mut Command) {
    use std::os::unix::process::CommandExt;
    command.process_group(0);
}

#[cfg(unix)]
fn terminate_process_group(child: &Child) {
    use rustix::process::{Pid, Signal, kill_process_group};
    if let Some(pid) = Pid::from_raw(child.id() as i32) {
        let _ = kill_process_group(pid, Signal::KILL);
    }
}

#[cfg(not(unix))]
fn isolate_process_group(_command: &mut Command) {}

#[cfg(not(unix))]
fn terminate_process_group(_child: &Child) {}

#[cfg(unix)]
fn open_local_lfs(storage: &Path, oid: &str) -> Result<Option<std::fs::File>> {
    use rustix::{
        fs::{Mode, OFlags, open, openat},
        io::Errno,
    };
    let directory_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let missing = |error: Errno| error == Errno::NOENT;
    let mut directory = match open(storage, directory_flags, Mode::empty()) {
        Ok(fd) => fd,
        Err(error) if missing(error) => return Ok(None),
        Err(error) => return Err(error).context("Unable to open local LFS storage safely"),
    };
    // Directory-relative opens prevent a concurrent symlink replacement from
    // redirecting a later component outside the chosen object store.
    for component in ["objects", &oid[..2], &oid[2..4]] {
        directory = match openat(&directory, component, directory_flags, Mode::empty()) {
            Ok(fd) => fd,
            Err(error) if missing(error) => return Ok(None),
            Err(error) => return Err(error).context("Unsafe or unreadable local LFS directory"),
        };
    }
    let file = match openat(
        &directory,
        oid,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    ) {
        Ok(fd) => fd,
        Err(error) if missing(error) => return Ok(None),
        Err(error) => return Err(error).context("Unsafe or unreadable local LFS object"),
    };
    Ok(Some(std::fs::File::from(file)))
}

#[cfg(not(unix))]
fn open_local_lfs(_storage: &Path, _oid: &str) -> Result<Option<std::fs::File>> {
    bail!("Safe local LFS resolution is currently supported on macOS and Linux")
}

fn validate_oid(oid: &str) -> Result<()> {
    ensure!(
        (oid.len() == 40 || oid.len() == 64) && oid.bytes().all(|b| b.is_ascii_hexdigit()),
        "Expected a full Git object ID"
    );
    Ok(())
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// Whether a failed command's `stderr` says no repository holds the path it
/// ran at: one of its lines in Git's own words ([`text`], split on line
/// feeds alone) starts with `fatal: ` and [`NO_REPOSITORY_WORDS`]. Git names
/// paths in its other failures, so the words anywhere else, a folder's name
/// in "fatal: cannot change to '/x/not a git repository': Permission
/// denied", are that failure. A carriage return in a path Git names, a mount
/// point's or a linked worktree's main repository's, stays inside its line,
/// where [`reported`] would leave only what follows it and turn a path with
/// no repository into a failure refusing every write.
fn no_repository_found(stderr: &[u8]) -> bool {
    text(stderr).split('\n').any(|line| {
        line.strip_prefix("fatal: ").is_some_and(|rest| {
            NO_REPOSITORY_WORDS
                .iter()
                .any(|words| rest.starts_with(words))
        })
    })
}

/// A Git command failed because, in its own words, no repository holds the
/// path it ran at (`no_repository_found`): told apart by this type rather
/// than by its message, which shows those words as a terminal leaves them,
/// so a carriage return in a path Git names leaves the message only what
/// follows it. It is the failure itself, its message the command's own
/// A failed Git command's error, `message` as it is shown: a
/// [`CoreError::NotARepository`] where Git's raw `stderr` says no repository holds the
/// path ([`no_repository_found`]), otherwise [`CoreError::GitFailure`] when a summary
/// line exists, or `message` alone.
fn git_failure(stderr: &[u8], message: String) -> anyhow::Error {
    git_failure_summarized(stderr, git_failure_line(stderr, b""), message)
}

/// [`git_failure`] whose banner line is `summary`: core's own headline, or
/// [`git_failure_line`] of the streams `message` reports. With none, the
/// failure carries no summary and the app shows the report's first line.
fn git_failure_summarized(
    stderr: &[u8],
    summary: Option<String>,
    message: String,
) -> anyhow::Error {
    if no_repository_found(stderr) {
        CoreError::NotARepository { message, summary }.into()
    } else if let Some(summary) = summary {
        CoreError::GitFailure {
            report: message,
            summary,
        }
        .into()
    } else {
        anyhow::Error::msg(message)
    }
}

/// The first line of Git's redacted `stderr`, and then `stdout`, that starts
/// `fatal:` or `error:`, as a terminal leaves it. Read here, while the two
/// streams are apart: in a report core's words open the first line, so no
/// line of Git's first output ever starts one, and a banner reading the
/// report could only pick the second marker. Always redacted and stripped of
/// Unicode bidi override controls, matching [`reported`], so neither the banner
/// nor `Details…` can leak echoed config credentials or spoofed paths.
/// A caller passes only the streams its report embeds.
fn git_failure_line(stderr: &[u8], stdout: &[u8]) -> Option<String> {
    [stderr, stdout].into_iter().find_map(|stream| {
        reported_redacted(stream, work::redact_stream)
            .lines()
            .find(|line| line.starts_with("fatal:") || line.starts_with("error:"))
            .map(str::to_owned)
    })
}

/// Whether `error` is a write core refused before starting Git
/// ([`CoreError::WriteRefused`]), with any words of ours added around it.
pub fn write_refused(error: &anyhow::Error) -> bool {
    matches!(
        CoreError::from_anyhow(error),
        Some(CoreError::WriteRefused(_))
    )
}

/// The line `error` carries for a compact banner, or `None` where it carries
/// none and the report's first non-empty line stands instead. Words of ours
/// added around the failure lead it, as they lead the report: "The repository
/// at … is gone: …" keeps its headline.
pub fn failure_summary(error: &anyhow::Error) -> Option<String> {
    let mut lead = String::new();
    for cause in error.chain() {
        if let Some(summary) = cause
            .downcast_ref::<CoreError>()
            .and_then(CoreError::summary)
        {
            return Some(format!("{lead}{summary}"));
        }
        lead.push_str(&format!("{cause}: "));
    }
    None
}

/// `error` as the same failure with its whole report and its line each read
/// through `redact`, preserving [`CoreError::NotARepository`],
/// [`CoreError::WriteRefused`], and [`CoreError::GitFailure`] summaries.
pub(crate) fn redacted_failure(
    error: &anyhow::Error,
    redact: impl Fn(&str) -> String,
) -> anyhow::Error {
    let report = redact(&format!("{error:#}"));
    let summary = failure_summary(error).map(|line| redact(&line));
    match CoreError::from_anyhow(error) {
        Some(CoreError::NotARepository { .. }) => CoreError::NotARepository {
            message: report,
            summary,
        }
        .into(),
        Some(CoreError::WriteRefused(_)) => CoreError::WriteRefused(report).into(),
        _ if summary.is_some() => CoreError::GitFailure {
            report,
            summary: summary.unwrap_or_default(),
        }
        .into(),
        _ => anyhow::Error::msg(report),
    }
}

/// Remove Unicode bidirectional override, embedding, and isolate control
/// characters (`U+202A..=U+202E`, `U+2066..=U+2069`) from untrusted Git
/// diagnostics, banners, and tooltips so spoofed text cannot disguise a path,
/// remote URL, or command message.
pub fn strip_bidi_controls(input: &str) -> std::borrow::Cow<'_, str> {
    if !input.chars().any(is_bidi_control) {
        return std::borrow::Cow::Borrowed(input);
    }
    input
        .chars()
        .filter(|ch| !is_bidi_control(*ch))
        .collect::<String>()
        .into()
}

fn is_bidi_control(ch: char) -> bool {
    matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Git's captured output in `bytes` as a message shows it: redacted for
/// credentials and stripped of Unicode bidi override controls, then rendered
/// as a terminal leaves it ([`as_terminal_leaves`]). Every failure that embeds
/// Git's stdout or stderr reads it through this, before its own words join it,
/// so echoed config values cannot leak credentials into `Details…` reports and
/// bidi controls cannot disguise a path or remote; diagnostics that match
/// Git's words read the raw bytes.
fn reported(bytes: &[u8]) -> String {
    let raw = text(bytes);
    let trailing_newline = raw.ends_with('\n') && !raw.contains('\r');
    let mut out = reported_redacted(bytes, work::redact_stream);
    if trailing_newline && !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out
}

/// [`reported`] for a failure that redacts Git's output: bidi controls are
/// stripped and `redact` reads Git's own text first, and only what it leaves
/// is read as a terminal leaves it, as a write's outcome is
/// (`GitRepository::execute`). Read the other way round, a carriage return
/// between a redaction's marker and its secret, as in "password=\rsecret",
/// left only the secret, which no marker then names.
fn reported_redacted(bytes: &[u8], redact: impl FnOnce(&str) -> String) -> String {
    let raw = text(bytes);
    let stripped = strip_bidi_controls(&raw);
    as_terminal_leaves(&redact(&stripped)).into_owned()
}

/// `output`, Git's reported output, as a terminal leaves it: Git writes a
/// step's progress on one line, each step ended by a carriage return so the
/// next overwrites it, so within each line only the text after its last
/// carriage return is kept, a trailing one (as in a `\r\n` line end)
/// keeping the text before it, and a line that ends up blank is dropped. A
/// line without a carriage return is kept as it is, so output without one
/// comes back unchanged. Decided 2026-11-07: after a rebase, the status read
/// "Rebasing (1/3)Rebasing (2/3)Rebasing (3/3)Successfully rebased and
/// updated refs/heads/main.", the returns dropped as it was drawn, where a
/// terminal leaves only the outcome. A write's outcome reads it so
/// (`GitRepository::execute`), and a failure reads Git's own streams so
/// ([`reported`]), never the text it composes around them, where our words
/// share a line with Git's. Where a carriage return was found, the blank
/// lines before the first kept one are dropped too, so the text never starts
/// with a line break. Lines are cut only at the ASCII CR and LF characters,
/// which never occur inside a multi-byte UTF-8 sequence, so every character
/// kept is one of the decoded text's own.
fn as_terminal_leaves(output: &str) -> std::borrow::Cow<'_, str> {
    if !output.contains('\r') {
        return output.into();
    }
    let lines: Vec<&str> = output
        .split('\n')
        .filter_map(|line| {
            if !line.contains('\r') {
                return Some(line);
            }
            let line = line.trim_end_matches('\r');
            let shown = line.rsplit_once('\r').map_or(line, |(_, after)| after);
            (!shown.trim().is_empty()).then_some(shown)
        })
        .skip_while(|line| line.trim().is_empty())
        .collect();
    lines.join("\n").into()
}

/// `count` with the noun that agrees with it ("1 byte", "2 bytes"), as the
/// app's `counted` builds every count it shows; this crate cannot reach the
/// app's, so every count core words is built here.
pub(crate) fn counted<T>(count: T, one: &str, many: &str) -> String
where
    T: std::fmt::Display + PartialEq + From<u8>,
{
    format!("{count} {}", if count == T::from(1) { one } else { many })
}

// Remove exactly Git's line terminator, never whitespace in a directory name.
fn trim_line(bytes: &[u8]) -> &[u8] {
    bytes.strip_suffix(b"\n").unwrap_or(bytes)
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStringExt;
    PathBuf::from(OsString::from_vec(bytes.to_vec()))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(text(bytes))
}

fn patch_label(prefix: &str, path: &Path) -> String {
    let label = format!("{prefix}/{}", path.to_string_lossy());
    if label.chars().any(char::is_control) {
        format!("{label:?}")
    } else {
        label
    }
}

#[cfg(unix)]
fn null_device() -> &'static OsStr {
    OsStr::new("/dev/null")
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs Git in `folder` with an empty system and global configuration
    /// and a fixed identity.
    fn git(folder: &Path, args: &[&str]) {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(folder)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "GitTurtle Test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "GitTurtle Test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid");
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
        ] {
            command.env_remove(name);
        }
        command.env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'");
        let output = command.output().unwrap();
        assert!(output.status.success(), "{}", text(&output.stderr));
    }

    /// Opens `folder` with `change` run between the capture and Git's
    /// confirmation.
    fn open_changed_part_way(
        folder: &Path,
        change: impl FnMut() + 'static,
    ) -> Result<GitRepository> {
        OPEN_CHECKPOINT.with_borrow_mut(|hook| *hook = Some(Box::new(change)));
        let opened = GitRepository::open(folder);
        OPEN_CHECKPOINT.with_borrow_mut(|hook| *hook = None);
        opened
    }

    /// The check of `repository`, with `change` run as it is about to ask
    /// Git.
    #[cfg(unix)]
    fn verify_changed_part_way(
        repository: &GitRepository,
        change: impl FnMut() + 'static,
    ) -> Result<FoundAtPath> {
        VERIFY_CHECKPOINT.with_borrow_mut(|hook| *hook = Some(Box::new(change)));
        let found = repository.verify_at_path();
        VERIFY_CHECKPOINT.with_borrow_mut(|hook| *hook = None);
        found
    }

    /// Points the existing link `link` at `target`.
    #[cfg(unix)]
    fn re_point(link: &Path, target: &Path) {
        std::fs::remove_file(link).unwrap();
        std::os::unix::fs::symlink(target, link).unwrap();
    }

    /// A folder `name` in `base` with a repository and one commit.
    #[cfg(unix)]
    fn committed_repository(base: &Path, name: &str) -> PathBuf {
        let root = base.join(name);
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "--quiet"]);
        git(&root, &["commit", "--quiet", "--allow-empty", "-m", name]);
        root
    }

    /// A worktree of `main` at `path`, on its own branch `name`.
    #[cfg(unix)]
    fn add_worktree(main: &Path, name: &str, path: &Path) {
        git(
            main,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                name,
                path.to_str().unwrap(),
            ],
        );
    }

    /// Where the entries the check keeps must lead, and the stored paths.
    #[cfg(unix)]
    fn guards(repository: &GitRepository) -> Vec<(PathBuf, PathBuf)> {
        repository
            .identity
            .confirmed
            .lock()
            .unwrap()
            .stored
            .iter()
            .map(|stored| (stored.leads_to.clone(), stored.path.clone()))
            .collect()
    }

    /// The guard on a `core.worktree` reached through a link is chosen by
    /// the file Git reads, never by where the link leads as it is chosen,
    /// and left alone while no stamped file changed: a flip during a check
    /// that went to Git once dropped it for the handle's life, and the next
    /// re-point staged the other tree. Whether or not the configuration
    /// changed during the flip, the write is refused before Git starts.
    #[cfg(unix)]
    #[test]
    fn a_link_flipped_during_a_check_keeps_the_work_tree_guard() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let root = committed_repository(&base, "root");
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::write(elsewhere.join("foreign.txt"), "foreign\n").unwrap();
        let link = base.join("tree-link");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        git(&root, &["config", "core.worktree", link.to_str().unwrap()]);
        let repository = GitRepository::open(&root).unwrap();
        assert_eq!(repository.verify_at_path().unwrap(), FoundAtPath::Same);

        for stamp_changed in [false, true] {
            re_point(&link, &elsewhere);
            if stamp_changed {
                git(&root, &["config", "gitturtle.marker", "1"]);
            }
            let (back, target) = (link.clone(), root.clone());
            let found = verify_changed_part_way(&repository, move || re_point(&back, &target));
            assert_eq!(found.unwrap(), FoundAtPath::Same, "stamp {stamp_changed}");

            re_point(&link, &elsewhere);
            let error = repository.execute(&WriteCommand::StageAll).unwrap_err();
            assert!(
                format!("{error:#}").contains("Git was not started"),
                "stamp {stamp_changed}: {error:#}"
            );
            re_point(&link, &root);
            assert_eq!(repository.verify_at_path().unwrap(), FoundAtPath::Same);
        }
    }

    /// The check keeps the paths Git reads for this repository and no
    /// others, as Git 2.56 reads them: `config.worktree` over the common
    /// `config` under `extensions.worktreeConfig`; otherwise the common
    /// `config`, but never where a `commondir` file exists, which itself
    /// always gets an entry. A value Git does not read is no guard, wherever
    /// it leads; one it reads is, wherever it leads now.
    #[cfg(unix)]
    #[test]
    fn the_check_guards_the_paths_git_reads() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let elsewhere = elsewhere.to_str().unwrap();
        let worktree_file = |value: &str| format!("[core]\n\tworktree = {value}\n");

        let plain = committed_repository(&base, "plain");
        let opened = GitRepository::open(&plain).unwrap();
        assert_eq!(guards(&opened), [], "nothing stored");

        let by_link = committed_repository(&base, "by-link");
        let link = base.join("by-link-tree");
        std::os::unix::fs::symlink(&by_link, &link).unwrap();
        git(
            &by_link,
            &["config", "core.worktree", link.to_str().unwrap()],
        );
        let opened = GitRepository::open(&by_link).unwrap();
        assert_eq!(guards(&opened), [(by_link, link)]);

        let unread = committed_repository(&base, "unread");
        let file = unread.join(".git/config.worktree");
        std::fs::write(&file, worktree_file(elsewhere)).unwrap();
        let opened = GitRepository::open(&unread).unwrap();
        assert_eq!(opened.path(), unread, "no extension: Git ignores the file");
        assert_eq!(guards(&opened), []);

        let main = committed_repository(&base, "main");
        let linked = base.join("linked");
        add_worktree(&main, "linked", &linked);
        git(
            &main,
            &["config", "core.worktree", linked.to_str().unwrap()],
        );
        let opened = GitRepository::open(&linked).unwrap();
        let private = opened.git_dir().to_owned();
        let common = main.join(".git");
        let common_entry = (common, private.join("../.."));
        assert_eq!(
            guards(&opened),
            std::slice::from_ref(&common_entry),
            "the main worktree's value is not a linked worktree's"
        );

        let per_worktree = committed_repository(&base, "per-worktree");
        let second = base.join("per-worktree-linked");
        add_worktree(&per_worktree, "second", &second);
        git(
            &per_worktree,
            &["config", "extensions.worktreeConfig", "true"],
        );
        let opened = GitRepository::open(&second).unwrap();
        let private = opened.git_dir().to_owned();
        let tree_link = base.join("second-tree");
        std::os::unix::fs::symlink(&second, &tree_link).unwrap();
        std::fs::write(
            private.join("config.worktree"),
            worktree_file(tree_link.to_str().unwrap()),
        )
        .unwrap();
        let opened = GitRepository::open(&second).unwrap();
        assert_eq!(
            guards(&opened),
            [
                (per_worktree.join(".git"), private.join("../..")),
                (second, tree_link),
            ]
        );

        let own = committed_repository(&base, "own");
        let own_git = own.join(".git");
        let own_link = base.join("own-link");
        std::os::unix::fs::symlink(&own_git, &own_link).unwrap();
        std::fs::write(
            own_git.join("commondir"),
            format!("{}\n", own_link.display()),
        )
        .unwrap();
        git(&own, &["config", "core.worktree", elsewhere]);
        let opened = GitRepository::open(&own).unwrap();
        assert_eq!(
            opened.path(),
            own,
            "a commondir file: Git ignores the value"
        );
        assert_eq!(guards(&opened), [(own_git, own_link)]);

        let both = committed_repository(&base, "both");
        git(&both, &["config", "extensions.worktreeConfig", "true"]);
        git(&both, &["config", "core.worktree", elsewhere]);
        let both_link = base.join("both-tree");
        std::os::unix::fs::symlink(&both, &both_link).unwrap();
        std::fs::write(
            both.join(".git/config.worktree"),
            worktree_file(both_link.to_str().unwrap()),
        )
        .unwrap();
        let opened = GitRepository::open(&both).unwrap();
        assert_eq!(guards(&opened), [(both, both_link)], "config.worktree wins");
    }

    /// A common `config` with no `core.repositoryformatversion` defines
    /// nothing: Git clears what it read from one, so it goes by neither its
    /// `core.worktree` nor the `config.worktree` its extension would name.
    /// No guard is kept on a value Git ignores, which asked Git at every
    /// check. The version in place, Git goes by the value, and a re-point of
    /// the link it reads is refused before Git starts.
    #[cfg(unix)]
    #[test]
    fn a_config_with_no_format_version_names_no_work_tree() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let common_settings = "\tfilemode = true\n\tbare = false\n";
        let layout = |name: &str, settings: String, own: Option<&str>| {
            let root = committed_repository(&base, name);
            for folder in ["sub1", "sub2"] {
                std::fs::create_dir(root.join(folder)).unwrap();
            }
            std::fs::write(
                root.join(".git/config"),
                format!("[core]\n{common_settings}{settings}"),
            )
            .unwrap();
            if let Some(own) = own {
                std::fs::write(root.join(".git/config.worktree"), own).unwrap();
            }
            root
        };
        let layouts = [
            ("relative", "\tworktree = ../sub1\n".to_owned(), None),
            (
                "absolute",
                format!("\tworktree = {}\n", elsewhere.display()),
                None,
            ),
            (
                "extension",
                "\tworktree = ../sub1\n[extensions]\n\tworktreeConfig = true\n".to_owned(),
                Some("[core]\n\tworktree = ../sub2\n"),
            ),
        ];
        for (name, settings, own) in layouts {
            let root = layout(name, settings, own);
            let opened = GitRepository::open(&root).unwrap();
            assert_eq!(opened.path(), root, "{name}");
            assert_eq!(guards(&opened), [], "{name}");
            for _ in 0..3 {
                let found = verify_changed_part_way(&opened, || panic!("the check asked Git"));
                assert_eq!(found.unwrap(), FoundAtPath::Same, "{name}");
            }
        }

        let root = committed_repository(&base, "versioned");
        let link = base.join("versioned-tree");
        std::os::unix::fs::symlink(&root, &link).unwrap();
        let settings = format!(
            "\trepositoryformatversion = 0\n\tworktree = {}\n",
            link.display()
        );
        std::fs::write(
            root.join(".git/config"),
            format!("[core]\n{common_settings}{settings}"),
        )
        .unwrap();
        let opened = GitRepository::open(&root).unwrap();
        assert_eq!(guards(&opened), [(root, link.clone())]);
        re_point(&link, &elsewhere);
        let error = opened.execute(&WriteCommand::StageAll).unwrap_err();
        assert!(
            format!("{error:#}").contains("Git was not started"),
            "{error:#}"
        );
    }

    /// `core.repositoryformatversion` as Git goes by it, real Git's answer
    /// for each spelling on whatever C library it was built with: a version
    /// of -1 is none, so Git ignores `core.worktree`, and a guard on that
    /// value once asked Git at every check. The last of several counts.
    #[cfg(unix)]
    #[test]
    fn a_format_version_reads_as_git_goes_by_it() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let line = |value: &str| format!("\trepositoryformatversion = {value}\n");
        let cases = [
            ("-1", line("-1")),
            ("-01", line("-01")),
            ("-0x1", line("-0x1")),
            ("-0b1", line("-0b1")),
            ("-2", line("-2")),
            ("-1k", line("-1k")),
            ("-0", line("-0")),
            ("0x0", line("0x0")),
            ("0", line("0")),
            ("1", line("1")),
            ("absent", String::new()),
            ("0 then -1", format!("{}{}", line("0"), line("-1"))),
            ("-1 then 0", format!("{}{}", line("-1"), line("0"))),
        ];
        for (index, (name, version)) in cases.into_iter().enumerate() {
            let root = committed_repository(&base, &format!("repository-{index}"));
            let tree = root.join("sub1");
            std::fs::create_dir(&tree).unwrap();
            let git_dir = root.join(".git");
            std::fs::write(
                git_dir.join("config"),
                format!("[core]\n{version}\tbare = false\n\tworktree = ../sub1\n"),
            )
            .unwrap();
            let by_git = Command::new("git")
                .arg("-C")
                .arg(&tree)
                .args(["rev-parse", "--show-toplevel"])
                .output()
                .unwrap();
            let by_git = by_git
                .status
                .success()
                .then(|| trim_line(&by_git.stdout) == tree.as_os_str().as_encoded_bytes());
            let ours = work_tree_git_reads(&git_dir, &git_dir)
                .map(|value| value.is_some())
                .ok();
            // Which spellings Git refuses is its C library's: macOS's Git
            // refuses the repository for `-0b1`. It then never opens, and a
            // check that meets the value asks Git and is refused, so nothing
            // relies on our answer for it.
            if by_git.is_some() {
                assert_eq!(ours, by_git, "{name}");
            }
        }
    }

    /// A negative format version below `-1` (such as `-2`) returns before
    /// `extensions.worktreeConfig` in every Git version, so `config.worktree`
    /// is never applied; whether common `core.worktree` still applies matches
    /// whatever the installed Git binary does.
    #[cfg(unix)]
    #[test]
    fn a_negative_format_version_skips_per_worktree_config_as_git_does() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();

        // Case 1: only `config.worktree` names a work tree — ignored by every Git.
        let root_only_wt = committed_repository(&base, "neg-only-wt");
        let sub1 = root_only_wt.join("sub1");
        std::fs::create_dir(&sub1).unwrap();
        let git_dir = root_only_wt.join(".git");
        std::fs::write(
            git_dir.join("config"),
            "[core]\n\trepositoryformatversion = -2\n\tbare = false\n[extensions]\n\tworktreeConfig = true\n",
        )
        .unwrap();
        std::fs::write(
            git_dir.join("config.worktree"),
            "[core]\n\tworktree = ../sub1\n",
        )
        .unwrap();
        let by_git = Command::new("git")
            .arg("-C")
            .arg(&sub1)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .unwrap();
        assert!(by_git.status.success());
        assert_eq!(
            trim_line(&by_git.stdout),
            root_only_wt.as_os_str().as_encoded_bytes()
        );
        assert_eq!(work_tree_git_reads(&git_dir, &git_dir).unwrap(), None);

        // Case 2: common `config` names `../sub1` while `config.worktree` names `../sub2`.
        let root_both = committed_repository(&base, "neg-both");
        let both_sub1 = root_both.join("sub1");
        let both_sub2 = root_both.join("sub2");
        std::fs::create_dir(&both_sub1).unwrap();
        std::fs::create_dir(&both_sub2).unwrap();
        let git_dir_both = root_both.join(".git");
        std::fs::write(
            git_dir_both.join("config"),
            "[core]\n\trepositoryformatversion = -2\n\tbare = false\n\tworktree = ../sub1\n[extensions]\n\tworktreeConfig = true\n",
        )
        .unwrap();
        std::fs::write(
            git_dir_both.join("config.worktree"),
            "[core]\n\tworktree = ../sub2\n",
        )
        .unwrap();
        let by_git_both = Command::new("git")
            .arg("-C")
            .arg(&both_sub1)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .unwrap();
        assert!(by_git_both.status.success());
        let expected_top =
            if trim_line(&by_git_both.stdout) == both_sub1.as_os_str().as_encoded_bytes() {
                Some(PathBuf::from("../sub1"))
            } else {
                assert_eq!(
                    trim_line(&by_git_both.stdout),
                    root_both.as_os_str().as_encoded_bytes()
                );
                None
            };
        assert_eq!(
            work_tree_git_reads(&git_dir_both, &git_dir_both).unwrap(),
            expected_top
        );

        // Case 3: linked worktree (`commondir`) with `-2`, common `core.worktree`,
        // and `config.worktree` (which negative versions skip in every Git).
        let root_linked = committed_repository(&base, "neg-linked");
        let linked_sub = root_linked.join("sub1");
        let linked_sub2 = root_linked.join("sub2");
        std::fs::create_dir(&linked_sub).unwrap();
        std::fs::create_dir(&linked_sub2).unwrap();
        let wt_dir = base.join("neg-linked-wt");
        git(&root_linked, &["worktree", "add", wt_dir.to_str().unwrap()]);
        let wt_git_dir = PathBuf::from(
            String::from_utf8(
                trim_line(
                    &Command::new("git")
                        .arg("-C")
                        .arg(&wt_dir)
                        .args(["rev-parse", "--absolute-git-dir"])
                        .output()
                        .unwrap()
                        .stdout,
                )
                .to_vec(),
            )
            .unwrap(),
        );
        let common_git_dir = root_linked.join(".git");
        // Use an absolute worktree path so Git >= 2.56 (which still applies
        // common `core.worktree` to linked worktrees when formatversion < -1)
        // can chdir to it from `wt_git_dir` (`.git/worktrees/<name>`).
        std::fs::write(
            common_git_dir.join("config"),
            format!(
                "[core]\n\trepositoryformatversion = -2\n\tbare = false\n\tworktree = {}\n[extensions]\n\tworktreeConfig = true\n",
                linked_sub.display()
            ),
        )
        .unwrap();
        std::fs::write(
            wt_git_dir.join("config.worktree"),
            format!("[core]\n\tworktree = {}\n", linked_sub2.display()),
        )
        .unwrap();
        let by_git_linked = Command::new("git")
            .arg("-C")
            .arg(&wt_dir)
            .args(["rev-parse", "--show-toplevel"])
            .output()
            .unwrap();
        assert!(
            by_git_linked.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&by_git_linked.stderr)
        );
        let expected_linked =
            if trim_line(&by_git_linked.stdout) == linked_sub.as_os_str().as_encoded_bytes() {
                Some(linked_sub)
            } else {
                assert_eq!(
                    trim_line(&by_git_linked.stdout),
                    wt_dir.as_os_str().as_encoded_bytes()
                );
                None
            };
        assert_eq!(
            work_tree_git_reads(&wt_git_dir, &common_git_dir).unwrap(),
            expected_linked
        );
    }

    #[test]
    fn not_in_work_tree_error_rejects_path_spoofing_and_unrelated_failures() {
        assert!(is_not_in_work_tree_error(
            b"fatal: this operation must be run in a work tree\n"
        ));
        assert!(is_not_in_work_tree_error(
            b"warning: core.bare and core.worktree do not make sense\nfatal: this operation must be run in a work tree\r\n"
        ));
        assert!(!is_not_in_work_tree_error(b""));
        assert!(!is_not_in_work_tree_error(
            b"fatal: cannot change to '/tmp/must be run in a work tree/repo': Permission denied\n"
        ));
        assert!(!is_not_in_work_tree_error(
            b"fatal: detected dubious ownership in repository at '/tmp/must be run in a work tree/repo'\n"
        ));
        assert!(!is_not_in_work_tree_error(
            b"fatal: cannot chdir to '../missing': No such file or directory\n"
        ));
        assert!(!is_not_in_work_tree_error(
            b"Checking\rfatal: this operation must be run in a work tree\n"
        ));
        assert!(!is_not_in_work_tree_error(
            b"fatal: other error\nfatal: this operation must be run in a work tree\n"
        ));
    }

    /// `extensions.worktreeConfig` reads as real Git reads it, one value of
    /// each form, on whatever C library this Git was built with: refused
    /// where Git refuses it. A spelling only Git can read goes to Git, and
    /// the last of several values is the one that counts.
    #[test]
    fn a_configuration_boolean_reads_as_git_reads_it() {
        let fixture = tempfile::tempdir().unwrap();
        let file = fixture.path().join("config");
        let values = [
            None,
            Some(""),
            Some("true"),
            Some("TRUE"),
            Some("yes"),
            Some("on"),
            Some("false"),
            Some("FALSE"),
            Some("no"),
            Some("off"),
            Some("0"),
            Some("00"),
            Some("1"),
            Some("2"),
            Some("-1"),
            Some("0x0"),
            Some("0x1"),
            Some("0x10"),
            Some("0xa"),
            Some("0k"),
            Some("1k"),
            Some("0b0"),
            Some("0B0"),
            Some("0b00"),
            Some("-0b0"),
            Some("0b0k"),
            Some("maybe"),
        ];
        let line = |value: Option<&str>| match value {
            Some(value) => format!("\tworktreeConfig = {value}\n"),
            None => "\tworktreeConfig\n".to_owned(),
        };
        for value in values {
            for lines in [line(value), format!("{}{}", line(Some("0x1")), line(value))] {
                std::fs::write(&file, format!("[extensions]\n{lines}")).unwrap();
                let by_git = Command::new("git")
                    .args(["config", "--file"])
                    .arg(&file)
                    .args(["--type=bool", "--get", "extensions.worktreeconfig"])
                    .output()
                    .unwrap();
                let by_git = by_git
                    .status
                    .success()
                    .then(|| String::from_utf8_lossy(&by_git.stdout).trim() == "true");
                let ours = WorkTreeSettings::read(fixture.path(), &file)
                    .and_then(|settings| settings.reads_per_worktree(fixture.path(), &file))
                    .ok();
                assert_eq!(ours, by_git, "{lines:?}");
            }
        }
    }

    /// A settings read Git could not finish is an error; only Git saying
    /// nothing at exit 1 means the file sets none of the keys. Each output
    /// is Git's own, for a file that names the word and so reaches Git.
    #[cfg(unix)]
    #[test]
    fn only_git_saying_nothing_means_a_file_sets_no_keys() {
        use std::os::unix::fs::PermissionsExt;
        let fixture = tempfile::tempdir().unwrap();
        let read_by_git = |file: &Path| {
            Command::new("git")
                .args(["config", "--null", "--file"])
                .arg(file)
                .args(["--get-regexp", r"^core\.worktree$"])
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .output()
                .unwrap()
        };
        let none = fixture.path().join("none");
        std::fs::write(&none, "[foo]\n\tworktree = 1\n").unwrap();
        assert!(sets_none_of_the_keys(&read_by_git(&none)));
        let settings = WorkTreeSettings::read(fixture.path(), &none).unwrap();
        assert!(settings.value.is_none() && settings.version.is_none());

        let malformed = fixture.path().join("malformed");
        std::fs::write(&malformed, "[core\n\tworktree = x\n").unwrap();
        let by_git = read_by_git(&malformed);
        assert_eq!(by_git.status.code(), Some(128));
        assert!(!sets_none_of_the_keys(&by_git));
        let error = WorkTreeSettings::read(fixture.path(), &malformed)
            .err()
            .expect("Git could not parse it");
        assert!(
            format!("{error:#}").starts_with("Git could not read "),
            "{error:#}"
        );

        // Root reads a mode-000 file, so only a normal user gets the warning.
        if !rustix::process::geteuid().is_root() {
            let denied = fixture.path().join("denied");
            std::fs::write(&denied, "[core]\n\tworktree = x\n").unwrap();
            std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o000)).unwrap();
            let by_git = read_by_git(&denied);
            std::fs::set_permissions(&denied, std::fs::Permissions::from_mode(0o600)).unwrap();
            assert_eq!(by_git.status.code(), Some(1), "Git exits 1 for it too");
            assert!(!by_git.stderr.is_empty());
            assert!(!sets_none_of_the_keys(&by_git));
        }
    }

    /// One failed read of the settings, after a configuration file's stamp
    /// changed, is an error and leaves the `core.worktree` guard as it was:
    /// the link on the way to the work tree re-pointed later is still seen,
    /// and the write refused. Taken for "no keys", that read confirmed a
    /// guard with nothing on it, the check answered `Same` from then on, and
    /// the write reached the other work tree.
    #[cfg(unix)]
    #[test]
    fn a_failed_settings_read_keeps_the_work_tree_guard() {
        use std::os::unix::fs::symlink;
        let fixture = tempfile::tempdir().unwrap();
        let holder = fixture.path().canonicalize().unwrap();
        let real_sub = holder.join("real/sub");
        let other_sub = holder.join("other/sub");
        std::fs::create_dir_all(&real_sub).unwrap();
        std::fs::create_dir_all(&other_sub).unwrap();
        git(&holder, &["init", "-q", "-b", "main"]);
        std::fs::write(real_sub.join("reviewed.txt"), "reviewed\n").unwrap();
        std::fs::write(other_sub.join("other.txt"), "other tree\n").unwrap();
        symlink("real", holder.join("link")).unwrap();
        git(&holder, &["config", "core.worktree", "../link/sub"]);
        git(&real_sub, &["add", "reviewed.txt"]);
        git(&real_sub, &["commit", "-q", "-m", "first"]);
        let handle = GitRepository::open(&real_sub).unwrap();
        assert_eq!(handle.verify_at_path().unwrap(), FoundAtPath::Same);

        // A stamp change: the file grows by a line feed.
        let config = holder.join(".git/config");
        let mut bytes = std::fs::read(&config).unwrap();
        bytes.push(b'\n');
        std::fs::write(&config, bytes).unwrap();
        SETTINGS_READ_FAILS.set(true);
        let failed = handle.verify_at_path();
        SETTINGS_READ_FAILS.set(false);
        let error = failed.expect_err("the read's failure, no answer");
        assert!(
            format!("{error:#}").starts_with("Git could not read "),
            "{error:#}"
        );

        // The link re-pointed; no Git file touched.
        std::fs::remove_file(holder.join("link")).unwrap();
        symlink("other", holder.join("link")).unwrap();
        assert_ne!(handle.verify_at_path().unwrap(), FoundAtPath::Same);
        let index = std::fs::read(holder.join(".git/index")).unwrap();
        handle
            .execute(&WriteCommand::StageAll)
            .expect_err("a write to the other work tree is refused");
        assert_eq!(std::fs::read(holder.join(".git/index")).unwrap(), index);
    }

    /// `work` on a thread of its own, its answer arriving on the channel:
    /// a read blocked opening a FIFO never answers, so a test can fail
    /// past a limit rather than hang.
    #[cfg(unix)]
    fn answering(work: impl FnOnce() -> bool + Send + 'static) -> std::sync::mpsc::Receiver<bool> {
        let (answer, answered) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = answer.send(work());
        });
        answered
    }

    #[cfg(unix)]
    fn make_fifo(path: &Path) {
        let _ = std::fs::remove_file(path);
        assert!(Command::new("mkfifo").arg(path).status().unwrap().success());
    }

    /// Lets go a reader waiting in `open` on the FIFO at `path`: a writer's
    /// open, which never waits itself.
    #[cfg(unix)]
    fn release_fifo(path: &Path) {
        use std::os::unix::fs::OpenOptionsExt;
        let _ = std::fs::OpenOptions::new()
            .write(true)
            .custom_flags(rustix::fs::OFlags::NONBLOCK.bits() as i32)
            .open(path);
    }

    /// A FIFO at a file the identity reads never blocks it: its open waits
    /// for a writer with no deadline, on the one reader thread and at a
    /// check holding the identity's lock, where one at `config.worktree`
    /// hung an open and one at `commondir` a check for as long as it stayed.
    /// Only a regular file is opened; anything else is Git's to read, under
    /// its deadline (`commondir`, and `config.worktree` under its extension,
    /// are ones Git reads, so those checks take it; with no extension
    /// neither reads that file).
    #[cfg(unix)]
    #[test]
    fn a_fifo_in_a_git_directory_never_blocks_the_identity() {
        const LIMIT: Duration = Duration::from_secs(40);
        let fixture = tempfile::tempdir().unwrap();
        let init = |name: &str| {
            let root = fixture.path().join(name);
            std::fs::create_dir(&root).unwrap();
            git(&root, &["init", "--quiet"]);
            git(&root, &["commit", "--quiet", "--allow-empty", "-m", name]);
            root.canonicalize().unwrap()
        };
        let linked = |main: &Path, name: &str| {
            let path = fixture.path().join(name);
            git(
                main,
                &[
                    "worktree",
                    "add",
                    "--quiet",
                    "-b",
                    name,
                    path.to_str().unwrap(),
                ],
            );
            path.canonicalize().unwrap()
        };

        // Every Git command and open before the first FIFO: this test's
        // own `git` has no deadline, and `worktree add` reads the
        // `commondir` of the worktrees already there.
        let config_at_open = init("config-at-open");
        let config_after_open = init("config-after-open");
        let per_worktree = init("per-worktree");
        git(
            &per_worktree,
            &["config", "extensions.worktreeConfig", "true"],
        );
        let main = init("main");
        let common_at_open = linked(&main, "common-at-open");
        let common_after_open = linked(&main, "common-after-open");
        let config_repository = GitRepository::open(&config_after_open).unwrap();
        let per_worktree_repository = GitRepository::open(&per_worktree).unwrap();
        let common_repository = GitRepository::open(&common_after_open).unwrap();
        let private = GitRepository::open(&common_at_open)
            .unwrap()
            .git_dir()
            .to_owned();
        let fifos = [
            config_at_open.join(".git/config.worktree"),
            config_after_open.join(".git/config.worktree"),
            per_worktree.join(".git/config.worktree"),
            private.join("commondir"),
            common_repository.git_dir().join("commondir"),
        ];
        for fifo in &fifos {
            make_fifo(fifo);
        }

        let fifo = fifos[0].clone();
        let answers = [
            (
                "reading a FIFO at config.worktree",
                answering(move || matches!(may_name_a_work_tree(&fifo), Ok(false))),
            ),
            (
                "reading a FIFO at commondir",
                answering(move || matches!(stored_common_dir(&private), Ok(None))),
            ),
            (
                "an open with a FIFO at config.worktree",
                answering(move || GitRepository::open(&config_at_open).is_ok()),
            ),
            (
                "a check with a FIFO at config.worktree",
                answering(move || {
                    config_repository
                        .verify_at_path()
                        .is_ok_and(|found| found == FoundAtPath::Same)
                }),
            ),
            (
                "a check with a FIFO at a config.worktree Git reads",
                answering(move || per_worktree_repository.verify_at_path().is_err()),
            ),
            (
                "an open with a FIFO at commondir",
                answering(move || GitRepository::open(&common_at_open).is_err()),
            ),
            (
                "a check with a FIFO at commondir",
                answering(move || common_repository.verify_at_path().is_err()),
            ),
        ];

        let deadline = std::time::Instant::now() + LIMIT;
        let (mut blocked, mut wrong) = (Vec::new(), Vec::new());
        for (what, answer) in &answers {
            match answer.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            {
                Ok(true) => {}
                Ok(false) => wrong.push(*what),
                Err(_) => blocked.push(*what),
            }
        }
        // Past the limit, whatever still waits is let go before the test
        // fails, so a regression ends here and holds no thread or process.
        if !blocked.is_empty() {
            for _ in 0..20 {
                for fifo in &fifos {
                    release_fifo(fifo);
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        assert!(blocked.is_empty(), "blocked past {LIMIT:?}: {blocked:?}");
        assert!(wrong.is_empty(), "the wrong answer: {wrong:?}");
    }

    /// A file the identity reads that cannot be opened is no file that is
    /// not there: only nothing at the path, or no regular file, reads as no
    /// entry. Failing as a process out of file descriptors does, the check
    /// that follows a configuration edit errs and keeps what it confirmed,
    /// where it once stored no guard on the `commondir` and Git, whose own
    /// open succeeded, confirmed that. The next check asks again.
    #[cfg(unix)]
    #[test]
    fn a_file_that_cannot_be_opened_is_no_file_that_is_not_there() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        assert!(matches!(open_regular_file(&base.join("gone")), Ok(None)));
        let plain = base.join("plain");
        std::fs::write(&plain, "").unwrap();
        assert!(matches!(open_regular_file(&plain.join("under")), Ok(None)));
        let looped = base.join("looped");
        std::os::unix::fs::symlink(&looped, &looped).unwrap();
        assert!(open_regular_file(&looped).is_err());

        // A `.git` directory, so the failing open is the stored path's:
        // a gitfile's would send the check to Git before it got there.
        let own = committed_repository(&base, "own");
        let link = base.join("own-link");
        std::os::unix::fs::symlink(own.join(".git"), &link).unwrap();
        std::fs::write(own.join(".git/commondir"), format!("{}\n", link.display())).unwrap();
        let opened = GitRepository::open(&own).unwrap();
        let confirmed = guards(&opened);
        assert_eq!(confirmed.len(), 1, "the commondir");

        git(&own, &["config", "gitturtle.marker", "1"]);
        OPEN_REFUSED.set(true);
        let found = opened.verify_at_path();
        OPEN_REFUSED.set(false);
        let error = format!("{:#}", found.unwrap_err());
        assert!(error.contains("commondir"), "names the file: {error}");
        assert_eq!(guards(&opened), confirmed);

        assert_eq!(opened.verify_at_path().unwrap(), FoundAtPath::Same);
        assert_eq!(guards(&opened), confirmed);
    }

    /// A gitfile Git accepts is read as Git reads it, as a C string that
    /// ends at its first NUL: read whole it was no gitfile, and the handle
    /// had no ceiling and asked Git at every check for its whole life.
    #[cfg(unix)]
    #[test]
    fn a_gitfile_with_a_nul_opens_confined() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let main = committed_repository(&base, "main");
        let linked = base.join("linked");
        add_worktree(&main, "linked", &linked);
        let private = GitRepository::open(&linked).unwrap().git_dir().to_owned();
        let mut gitfile = format!("gitdir: {}", private.display()).into_bytes();
        gitfile.extend_from_slice(b"\0trailing junk");
        std::fs::write(linked.join(".git"), gitfile).unwrap();

        let opened = GitRepository::open(&linked).unwrap();
        assert_eq!(opened.git_dir(), private);
        assert!(opened.identity.confined);
        assert!(opened.identity.holds(opened.path(), false));
        for _ in 0..3 {
            let found = verify_changed_part_way(&opened, || panic!("the check asked Git"));
            assert_eq!(found.unwrap(), FoundAtPath::Same);
        }
    }

    /// A gitfile that cannot be read as the repository is captured refuses
    /// the open, though Git, asked a moment later, finds the repository:
    /// captured so, the handle could not be confined for its whole life.
    /// Opened again with the gitfile in place, it is confined. A FIFO at
    /// `.git` is as unread as one met at the open. Past the limit, whatever
    /// still waits is let go before the test fails.
    #[cfg(unix)]
    #[test]
    fn a_gitfile_unreadable_at_capture_refuses_the_open() {
        const LIMIT: Duration = Duration::from_secs(40);
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let main = committed_repository(&base, "main");
        let linked = base.join("linked");
        add_worktree(&main, "linked", &linked);
        let entry = linked.join(".git");
        let gitfile = std::fs::read(&entry).unwrap();
        let fifo = base.join("fifo");
        make_fifo(&fifo);

        let (root, swapped, to, aside, back) = (
            linked.clone(),
            fifo.clone(),
            entry.clone(),
            fifo.clone(),
            entry.clone(),
        );
        let answer = answering(move || {
            GITFILE_CHECKPOINT.with_borrow_mut(|hook| {
                *hook = Some(Box::new(move || {
                    let _ = std::fs::rename(&swapped, &to);
                }));
            });
            let opened = open_changed_part_way(&root, move || {
                std::fs::rename(&back, &aside).unwrap();
                std::fs::write(&back, &gitfile).unwrap();
            });
            GITFILE_CHECKPOINT.with_borrow_mut(|hook| *hook = None);
            let said = format!(
                "The repository at {} changed while it was opened. Open it again.",
                root.display()
            );
            opened.is_err_and(|error| {
                matches!(
                    CoreError::from_anyhow(&error),
                    Some(CoreError::ChangedWhileOpening { .. })
                ) && format!("{error:#}") == said
            })
        });
        let answered = answer.recv_timeout(LIMIT);
        if answered.is_err() {
            for _ in 0..20 {
                release_fifo(&entry);
                release_fifo(&fifo);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        assert_eq!(answered, Ok(true), "blocked past {LIMIT:?}, or opened it");

        let opened = GitRepository::open(&linked).unwrap();
        assert!(opened.identity.confined);

        std::fs::rename(&fifo, base.join("at-git-next")).unwrap();
        let holder = base.join("holder");
        std::fs::create_dir(&holder).unwrap();
        std::fs::rename(base.join("at-git-next"), holder.join(".git")).unwrap();
        assert!(matches!(read_git_entry(&holder), GitEntry::Unread));
    }

    /// A gitfile swapped for a FIFO between the look at its type and its
    /// open is no gitfile: the check opens it every time, on the one reader
    /// thread, and that exchange once held a check for as long as the FIFO
    /// stayed. Past the limit, whatever still waits is let go before the
    /// test fails.
    #[cfg(unix)]
    #[test]
    fn a_gitfile_swapped_for_a_fifo_never_blocks_its_reading() {
        const LIMIT: Duration = Duration::from_secs(40);
        let fixture = tempfile::tempdir().unwrap();
        let holder = fixture.path().join("holder");
        std::fs::create_dir(&holder).unwrap();
        let entry = holder.join(".git");
        std::fs::write(&entry, "gitdir: elsewhere\n").unwrap();
        let fifo = fixture.path().join("fifo");
        make_fifo(&fifo);

        let (from, to) = (fifo, entry.clone());
        let answer = answering(move || {
            GITFILE_CHECKPOINT.with_borrow_mut(|hook| {
                *hook = Some(Box::new(move || std::fs::rename(&from, &to).unwrap()));
            });
            resolve_git_entry(&holder).is_none()
        });
        let answered = answer.recv_timeout(LIMIT);
        if answered.is_err() {
            for _ in 0..20 {
                release_fifo(&entry);
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        assert_eq!(answered, Ok(true), "blocked past {LIMIT:?}, or read it");
    }

    /// An open stamps the files that can move the work tree or the common
    /// directory after Git reported the root and `commondir` was read, then
    /// asks Git again: a linked worktree's `commondir` re-pointed at another
    /// repository, or `core.worktree` re-pointed, between the two is refused
    /// with what Git finds. It once returned a handle bound to what it had
    /// read, whose stamps verified the changed files as its own, so writes
    /// went to the other repository or work tree.
    #[test]
    fn an_open_refuses_what_changed_while_it_was_captured() {
        let fixture = tempfile::tempdir().unwrap();
        let main = fixture.path().join("main");
        std::fs::create_dir(&main).unwrap();
        git(&main, &["init", "--quiet"]);
        git(&main, &["commit", "--quiet", "--allow-empty", "-m", "main"]);
        let linked = fixture.path().join("linked");
        git(
            &main,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "linked",
                linked.to_str().unwrap(),
            ],
        );
        let other = fixture.path().join("other");
        std::fs::create_dir(&other).unwrap();
        git(&other, &["init", "--quiet"]);
        let other_git = other.join(".git").canonicalize().unwrap();
        let commondir = GitRepository::open(&linked)
            .unwrap()
            .git_dir()
            .join("commondir");
        let pointed = other_git.clone();
        let changed = commondir;
        let refused = open_changed_part_way(&linked, move || {
            std::fs::write(&changed, format!("{}\n", pointed.display())).unwrap();
        })
        .unwrap_err()
        .downcast::<CoreError>()
        .expect("refused as changed");
        let CoreError::ChangedWhileOpening { found, .. } = refused else {
            panic!("expected ChangedWhileOpening, got {refused:?}");
        };
        assert_eq!(found.as_deref(), Some(other_git.as_path()));

        let elsewhere = fixture.path().join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        let elsewhere = elsewhere.canonicalize().unwrap();
        let (folder, moved) = (main.clone(), elsewhere.clone());
        let refused = open_changed_part_way(&main, move || {
            git(
                &folder,
                &["config", "core.worktree", moved.to_str().unwrap()],
            );
        })
        .unwrap_err()
        .downcast::<CoreError>()
        .expect("refused as changed");
        let CoreError::ChangedWhileOpening { found, .. } = refused else {
            panic!("expected ChangedWhileOpening, got {refused:?}");
        };
        assert_eq!(found.as_deref(), Some(elsewhere.as_path()));
    }

    /// A repository in `folder` whose `core.worktree` is `work_tree`.
    fn repository_working_elsewhere(folder: &Path, work_tree: &Path) {
        std::fs::create_dir_all(folder).unwrap();
        git(folder, &["init", "--quiet"]);
        git(
            folder,
            &["config", "core.worktree", work_tree.to_str().unwrap()],
        );
    }

    fn outside_message(path: &Path, work_tree: &Path) -> String {
        format!(
            "GitTurtle opens a repository only inside the folder Git found it in: the work tree of the repository at {} is {} (core.worktree).",
            path.display(),
            work_tree.display()
        )
    }

    /// A layout Git reports the same both times, its work tree outside the
    /// folder Git found the repository in, is refused as what it is, naming
    /// both folders, with nothing to retry; it once said the repository
    /// "changed while it was opened" and "Open it again". Opened from a
    /// folder inside the repository, or with its work tree inside another
    /// repository, it is still the same refusal.
    #[test]
    fn a_work_tree_outside_its_folder_is_refused_in_its_own_words() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let repository = base.join("repository");
        let elsewhere = base.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        repository_working_elsewhere(&repository, &elsewhere);
        let inside = repository.join("inside");
        std::fs::create_dir(&inside).unwrap();
        for opened in [&repository, &inside] {
            let refused = GitRepository::open(opened).unwrap_err();
            assert!(
                !matches!(
                    CoreError::from_anyhow(&refused),
                    Some(CoreError::ChangedWhileOpening { .. })
                ),
                "{refused:#}"
            );
            let message = refused.to_string();
            assert_eq!(message, outside_message(&repository, &elsewhere));
            assert!(!message.contains("Open it again"), "{message}");
            let CoreError::WorkTreeOutside { path, work_tree } =
                refused.downcast::<CoreError>().expect("its own")
            else {
                panic!("expected WorkTreeOutside");
            };
            assert_eq!(path, repository);
            assert_eq!(work_tree, elsewhere);
        }

        // Inside another repository, whose own work tree Git finds there.
        let enclosing = base.join("enclosing");
        std::fs::create_dir(&enclosing).unwrap();
        git(&enclosing, &["init", "--quiet"]);
        let within = enclosing.join("within");
        std::fs::create_dir(&within).unwrap();
        let second = base.join("second");
        repository_working_elsewhere(&second, &within);
        let refused = GitRepository::open(&second).unwrap_err();
        assert_eq!(refused.to_string(), outside_message(&second, &within));

        // A Git directory opened as it is, with no `.git` entry: named itself.
        let plain = base.join("plain.git");
        std::fs::create_dir(&plain).unwrap();
        git(&plain, &["init", "--quiet", "--bare"]);
        git(&plain, &["config", "core.bare", "false"]);
        git(
            &plain,
            &["config", "core.worktree", elsewhere.to_str().unwrap()],
        );
        let refused = GitRepository::open(&plain).unwrap_err();
        assert_eq!(refused.to_string(), outside_message(&plain, &elsewhere));
    }

    /// A work tree outside its folder that Git reports differently the
    /// second time was re-pointed while it was opened: changed, as is a
    /// repository re-pointed there after an open. The handle already open
    /// is refused as changed, and only a new open meets the layout as it
    /// now stands.
    #[test]
    fn a_work_tree_re_pointed_outside_is_still_a_change() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let first = base.join("first");
        let second = base.join("second");
        std::fs::create_dir(&first).unwrap();
        std::fs::create_dir(&second).unwrap();
        let repository = base.join("repository");
        repository_working_elsewhere(&repository, &first);
        let (folder, moved) = (repository.clone(), second.clone());
        let refused = open_changed_part_way(&repository, move || {
            git(
                &folder,
                &["config", "core.worktree", moved.to_str().unwrap()],
            );
        })
        .unwrap_err();
        assert!(
            !matches!(
                CoreError::from_anyhow(&refused),
                Some(CoreError::WorkTreeOutside { .. })
            ),
            "{refused:#}"
        );
        let CoreError::ChangedWhileOpening { path, .. } =
            refused.downcast::<CoreError>().expect("refused as changed")
        else {
            panic!("expected ChangedWhileOpening");
        };
        assert_eq!(path, first);

        let inside = base.join("inside");
        std::fs::create_dir(&inside).unwrap();
        git(&inside, &["init", "--quiet"]);
        let opened = GitRepository::open(&inside).unwrap();
        git(
            &inside,
            &["config", "core.worktree", second.to_str().unwrap()],
        );
        assert_eq!(
            opened.verify_at_path().unwrap(),
            FoundAtPath::Other(second.clone())
        );
        let refused = opened.ensure_found_at_path().unwrap_err().to_string();
        assert!(refused.contains("The repository changed"), "{refused}");
        assert!(refused.contains("Git was not started"), "{refused}");
        let reopened = GitRepository::open(&inside).unwrap_err();
        assert_eq!(reopened.to_string(), outside_message(&inside, &second));
    }

    /// A write is refused before Git starts where the handle's Git or
    /// common directory is another directory now at its path: by its inode,
    /// as a repository cloned again in place leaves it, every path and the
    /// `.git` entry the captured ones; by its device, the same inode number
    /// on another filesystem; and by its birth time, an inode number taken
    /// again or an overlayfs copy-up. The refusal names that directory as a
    /// marked tab does, and nothing is written; an open of the re-clone
    /// writes. The paths alone were checked, so a write through the replaced
    /// repository's handle went to the re-clone (security re-check R1,
    /// FU44-C).
    #[cfg(unix)]
    #[test]
    fn a_write_is_refused_where_its_git_directory_is_another_one_now() {
        let fixture = tempfile::tempdir().unwrap();
        let base = fixture.path().canonicalize().unwrap();
        let root = base.join("repository");
        std::fs::create_dir(&root).unwrap();
        git(&root, &["init", "--quiet"]);
        git(&root, &["commit", "--quiet", "--allow-empty", "-m", "base"]);
        let branch = |name: &str| WriteCommand::CreateBranch {
            name: name.into(),
            start_point: None,
        };
        let refused = |repository: &GitRepository, named: &Path| {
            let error = format!("{:#}", repository.execute(&branch("refused")).unwrap_err());
            let words = format!(
                "The repository changed: at {} Git now finds the repository at {}. Git was not started.",
                repository.path().display(),
                named.display()
            );
            assert!(error.contains(&words), "{error}");
        };
        let made = |git_dir: &Path| git_dir.join("refs/heads/refused").exists();

        // Another device: the Git directory's stat reads another one.
        let opened = GitRepository::open(&root).unwrap();
        let git_dir = opened.git_dir().to_owned();
        DIRECTORY_READ.with_borrow_mut(|read| {
            *read = Some((git_dir.clone(), |identity| DirectoryIdentity {
                device: identity.device.map(|device| device + 1),
                ..identity
            }))
        });
        refused(&opened, &git_dir);
        DIRECTORY_READ.with_borrow_mut(|read| *read = None);
        assert!(!made(&git_dir));
        assert!(
            opened
                .verify_at_path()
                .is_ok_and(|found| found == FoundAtPath::Same)
        );

        // Another birth time of a linked worktree's common directory, read
        // at its open as one time and at the write as another.
        let linked = base.join("linked");
        git(
            &root,
            &[
                "worktree",
                "add",
                "--quiet",
                "-b",
                "linked",
                linked.to_str().unwrap(),
            ],
        );
        let born = |at: u64| -> fn(DirectoryIdentity) -> DirectoryIdentity {
            match at {
                1 => |identity| DirectoryIdentity {
                    birth: Some(Duration::from_secs(1)),
                    ..identity
                },
                _ => |identity| DirectoryIdentity {
                    birth: Some(Duration::from_secs(2)),
                    ..identity
                },
            }
        };
        DIRECTORY_READ.with_borrow_mut(|read| *read = Some((git_dir.clone(), born(1))));
        let worktree = GitRepository::open(&linked).unwrap();
        assert_eq!(worktree.common_dir(), git_dir);
        assert_eq!(worktree.common_dir_birth(), Some(Duration::from_secs(1)));
        DIRECTORY_READ.with_borrow_mut(|read| *read = Some((git_dir.clone(), born(2))));
        refused(&worktree, &git_dir);
        DIRECTORY_READ.with_borrow_mut(|read| *read = None);
        assert!(!made(&git_dir));

        // Another inode: a repository cloned again in place.
        let opened = GitRepository::open(&root).unwrap();
        let other = base.join("other");
        std::fs::create_dir(&other).unwrap();
        git(&other, &["init", "--quiet"]);
        git(
            &other,
            &["commit", "--quiet", "--allow-empty", "-m", "other"],
        );
        std::fs::rename(root.join(".git"), base.join("replaced-git")).unwrap();
        std::fs::rename(other.join(".git"), root.join(".git")).unwrap();
        assert_eq!(opened.verify_at_path().unwrap(), FoundAtPath::Same);
        refused(&opened, &git_dir);
        assert!(!made(&git_dir) && !made(&base.join("replaced-git")));
        GitRepository::open(&root)
            .unwrap()
            .execute(&branch("refused"))
            .unwrap();
        assert!(made(&git_dir), "an open of the re-clone writes");
    }

    /// The confinement appends to the person's own ceilings, never
    /// replacing them.
    #[test]
    fn the_ceiling_follows_the_person_s_own_ceilings() {
        let ceiling = Path::new("/projects");
        assert_eq!(ceiling_directories(None, ceiling), "/projects");
        assert_eq!(ceiling_directories(Some("".into()), ceiling), "/projects");
        assert_eq!(
            ceiling_directories(Some(format!("/home{LIST_SEPARATOR}/srv").into()), ceiling),
            format!("/home{LIST_SEPARATOR}/srv{LIST_SEPARATOR}/projects").as_str()
        );
    }

    /// Where the parent of the folder holding `.git` holds the list
    /// separator, `GIT_CEILING_DIRECTORIES` would split it and confine
    /// nothing: no ceiling is set there, and the repository is unconfined,
    /// so its writes and Changes' read ask Git first.
    #[test]
    fn a_ceiling_holding_the_list_separator_is_never_set() {
        let temp = tempfile::TempDir::new().unwrap();
        let named = temp.path().join(format!("a{LIST_SEPARATOR}b"));
        let root = named.join("repository");
        std::fs::create_dir_all(&named).unwrap();
        GitRepository::init(&root, "main").unwrap();
        let repo = GitRepository::open(&root).unwrap();
        assert_eq!(repo.identity.ceiling, None);
        assert!(!repo.identity.confined);
        let command = git_command(repo.target());
        assert!(
            !command
                .get_envs()
                .any(|(name, _)| name == "GIT_CEILING_DIRECTORIES")
        );

        let root = temp.path().join("plain").join("repository");
        std::fs::create_dir_all(temp.path().join("plain")).unwrap();
        GitRepository::init(&root, "main").unwrap();
        let repo = GitRepository::open(&root).unwrap();
        let parent = temp.path().join("plain").canonicalize().unwrap();
        assert_eq!(repo.identity.ceiling.as_deref(), Some(parent.as_path()));
        assert!(repo.identity.confined);
        let command = work::normal_command(repo.target());
        let set = command
            .get_envs()
            .find(|(name, _)| *name == "GIT_CEILING_DIRECTORIES")
            .and_then(|(_, value)| value.map(OsStr::to_owned));
        assert_eq!(
            set,
            Some(ceiling_directories(
                std::env::var_os("GIT_CEILING_DIRECTORIES"),
                &parent
            ))
        );
    }

    /// A repository opened at a path that reaches it through a link, a
    /// linked folder above it (as macOS reaches every temporary folder
    /// through `/var`) or a link to its own folder, is the repository at its
    /// real root, as Git reports it, confined there: its root, Git
    /// directory and ceiling are the real folders, its check from the
    /// filesystem and Git's both find it the same, starting no write, and
    /// its reads run.
    #[cfg(unix)]
    #[test]
    fn an_open_through_a_link_is_the_repository_at_its_real_root() {
        let temp = tempfile::TempDir::new().unwrap();
        let base = temp.path().canonicalize().unwrap();
        let real = base.join("real");
        let root = real.join("repository");
        std::fs::create_dir_all(&root).unwrap();
        git(&root, &["init", "--quiet"]);
        git(
            &root,
            &["commit", "--quiet", "--allow-empty", "-m", "linked"],
        );
        std::os::unix::fs::symlink(&real, base.join("link")).unwrap();
        std::os::unix::fs::symlink(&root, base.join("repository-link")).unwrap();
        for at in [
            base.join("link").join("repository"),
            base.join("repository-link"),
        ] {
            let repo = GitRepository::open(&at).unwrap();
            let opened = at.display();
            assert_eq!(repo.path(), root, "{opened}");
            assert_eq!(repo.git_dir(), root.join(".git"), "{opened}");
            assert_eq!(repo.identity.root, root, "{opened}");
            assert_eq!(repo.identity.ceiling.as_deref(), Some(real.as_path()));
            assert!(repo.identity.confined, "{opened}");
            assert_eq!(repo.verify_at_path().unwrap(), FoundAtPath::Same);
            assert_eq!(repo.found_at_path().unwrap(), FoundAtPath::Same);
            assert!(repo.ensure_found_at_path().is_ok(), "{opened}");
            assert!(repo.status().unwrap().entries.is_empty(), "{opened}");
            assert_eq!(repo.branches().unwrap().len(), 1, "{opened}");
        }
    }

    /// `git <args>` failing with `stderr`, as [`run_git`] reports it.
    #[cfg(unix)]
    fn failed(args: &[&str], stderr: &[u8]) -> anyhow::Error {
        use std::os::unix::process::ExitStatusExt;
        let output = Output {
            status: std::process::ExitStatus::from_raw(128 << 8),
            stdout: Vec::new(),
            stderr: stderr.to_vec(),
        };
        checked_git_output(args, output).expect_err("a failed command")
    }

    /// A path with no repository is told apart in Git's own words, even
    /// where the mount point Git names holds a carriage return, which leaves
    /// only "b)" once read as a terminal leaves it; any other failure reports
    /// Git's output as a terminal leaves it.
    #[cfg(unix)]
    #[test]
    fn no_repository_is_found_in_git_s_own_words() {
        let boundary = b"fatal: not a git repository (or any parent up to mount point /mnt/a\rb)\nStopping at filesystem boundary (GIT_DISCOVERY_ACROSS_FILESYSTEM not set).\n";
        assert!(no_repository_found(boundary));
        assert!(no_repository_found(
            b"fatal: not a git repository: '.git'\n"
        ));
        let failure = failed(
            &["rev-parse", "--absolute-git-dir"],
            b"Checking (1/2)\rChecking (2/2)\rfatal: bad object HEAD\n",
        );
        assert!(
            !matches!(
                CoreError::from_anyhow(&failure),
                Some(CoreError::NotARepository { .. })
            ),
            "{failure}"
        );
        assert_eq!(
            failure.to_string(),
            "Git rev-parse failed: fatal: bad object HEAD"
        );
        // As an open reports them: the folder with no repository by its type,
        // whatever its message keeps.
        let open = failed(&["rev-parse", "--is-bare-repository"], boundary);
        assert!(
            matches!(
                CoreError::from_anyhow(&open),
                Some(CoreError::NotARepository { .. })
            ),
            "{open}"
        );
        assert_eq!(
            open.to_string(),
            "Git rev-parse failed: b)\nStopping at filesystem boundary (GIT_DISCOVERY_ACROSS_FILESYSTEM not set)."
        );
        // Git names the path it could not enter, so a folder called "not a
        // git repository", or one inside it, whose access was denied is that
        // failure, never a folder with no repository.
        for denied in [
            b"fatal: cannot change to '/x/not a git repository': Permission denied\n".as_slice(),
            b"fatal: cannot change to '/x/not a git repository/inner': Permission denied\n",
        ] {
            assert!(!no_repository_found(denied));
            let error = failed(&["rev-parse"], denied);
            assert!(
                !matches!(
                    CoreError::from_anyhow(&error),
                    Some(CoreError::NotARepository { .. })
                ),
                "{error}"
            );
            assert!(error.to_string().ends_with("Permission denied"), "{error}");
        }
    }

    /// A read whose `.git` is gone, as every command of an opened repository
    /// fails once it is: where the path Git names holds a carriage return,
    /// its message keeps only what follows it, as it did, with none of Git's
    /// "not a git repository", and the read is still told apart as finding no
    /// repository, by the type its failure carries, through any context.
    /// Telling it apart by the message, the tab stayed unmarked.
    #[cfg(unix)]
    #[test]
    fn a_read_finding_no_repository_is_told_apart_whatever_its_message_keeps() {
        let stderr = b"fatal: not a git repository: /a\rb/.git/worktrees/x\n";
        let error = failed(&["rev-parse", "--absolute-git-dir"], stderr);
        // Shown as it was before the type: Git's words as a terminal leaves
        // them, after ours.
        let shown = "Git rev-parse failed: b/.git/worktrees/x";
        assert_eq!(error.to_string(), shown);
        assert_eq!(format!("{error:#}"), shown);
        assert!(
            matches!(
                CoreError::from_anyhow(&error),
                Some(CoreError::NotARepository { .. })
            ),
            "{error}"
        );
        assert!(finds_no_repository(&error), "{error:#}");
        let resolved = error.context("Resolve Git administration directory");
        assert_eq!(
            format!("{resolved:#}"),
            format!("Resolve Git administration directory: {shown}")
        );
        assert!(finds_no_repository(&resolved), "{resolved:#}");
        // Another failure carries no type, and its message alone decides.
        let other = failed(&["status"], b"fatal: index file corrupt\n");
        assert!(!finds_no_repository(&other), "{other:#}");
        assert!(finds_no_repository(&anyhow::anyhow!(
            "fatal: not a git repository (or any of the parent directories): .git"
        )));
    }

    #[cfg(unix)]
    #[test]
    fn passive_deadline_includes_pipe_holders_after_parent_exit() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 0.3 & exit 0"]);
        let started = Instant::now();
        let error = bounded_output(command, Duration::from_millis(30)).unwrap_err();
        assert!(error.to_string().contains("time limit"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn passive_deadline_joins_readers_with_detached_pipe_holders() {
        let (fixture, command) = process_io::fixtures::DetachedPipeHolder::command(false);
        let started = Instant::now();
        let error = bounded_output(command, Duration::from_millis(300)).unwrap_err();
        fixture.wait_ready();
        assert!(error.to_string().contains("time limit"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn object_timeout_joins_its_reader_with_detached_pipe_holders() {
        let (fixture, command) = process_io::fixtures::DetachedPipeHolder::command(false);
        let reader = BatchReader::spawn_command(command, Duration::from_millis(30)).unwrap();
        fixture.wait_ready();
        let started = Instant::now();
        let error = reader.read_object(&"0".repeat(40), "blob").unwrap_err();
        assert!(error.to_string().contains("time limit"));
        drop(reader);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn command_deadline_terminates_a_child_and_its_pipe_holding_descendant() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 10 & wait"]);
        let started = Instant::now();
        let error = bounded_output(command, Duration::from_millis(30)).unwrap_err();
        assert!(error.to_string().contains("time limit"));
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    #[test]
    fn stalled_object_response_times_out_and_reaps_its_reader() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "read line; sleep 10"]);
        let started = Instant::now();
        let reader = BatchReader::spawn_command(command, Duration::from_millis(30)).unwrap();
        let error = reader.read_object(&"0".repeat(40), "blob").unwrap_err();
        assert!(error.to_string().contains("time limit"));
        drop(reader);
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    #[cfg(unix)]
    use process_io::fixtures::shell;

    /// Each stream is kept whole up to its cap and the read is refused one
    /// byte past it, in the words callers show. Far past it the reader has
    /// closed its end, so the writer fails and the read still ends at once.
    #[cfg(unix)]
    #[test]
    fn passive_output_is_kept_up_to_its_caps_and_refused_past_them() {
        let read = |script: &str| bounded_output(shell(script), GIT_TIMEOUT);
        let kept = read("head -c 131072 /dev/zero >&2").unwrap();
        assert!(kept.status.success());
        assert_eq!(kept.stderr.len(), 128 * 1024);
        assert!(kept.stdout.is_empty());
        let started = Instant::now();
        for past in [
            "head -c 131073 /dev/zero >&2",
            "head -c 134217729 /dev/zero",
            "head -c 4194304 /dev/zero >&2; exit 0",
        ] {
            let error = read(past).unwrap_err();
            assert_eq!(
                error.to_string(),
                "Git command output exceeded its memory limit",
                "{past}"
            );
        }
        assert!(started.elapsed() < GIT_TIMEOUT);
    }

    /// A read whose inspection is already cancelled starts no process: this
    /// program does not exist, and starting it would fail in other words.
    #[test]
    fn a_cancelled_inspection_starts_no_process() {
        let cancellation = HistoryCancellation::default();
        let inside = cancellation.clone();
        let error = run_cancellable_inspection(cancellation, || {
            inside.cancel();
            bounded_output(Command::new("/nonexistent/gitturtle-fixture"), GIT_TIMEOUT)
        })
        .unwrap_err();
        assert_eq!(error.to_string(), "Repository inspection cancelled");
    }

    /// A read leaves no child behind to wait for, whether it succeeded, ran
    /// out of time or was cancelled; and a child that closes both streams and
    /// lingers is not complete: its read ends at the deadline, in the words
    /// a sub-second limit has.
    #[cfg(unix)]
    #[test]
    fn a_passive_read_leaves_no_child_to_wait_for() {
        use process_io::fixtures::{still_a_child, written_line};
        let output = bounded_output(shell("echo $$"), GIT_TIMEOUT).unwrap();
        assert!(!still_a_child(&String::from_utf8_lossy(&output.stdout)));

        let temp = tempfile::tempdir().unwrap();
        let lingering = |name: &str| {
            let pid = temp.path().join(name);
            let mut command = shell("echo $$ > \"$1\"; exec >&- 2>&-; sleep 10");
            command.arg(&pid);
            (pid, command)
        };
        let (pid, command) = lingering("deadline");
        let started = Instant::now();
        let error = bounded_output(command, Duration::from_millis(300)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Git read exceeded its 0 second time limit"
        );
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!still_a_child(&written_line(&pid)));

        let (pid, command) = lingering("cancel");
        let cancellation = HistoryCancellation::default();
        let worker = {
            let cancellation = cancellation.clone();
            thread::spawn(move || {
                run_cancellable_inspection(cancellation, || bounded_output(command, GIT_TIMEOUT))
            })
        };
        let child = written_line(&pid);
        let started = Instant::now();
        cancellation.cancel();
        let error = worker.join().unwrap().unwrap_err();
        assert_eq!(error.to_string(), "Repository inspection cancelled");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!still_a_child(&child));
    }

    /// A deadline and a cancel kill the child's whole group, not the child
    /// alone: the descendant never gets to leave its marker.
    #[cfg(unix)]
    #[test]
    fn a_passive_deadline_and_a_cancel_kill_the_child_s_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let with_descendant = |name: &str| {
            let marker = temp.path().join(name);
            let mut command = shell("(sleep 0.3; touch \"$1\") & wait");
            command.arg(&marker);
            (marker, command)
        };
        let (after_deadline, command) = with_descendant("deadline");
        let error = bounded_output(command, Duration::from_millis(30)).unwrap_err();
        assert!(error.to_string().contains("time limit"), "{error}");

        let (after_cancel, command) = with_descendant("cancel");
        let cancellation = HistoryCancellation::default();
        let trigger = {
            let cancellation = cancellation.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(30));
                cancellation.cancel();
            })
        };
        let error =
            run_cancellable_inspection(cancellation, || bounded_output(command, GIT_TIMEOUT))
                .unwrap_err();
        trigger.join().unwrap();
        assert_eq!(error.to_string(), "Repository inspection cancelled");

        thread::sleep(Duration::from_millis(350));
        assert!(!after_deadline.exists());
        assert!(!after_cancel.exists());
    }

    /// The order of the passive wait, as its doc says it: the columns are
    /// cancelled, a failed wait, complete and past the deadline.
    #[test]
    fn the_passive_wait_judges_a_cancel_then_its_failure_then_completion_then_the_deadline() {
        use WaitStep::{Cancelled, Complete, TimedOut, Wait, WaitFailed};
        for ((cancelled, wait_failed, complete, timed_out), step) in [
            ((false, false, false, false), Wait),
            ((false, false, false, true), TimedOut),
            ((false, false, true, false), Complete),
            ((false, false, true, true), Complete),
            ((false, true, false, false), WaitFailed),
            ((false, true, false, true), WaitFailed),
            ((false, true, true, false), WaitFailed),
            ((false, true, true, true), WaitFailed),
            ((true, false, false, false), Cancelled),
            ((true, false, false, true), Cancelled),
            ((true, false, true, false), Cancelled),
            ((true, false, true, true), Cancelled),
            ((true, true, false, false), Cancelled),
            ((true, true, false, true), Cancelled),
            ((true, true, true, false), Cancelled),
            ((true, true, true, true), Cancelled),
        ] {
            assert_eq!(
                passive_wait_step(cancelled, wait_failed, complete, timed_out),
                step,
                "cancelled {cancelled}, wait failed {wait_failed}, complete {complete}, past the deadline {timed_out}"
            );
        }
    }

    /// A seam for one wait and the count its owned threads hold: 1 once every
    /// one of them has ended.
    #[cfg(unix)]
    fn seam(
        tick: Duration,
        exit: process_io::ExitWatch,
        fault: Option<process_io::Fault>,
    ) -> (WaitSeam, Arc<()>) {
        let seam = WaitSeam {
            exit,
            fault,
            ..WaitSeam::new(tick)
        };
        let owned = Arc::clone(&seam.owned);
        (seam, owned)
    }

    /// A read with no cancellation to look for wakes for nothing but its
    /// events: with its tick and its deadline both at ten seconds it still
    /// ends as its child and both streams do, whichever ends last. A child
    /// that exits at once, one that closes both streams and exits later, and
    /// one whose descendant keeps the streams after it and then lets go.
    #[cfg(unix)]
    #[test]
    fn a_passive_read_ends_with_its_child_and_streams_at_no_tick() {
        let long = Duration::from_secs(10);
        for (script, shown, code) in [
            ("printf done; exit 3", "done", 3),
            ("printf early; exec >&- 2>&-; sleep 0.2", "early", 0),
            ("(sleep 0.2; printf late) & printf first", "firstlate", 0),
        ] {
            let (seam, owned) = seam(long, process_io::ExitWatch::Readiness, None);
            let started = Instant::now();
            let output = bounded_output_with(shell(script), long, seam).unwrap();
            let elapsed = started.elapsed();
            assert!(elapsed < Duration::from_secs(2), "{script}: {elapsed:?}");
            assert_eq!(output.status.code(), Some(code), "{script}");
            assert_eq!(text(&output.stdout), shown, "{script}");
            assert_eq!(Arc::strong_count(&owned), 1, "{script}");
        }
    }

    /// An exit report is a hint. One with no exit behind it, like no helper
    /// to report at all, leaves the wait asking at every tick, and the status
    /// it returns is still the child's own.
    #[cfg(unix)]
    #[test]
    fn a_false_exit_report_leaves_the_wait_polling_for_the_status() {
        use process_io::{ExitWatch, Fault};
        for (exit, fault) in [
            (ExitWatch::ReportsEarly, None),
            (ExitWatch::Poll, None),
            (
                ExitWatch::Readiness,
                Some(Fault::CannotStart(WaitPart::Exit)),
            ),
        ] {
            let (seam, owned) = seam(PASSIVE_WAIT_TICK, exit, fault);
            let started = Instant::now();
            let command = shell("printf kept; exec >&- 2>&-; sleep 0.2; exit 3");
            let output = bounded_output_with(command, GIT_TIMEOUT, seam).unwrap();
            let elapsed = started.elapsed();
            assert!(elapsed < Duration::from_secs(2), "{exit:?}: {elapsed:?}");
            assert_eq!(output.status.code(), Some(3), "{exit:?}");
            assert_eq!(text(&output.stdout), "kept", "{exit:?}");
            assert_eq!(Arc::strong_count(&owned), 1, "{exit:?}");
        }
    }

    /// A report that arrives while the child is only stopped, as one platform
    /// is said to give, is never taken for an exit to block on: the wait runs
    /// to its deadline, and the child is killed and reaped then. With the
    /// real helper the same holds, whether or not it reports the stop.
    #[cfg(unix)]
    #[test]
    fn a_report_for_a_stopped_child_leaves_the_wait_to_its_deadline() {
        use process_io::fixtures::{still_a_child, written_line};
        use rustix::process::{Pid, Signal, kill_process};
        for exit in [
            process_io::ExitWatch::ReportsEarly,
            process_io::ExitWatch::Readiness,
        ] {
            let temp = tempfile::tempdir().unwrap();
            let pid = temp.path().join("pid");
            let mut command = shell("echo $$ > \"$1\"; exec >&- 2>&-; kill -STOP $$; sleep 10");
            command.arg(&pid);
            // A wait that blocked on the stopped child would never return:
            // at this test's limit the child is killed, which ends it.
            let (returned, limit) = mpsc::channel::<()>();
            let release = {
                let pid = pid.clone();
                thread::spawn(move || {
                    if limit.recv_timeout(Duration::from_secs(5))
                        == Err(mpsc::RecvTimeoutError::Timeout)
                        && let Some(child) = Pid::from_raw(written_line(&pid).parse().unwrap())
                    {
                        let _ = kill_process(child, Signal::KILL);
                    }
                })
            };
            let (seam, owned) = seam(PASSIVE_WAIT_TICK, exit, None);
            let started = Instant::now();
            let result = bounded_output_with(command, Duration::from_millis(400), seam);
            let elapsed = started.elapsed();
            drop(returned);
            release.join().unwrap();
            assert_eq!(
                result.unwrap_err().to_string(),
                "Git read exceeded its 0 second time limit",
                "{exit:?}"
            );
            assert!(elapsed < Duration::from_secs(2), "{exit:?}: {elapsed:?}");
            assert!(!still_a_child(&written_line(&pid)), "{exit:?}");
            assert_eq!(Arc::strong_count(&owned), 1, "{exit:?}");
        }
    }

    /// The reap is the last thing a read does to its child, however it
    /// learns of the exit: from its helper, by asking at every tick, or by
    /// asking because its helper could not start. A child that has exited
    /// while a descendant still holds its pipes stays unreaped, its process
    /// ID and its group's still its own for a kill at the deadline, until the
    /// read is complete; a wait that asked sooner reaped it within a tick.
    ///
    /// The descendant holds the pipes until this test lets it go, so the look
    /// races nothing: a tenth of a second after the exit, long after a wait
    /// that took the status there would have reaped the child, it is still
    /// this process's to wait for, and it is reaped once the read returns.
    /// Left alone the descendant lets go by itself, so nothing can hang.
    #[cfg(unix)]
    #[test]
    fn a_passive_read_reaps_its_exited_child_only_once_it_is_complete() {
        use process_io::fixtures::{ChildState, child_state, written_line};
        use process_io::{ExitWatch, Fault};
        let modes = [
            (ExitWatch::Readiness, None),
            (ExitWatch::Poll, None),
            (
                ExitWatch::Readiness,
                Some(Fault::CannotStart(WaitPart::Exit)),
            ),
        ];
        let seen = modes.map(|(exit, fault)| {
            let temp = tempfile::tempdir().unwrap();
            let (pid, release) = (temp.path().join("pid"), temp.path().join("release"));
            let mut command = shell(
                "echo $$ > \"$1\"; \
                 (i=0; while [ ! -e \"$2\" ] && [ $i -lt 300 ]; do sleep 0.01; i=$((i+1)); done) & \
                 exit 0",
            );
            command.arg(&pid).arg(&release);
            let (seam, _) = seam(PASSIVE_WAIT_TICK, exit, fault);
            let worker = thread::spawn(move || bounded_output_with(command, GIT_TIMEOUT, seam));
            let child = written_line(&pid);
            let started = Instant::now();
            while child_state(&child) == ChildState::Running
                && started.elapsed() < Duration::from_secs(3)
            {
                thread::sleep(Duration::from_millis(1));
            }
            thread::sleep(Duration::from_millis(100));
            let held = child_state(&child);
            std::fs::write(&release, "").unwrap();
            let output = worker.join().unwrap().unwrap();
            assert!(output.status.success(), "{exit:?}, {fault:?}");
            (exit, fault, held, child_state(&child))
        });
        // Every way of waiting at once, so that a failure names each one
        // that reaped its child early.
        assert_eq!(
            seen,
            modes.map(|(exit, fault)| (exit, fault, ChildState::Exited, ChildState::Reaped))
        );
    }

    /// The child that stays unreaped still leads its group, so the deadline's
    /// kill reaches the descendant that outlived it: the descendant never
    /// leaves its marker, and the child is reaped after that kill.
    #[cfg(unix)]
    #[test]
    fn a_passive_deadline_kills_the_descendants_of_a_child_that_has_exited() {
        use process_io::fixtures::{ChildState, child_state, written_line};
        let temp = tempfile::tempdir().unwrap();
        let (pid, marker) = (temp.path().join("pid"), temp.path().join("marker"));
        let mut command = shell("echo $$ > \"$1\"; (sleep 0.4; touch \"$2\") & exit 0");
        command.arg(&pid).arg(&marker);
        let error = bounded_output(command, Duration::from_millis(150)).unwrap_err();
        assert!(error.to_string().contains("time limit"), "{error}");
        assert_eq!(child_state(&written_line(&pid)), ChildState::Reaped);
        thread::sleep(Duration::from_millis(450));
        assert!(!marker.exists());
    }

    /// Every thread a read started has ended when it returns, after a
    /// deadline that left a helper in another session holding both pipes and
    /// after a cancel with the child alive, as after a success.
    #[cfg(unix)]
    #[test]
    fn a_passive_read_has_ended_every_thread_it_started_when_it_returns() {
        let (fixture, command) = process_io::fixtures::DetachedPipeHolder::command(false);
        let (waited, owned) = seam(PASSIVE_WAIT_TICK, process_io::ExitWatch::Readiness, None);
        let error = bounded_output_with(command, Duration::from_millis(300), waited).unwrap_err();
        let held = Arc::strong_count(&owned);
        fixture.wait_ready();
        assert!(error.to_string().contains("time limit"), "{error}");
        assert_eq!(held, 1);

        let (waited, owned) = seam(PASSIVE_WAIT_TICK, process_io::ExitWatch::Readiness, None);
        let cancellation = HistoryCancellation::default();
        let trigger = {
            let cancellation = cancellation.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(30));
                cancellation.cancel();
            })
        };
        let started = Instant::now();
        let error = run_cancellable_inspection(cancellation, || {
            bounded_output_with(shell("sleep 10"), GIT_TIMEOUT, waited)
        })
        .unwrap_err();
        let held = Arc::strong_count(&owned);
        trigger.join().unwrap();
        assert_eq!(error.to_string(), "Repository inspection cancelled");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(held, 1);
    }

    /// A reader that cannot start is an error and never a child left
    /// running: the read fails, has ended what it did start, and the child's
    /// group is killed before it can leave its marker, which is what shows
    /// that the read did not wait for it.
    #[cfg(unix)]
    #[test]
    fn a_passive_reader_that_cannot_start_leaves_no_child_running() {
        let temp = tempfile::tempdir().unwrap();
        let mut markers = Vec::new();
        for (name, part) in [("output", WaitPart::Output), ("error", WaitPart::Error)] {
            let marker = temp.path().join(name);
            let mut command = shell("sleep 0.3; touch \"$1\"");
            command.arg(&marker);
            markers.push(marker);
            let (seam, owned) = seam(
                PASSIVE_WAIT_TICK,
                process_io::ExitWatch::Readiness,
                Some(process_io::Fault::CannotStart(part)),
            );
            let error = bounded_output_with(command, GIT_TIMEOUT, seam).unwrap_err();
            assert!(
                error
                    .to_string()
                    .starts_with("Unable to start a Git pipe reader: "),
                "{name}: {error}"
            );
            assert_eq!(Arc::strong_count(&owned), 1, "{name}");
        }
        thread::sleep(Duration::from_millis(350));
        for marker in markers {
            assert!(!marker.exists(), "{}", marker.display());
        }
    }

    /// A reader that panics says that it ended as one that returns does, so
    /// the read ends with its child instead of at its deadline, ten seconds
    /// away here with no tick before it, and reports the reader.
    #[cfg(unix)]
    #[test]
    fn a_passive_reader_s_panic_ends_the_read_and_is_its_error() {
        let long = Duration::from_secs(10);
        for (part, stopped) in [
            (WaitPart::Output, "Git output reader stopped"),
            (WaitPart::Error, "Git error reader stopped"),
        ] {
            let (seam, owned) = seam(
                long,
                process_io::ExitWatch::Readiness,
                Some(process_io::Fault::Panics(part)),
            );
            let started = Instant::now();
            let error = bounded_output_with(shell("sleep 0.2"), long, seam).unwrap_err();
            let elapsed = started.elapsed();
            assert_eq!(error.to_string(), stopped);
            assert!(elapsed < Duration::from_secs(2), "{stopped}: {elapsed:?}");
            assert_eq!(Arc::strong_count(&owned), 1, "{stopped}");
        }
    }

    #[test]
    fn failed_read_reports_redact_echoed_credentials_and_strip_bidi_controls() {
        let stderr = concat!(
            "fatal: invalid 'status.showUntrackedFiles' value: ",
            "'https://user:s3cr3t@example.invalid/repo.git?token=rawtok ",
            "\u{202A}a\u{202B}b\u{202C}c\u{202D}d\u{202E}txt.exe",
            "\u{2066}e\u{2067}f\u{2068}g\u{2069} 🐢'\n"
        );
        let failure = git_failure(
            stderr.as_bytes(),
            format!("Git status failed: {}", reported(stderr.as_bytes()).trim()),
        );
        let report = format!("{failure:#}");
        let summary = failure_summary(&failure).expect("fatal summary");
        for shown in [&report, &summary] {
            assert!(!shown.contains("s3cr3t"), "leaked password in {shown:?}");
            assert!(!shown.contains("rawtok"), "leaked token in {shown:?}");
            assert!(
                shown.contains("[redacted]"),
                "missing redaction in {shown:?}"
            );
            assert!(
                !shown
                    .chars()
                    .any(|ch| matches!(ch, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')),
                "bidi control survived in {shown:?}"
            );
            assert!(shown.contains("txt.exe"), "lost visible text in {shown:?}");
            assert!(shown.contains("🐢"), "lost normal Unicode in {shown:?}");
        }

        // Bidi override inside a credential marker cannot bypass redaction.
        let spoofed = "fatal: pass\u{202E}word=MY_HIDDEN_VAL";
        let cleaned = reported(spoofed.as_bytes());
        assert!(!cleaned.contains("MY_HIDDEN_VAL"), "{cleaned:?}");
        assert!(cleaned.contains("password=[redacted]"), "{cleaned:?}");
    }

    #[test]
    fn all_history_excludes_refs_stash() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("README.md"), "initial\n").unwrap();
        git(dir.path(), &["add", "README.md"]);
        git(dir.path(), &["commit", "-q", "-m", "initial"]);
        let repo = GitRepository::open(dir.path()).unwrap();
        std::fs::write(dir.path().join("README.md"), "wip stashed change\n").unwrap();
        git(dir.path(), &["stash", "push", "-m", "secret stash commit"]);
        let stash_oid = String::from_utf8(
            Command::new("git")
                .args(["rev-parse", "refs/stash"])
                .current_dir(dir.path())
                .output()
                .unwrap()
                .stdout,
        )
        .unwrap()
        .trim()
        .to_owned();
        assert!(!stash_oid.is_empty());

        let commits = repo.history(50).unwrap();
        assert!(
            commits.iter().all(|c| c.oid != stash_oid),
            "history() must exclude refs/stash"
        );
        let cancel = HistoryCancellation::default();
        let mut traversal = repo
            .history_traversal(&HistoryScope::AllRefs, &cancel)
            .unwrap();
        if let HistoryScope::PinnedRefs(refs) = traversal.scope() {
            assert!(
                refs.iter().all(|oid| oid != &stash_oid),
                "pinned AllRefs scope must exclude refs/stash"
            );
        }
        let page = traversal.next_page(50, &cancel).unwrap();
        assert!(
            page.commits.iter().all(|c| c.oid != stash_oid),
            "AllRefs traversal must exclude refs/stash"
        );
    }

    #[test]
    fn unstable_fs_helpers_recognize_fat_exfat_fuse_and_smb() {
        for magic in [
            0x4d44_i64,
            0x2011_BAB0,
            0x6573_5546,
            0x6573_5543,
            0x517B,
            0xFE53_4D42,
            0xFF53_4D42,
        ] {
            assert!(is_unstable_linux_fs_magic(magic), "magic {magic:#x}");
        }
        assert!(!is_unstable_linux_fs_magic(0xEF53)); // ext4
        assert!(!is_unstable_linux_fs_magic(0x9123_683E)); // btrfs

        for name in [
            "msdos", "exfat", "fuse", "fusefs", "macfuse", "osxfuse", "fuse-t", "smbfs", "webdav",
        ] {
            assert!(is_unstable_macos_fs_name(name), "fs {name}");
        }
        assert!(!is_unstable_macos_fs_name("apfs"));
        assert!(!is_unstable_macos_fs_name("hfs"));
    }

    #[test]
    fn index_blob_oid_reads_staged_blob_passively() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("README.md"), "initial\n").unwrap();
        git(dir.path(), &["add", "README.md"]);
        git(dir.path(), &["commit", "-q", "-m", "initial"]);
        let repo = GitRepository::open(dir.path()).unwrap();
        let first = repo.index_blob_oid(Path::new("README.md")).unwrap();
        assert!(first.is_some());
        std::fs::write(dir.path().join("README.md"), "unstaged edit\n").unwrap();
        let still_first = repo.index_blob_oid(Path::new("README.md")).unwrap();
        assert_eq!(still_first, first);
        git(dir.path(), &["add", "README.md"]);
        let second = repo.index_blob_oid(Path::new("README.md")).unwrap();
        assert!(second.is_some());
        assert_ne!(second, first);
        assert_eq!(
            repo.index_blob_oid(Path::new("nonexistent.txt")).unwrap(),
            None
        );
    }

    #[test]
    fn batch_pool_supports_two_concurrent_readers_and_bounds_idle_count() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("a.txt"), "alpha\n").unwrap();
        std::fs::write(dir.path().join("b.txt"), "beta\n").unwrap();
        git(dir.path(), &["add", "a.txt", "b.txt"]);
        git(dir.path(), &["commit", "-q", "-m", "initial"]);
        let repo = GitRepository::open(dir.path()).unwrap();
        let oid_a = repo.index_blob_oid(Path::new("a.txt")).unwrap().unwrap();
        let oid_b = repo.index_blob_oid(Path::new("b.txt")).unwrap().unwrap();

        let barrier = Arc::new(std::sync::Barrier::new(2));
        let repo_a = repo.clone();
        let repo_b = repo.clone();
        let b1 = Arc::clone(&barrier);
        let b2 = Arc::clone(&barrier);
        let h1 = thread::spawn(move || {
            let mut lease = repo_a.batch.checkout(repo_a.target(), None).unwrap();
            b1.wait();
            let (bytes, clean) = lease.reader().read_object_checked(&oid_a, "blob", None);
            assert!(clean);
            lease.mark_clean();
            assert_eq!(bytes.unwrap(), b"alpha\n");
        });
        let h2 = thread::spawn(move || {
            let mut lease = repo_b.batch.checkout(repo_b.target(), None).unwrap();
            b2.wait();
            let (bytes, clean) = lease.reader().read_object_checked(&oid_b, "blob", None);
            assert!(clean);
            lease.mark_clean();
            assert_eq!(bytes.unwrap(), b"beta\n");
        });
        h1.join().unwrap();
        h2.join().unwrap();
        assert_eq!(repo.batch.idle_count(), BATCH_POOL_LIMIT);
    }

    #[test]
    fn blob_bounded_and_independent_pair_keep_pool_warm_and_isolate_errors() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("small.txt"), "hello world\n").unwrap();
        std::fs::write(dir.path().join("big.txt"), vec![b'x'; 2048]).unwrap();
        git(dir.path(), &["add", "small.txt", "big.txt"]);
        git(dir.path(), &["commit", "-q", "-m", "initial"]);
        let repo = GitRepository::open(dir.path()).unwrap();
        let small = repo
            .index_blob_oid(Path::new("small.txt"))
            .unwrap()
            .unwrap();
        let big = repo.index_blob_oid(Path::new("big.txt")).unwrap().unwrap();
        let commit_oid = repo.history(1).unwrap()[0].oid.clone();
        let missing = "0".repeat(40);

        // Size refusal stays protocol-clean and returns reader to the pool.
        assert_eq!(
            repo.blob_bounded(&big, 1024, None).unwrap(),
            BoundedBlob::TooLarge(2048)
        );
        assert_eq!(repo.batch.idle_count(), 1);
        assert_eq!(
            repo.blob_bounded(&small, 1024, None).unwrap(),
            BoundedBlob::Bytes(b"hello world\n".to_vec())
        );
        assert_eq!(repo.batch.idle_count(), 1);

        // Missing or wrong-type one side never blocks the valid other side.
        let [left, right] =
            repo.blobs_bounded_independent([Some((&missing, None)), Some((&small, None))], 1024);
        assert!(left.unwrap().is_err());
        assert_eq!(
            right.unwrap().unwrap(),
            BoundedBlob::Bytes(b"hello world\n".to_vec())
        );

        let [left, right] = repo
            .blobs_bounded_independent([Some((&commit_oid, None)), Some((&small, Some(12)))], 1024);
        assert!(left.unwrap().is_err());
        assert_eq!(
            right.unwrap().unwrap(),
            BoundedBlob::Bytes(b"hello world\n".to_vec())
        );

        let [left, right] = repo
            .blobs_bounded_independent([Some((&big, Some(2048))), Some((&small, Some(12)))], 1024);
        assert_eq!(left.unwrap().unwrap(), BoundedBlob::TooLarge(2048));
        assert_eq!(
            right.unwrap().unwrap(),
            BoundedBlob::Bytes(b"hello world\n".to_vec())
        );
        assert_eq!(repo.batch.idle_count(), 1);
    }

    #[cfg(unix)]
    #[test]
    fn batch_reply_wakes_promptly_on_history_cancellation() {
        let mut command = Command::new("sh");
        command.args(["-c", "read -r _line; sleep 10"]);
        let reader = BatchReader::spawn_command(command, Duration::from_secs(10)).unwrap();
        let cancel = HistoryCancellation::default();
        let trigger = cancel.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(60));
            trigger.cancel();
        });
        let started = Instant::now();
        let (result, clean) = reader.request_header_checked(&"a".repeat(40), "blob", Some(&cancel));
        let elapsed = started.elapsed();
        canceller.join().unwrap();
        assert!(!clean);
        let err = result.unwrap_err();
        assert!(matches!(
            err.downcast_ref::<CoreError>(),
            Some(CoreError::ReadCancelled)
        ));
        assert!(
            elapsed < Duration::from_secs(2),
            "cancellation waited too long: {elapsed:?}"
        );
        drop(reader);
    }

    #[test]
    fn has_commit_graph_tracks_objects_info_files() {
        let dir = tempfile::tempdir().unwrap();
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(dir.path().join("README.md"), "initial\n").unwrap();
        git(dir.path(), &["add", "README.md"]);
        git(dir.path(), &["commit", "-q", "-m", "initial"]);
        let repo = GitRepository::open(dir.path()).unwrap();
        assert!(!repo.has_commit_graph());
        git(dir.path(), &["commit-graph", "write", "--reachable"]);
        assert!(repo.has_commit_graph());
    }

    #[test]
    fn passive_git_command_enforces_isolation_and_no_lazy_fetch_policy() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = git_command(GitTarget::unconfined(dir.path()));
        let args: Vec<&str> = cmd.get_args().filter_map(|a| a.to_str()).collect();
        assert!(args.contains(&"--no-pager"));
        assert!(args.contains(&"--no-optional-locks"));
        assert!(args.contains(&"core.fsmonitor=false"));
        assert!(args.contains(&"gc.auto=0"));
        assert!(args.contains(&"maintenance.auto=false"));
        assert!(args.contains(&"protocol.allow=never"));
        assert!(args.contains(&"credential.helper="));

        let envs: std::collections::HashMap<&OsStr, Option<&OsStr>> = cmd.get_envs().collect();
        assert_eq!(
            envs.get(OsStr::new("GIT_OPTIONAL_LOCKS")),
            Some(&Some(OsStr::new("0")))
        );
        assert_eq!(
            envs.get(OsStr::new("GIT_NO_LAZY_FETCH")),
            Some(&Some(OsStr::new("1")))
        );
        assert_eq!(
            envs.get(OsStr::new("GIT_NO_REPLACE_OBJECTS")),
            Some(&Some(OsStr::new("1")))
        );
        assert_eq!(
            envs.get(OsStr::new("GIT_TERMINAL_PROMPT")),
            Some(&Some(OsStr::new("0")))
        );
        assert_eq!(
            envs.get(OsStr::new("GIT_CONFIG_NOSYSTEM")),
            Some(&Some(OsStr::new("1")))
        );
        assert_eq!(
            envs.get(OsStr::new("GIT_CONFIG_GLOBAL")),
            Some(&Some(null_device()))
        );
        for scrubbed in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
            "GIT_EXTERNAL_DIFF",
        ] {
            assert_eq!(
                envs.get(OsStr::new(scrubbed)),
                Some(&None),
                "passive command must scrub {scrubbed}"
            );
        }
    }
}

#[cfg(not(unix))]
fn null_device() -> &'static OsStr {
    OsStr::new("NUL")
}
