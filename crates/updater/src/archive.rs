//! Bounded pure-Rust `.tar.gz` extractor, ELF64 executable inspector, and
//! `--build-info` JSON identity verifier (`docs/updater.md` Section 7.2).

use std::collections::{HashMap, HashSet};
use std::io::{self, Cursor, Read, Seek, SeekFrom};

use flate2::read::GzDecoder;

use crate::error::UpdaterError;
use crate::manifest::{
    LINUX_TARGET_AARCH64, LINUX_TARGET_X86_64, LinuxManifest, parse_unique_json_object,
};
use crate::url::{MAX_ARCHIVE_ENTRIES, MAX_EXPANDED_ARCHIVE_BYTES};

const TAR_BLOCK_SIZE: usize = 512;
const MAX_LONGNAME_BYTES: usize = 4_096;
const MAX_PATH_DEPTH: usize = 16;
const MAX_TRAILING_ZERO_BYTES: usize = 64 * 1024;
const COPY_BUF_BYTES: usize = 64 * 1024;

/// Maximum `--build-info` stdout + stderr size (`docs/updater.md` Section 7.2 step 6).
pub const MAX_BUILD_INFO_BYTES: usize = 16 * 1024;

const SKIPPED_HELPERS: &[&str] = &["install.py", "package_identity.py", "SHA256SUMS"];
const REQUIRED_MEMBERS: &[&str] = &["bin/gitturtle", "build-info.json", "README.md"];

const ELF_HEADER_SIZE: usize = 64;
const ELF_PHDR_SIZE: usize = 56;
const ELF_DYN_SIZE: usize = 16;
const ELF_MAX_PHNUM: u16 = 1_024;
const ELF_MAX_INTERP_BYTES: u64 = 4_096;
const ELF_MAX_DYNAMIC_BYTES: u64 = 16 * 1024 * 1024;

const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;
const EV_CURRENT_U8: u8 = 1;
const EV_CURRENT_U32: u32 = 1;
const ET_EXEC: u16 = 2;
const ET_DYN: u16 = 3;
const EM_X86_64: u16 = 62;
const EM_AARCH64: u16 = 183;
const PT_DYNAMIC: u32 = 2;
const PT_INTERP: u32 = 3;
const DT_NULL: i64 = 0;
const DT_RPATH: i64 = 15;
const DT_RUNPATH: i64 = 29;

/// Summary of allowlisted runtime files extracted from a Linux release archive.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtractedBundle {
    /// Relative paths (without `<bundle_stem>/`) of all extracted regular files.
    pub files: Vec<String>,
    /// Extracted relative paths under `licenses/`.
    pub license_files: Vec<String>,
    /// Extracted relative paths under `icons/`.
    pub icon_files: Vec<String>,
    /// Total expanded file bytes across allowlisted and skipped regular members.
    pub expanded_bytes: u64,
    /// Total tar header entries processed.
    pub entries: usize,
}

/// Validates a `.tar.gz` stream in memory without writing to disk, enforcing all
/// production byte, entry, type, permission, and allowlist invariants.
pub fn validate_tar_gz_stream<R: Read>(
    reader: R,
    expected_bundle_stem: &str,
) -> Result<ExtractedBundle, UpdaterError> {
    process_tar_gz(
        reader,
        expected_bundle_stem,
        MAX_EXPANDED_ARCHIVE_BYTES,
        MAX_ARCHIVE_ENTRIES,
        &mut DiscardSink,
    )
}

/// Safely extracts an already-verified `.tar.gz` stream into `stage_dir_fd` using
/// fd-relative `mkdirat` / `openat(..., O_NOFOLLOW | O_CREAT | O_EXCL | O_CLOEXEC)`.
#[cfg(unix)]
pub fn extract_tar_gz_to_dir<R: Read>(
    reader: R,
    stage_dir_fd: rustix::fd::BorrowedFd<'_>,
    expected_bundle_stem: &str,
) -> Result<ExtractedBundle, UpdaterError> {
    extract_tar_gz_to_dir_with_limits(
        reader,
        stage_dir_fd,
        expected_bundle_stem,
        MAX_EXPANDED_ARCHIVE_BYTES,
        MAX_ARCHIVE_ENTRIES,
    )
}

/// Same as [`extract_tar_gz_to_dir`] with caller-supplied byte and entry ceilings
/// (bounded above by the production constants).
#[cfg(unix)]
pub fn extract_tar_gz_to_dir_with_limits<R: Read>(
    reader: R,
    stage_dir_fd: rustix::fd::BorrowedFd<'_>,
    expected_bundle_stem: &str,
    max_expanded_bytes: u64,
    max_entries: usize,
) -> Result<ExtractedBundle, UpdaterError> {
    let mut sink = UnixDirSink {
        root_fd: stage_dir_fd,
    };
    process_tar_gz(
        reader,
        expected_bundle_stem,
        max_expanded_bytes.min(MAX_EXPANDED_ARCHIVE_BYTES),
        max_entries.min(MAX_ARCHIVE_ENTRIES),
        &mut sink,
    )
}

trait ExtractSink {
    fn ensure_dir(&mut self, rel_segments: &[&str]) -> Result<(), UpdaterError>;
    fn write_file(
        &mut self,
        rel_segments: &[&str],
        executable: bool,
        size: u64,
        reader: &mut dyn Read,
    ) -> Result<(), UpdaterError>;
}

struct DiscardSink;

impl ExtractSink for DiscardSink {
    fn ensure_dir(&mut self, _rel_segments: &[&str]) -> Result<(), UpdaterError> {
        Ok(())
    }

    fn write_file(
        &mut self,
        _rel_segments: &[&str],
        _executable: bool,
        size: u64,
        reader: &mut dyn Read,
    ) -> Result<(), UpdaterError> {
        drain_exact(reader, size)
    }
}

#[cfg(unix)]
struct UnixDirSink<'a> {
    root_fd: rustix::fd::BorrowedFd<'a>,
}

#[cfg(unix)]
impl ExtractSink for UnixDirSink<'_> {
    fn ensure_dir(&mut self, rel_segments: &[&str]) -> Result<(), UpdaterError> {
        let _ = open_or_create_subdir_nofollow(self.root_fd, rel_segments)?;
        Ok(())
    }

    fn write_file(
        &mut self,
        rel_segments: &[&str],
        executable: bool,
        size: u64,
        reader: &mut dyn Read,
    ) -> Result<(), UpdaterError> {
        use rustix::fs::{Mode, OFlags, fchmod, fsync, openat};
        use std::io::Write;

        let Some((leaf, parents)) = rel_segments.split_last() else {
            return Err(UpdaterError::InvalidArchive("empty target filename"));
        };
        let parent_fd = open_or_create_subdir_nofollow(self.root_fd, parents)?;
        let mode = if executable { mode_0755() } else { mode_0644() };
        let fd = openat(
            &parent_fd,
            *leaf,
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            mode,
        )
        .map_err(|_| UpdaterError::InvalidArchive("failed creating staged archive file"))?;
        let mut file = std::fs::File::from(fd);

        let mut remaining = size;
        let mut buf = [0u8; COPY_BUF_BYTES];
        while remaining > 0 {
            let want = remaining.min(buf.len() as u64) as usize;
            read_exact_checked(reader, &mut buf[..want])?;
            file.write_all(&buf[..want])
                .map_err(|_| UpdaterError::Io("failed writing staged archive file"))?;
            remaining -= want as u64;
        }
        // Apply explicit mode regardless of process umask.
        fchmod(&file, mode)
            .map_err(|_| UpdaterError::Io("failed setting mode on staged archive file"))?;
        fsync(&file).map_err(|_| UpdaterError::Io("failed syncing staged archive file"))?;
        let _ = Mode::empty();
        Ok(())
    }
}

#[cfg(unix)]
fn mode_0755() -> rustix::fs::Mode {
    use rustix::fs::Mode;
    Mode::RUSR | Mode::WUSR | Mode::XUSR | Mode::RGRP | Mode::XGRP | Mode::ROTH | Mode::XOTH
}

#[cfg(unix)]
fn mode_0644() -> rustix::fs::Mode {
    use rustix::fs::Mode;
    Mode::RUSR | Mode::WUSR | Mode::RGRP | Mode::ROTH
}

#[cfg(unix)]
fn open_or_create_subdir_nofollow(
    root_fd: rustix::fd::BorrowedFd<'_>,
    segments: &[&str],
) -> Result<rustix::fd::OwnedFd, UpdaterError> {
    use rustix::fs::{FileType, Mode, OFlags, fstat, mkdirat, openat};
    use rustix::io::Errno;

    let mut current = openat(
        root_fd,
        ".",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| UpdaterError::UnsafePath("unable to reopen staging root directory"))?;

    let dir_mode = mode_0755();
    for &seg in segments {
        match mkdirat(&current, seg, dir_mode) {
            Ok(()) | Err(Errno::EXIST) => {}
            Err(_) => {
                return Err(UpdaterError::InvalidArchive(
                    "failed creating staging subdirectory",
                ));
            }
        }
        let next = openat(
            &current,
            seg,
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )
        .map_err(|_| UpdaterError::UnsafePath("staging subdirectory is missing or symlinked"))?;
        let st = fstat(&next)
            .map_err(|_| UpdaterError::UnsafePath("failed stating staging subdirectory"))?;
        if FileType::from_raw_mode(st.st_mode) != FileType::Directory {
            return Err(UpdaterError::InvalidArchive(
                "staging path collision between file and directory",
            ));
        }
        current = next;
    }
    Ok(current)
}

/// Reader wrapper bounding total decompressed stream bytes so an all-zero gzip bomb
/// cannot spin forever.
struct BoundedReader<R> {
    inner: R,
    read_so_far: u64,
    limit: u64,
}

impl<R: Read> Read for BoundedReader<R> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.read_so_far >= self.limit {
            let mut probe = [0u8; 1];
            let extra = self.inner.read(&mut probe)?;
            if extra == 0 {
                return Ok(0);
            }
            return Err(io::Error::new(
                io::ErrorKind::FileTooLarge,
                "decompressed stream limit exceeded",
            ));
        }
        let allowed = (self.limit - self.read_so_far).min(buf.len() as u64) as usize;
        let n = self.inner.read(&mut buf[..allowed])?;
        self.read_so_far = self.read_so_far.saturating_add(n as u64);
        Ok(n)
    }
}

fn is_valid_bundle_stem(stem: &str) -> bool {
    !stem.is_empty()
        && stem.len() <= 200
        && !stem.contains('/')
        && !stem.contains('\\')
        && !stem.contains('\0')
        && !matches!(stem, "." | "..")
}

fn process_tar_gz<R: Read>(
    reader: R,
    expected_bundle_stem: &str,
    max_expanded_bytes: u64,
    max_entries: usize,
    sink: &mut dyn ExtractSink,
) -> Result<ExtractedBundle, UpdaterError> {
    if !is_valid_bundle_stem(expected_bundle_stem) {
        return Err(UpdaterError::InvalidArchive("invalid expected bundle stem"));
    }

    let decompressed_limit = max_expanded_bytes
        .saturating_add((max_entries as u64).saturating_mul(5_120))
        .saturating_add(1_048_576);
    let mut gz = BoundedReader {
        inner: GzDecoder::new(reader),
        read_so_far: 0,
        limit: decompressed_limit,
    };

    let mut bundle = ExtractedBundle::default();
    let mut pending_longname: Option<String> = None;
    let mut seen_root_dir = false;
    let mut seen_paths: HashSet<String> = HashSet::new();
    let mut seen_folded: HashMap<String, String> = HashMap::new();
    let mut seen_files: HashSet<String> = HashSet::new();
    let mut seen_dirs: HashSet<String> = HashSet::new();
    let mut header = [0u8; TAR_BLOCK_SIZE];

    loop {
        match read_tar_block(&mut gz, &mut header)? {
            BlockRead::Eof => break,
            BlockRead::Block => {}
        }

        if is_all_zero(&header) {
            if pending_longname.is_some() {
                return Err(UpdaterError::InvalidArchive(
                    "dangling GNU longname header before tar EOF",
                ));
            }
            // Verify optional second zero block and bounded zero record padding.
            verify_trailing_zeros(&mut gz)?;
            break;
        }

        bundle.entries = bundle.entries.saturating_add(1);
        if bundle.entries > max_entries {
            return Err(UpdaterError::SizeCapExceeded(
                "archive exceeds maximum entry count",
            ));
        }

        verify_tar_checksum(&header)?;
        let mode = parse_tar_octal(&header[100..108], "mode")?;
        if (mode & !0o177_777) != 0 || (mode & 0o7000) != 0 {
            return Err(UpdaterError::InvalidArchive(
                "archive entry carries forbidden special permission bits",
            ));
        }
        let file_type = mode & 0o170_000;
        let size = parse_tar_octal(&header[124..136], "size")?;
        let typeflag = header[156];

        match typeflag {
            b'L' => {
                if file_type != 0 && file_type != 0o100_000 {
                    return Err(UpdaterError::InvalidArchive(
                        "archive entry carries mismatched file type mode bits",
                    ));
                }
                if pending_longname.is_some() {
                    return Err(UpdaterError::InvalidArchive(
                        "duplicate GNU longname header is forbidden",
                    ));
                }
                if size == 0 || size > MAX_LONGNAME_BYTES as u64 {
                    return Err(UpdaterError::InvalidArchive(
                        "GNU longname entry size is out of bounds",
                    ));
                }
                let mut raw_name = vec![0u8; size as usize];
                read_exact_checked(&mut gz, &mut raw_name)?;
                skip_tar_padding(&mut gz, size)?;
                let trimmed = raw_name.strip_suffix(&[0]).unwrap_or(&raw_name);
                if trimmed.is_empty() || trimmed.contains(&0) {
                    return Err(UpdaterError::InvalidArchive(
                        "GNU longname entry is empty or contains embedded NUL",
                    ));
                }
                let name = std::str::from_utf8(trimmed)
                    .map_err(|_| UpdaterError::InvalidArchive("GNU longname is not valid UTF-8"))?;
                pending_longname = Some(name.to_owned());
                continue;
            }
            b'x' | b'g' | b'X' => {
                return Err(UpdaterError::InvalidArchive(
                    "PAX tar headers are forbidden",
                ));
            }
            b'S' => {
                return Err(UpdaterError::InvalidArchive(
                    "GNU sparse tar entries are forbidden",
                ));
            }
            b'K' => {
                return Err(UpdaterError::InvalidArchive(
                    "GNU longlink tar entries are forbidden",
                ));
            }
            b'1' => {
                return Err(UpdaterError::InvalidArchive(
                    "hardlinks are forbidden in update archives",
                ));
            }
            b'2' => {
                return Err(UpdaterError::InvalidArchive(
                    "symlinks are forbidden in update archives",
                ));
            }
            b'3' | b'4' => {
                return Err(UpdaterError::InvalidArchive(
                    "device nodes are forbidden in update archives",
                ));
            }
            b'6' => {
                return Err(UpdaterError::InvalidArchive(
                    "FIFOs are forbidden in update archives",
                ));
            }
            b'V' => {
                return Err(UpdaterError::InvalidArchive(
                    "volume labels are forbidden in update archives",
                ));
            }
            b'5' | b'0' | b'\0' => {}
            _ => {
                return Err(UpdaterError::InvalidArchive("unsupported tar entry type"));
            }
        }

        let is_dir = typeflag == b'5';
        let expected_ifmt = if is_dir { 0o040_000 } else { 0o100_000 };
        if file_type != 0 && file_type != expected_ifmt {
            return Err(UpdaterError::InvalidArchive(
                "archive entry carries mismatched file type mode bits",
            ));
        }
        if is_dir && size != 0 {
            return Err(UpdaterError::InvalidArchive(
                "directory tar entry must have zero size",
            ));
        }

        let raw_path = match pending_longname.take() {
            Some(long) => long,
            None => extract_header_path(&header)?,
        };

        let rel_segments = normalize_and_check_path(&raw_path, expected_bundle_stem, is_dir)?;
        if rel_segments.is_empty() {
            // Top-level `<bundle_stem>/` directory entry.
            if !is_dir {
                return Err(UpdaterError::InvalidArchive(
                    "top-level bundle entry must be a directory",
                ));
            }
            if seen_root_dir {
                return Err(UpdaterError::InvalidArchive(
                    "duplicate top-level bundle directory entry",
                ));
            }
            seen_root_dir = true;
            continue;
        }

        let rel_path = rel_segments.join("/");
        let folded = rel_path.to_lowercase();
        if !seen_paths.insert(rel_path.clone()) {
            return Err(UpdaterError::InvalidArchive("duplicate archive entry path"));
        }
        if seen_folded.insert(folded, rel_path.clone()).is_some() {
            return Err(UpdaterError::InvalidArchive(
                "case-colliding archive entry path",
            ));
        }

        // Prevent file/directory prefix conflicts.
        for depth in 1..rel_segments.len() {
            let prefix = rel_segments[..depth].join("/");
            if seen_files.contains(&prefix) {
                return Err(UpdaterError::InvalidArchive(
                    "archive entry conflicts with an earlier regular file",
                ));
            }
            seen_dirs.insert(prefix);
        }

        if is_dir {
            if seen_files.contains(&rel_path) {
                return Err(UpdaterError::InvalidArchive(
                    "directory collides with earlier regular file",
                ));
            }
            if !is_allowed_dir(&rel_path) {
                return Err(UpdaterError::InvalidArchive(
                    "archive contains disallowed directory",
                ));
            }
            seen_dirs.insert(rel_path);
            sink.ensure_dir(&rel_segments)?;
            continue;
        }

        if seen_dirs.contains(&rel_path) {
            return Err(UpdaterError::InvalidArchive(
                "regular file collides with earlier directory",
            ));
        }
        seen_files.insert(rel_path.clone());

        bundle.expanded_bytes =
            bundle
                .expanded_bytes
                .checked_add(size)
                .ok_or(UpdaterError::SizeCapExceeded(
                    "expanded archive byte count overflow",
                ))?;
        if bundle.expanded_bytes > max_expanded_bytes {
            return Err(UpdaterError::SizeCapExceeded(
                "expanded archive exceeds byte cap",
            ));
        }

        let has_exec = (mode & 0o111) != 0;

        if SKIPPED_HELPERS.contains(&rel_path.as_str()) {
            // `scripts/package-linux.sh` installs `install.py` with mode 0755; it is
            // explicitly skipped and never written to disk (`update_feed.py:1266`).
            if has_exec && rel_path != "install.py" {
                return Err(UpdaterError::InvalidArchive(
                    "unexpected execute bit on skipped helper file",
                ));
            }
            drain_exact(&mut gz, size)?;
            skip_tar_padding(&mut gz, size)?;
            continue;
        }

        let is_binary = rel_path == "bin/gitturtle";
        if is_binary {
            if (mode & 0o100) == 0 {
                return Err(UpdaterError::InvalidArchive(
                    "bin/gitturtle must carry owner execute permission",
                ));
            }
        } else if is_allowed_runtime_file(&rel_path) {
            if has_exec {
                return Err(UpdaterError::InvalidArchive(
                    "unexpected execute bit on non-binary archive member",
                ));
            }
        } else {
            return Err(UpdaterError::InvalidArchive(
                "archive contains unknown non-allowlisted member",
            ));
        }

        sink.write_file(&rel_segments, is_binary, size, &mut gz)?;
        skip_tar_padding(&mut gz, size)?;

        if rel_path.starts_with("licenses/") {
            bundle.license_files.push(rel_path.clone());
        } else if rel_path.starts_with("icons/") {
            bundle.icon_files.push(rel_path.clone());
        }
        bundle.files.push(rel_path);
    }

    if pending_longname.is_some() {
        return Err(UpdaterError::InvalidArchive(
            "archive ended with dangling GNU longname header",
        ));
    }

    for &required in REQUIRED_MEMBERS {
        if !seen_files.contains(required) {
            return Err(UpdaterError::InvalidArchive(
                "archive is missing a required runtime member",
            ));
        }
    }

    Ok(bundle)
}

fn is_allowed_dir(rel: &str) -> bool {
    rel == "bin"
        || rel == "licenses"
        || rel.starts_with("licenses/")
        || rel == "icons"
        || rel.starts_with("icons/")
}

fn is_allowed_runtime_file(rel: &str) -> bool {
    rel == "build-info.json"
        || rel == "README.md"
        || rel.starts_with("licenses/")
        || rel.starts_with("icons/")
}

fn normalize_and_check_path<'a>(
    raw: &'a str,
    expected_stem: &str,
    is_dir: bool,
) -> Result<Vec<&'a str>, UpdaterError> {
    if raw.is_empty() || raw.contains('\0') || raw.contains('\\') || raw.starts_with('/') {
        return Err(UpdaterError::InvalidArchive(
            "archive entry path is empty, absolute, or contains NUL/backslash",
        ));
    }
    let trimmed = if is_dir {
        raw.strip_suffix('/').unwrap_or(raw)
    } else {
        if raw.ends_with('/') {
            return Err(UpdaterError::InvalidArchive(
                "regular file tar entry ends with '/'",
            ));
        }
        raw
    };
    if trimmed.is_empty() {
        return Err(UpdaterError::InvalidArchive("archive entry path is empty"));
    }

    let mut segments = Vec::new();
    for seg in trimmed.split('/') {
        if matches!(seg, "" | "." | "..") {
            return Err(UpdaterError::InvalidArchive(
                "archive entry contains empty, '.', or '..' path segment",
            ));
        }
        if seg.bytes().any(|b| b < 0x20 || b == 0x7F) {
            return Err(UpdaterError::InvalidArchive(
                "archive entry path contains control character",
            ));
        }
        segments.push(seg);
        if segments.len() > MAX_PATH_DEPTH + 1 {
            return Err(UpdaterError::InvalidArchive(
                "archive entry exceeds maximum directory depth",
            ));
        }
    }

    if segments[0] != expected_stem {
        return Err(UpdaterError::InvalidArchive(
            "archive entry top-level directory does not match expected bundle stem",
        ));
    }

    Ok(segments.split_off(1))
}

fn extract_header_path(header: &[u8; TAR_BLOCK_SIZE]) -> Result<String, UpdaterError> {
    let name_bytes = slice_until_nul(&header[0..100]);
    let name = std::str::from_utf8(name_bytes)
        .map_err(|_| UpdaterError::InvalidArchive("tar entry name is not valid UTF-8"))?;
    let magic = &header[257..263];
    if magic == b"ustar\0" {
        let prefix_bytes = slice_until_nul(&header[345..500]);
        if !prefix_bytes.is_empty() {
            let prefix = std::str::from_utf8(prefix_bytes)
                .map_err(|_| UpdaterError::InvalidArchive("tar ustar prefix is not valid UTF-8"))?;
            return Ok(format!("{prefix}/{name}"));
        }
    }
    Ok(name.to_owned())
}

fn slice_until_nul(field: &[u8]) -> &[u8] {
    match field.iter().position(|&b| b == 0) {
        Some(pos) => &field[..pos],
        None => field,
    }
}

fn verify_tar_checksum(header: &[u8; TAR_BLOCK_SIZE]) -> Result<(), UpdaterError> {
    let recorded = parse_tar_octal(&header[148..156], "checksum")?;
    let mut sum = 0u64;
    for (idx, &byte) in header.iter().enumerate() {
        let contribution = if (148..156).contains(&idx) {
            b' '
        } else {
            byte
        };
        sum += u64::from(contribution);
    }
    if sum != recorded {
        return Err(UpdaterError::InvalidArchive("tar header checksum mismatch"));
    }
    Ok(())
}

fn parse_tar_octal(field: &[u8], _label: &str) -> Result<u64, UpdaterError> {
    if field.is_empty() {
        return Err(UpdaterError::InvalidArchive("empty tar octal field"));
    }
    // Explicitly reject GNU base-256 / negative signed extension.
    if (field[0] & 0x80) != 0 {
        return Err(UpdaterError::InvalidArchive(
            "base-256 or negative tar header integers are forbidden",
        ));
    }
    let mut start = 0;
    while start < field.len() && field[start] == b' ' {
        start += 1;
    }
    let mut end = field.len();
    while end > start && matches!(field[end - 1], 0 | b' ') {
        end -= 1;
    }
    let digits = &field[start..end];
    if digits.is_empty() {
        return Err(UpdaterError::InvalidArchive(
            "missing octal digits in tar header",
        ));
    }
    let mut acc = 0u64;
    for &byte in digits {
        if !(b'0'..=b'7').contains(&byte) {
            return Err(UpdaterError::InvalidArchive(
                "invalid octal digit in tar header",
            ));
        }
        acc = acc
            .checked_mul(8)
            .and_then(|v| v.checked_add(u64::from(byte - b'0')))
            .ok_or(UpdaterError::InvalidArchive(
                "tar octal field overflows u64",
            ))?;
    }
    Ok(acc)
}

enum BlockRead {
    Block,
    Eof,
}

fn read_tar_block<R: Read>(
    reader: &mut R,
    buf: &mut [u8; TAR_BLOCK_SIZE],
) -> Result<BlockRead, UpdaterError> {
    let mut offset = 0;
    while offset < TAR_BLOCK_SIZE {
        match reader.read(&mut buf[offset..]) {
            Ok(0) => {
                if offset == 0 {
                    return Ok(BlockRead::Eof);
                }
                return Err(UpdaterError::InvalidArchive("truncated tar header block"));
            }
            Ok(n) => offset += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
                return Err(UpdaterError::SizeCapExceeded(
                    "decompressed archive stream exceeds limit",
                ));
            }
            Err(_) => {
                return Err(UpdaterError::InvalidArchive(
                    "corrupt gzip stream in update archive",
                ));
            }
        }
    }
    Ok(BlockRead::Block)
}

fn read_exact_checked<R: Read + ?Sized>(
    reader: &mut R,
    buf: &mut [u8],
) -> Result<(), UpdaterError> {
    let mut offset = 0;
    while offset < buf.len() {
        match reader.read(&mut buf[offset..]) {
            Ok(0) => {
                return Err(UpdaterError::InvalidArchive(
                    "unexpected EOF inside tar member payload",
                ));
            }
            Ok(n) => offset += n,
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
                return Err(UpdaterError::SizeCapExceeded(
                    "decompressed archive stream exceeds limit",
                ));
            }
            Err(_) => {
                return Err(UpdaterError::InvalidArchive(
                    "corrupt gzip stream while reading tar payload",
                ));
            }
        }
    }
    Ok(())
}

fn drain_exact<R: Read + ?Sized>(reader: &mut R, mut remaining: u64) -> Result<(), UpdaterError> {
    let mut buf = [0u8; 8_192];
    while remaining > 0 {
        let want = remaining.min(buf.len() as u64) as usize;
        read_exact_checked(reader, &mut buf[..want])?;
        remaining -= want as u64;
    }
    Ok(())
}

fn skip_tar_padding<R: Read>(reader: &mut R, size: u64) -> Result<(), UpdaterError> {
    let rem = size % (TAR_BLOCK_SIZE as u64);
    if rem == 0 {
        return Ok(());
    }
    let pad = (TAR_BLOCK_SIZE as u64 - rem) as usize;
    let mut buf = [0u8; TAR_BLOCK_SIZE];
    read_exact_checked(reader, &mut buf[..pad])
}

fn verify_trailing_zeros<R: Read>(reader: &mut R) -> Result<(), UpdaterError> {
    let mut total = 0usize;
    let mut buf = [0u8; 4_096];
    loop {
        match reader.read(&mut buf) {
            Ok(0) => return Ok(()),
            Ok(n) => {
                if !is_all_zero(&buf[..n]) {
                    return Err(UpdaterError::InvalidArchive(
                        "unexpected non-zero trailing data after tar EOF marker",
                    ));
                }
                total = total.saturating_add(n);
                if total > MAX_TRAILING_ZERO_BYTES {
                    return Err(UpdaterError::SizeCapExceeded(
                        "excessive trailing zero padding after tar EOF marker",
                    ));
                }
            }
            Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
            Err(err) if err.kind() == io::ErrorKind::FileTooLarge => {
                return Err(UpdaterError::SizeCapExceeded(
                    "decompressed archive stream exceeds limit",
                ));
            }
            Err(_) => {
                return Err(UpdaterError::InvalidArchive(
                    "corrupt gzip trailer after tar EOF marker",
                ));
            }
        }
    }
}

fn is_all_zero(slice: &[u8]) -> bool {
    slice.iter().all(|&b| b == 0)
}

/// Validates a staged Linux ELF64 little-endian dynamic executable from an open file
/// without loading the entire file into memory.
pub fn inspect_elf64_file(
    file: &mut std::fs::File,
    expected_target: &str,
) -> Result<(), UpdaterError> {
    let file_len = file
        .seek(SeekFrom::End(0))
        .map_err(|_| UpdaterError::InvalidElf("unable to determine ELF file size"))?;
    file.seek(SeekFrom::Start(0))
        .map_err(|_| UpdaterError::InvalidElf("unable to rewind ELF file"))?;
    inspect_elf64_reader(file, file_len, expected_target)
}

/// Validates an in-memory ELF64 little-endian dynamic executable slice.
pub fn inspect_elf64_bytes(bytes: &[u8], expected_target: &str) -> Result<(), UpdaterError> {
    let mut cursor = Cursor::new(bytes);
    inspect_elf64_reader(&mut cursor, bytes.len() as u64, expected_target)
}

fn inspect_elf64_reader<R: Read + Seek>(
    reader: &mut R,
    file_len: u64,
    expected_target: &str,
) -> Result<(), UpdaterError> {
    let expected_machine = match expected_target {
        LINUX_TARGET_X86_64 => EM_X86_64,
        LINUX_TARGET_AARCH64 => EM_AARCH64,
        _ => return Err(UpdaterError::UnsupportedTarget),
    };

    if file_len < ELF_HEADER_SIZE as u64 {
        return Err(UpdaterError::InvalidElf(
            "file is smaller than ELF64 header",
        ));
    }
    if file_len > MAX_EXPANDED_ARCHIVE_BYTES {
        return Err(UpdaterError::SizeCapExceeded("ELF file exceeds size cap"));
    }

    let mut ehdr = [0u8; ELF_HEADER_SIZE];
    read_at_exact(reader, 0, &mut ehdr)?;

    if &ehdr[0..4] != b"\x7fELF" {
        return Err(UpdaterError::InvalidElf("missing ELF magic bytes"));
    }
    if ehdr[4] != ELFCLASS64 {
        return Err(UpdaterError::InvalidElf("executable is not ELF64"));
    }
    if ehdr[5] != ELFDATA2LSB {
        return Err(UpdaterError::InvalidElf(
            "executable is not little-endian ELF",
        ));
    }
    if ehdr[6] != EV_CURRENT_U8 {
        return Err(UpdaterError::InvalidElf("unsupported ELF ident version"));
    }

    let e_type = read_u16_le(&ehdr[16..18]);
    if !matches!(e_type, ET_EXEC | ET_DYN) {
        return Err(UpdaterError::InvalidElf(
            "ELF type must be ET_EXEC or ET_DYN",
        ));
    }
    let e_machine = read_u16_le(&ehdr[18..20]);
    if e_machine != expected_machine {
        return Err(UpdaterError::InvalidElf(
            "ELF machine architecture does not match expected target",
        ));
    }
    let e_version = read_u32_le(&ehdr[20..24]);
    if e_version != EV_CURRENT_U32 {
        return Err(UpdaterError::InvalidElf("unsupported ELF header version"));
    }

    let e_phoff = read_u64_le(&ehdr[32..40]);
    let e_phentsize = read_u16_le(&ehdr[54..56]);
    let e_phnum = read_u16_le(&ehdr[56..58]);

    if e_phentsize as usize != ELF_PHDR_SIZE {
        return Err(UpdaterError::InvalidElf(
            "unexpected ELF64 program header entry size",
        ));
    }
    if e_phnum == 0 || e_phnum == u16::MAX || e_phnum > ELF_MAX_PHNUM {
        return Err(UpdaterError::InvalidElf(
            "ELF64 program header count is zero or exceeds cap",
        ));
    }
    let ph_table_size =
        u64::from(e_phnum)
            .checked_mul(ELF_PHDR_SIZE as u64)
            .ok_or(UpdaterError::InvalidElf(
                "ELF program header table overflow",
            ))?;
    let ph_table_end = e_phoff
        .checked_add(ph_table_size)
        .ok_or(UpdaterError::InvalidElf(
            "ELF program header offset overflow",
        ))?;
    if ph_table_end > file_len {
        return Err(UpdaterError::InvalidElf(
            "ELF program header table extends past end of file",
        ));
    }

    let mut interp_ranges: Vec<(u64, u64)> = Vec::new();
    let mut dynamic_ranges: Vec<(u64, u64)> = Vec::new();
    let mut phdr_buf = [0u8; ELF_PHDR_SIZE];

    for idx in 0..u64::from(e_phnum) {
        let entry_off = e_phoff + idx * ELF_PHDR_SIZE as u64;
        read_at_exact(reader, entry_off, &mut phdr_buf)?;
        let p_type = read_u32_le(&phdr_buf[0..4]);
        let p_offset = read_u64_le(&phdr_buf[8..16]);
        let p_filesz = read_u64_le(&phdr_buf[32..40]);

        match p_type {
            PT_INTERP => {
                if !interp_ranges.is_empty() {
                    return Err(UpdaterError::InvalidElf("duplicate PT_INTERP header"));
                }
                if !(2..=ELF_MAX_INTERP_BYTES).contains(&p_filesz) {
                    return Err(UpdaterError::InvalidElf("invalid PT_INTERP size"));
                }
                let end = p_offset
                    .checked_add(p_filesz)
                    .ok_or(UpdaterError::InvalidElf("PT_INTERP offset overflow"))?;
                if end > file_len {
                    return Err(UpdaterError::InvalidElf(
                        "PT_INTERP extends past end of file",
                    ));
                }
                interp_ranges.push((p_offset, p_filesz));
            }
            PT_DYNAMIC => {
                if p_filesz > ELF_MAX_DYNAMIC_BYTES || !p_filesz.is_multiple_of(ELF_DYN_SIZE as u64)
                {
                    return Err(UpdaterError::InvalidElf(
                        "invalid or oversized PT_DYNAMIC section",
                    ));
                }
                let end = p_offset
                    .checked_add(p_filesz)
                    .ok_or(UpdaterError::InvalidElf("PT_DYNAMIC offset overflow"))?;
                if end > file_len {
                    return Err(UpdaterError::InvalidElf(
                        "PT_DYNAMIC extends past end of file",
                    ));
                }
                dynamic_ranges.push((p_offset, p_filesz));
            }
            _ => {}
        }
    }

    let Some(&(interp_off, interp_len)) = interp_ranges.first() else {
        return Err(UpdaterError::InvalidElf(
            "executable is missing required PT_INTERP program header",
        ));
    };
    let mut interp = vec![0u8; interp_len as usize];
    read_at_exact(reader, interp_off, &mut interp)?;
    if interp.last() != Some(&0) {
        return Err(UpdaterError::InvalidElf(
            "PT_INTERP path is not NUL-terminated",
        ));
    }
    let path_bytes = &interp[..interp.len() - 1];
    if path_bytes.is_empty()
        || path_bytes[0] != b'/'
        || !path_bytes.iter().all(|&b| (0x21..=0x7E).contains(&b))
    {
        return Err(UpdaterError::InvalidElf(
            "PT_INTERP does not contain a valid printable ASCII absolute path",
        ));
    }

    let mut dyn_chunk = [0u8; 4_096];
    for (dyn_off, dyn_len) in dynamic_ranges {
        reader
            .seek(SeekFrom::Start(dyn_off))
            .map_err(|_| UpdaterError::InvalidElf("failed seeking to PT_DYNAMIC"))?;
        let mut remaining = dyn_len;
        'dyn_scan: while remaining > 0 {
            let want = remaining.min(dyn_chunk.len() as u64) as usize;
            // `dyn_len` and `dyn_chunk.len()` are both multiples of 16.
            read_exact_elf(reader, &mut dyn_chunk[..want])?;
            for entry in dyn_chunk[..want].as_chunks::<ELF_DYN_SIZE>().0 {
                let d_tag = read_i64_le(&entry[0..8]);
                match d_tag {
                    DT_NULL => break 'dyn_scan,
                    DT_RPATH => {
                        return Err(UpdaterError::InvalidElf(
                            "executable sets forbidden DT_RPATH",
                        ));
                    }
                    DT_RUNPATH => {
                        return Err(UpdaterError::InvalidElf(
                            "executable sets forbidden DT_RUNPATH",
                        ));
                    }
                    _ => {}
                }
            }
            remaining -= want as u64;
        }
    }

    Ok(())
}

fn read_at_exact<R: Read + Seek>(
    reader: &mut R,
    offset: u64,
    buf: &mut [u8],
) -> Result<(), UpdaterError> {
    reader
        .seek(SeekFrom::Start(offset))
        .map_err(|_| UpdaterError::InvalidElf("ELF seek out of bounds"))?;
    read_exact_elf(reader, buf)
}

fn read_exact_elf<R: Read>(reader: &mut R, buf: &mut [u8]) -> Result<(), UpdaterError> {
    reader
        .read_exact(buf)
        .map_err(|_| UpdaterError::InvalidElf("truncated ELF data"))
}

fn read_u16_le(slice: &[u8]) -> u16 {
    u16::from_le_bytes([slice[0], slice[1]])
}

fn read_u32_le(slice: &[u8]) -> u32 {
    u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]])
}

fn read_u64_le(slice: &[u8]) -> u64 {
    u64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ])
}

fn read_i64_le(slice: &[u8]) -> i64 {
    i64::from_le_bytes([
        slice[0], slice[1], slice[2], slice[3], slice[4], slice[5], slice[6], slice[7],
    ])
}

/// Validates JSON emitted by `<staged>/bin/gitturtle --build-info` using duplicate-key
/// rejection and checks exact agreement with the signed [`LinuxManifest`] and target.
pub fn verify_build_info_json(
    bytes: &[u8],
    manifest: &LinuxManifest,
    expected_target: &str,
) -> Result<(), UpdaterError> {
    let map = match parse_unique_json_object(bytes, MAX_BUILD_INFO_BYTES) {
        Ok(map) => map,
        Err(err @ (UpdaterError::DuplicateJsonKey | UpdaterError::SizeCapExceeded(_))) => {
            return Err(err);
        }
        Err(_) => {
            return Err(UpdaterError::IdentityMismatch(
                "--build-info output is not valid JSON",
            ));
        }
    };

    let expect_str = |key: &str, expected: &str, msg: &'static str| -> Result<(), UpdaterError> {
        match map.get(key).and_then(serde_json::Value::as_str) {
            Some(actual) if actual == expected => Ok(()),
            _ => Err(UpdaterError::IdentityMismatch(msg)),
        }
    };

    expect_str(
        "application",
        "GitTurtle",
        "--build-info application mismatch",
    )?;
    expect_str(
        "version",
        &manifest.version,
        "--build-info version mismatch",
    )?;
    match map.get("build").and_then(serde_json::Value::as_u64) {
        Some(actual) if actual == manifest.build => {}
        _ => {
            return Err(UpdaterError::IdentityMismatch(
                "--build-info build number mismatch",
            ));
        }
    }
    expect_str(
        "source_revision",
        &manifest.source_revision,
        "--build-info source_revision mismatch",
    )?;
    expect_str("target", expected_target, "--build-info target mismatch")?;
    expect_str(
        "source_tree",
        "clean",
        "--build-info source_tree must be 'clean'",
    )?;
    expect_str(
        "profile",
        "release",
        "--build-info profile must be 'release'",
    )?;

    Ok(())
}
