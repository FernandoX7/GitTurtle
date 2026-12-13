//! Pure-Rust disposable Git repository, `fast-import`, worktree, and DIRC v2
//! index emitter for `crates/app` tests.
//!
//! Eliminates `git init`, `git config`, `git fast-import`, `git reset --hard`,
//! `git add`, and tight-loop `git diff --cached` subprocess spawns while
//! producing bit-compatible `.git/` objects, refs, config, and index files.
//! Unsupported `fast-import` directives fall back transparently to
//! `git fast-import --quiet` with [`FSYNC_NONE_ENV`].

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

/// Canonical env pair for disabling fsync in remaining ephemeral test `git` subprocesses.
pub(crate) const FSYNC_NONE_ENV: (&str, &str) = ("GIT_CONFIG_PARAMETERS", "'core.fsync=none'");

const FIXTURE_CONFIG: &str = if cfg!(target_os = "macos") {
    "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n\tignorecase = true\n\tprecomposeunicode = true\n[user]\n\tname = Fixture\n\temail = fixture@example.invalid\n"
} else {
    "[core]\n\trepositoryformatversion = 0\n\tfilemode = true\n\tbare = false\n\tlogallrefupdates = true\n[user]\n\tname = Fixture\n\temail = fixture@example.invalid\n"
};

/// Initialize a disposable repository at `path` on branch `main` with fixture identity
/// (`Fixture <fixture@example.invalid>`) and standard `.git/{HEAD,config,objects,refs,info}`.
/// Creates `path` if absent. Zero `git` subprocess spawns.
pub(crate) fn init_fixture_repo(path: &Path) -> io::Result<()> {
    let git_dir = path.join(".git");
    fs::create_dir_all(git_dir.join("objects/info"))?;
    fs::create_dir_all(git_dir.join("objects/pack"))?;
    fs::create_dir_all(git_dir.join("refs/heads"))?;
    fs::create_dir_all(git_dir.join("refs/tags"))?;
    fs::create_dir_all(git_dir.join("info"))?;

    let head = git_dir.join("HEAD");
    if !head.exists() {
        fs::write(&head, b"ref: refs/heads/main\n")?;
    }
    let config = git_dir.join("config");
    if !config.exists() {
        fs::write(&config, FIXTURE_CONFIG.as_bytes())?;
    }
    let exclude = git_dir.join("info/exclude");
    if !exclude.exists() {
        fs::write(&exclude, b"")?;
    }
    Ok(())
}

/// Initialize a disposable repository at `path` and import a `git fast-import` byte stream
/// directly into `.git/objects` and `.git/refs`. Falls back to `git fast-import --quiet`
/// (with `GIT_CONFIG_PARAMETERS="'core.fsync=none'"`) if any unsupported directive appears.
pub(crate) fn import_fast_import_repo(path: &Path, input: &[u8]) -> io::Result<()> {
    init_fixture_repo(path)?;
    let git_dir = path.join(".git");
    match FastImport::new(&git_dir).run(input)? {
        ParseOutcome::Done => Ok(()),
        ParseOutcome::Fallback => fallback_fast_import(path, input),
    }
}

/// Materialize `HEAD`'s tree into the worktree at `path`, write a matching DIRC v2 `.git/index`
/// (with real file stat metadata), write & stage `staged` `(rel_path, bytes)` entries, and
/// write `unstaged` `(rel_path, bytes)` files to the worktree without modifying the index.
/// Replaces `git reset --hard --quiet` + `std::fs::write` + `git add` with zero `git` spawns.
pub(crate) fn populate_working_tree(
    path: &Path,
    staged: &[(&str, &[u8])],
    unstaged: &[(&str, &[u8])],
) -> io::Result<()> {
    let git_dir = path.join(".git");
    let mut entries: BTreeMap<Vec<u8>, (FileMode, [u8; 20])> = BTreeMap::new();

    if let Some(head_oid) = resolve_head_oid(&git_dir)? {
        let Some(tree_oid) = read_commit_tree_oid(&git_dir, &head_oid)? else {
            return fallback_populate_working_tree(path, staged, unstaged);
        };
        if materialize_tree(&git_dir, &tree_oid, path, Vec::new(), &mut entries)?.is_none() {
            return fallback_populate_working_tree(path, staged, unstaged);
        }
    }

    for (rel_path, bytes) in staged {
        let oid = write_loose_object(&git_dir, b"blob", bytes)?;
        let target = path.join(rel_path);
        write_regular_file(&target, bytes)?;
        let key = rel_path.as_bytes().to_vec();
        let mode = entries
            .get(&key)
            .map(|(mode, _)| match mode {
                FileMode::Executable => FileMode::Executable,
                FileMode::Regular | FileMode::Symlink => FileMode::Regular,
            })
            .unwrap_or(FileMode::Regular);
        entries.insert(key, (mode, oid));
    }

    let mut unstaged_paths: HashSet<&[u8]> = HashSet::with_capacity(unstaged.len());
    for (rel_path, bytes) in unstaged {
        let target = path.join(rel_path);
        write_regular_file(&target, bytes)?;
        unstaged_paths.insert(rel_path.as_bytes());
    }

    write_dirc_v2_index(&git_dir, path, &entries, &unstaged_paths)
}

/// Read all `(path, blob_oid)` entries directly from `.git/index` (DIRC v2/v3) in sorted index
/// order for fast in-loop assertions without spawning `git diff --cached`.
pub(crate) fn read_index_entries(repo_root: &Path) -> io::Result<Vec<(String, [u8; 20])>> {
    let data = fs::read(repo_root.join(".git/index"))?;
    if data.len() < 32 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "index file too short",
        ));
    }
    if &data[0..4] != b"DIRC" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid DIRC header",
        ));
    }
    let version = u32::from_be_bytes([data[4], data[5], data[6], data[7]]);
    if version != 2 && version != 3 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("unsupported DIRC version {version}"),
        ));
    }
    let count = u32::from_be_bytes([data[8], data[9], data[10], data[11]]) as usize;
    let body_end = data.len() - 20;
    let mut offset = 12usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if offset + 62 > body_end {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "truncated DIRC entry",
            ));
        }
        let mut oid = [0u8; 20];
        oid.copy_from_slice(&data[offset + 40..offset + 60]);
        let flags = u16::from_be_bytes([data[offset + 60], data[offset + 61]]);
        let entry_hdr = if version >= 3 && (flags & 0x4000) != 0 {
            if offset + 64 > body_end {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "truncated DIRC v3 extended entry",
                ));
            }
            64usize
        } else {
            62usize
        };
        let path_start = offset + entry_hdr;
        let Some(nul_rel) = data[path_start..body_end].iter().position(|&b| b == 0) else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "missing NUL terminator in DIRC entry",
            ));
        };
        let path_bytes = &data[path_start..path_start + nul_rel];
        let path = String::from_utf8_lossy(path_bytes).into_owned();
        out.push((path, oid));
        let raw_len = entry_hdr + nul_rel;
        let padded_len = (raw_len + 8) & !7;
        offset += padded_len;
        if offset > body_end {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "DIRC entry padding overflows index body",
            ));
        }
    }
    Ok(out)
}

fn fallback_fast_import(path: &Path, input: &[u8]) -> io::Result<()> {
    let git_dir = path.join(".git");
    if git_dir.exists() {
        fs::remove_dir_all(&git_dir)?;
    }
    run_isolated_git(path, &["init", "-b", "main"], None)?;
    run_isolated_git(path, &["config", "user.name", "Fixture"], None)?;
    run_isolated_git(
        path,
        &["config", "user.email", "fixture@example.invalid"],
        None,
    )?;
    run_isolated_git(path, &["fast-import", "--quiet"], Some(input))
}

fn fallback_populate_working_tree(
    path: &Path,
    staged: &[(&str, &[u8])],
    unstaged: &[(&str, &[u8])],
) -> io::Result<()> {
    run_isolated_git(path, &["reset", "--hard", "--quiet"], None)?;
    if !staged.is_empty() {
        let mut args = vec!["add", "--"];
        for (rel_path, bytes) in staged {
            let target = path.join(rel_path);
            write_regular_file(&target, bytes)?;
            args.push(*rel_path);
        }
        run_isolated_git(path, &args, None)?;
    }
    for (rel_path, bytes) in unstaged {
        let target = path.join(rel_path);
        write_regular_file(&target, bytes)?;
    }
    Ok(())
}

fn write_regular_file(target: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    if fs::symlink_metadata(target).is_ok_and(|meta| meta.file_type().is_symlink()) {
        fs::remove_file(target)?;
    }
    fs::write(target, bytes)
}

fn run_isolated_git(path: &Path, args: &[&str], stdin_bytes: Option<&[u8]>) -> io::Result<()> {
    let mut command = Command::new("git");
    command
        .arg("-C")
        .arg(path)
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0");
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_ASKPASS",
        "SSH_ASKPASS",
    ] {
        command.env_remove(name);
    }
    command.env(FSYNC_NONE_ENV.0, FSYNC_NONE_ENV.1);
    if stdin_bytes.is_some() {
        command.stdin(Stdio::piped());
    } else {
        command.stdin(Stdio::null());
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn()?;
    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin.write_all(bytes)?;
    }
    let output = child.wait_with_output()?;
    if !output.status.success() {
        return Err(io::Error::other(format!(
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Pure-Rust FIPS 180-4 SHA-1 + Adler-32 + RFC 1950/1951 stored-block zlib
// ---------------------------------------------------------------------------

struct Sha1 {
    state: [u32; 5],
    count: u64,
    buf: [u8; 64],
    buf_len: usize,
}

impl Sha1 {
    fn new() -> Self {
        Self {
            state: [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0],
            count: 0,
            buf: [0; 64],
            buf_len: 0,
        }
    }

    fn update(&mut self, mut data: &[u8]) {
        self.count += data.len() as u64;
        if self.buf_len > 0 {
            let need = 64 - self.buf_len;
            if data.len() < need {
                self.buf[self.buf_len..self.buf_len + data.len()].copy_from_slice(data);
                self.buf_len += data.len();
                return;
            }
            self.buf[self.buf_len..64].copy_from_slice(&data[..need]);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
            data = &data[need..];
        }
        while data.len() >= 64 {
            let (chunk, rest) = data.split_at(64);
            let mut block = [0u8; 64];
            block.copy_from_slice(chunk);
            self.compress(&block);
            data = rest;
        }
        if !data.is_empty() {
            self.buf[..data.len()].copy_from_slice(data);
            self.buf_len = data.len();
        }
    }

    fn finalize(mut self) -> [u8; 20] {
        let bit_len = self.count.wrapping_mul(8);
        self.buf[self.buf_len] = 0x80;
        self.buf_len += 1;
        if self.buf_len > 56 {
            self.buf[self.buf_len..64].fill(0);
            let block = self.buf;
            self.compress(&block);
            self.buf_len = 0;
        }
        self.buf[self.buf_len..56].fill(0);
        self.buf[56..64].copy_from_slice(&bit_len.to_be_bytes());
        let block = self.buf;
        self.compress(&block);

        let mut out = [0u8; 20];
        for (i, word) in self.state.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
        }
        out
    }

    fn compress(&mut self, block: &[u8; 64]) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                block[i * 4],
                block[i * 4 + 1],
                block[i * 4 + 2],
                block[i * 4 + 3],
            ]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }

        let [mut a, mut b, mut c, mut d, mut e] = self.state;
        for (i, &wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | ((!b) & d), 0x5A82_7999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9_EBA1u32),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1B_BCDCu32),
                _ => (b ^ c ^ d, 0xCA62_C1D6u32),
            };
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }
        self.state[0] = self.state[0].wrapping_add(a);
        self.state[1] = self.state[1].wrapping_add(b);
        self.state[2] = self.state[2].wrapping_add(c);
        self.state[3] = self.state[3].wrapping_add(d);
        self.state[4] = self.state[4].wrapping_add(e);
    }
}

struct Adler32 {
    s1: u32,
    s2: u32,
}

impl Adler32 {
    fn new() -> Self {
        Self { s1: 1, s2: 0 }
    }

    fn update(&mut self, data: &[u8]) {
        const MOD: u32 = 65521;
        // Process in chunks <= 5552 bytes to avoid u32 overflow before modulo.
        for chunk in data.chunks(5552) {
            for &b in chunk {
                self.s1 += u32::from(b);
                self.s2 += self.s1;
            }
            self.s1 %= MOD;
            self.s2 %= MOD;
        }
    }

    fn finish(self) -> u32 {
        (self.s2 << 16) | self.s1
    }
}

fn write_loose_object(git_dir: &Path, kind: &[u8], body: &[u8]) -> io::Result<[u8; 20]> {
    let mut header = Vec::with_capacity(kind.len() + 24);
    header.extend_from_slice(kind);
    header.push(b' ');
    header.extend_from_slice(body.len().to_string().as_bytes());
    header.push(0);

    let mut hasher = Sha1::new();
    hasher.update(&header);
    hasher.update(body);
    let oid = hasher.finalize();

    let hex = hex_encode(&oid);
    let dir = git_dir.join("objects").join(&hex[..2]);
    let obj_path = dir.join(&hex[2..]);
    if obj_path.exists() {
        return Ok(oid);
    }
    if !dir.exists() {
        fs::create_dir_all(&dir)?;
    }
    let file = match OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&obj_path)
    {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => return Ok(oid),
        Err(err) => return Err(err),
    };
    let mut writer = BufWriter::new(file);
    write_zlib_stored(&mut writer, &header, body)?;
    writer.flush()?;
    Ok(oid)
}

fn write_zlib_stored<W: Write>(out: &mut W, header: &[u8], body: &[u8]) -> io::Result<()> {
    out.write_all(&[0x78, 0x01])?;

    let mut adler = Adler32::new();
    adler.update(header);
    adler.update(body);

    let total = header.len() + body.len();
    let mut offset = 0usize;
    while offset < total {
        let remaining = total - offset;
        let block_len = remaining.min(65_535);
        let is_final = offset + block_len == total;
        let len_u16 = block_len as u16;
        let nlen_u16 = !len_u16;
        let mut block_hdr = [0u8; 5];
        block_hdr[0] = if is_final { 0x01 } else { 0x00 };
        block_hdr[1..3].copy_from_slice(&len_u16.to_le_bytes());
        block_hdr[3..5].copy_from_slice(&nlen_u16.to_le_bytes());
        out.write_all(&block_hdr)?;

        // Copy `block_len` bytes spanning `header` then `body`.
        let mut left = block_len;
        if offset < header.len() {
            let take = (header.len() - offset).min(left);
            out.write_all(&header[offset..offset + take])?;
            offset += take;
            left -= take;
        }
        if left > 0 {
            let body_offset = offset - header.len();
            out.write_all(&body[body_offset..body_offset + left])?;
            offset += left;
        }
    }
    out.write_all(&adler.finish().to_be_bytes())
}

fn read_stored_loose_object(
    git_dir: &Path,
    oid: &[u8; 20],
) -> io::Result<Option<(Vec<u8>, Vec<u8>)>> {
    let hex = hex_encode(oid);
    let obj_path = git_dir.join("objects").join(&hex[..2]).join(&hex[2..]);
    let compressed = match fs::read(&obj_path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    if compressed.len() < 6 || (compressed[0] & 0x0F) != 8 {
        return Ok(None);
    }
    // Check FDICT bit (bit 5 of FLG).
    if (compressed[1] & 0x20) != 0 {
        return Ok(None);
    }
    let mut pos = 2usize;
    let payload_end = compressed.len() - 4;
    let mut raw = Vec::new();
    loop {
        if pos >= payload_end {
            return Ok(None);
        }
        let hdr = compressed[pos];
        pos += 1;
        let bfinal = (hdr & 0x01) != 0;
        let btype = (hdr >> 1) & 0x03;
        if btype != 0 {
            // Compressed DEFLATE block (e.g. written by real `git`); trigger fallback.
            return Ok(None);
        }
        if pos + 4 > payload_end {
            return Ok(None);
        }
        let len = u16::from_le_bytes([compressed[pos], compressed[pos + 1]]) as usize;
        let nlen = u16::from_le_bytes([compressed[pos + 2], compressed[pos + 3]]);
        if (len as u16) != !nlen {
            return Ok(None);
        }
        pos += 4;
        if pos + len > payload_end {
            return Ok(None);
        }
        raw.extend_from_slice(&compressed[pos..pos + len]);
        pos += len;
        if bfinal {
            break;
        }
    }
    let Some(nul) = raw.iter().position(|&b| b == 0) else {
        return Ok(None);
    };
    let header = raw[..nul].to_vec();
    let body = raw[nul + 1..].to_vec();
    Ok(Some((header, body)))
}

// ---------------------------------------------------------------------------
// Git Trees, Commits, Refs, and Index
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FileMode {
    Regular,
    Executable,
    Symlink,
}

impl FileMode {
    fn as_tree_bytes(self) -> &'static [u8] {
        match self {
            Self::Regular => b"100644",
            Self::Executable => b"100755",
            Self::Symlink => b"120000",
        }
    }

    fn as_index_u32(self) -> u32 {
        match self {
            Self::Regular => 0o100644,
            Self::Executable => 0o100755,
            Self::Symlink => 0o120000,
        }
    }

    fn from_tree_mode(mode: &[u8]) -> Option<Self> {
        match mode {
            b"100644" | b"644" => Some(Self::Regular),
            b"100755" | b"755" => Some(Self::Executable),
            b"120000" => Some(Self::Symlink),
            _ => None,
        }
    }
}

#[derive(Clone, Default)]
struct TreeNode {
    entries: BTreeMap<Vec<u8>, TreeEntry>,
    cached_oid: Option<[u8; 20]>,
}

#[derive(Clone)]
enum TreeEntry {
    File { mode: FileMode, oid: [u8; 20] },
    Dir(TreeNode),
}

impl TreeNode {
    fn insert(&mut self, components: &[&[u8]], mode: FileMode, oid: [u8; 20]) {
        self.cached_oid = None;
        if components.len() == 1 {
            self.entries
                .insert(components[0].to_vec(), TreeEntry::File { mode, oid });
            return;
        }
        let dir_name = components[0];
        let needs_dir = !matches!(self.entries.get(dir_name), Some(TreeEntry::Dir(_)));
        if needs_dir {
            self.entries
                .insert(dir_name.to_vec(), TreeEntry::Dir(TreeNode::default()));
        }
        if let Some(TreeEntry::Dir(sub)) = self.entries.get_mut(dir_name) {
            sub.insert(&components[1..], mode, oid);
        }
    }

    fn remove(&mut self, components: &[&[u8]]) {
        self.cached_oid = None;
        if components.is_empty() {
            return;
        }
        if components.len() == 1 {
            self.entries.remove(components[0]);
            return;
        }
        let dir_name = components[0];
        let become_empty = if let Some(TreeEntry::Dir(sub)) = self.entries.get_mut(dir_name) {
            sub.remove(&components[1..]);
            sub.entries.is_empty()
        } else {
            false
        };
        if become_empty {
            self.entries.remove(dir_name);
        }
    }

    fn clear(&mut self) {
        self.entries.clear();
        self.cached_oid = None;
    }

    fn write_tree(&mut self, git_dir: &Path) -> io::Result<[u8; 20]> {
        if let Some(oid) = self.cached_oid {
            return Ok(oid);
        }
        struct SerializedTreeEntry {
            sort_key: Vec<u8>,
            mode: &'static [u8],
            name: Vec<u8>,
            oid: [u8; 20],
        }
        let mut items: Vec<SerializedTreeEntry> = Vec::with_capacity(self.entries.len());
        for (name, entry) in &mut self.entries {
            match entry {
                TreeEntry::File { mode, oid } => {
                    items.push(SerializedTreeEntry {
                        sort_key: name.clone(),
                        mode: mode.as_tree_bytes(),
                        name: name.clone(),
                        oid: *oid,
                    });
                }
                TreeEntry::Dir(sub) => {
                    if sub.entries.is_empty() {
                        continue;
                    }
                    let sub_oid = sub.write_tree(git_dir)?;
                    let mut sort_key = Vec::with_capacity(name.len() + 1);
                    sort_key.extend_from_slice(name);
                    sort_key.push(b'/');
                    items.push(SerializedTreeEntry {
                        sort_key,
                        mode: b"40000",
                        name: name.clone(),
                        oid: sub_oid,
                    });
                }
            }
        }
        items.sort_by(|a, b| a.sort_key.cmp(&b.sort_key));

        let mut payload = Vec::with_capacity(items.len() * 32);
        for item in &items {
            payload.extend_from_slice(item.mode);
            payload.push(b' ');
            payload.extend_from_slice(&item.name);
            payload.push(0);
            payload.extend_from_slice(&item.oid);
        }
        let oid = write_loose_object(git_dir, b"tree", &payload)?;
        self.cached_oid = Some(oid);
        Ok(oid)
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        out.push(HEX[(b >> 4) as usize] as char);
        out.push(HEX[(b & 0x0F) as usize] as char);
    }
    out
}

fn hex_decode_20(hex: &[u8]) -> Option<[u8; 20]> {
    if hex.len() != 40 {
        return None;
    }
    let mut out = [0u8; 20];
    for (i, chunk) in hex.as_chunks::<2>().0.iter().enumerate() {
        let hi = hex_nibble(chunk[0])?;
        let lo = hex_nibble(chunk[1])?;
        out[i] = (hi << 4) | lo;
    }
    Some(out)
}

fn hex_nibble(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// `git fast-import` Parser
// ---------------------------------------------------------------------------

enum ParseOutcome {
    Done,
    Fallback,
}

struct FastImport<'a> {
    git_dir: &'a Path,
    marks: HashMap<u64, MarkedObject>,
    refs: HashMap<String, [u8; 20]>,
    initial_refs: HashMap<String, Option<[u8; 20]>>,
    updated_refs: HashMap<String, [u8; 20]>,
    commit_trees: HashMap<[u8; 20], TreeNode>,
}

#[derive(Clone)]
enum MarkedObject {
    Blob([u8; 20]),
    Commit([u8; 20]),
}

struct Cursor<'a> {
    input: &'a [u8],
    pos: usize,
}

impl<'a> Cursor<'a> {
    fn new(input: &'a [u8]) -> Self {
        Self { input, pos: 0 }
    }

    fn peek_line(&self) -> Option<&'a [u8]> {
        if self.pos >= self.input.len() {
            return None;
        }
        let rest = &self.input[self.pos..];
        let end = rest.iter().position(|&b| b == b'\n').unwrap_or(rest.len());
        Some(&rest[..end])
    }

    fn next_line(&mut self) -> Option<&'a [u8]> {
        if self.pos >= self.input.len() {
            return None;
        }
        let rest = &self.input[self.pos..];
        if let Some(nl) = rest.iter().position(|&b| b == b'\n') {
            self.pos += nl + 1;
            Some(&rest[..nl])
        } else {
            self.pos = self.input.len();
            Some(rest)
        }
    }

    fn skip_blank_and_comments(&mut self) {
        while let Some(line) = self.peek_line() {
            if line.is_empty() || line.starts_with(b"#") {
                self.next_line();
            } else {
                break;
            }
        }
    }

    fn read_data(&mut self) -> Option<&'a [u8]> {
        let line = self.next_line()?;
        let rest = line.strip_prefix(b"data ")?;
        if rest.starts_with(b"<<") {
            return None;
        }
        let count_str = std::str::from_utf8(rest).ok()?.trim();
        let count: usize = count_str.parse().ok()?;
        if self.pos + count > self.input.len() {
            return None;
        }
        let bytes = &self.input[self.pos..self.pos + count];
        self.pos += count;
        if self.input.get(self.pos) == Some(&b'\n') {
            self.pos += 1;
        }
        Some(bytes)
    }
}

impl<'a> FastImport<'a> {
    fn new(git_dir: &'a Path) -> Self {
        Self {
            git_dir,
            marks: HashMap::new(),
            refs: HashMap::new(),
            initial_refs: HashMap::new(),
            updated_refs: HashMap::new(),
            commit_trees: HashMap::new(),
        }
    }

    fn run(&mut self, input: &[u8]) -> io::Result<ParseOutcome> {
        let mut cursor = Cursor::new(input);
        loop {
            cursor.skip_blank_and_comments();
            let Some(line) = cursor.peek_line() else {
                self.finalize_reflogs()?;
                return Ok(ParseOutcome::Done);
            };
            if line == b"done" {
                self.finalize_reflogs()?;
                return Ok(ParseOutcome::Done);
            }
            if line == b"blob" {
                cursor.next_line();
                if !self.parse_blob(&mut cursor)? {
                    return Ok(ParseOutcome::Fallback);
                }
            } else if let Some(ref_bytes) = line.strip_prefix(b"commit ") {
                cursor.next_line();
                let Ok(ref_name) = std::str::from_utf8(ref_bytes) else {
                    return Ok(ParseOutcome::Fallback);
                };
                if !self.parse_commit(&mut cursor, ref_name.trim())? {
                    return Ok(ParseOutcome::Fallback);
                }
            } else if let Some(ref_bytes) = line.strip_prefix(b"reset ") {
                cursor.next_line();
                let Ok(ref_name) = std::str::from_utf8(ref_bytes) else {
                    return Ok(ParseOutcome::Fallback);
                };
                if !self.parse_reset(&mut cursor, ref_name.trim())? {
                    return Ok(ParseOutcome::Fallback);
                }
            } else if let Some(tag_bytes) = line.strip_prefix(b"tag ") {
                cursor.next_line();
                let Ok(tag_name) = std::str::from_utf8(tag_bytes) else {
                    return Ok(ParseOutcome::Fallback);
                };
                if !self.parse_tag(&mut cursor, tag_name.trim())? {
                    return Ok(ParseOutcome::Fallback);
                }
            } else {
                return Ok(ParseOutcome::Fallback);
            }
        }
    }

    fn parse_blob(&mut self, cursor: &mut Cursor<'_>) -> io::Result<bool> {
        cursor.skip_blank_and_comments();
        let mut mark_id = None;
        if let Some(line) = cursor.peek_line()
            && let Some(rest) = line.strip_prefix(b"mark :")
        {
            let Ok(s) = std::str::from_utf8(rest) else {
                return Ok(false);
            };
            let Ok(id) = s.trim().parse::<u64>() else {
                return Ok(false);
            };
            mark_id = Some(id);
            cursor.next_line();
            cursor.skip_blank_and_comments();
        }
        let Some(data) = cursor.read_data() else {
            return Ok(false);
        };
        let oid = write_loose_object(self.git_dir, b"blob", data)?;
        if let Some(id) = mark_id {
            self.marks.insert(id, MarkedObject::Blob(oid));
        }
        Ok(true)
    }

    fn parse_commit(&mut self, cursor: &mut Cursor<'_>, ref_name: &str) -> io::Result<bool> {
        if !is_safe_ref_name(ref_name) {
            return Ok(false);
        }
        let mut mark_id: Option<u64> = None;
        let mut author: Option<Vec<u8>> = None;
        let mut committer: Option<Vec<u8>> = None;

        cursor.skip_blank_and_comments();
        while let Some(line) = cursor.peek_line() {
            if let Some(rest) = line.strip_prefix(b"mark :") {
                let Ok(s) = std::str::from_utf8(rest) else {
                    return Ok(false);
                };
                let Ok(id) = s.trim().parse::<u64>() else {
                    return Ok(false);
                };
                mark_id = Some(id);
                cursor.next_line();
                cursor.skip_blank_and_comments();
            } else if let Some(rest) = line.strip_prefix(b"author ") {
                author = Some(rest.to_vec());
                cursor.next_line();
                cursor.skip_blank_and_comments();
            } else if let Some(rest) = line.strip_prefix(b"committer ") {
                committer = Some(rest.to_vec());
                cursor.next_line();
                cursor.skip_blank_and_comments();
            } else {
                break;
            }
        }
        let Some(committer_bytes) = committer else {
            return Ok(false);
        };
        let author_bytes = author.unwrap_or_else(|| committer_bytes.clone());

        let Some(message) = cursor.read_data() else {
            return Ok(false);
        };

        let mut explicit_from: Option<[u8; 20]> = None;
        let mut from_seen = false;
        let mut merges: Vec<[u8; 20]> = Vec::new();

        loop {
            cursor.skip_blank_and_comments();
            let Some(line) = cursor.peek_line() else {
                break;
            };
            if let Some(rest) = line.strip_prefix(b"from ") {
                if from_seen {
                    return Ok(false);
                }
                from_seen = true;
                cursor.next_line();
                let Some(oid) = self.resolve_committish(rest) else {
                    return Ok(false);
                };
                explicit_from = Some(oid);
            } else if let Some(rest) = line.strip_prefix(b"merge ") {
                cursor.next_line();
                let Some(oid) = self.resolve_committish(rest) else {
                    return Ok(false);
                };
                merges.push(oid);
            } else {
                break;
            }
        }

        let (first_parent, mut tree) = if from_seen {
            let Some(parent_oid) = explicit_from else {
                return Ok(false);
            };
            let Some(parent_tree) = self.commit_trees.get(&parent_oid).cloned() else {
                return Ok(false);
            };
            (Some(parent_oid), parent_tree)
        } else if let Some(&tip_oid) = self.refs.get(ref_name) {
            let Some(tip_tree) = self.commit_trees.get(&tip_oid).cloned() else {
                return Ok(false);
            };
            (Some(tip_oid), tip_tree)
        } else {
            (None, TreeNode::default())
        };

        loop {
            cursor.skip_blank_and_comments();
            let Some(line) = cursor.peek_line() else {
                break;
            };
            if let Some(rest) = line.strip_prefix(b"M ") {
                cursor.next_line();
                if !self.apply_filemodify(cursor, &mut tree, rest)? {
                    return Ok(false);
                }
            } else if let Some(rest) = line.strip_prefix(b"D ") {
                cursor.next_line();
                let Some(path) = parse_fast_import_path(rest) else {
                    return Ok(false);
                };
                let Some(components) = split_git_path(&path) else {
                    return Ok(false);
                };
                tree.remove(&components);
            } else if line == b"deleteall" {
                cursor.next_line();
                tree.clear();
            } else if is_top_level_command(line) {
                break;
            } else {
                return Ok(false);
            }
        }

        let tree_oid = tree.write_tree(self.git_dir)?;
        let mut commit_body = Vec::with_capacity(256 + message.len());
        commit_body.extend_from_slice(b"tree ");
        commit_body.extend_from_slice(hex_encode(&tree_oid).as_bytes());
        commit_body.push(b'\n');
        if let Some(parent) = first_parent {
            commit_body.extend_from_slice(b"parent ");
            commit_body.extend_from_slice(hex_encode(&parent).as_bytes());
            commit_body.push(b'\n');
        }
        for merge in &merges {
            commit_body.extend_from_slice(b"parent ");
            commit_body.extend_from_slice(hex_encode(merge).as_bytes());
            commit_body.push(b'\n');
        }
        commit_body.extend_from_slice(b"author ");
        commit_body.extend_from_slice(&author_bytes);
        commit_body.push(b'\n');
        commit_body.extend_from_slice(b"committer ");
        commit_body.extend_from_slice(&committer_bytes);
        commit_body.extend_from_slice(b"\n\n");
        commit_body.extend_from_slice(message);

        let commit_oid = write_loose_object(self.git_dir, b"commit", &commit_body)?;
        self.write_ref(ref_name, commit_oid)?;
        self.commit_trees.insert(commit_oid, tree);
        if let Some(id) = mark_id {
            self.marks.insert(id, MarkedObject::Commit(commit_oid));
        }
        Ok(true)
    }

    fn apply_filemodify(
        &mut self,
        cursor: &mut Cursor<'_>,
        tree: &mut TreeNode,
        rest: &[u8],
    ) -> io::Result<bool> {
        let Some(sp1) = rest.iter().position(|&b| b == b' ') else {
            return Ok(false);
        };
        let mode_bytes = &rest[..sp1];
        let Some(mode) = FileMode::from_tree_mode(mode_bytes) else {
            return Ok(false);
        };
        let after_mode = &rest[sp1 + 1..];
        let Some(sp2) = after_mode.iter().position(|&b| b == b' ') else {
            return Ok(false);
        };
        let dataref = &after_mode[..sp2];
        let raw_path = &after_mode[sp2 + 1..];
        let Some(path) = parse_fast_import_path(raw_path) else {
            return Ok(false);
        };
        let Some(components) = split_git_path(&path) else {
            return Ok(false);
        };

        let oid = if dataref == b"inline" {
            let Some(data) = cursor.read_data() else {
                return Ok(false);
            };
            write_loose_object(self.git_dir, b"blob", data)?
        } else if let Some(mark_bytes) = dataref.strip_prefix(b":") {
            let Ok(s) = std::str::from_utf8(mark_bytes) else {
                return Ok(false);
            };
            let Ok(id) = s.parse::<u64>() else {
                return Ok(false);
            };
            match self.marks.get(&id) {
                Some(MarkedObject::Blob(oid)) => *oid,
                _ => return Ok(false),
            }
        } else if let Some(oid) = hex_decode_20(dataref) {
            oid
        } else {
            return Ok(false);
        };

        tree.insert(&components, mode, oid);
        Ok(true)
    }

    fn parse_reset(&mut self, cursor: &mut Cursor<'_>, ref_name: &str) -> io::Result<bool> {
        if !is_safe_ref_name(ref_name) {
            return Ok(false);
        }
        cursor.skip_blank_and_comments();
        if let Some(line) = cursor.peek_line()
            && let Some(rest) = line.strip_prefix(b"from ")
        {
            cursor.next_line();
            let trimmed = trim_ascii_whitespace(rest);
            if trimmed == b":0" || trimmed == [b'0'; 40] {
                self.clear_ref(ref_name)?;
                return Ok(true);
            }
            let Some(oid) = self.resolve_committish(trimmed) else {
                return Ok(false);
            };
            self.write_ref(ref_name, oid)?;
            return Ok(true);
        }
        self.clear_ref(ref_name)?;
        Ok(true)
    }

    fn parse_tag(&mut self, cursor: &mut Cursor<'_>, tag_name: &str) -> io::Result<bool> {
        let ref_name = if tag_name.starts_with("refs/tags/") {
            tag_name.to_owned()
        } else {
            format!("refs/tags/{tag_name}")
        };
        if !is_safe_ref_name(&ref_name) {
            return Ok(false);
        }
        let short_name = ref_name.strip_prefix("refs/tags/").unwrap_or(tag_name);

        cursor.skip_blank_and_comments();
        let Some(from_line) = cursor.next_line() else {
            return Ok(false);
        };
        let Some(from_rest) = from_line.strip_prefix(b"from ") else {
            return Ok(false);
        };
        let Some(target_oid) = self.resolve_committish(from_rest) else {
            return Ok(false);
        };

        cursor.skip_blank_and_comments();
        let mut tagger: Option<Vec<u8>> = None;
        if let Some(line) = cursor.peek_line()
            && let Some(rest) = line.strip_prefix(b"tagger ")
        {
            tagger = Some(rest.to_vec());
            cursor.next_line();
            cursor.skip_blank_and_comments();
        }
        let Some(message) = cursor.read_data() else {
            return Ok(false);
        };

        let mut tag_body = Vec::with_capacity(192 + message.len());
        tag_body.extend_from_slice(b"object ");
        tag_body.extend_from_slice(hex_encode(&target_oid).as_bytes());
        tag_body.extend_from_slice(b"\ntype commit\ntag ");
        tag_body.extend_from_slice(short_name.as_bytes());
        tag_body.push(b'\n');
        if let Some(tagger_bytes) = tagger {
            tag_body.extend_from_slice(b"tagger ");
            tag_body.extend_from_slice(&tagger_bytes);
            tag_body.push(b'\n');
        }
        tag_body.push(b'\n');
        tag_body.extend_from_slice(message);

        let tag_oid = write_loose_object(self.git_dir, b"tag", &tag_body)?;
        self.write_ref(&ref_name, tag_oid)?;
        Ok(true)
    }

    fn resolve_committish(&self, raw: &[u8]) -> Option<[u8; 20]> {
        let trimmed = trim_ascii_whitespace(raw);
        if let Some(mark_bytes) = trimmed.strip_prefix(b":") {
            let id = std::str::from_utf8(mark_bytes).ok()?.parse::<u64>().ok()?;
            return match self.marks.get(&id) {
                Some(MarkedObject::Commit(oid)) => Some(*oid),
                _ => None,
            };
        }
        if let Some(oid) = hex_decode_20(trimmed) {
            return Some(oid);
        }
        let ref_name = std::str::from_utf8(trimmed).ok()?;
        self.refs.get(ref_name).copied()
    }

    fn record_initial_ref(&mut self, ref_name: &str) -> io::Result<()> {
        if self.initial_refs.contains_key(ref_name) {
            return Ok(());
        }
        let existing = match fs::read_to_string(self.git_dir.join(ref_name)) {
            Ok(hex) => hex_decode_20(hex.trim().as_bytes()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => None,
            Err(err) => return Err(err),
        };
        self.initial_refs.insert(ref_name.to_owned(), existing);
        Ok(())
    }

    fn write_ref(&mut self, ref_name: &str, oid: [u8; 20]) -> io::Result<()> {
        self.record_initial_ref(ref_name)?;
        let ref_path = self.git_dir.join(ref_name);
        if let Some(parent) = ref_path.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut line = hex_encode(&oid);
        line.push('\n');
        fs::write(&ref_path, line.as_bytes())?;
        self.refs.insert(ref_name.to_owned(), oid);
        self.updated_refs.insert(ref_name.to_owned(), oid);
        Ok(())
    }

    fn clear_ref(&mut self, ref_name: &str) -> io::Result<()> {
        self.record_initial_ref(ref_name)?;
        self.refs.remove(ref_name);
        self.updated_refs.remove(ref_name);
        let ref_path = self.git_dir.join(ref_name);
        match fs::remove_file(&ref_path) {
            Ok(()) => {}
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        let log_path = self.git_dir.join("logs").join(ref_name);
        match fs::remove_file(&log_path) {
            Ok(()) => Ok(()),
            Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(err) => Err(err),
        }
    }

    fn finalize_reflogs(&self) -> io::Result<()> {
        let head_symref = fs::read_to_string(self.git_dir.join("HEAD"))
            .ok()
            .and_then(|head| {
                head.trim()
                    .strip_prefix("ref: ")
                    .map(|target| target.trim().to_owned())
            });
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(1_700_000_000, |duration| duration.as_secs());
        let suffix = format!("Fixture <fixture@example.invalid> {now} +0000\tfast-import\n");

        for (ref_name, new_oid) in &self.updated_refs {
            let should_log = ref_name == "HEAD"
                || ref_name.starts_with("refs/heads/")
                || ref_name.starts_with("refs/remotes/")
                || ref_name.starts_with("refs/notes/");
            if !should_log {
                continue;
            }
            let old_oid = self
                .initial_refs
                .get(ref_name)
                .and_then(|oid| *oid)
                .unwrap_or([0u8; 20]);
            let entry = format!("{} {} {suffix}", hex_encode(&old_oid), hex_encode(new_oid));
            append_reflog_line(&self.git_dir.join("logs").join(ref_name), &entry)?;
            if head_symref.as_deref() == Some(ref_name.as_str()) {
                append_reflog_line(&self.git_dir.join("logs/HEAD"), &entry)?;
            }
        }
        Ok(())
    }
}

fn append_reflog_line(path: &Path, line: &str) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.write_all(line.as_bytes())
}

fn is_top_level_command(line: &[u8]) -> bool {
    line == b"done"
        || line == b"blob"
        || line.starts_with(b"commit ")
        || line.starts_with(b"reset ")
        || line.starts_with(b"tag ")
        || line.starts_with(b"feature ")
        || line.starts_with(b"option ")
        || line.starts_with(b"progress ")
        || line == b"checkpoint"
        || line.starts_with(b"cat-blob ")
        || line.starts_with(b"get-mark ")
        || line.starts_with(b"ls ")
}

fn trim_ascii_whitespace(mut bytes: &[u8]) -> &[u8] {
    while let Some((&first, rest)) = bytes.split_first() {
        if first.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    while let Some((&last, rest)) = bytes.split_last() {
        if last.is_ascii_whitespace() {
            bytes = rest;
        } else {
            break;
        }
    }
    bytes
}

fn is_safe_ref_name(ref_name: &str) -> bool {
    if ref_name.is_empty() || ref_name.contains("..") || ref_name.contains('\\') {
        return false;
    }
    let path = Path::new(ref_name);
    path.components().all(|c| matches!(c, Component::Normal(_)))
        && (ref_name.starts_with("refs/") || ref_name == "HEAD")
}

fn parse_fast_import_path(raw: &[u8]) -> Option<Vec<u8>> {
    if raw.is_empty() {
        return None;
    }
    if !raw.starts_with(b"\"") {
        return Some(raw.to_vec());
    }
    if raw.len() < 2 || !raw.ends_with(b"\"") {
        return None;
    }
    let inner = &raw[1..raw.len() - 1];
    let mut out = Vec::with_capacity(inner.len());
    let mut i = 0usize;
    while i < inner.len() {
        let b = inner[i];
        if b != b'\\' {
            out.push(b);
            i += 1;
            continue;
        }
        i += 1;
        if i >= inner.len() {
            return None;
        }
        match inner[i] {
            b'\\' => {
                out.push(b'\\');
                i += 1;
            }
            b'"' => {
                out.push(b'"');
                i += 1;
            }
            b'a' => {
                out.push(0x07);
                i += 1;
            }
            b'b' => {
                out.push(0x08);
                i += 1;
            }
            b't' => {
                out.push(b'\t');
                i += 1;
            }
            b'n' => {
                out.push(b'\n');
                i += 1;
            }
            b'v' => {
                out.push(0x0b);
                i += 1;
            }
            b'f' => {
                out.push(0x0c);
                i += 1;
            }
            b'r' => {
                out.push(b'\r');
                i += 1;
            }
            c @ b'0'..=b'7' => {
                let mut val = u16::from(c - b'0');
                i += 1;
                for _ in 0..2 {
                    if let Some(&next) = inner.get(i)
                        && (b'0'..=b'7').contains(&next)
                    {
                        val = val * 8 + u16::from(next - b'0');
                        i += 1;
                    } else {
                        break;
                    }
                }
                if val > 255 {
                    return None;
                }
                out.push(val as u8);
            }
            _ => return None,
        }
    }
    Some(out)
}

fn split_git_path(path: &[u8]) -> Option<Vec<&[u8]>> {
    if path.is_empty() || path.starts_with(b"/") || path.ends_with(b"/") || path.contains(&0) {
        return None;
    }
    let parts: Vec<&[u8]> = path.split(|&b| b == b'/').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == b"." || *p == b".." || *p == b".git")
    {
        return None;
    }
    Some(parts)
}

// ---------------------------------------------------------------------------
// Worktree Materialization + DIRC v2 Index Writer
// ---------------------------------------------------------------------------

fn resolve_head_oid(git_dir: &Path) -> io::Result<Option<[u8; 20]>> {
    let head_bytes = match fs::read_to_string(git_dir.join("HEAD")) {
        Ok(s) => s,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err),
    };
    let trimmed = head_bytes.trim();
    if let Some(ref_name) = trimmed.strip_prefix("ref: ") {
        let ref_path = git_dir.join(ref_name.trim());
        match fs::read_to_string(&ref_path) {
            Ok(hex) => Ok(hex_decode_20(hex.trim().as_bytes())),
            Err(err) if err.kind() == io::ErrorKind::NotFound => {
                // Check packed-refs if ref was packed.
                let packed_path = git_dir.join("packed-refs");
                let Ok(packed) = fs::read_to_string(packed_path) else {
                    return Ok(None);
                };
                for line in packed.lines() {
                    if line.starts_with('#') || line.starts_with('^') {
                        continue;
                    }
                    if let Some((oid_hex, name)) = line.split_once(' ')
                        && name.trim() == ref_name.trim()
                    {
                        return Ok(hex_decode_20(oid_hex.trim().as_bytes()));
                    }
                }
                Ok(None)
            }
            Err(err) => Err(err),
        }
    } else {
        Ok(hex_decode_20(trimmed.as_bytes()))
    }
}

fn read_commit_tree_oid(git_dir: &Path, commit_oid: &[u8; 20]) -> io::Result<Option<[u8; 20]>> {
    let Some((header, body)) = read_stored_loose_object(git_dir, commit_oid)? else {
        return Ok(None);
    };
    if !header.starts_with(b"commit ") {
        return Ok(None);
    }
    let Some(tree_line) = body.split(|&b| b == b'\n').next() else {
        return Ok(None);
    };
    let Some(hex) = tree_line.strip_prefix(b"tree ") else {
        return Ok(None);
    };
    Ok(hex_decode_20(hex))
}

fn materialize_tree(
    git_dir: &Path,
    tree_oid: &[u8; 20],
    dir_path: &Path,
    rel_prefix: Vec<u8>,
    entries: &mut BTreeMap<Vec<u8>, (FileMode, [u8; 20])>,
) -> io::Result<Option<()>> {
    let Some((header, body)) = read_stored_loose_object(git_dir, tree_oid)? else {
        return Ok(None);
    };
    if !header.starts_with(b"tree ") {
        return Ok(None);
    }
    fs::create_dir_all(dir_path)?;

    let mut pos = 0usize;
    while pos < body.len() {
        let Some(sp_rel) = body[pos..].iter().position(|&b| b == b' ') else {
            return Ok(None);
        };
        let mode_bytes = &body[pos..pos + sp_rel];
        pos += sp_rel + 1;
        let Some(nul_rel) = body[pos..].iter().position(|&b| b == 0) else {
            return Ok(None);
        };
        let name_bytes = &body[pos..pos + nul_rel];
        pos += nul_rel + 1;
        if pos + 20 > body.len() {
            return Ok(None);
        }
        let mut child_oid = [0u8; 20];
        child_oid.copy_from_slice(&body[pos..pos + 20]);
        pos += 20;

        let mut child_rel = rel_prefix.clone();
        if !child_rel.is_empty() {
            child_rel.push(b'/');
        }
        child_rel.extend_from_slice(name_bytes);
        let child_fs_path = dir_path.join(os_str_from_bytes(name_bytes));

        if mode_bytes == b"40000" {
            if materialize_tree(git_dir, &child_oid, &child_fs_path, child_rel, entries)?.is_none()
            {
                return Ok(None);
            }
        } else {
            let Some(mode) = FileMode::from_tree_mode(mode_bytes) else {
                return Ok(None);
            };
            let Some((blob_hdr, blob_body)) = read_stored_loose_object(git_dir, &child_oid)? else {
                return Ok(None);
            };
            if !blob_hdr.starts_with(b"blob ") {
                return Ok(None);
            }
            write_worktree_entry(&child_fs_path, mode, &blob_body)?;
            entries.insert(child_rel, (mode, child_oid));
        }
    }
    Ok(Some(()))
}

fn write_worktree_entry(path: &Path, mode: FileMode, bytes: &[u8]) -> io::Result<()> {
    match mode {
        FileMode::Symlink => {
            if path.symlink_metadata().is_ok() {
                let _ = fs::remove_file(path);
            }
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(os_str_from_bytes(bytes), path)?;
            }
            #[cfg(not(unix))]
            {
                fs::write(path, bytes)?;
            }
            Ok(())
        }
        FileMode::Regular | FileMode::Executable => {
            write_regular_file(path, bytes)?;
            #[cfg(unix)]
            if mode == FileMode::Executable {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = fs::metadata(path)?.permissions();
                perms.set_mode(0o755);
                fs::set_permissions(path, perms)?;
            }
            Ok(())
        }
    }
}

#[cfg(unix)]
fn os_str_from_bytes(bytes: &[u8]) -> &std::ffi::OsStr {
    use std::os::unix::ffi::OsStrExt;
    std::ffi::OsStr::from_bytes(bytes)
}

#[cfg(not(unix))]
fn os_str_from_bytes(bytes: &[u8]) -> std::ffi::OsString {
    std::ffi::OsString::from(String::from_utf8_lossy(bytes).into_owned())
}

fn write_dirc_v2_index(
    git_dir: &Path,
    repo_root: &Path,
    entries: &BTreeMap<Vec<u8>, (FileMode, [u8; 20])>,
    unstaged_paths: &HashSet<&[u8]>,
) -> io::Result<()> {
    let mut buf = Vec::with_capacity(12 + entries.len() * 80 + 20);
    buf.extend_from_slice(b"DIRC");
    buf.extend_from_slice(&2u32.to_be_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_be_bytes());

    for (rel_path, &(mode, oid)) in entries {
        let is_unstaged = unstaged_paths.contains(rel_path.as_slice());
        let stat = if is_unstaged {
            // Zero stat-cache fields when `unstaged` overwrites this path so
            // racy-git never reports a false clean entry for same-size edits
            // within the same filesystem timestamp tick.
            IndexStatCache::default()
        } else {
            stat_cache_fields(&repo_root.join(path_from_bytes(rel_path)))?
        };
        buf.extend_from_slice(&stat.ctime_s.to_be_bytes());
        buf.extend_from_slice(&stat.ctime_ns.to_be_bytes());
        buf.extend_from_slice(&stat.mtime_s.to_be_bytes());
        buf.extend_from_slice(&stat.mtime_ns.to_be_bytes());
        buf.extend_from_slice(&stat.dev.to_be_bytes());
        buf.extend_from_slice(&stat.ino.to_be_bytes());
        buf.extend_from_slice(&mode.as_index_u32().to_be_bytes());
        buf.extend_from_slice(&stat.uid.to_be_bytes());
        buf.extend_from_slice(&stat.gid.to_be_bytes());
        buf.extend_from_slice(&stat.size.to_be_bytes());
        buf.extend_from_slice(&oid);
        let flags = (rel_path.len().min(0x0FFF)) as u16;
        buf.extend_from_slice(&flags.to_be_bytes());
        buf.extend_from_slice(rel_path);
        // DIRC header is 12 bytes, so pad EACH entry's own length (`62 + path.len() + pad`)
        // to a multiple of 8 (1..=8 NUL bytes), NOT file offset % 8.
        let pad_len = 8 - ((62 + rel_path.len()) % 8);
        buf.resize(buf.len() + pad_len, 0);
    }

    let mut hasher = Sha1::new();
    hasher.update(&buf);
    let checksum = hasher.finalize();
    buf.extend_from_slice(&checksum);

    fs::write(git_dir.join("index"), &buf)
}

#[cfg(unix)]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(std::ffi::OsStr::from_bytes(bytes))
}

#[cfg(not(unix))]
fn path_from_bytes(bytes: &[u8]) -> PathBuf {
    PathBuf::from(String::from_utf8_lossy(bytes).into_owned())
}

#[derive(Default)]
struct IndexStatCache {
    ctime_s: u32,
    ctime_ns: u32,
    mtime_s: u32,
    mtime_ns: u32,
    dev: u32,
    ino: u32,
    uid: u32,
    gid: u32,
    size: u32,
}

#[cfg(unix)]
fn stat_cache_fields(path: &Path) -> io::Result<IndexStatCache> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path)?;
    Ok(IndexStatCache {
        ctime_s: meta.ctime() as u32,
        ctime_ns: meta.ctime_nsec() as u32,
        mtime_s: meta.mtime() as u32,
        mtime_ns: meta.mtime_nsec() as u32,
        dev: meta.dev() as u32,
        ino: meta.ino() as u32,
        uid: meta.uid(),
        gid: meta.gid(),
        size: meta.size() as u32,
    })
}

#[cfg(not(unix))]
fn stat_cache_fields(_path: &Path) -> io::Result<IndexStatCache> {
    Ok(IndexStatCache::default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn real_git(path: &Path, args: &[&str], stdin_bytes: Option<&[u8]>) -> Vec<u8> {
        let mut command = Command::new("git");
        command
            .arg("-C")
            .arg(path)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_TERMINAL_PROMPT", "0");
        for name in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_OBJECT_DIRECTORY",
            "GIT_ALTERNATE_OBJECT_DIRECTORIES",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
            "GIT_ASKPASS",
            "SSH_ASKPASS",
        ] {
            command.env_remove(name);
        }
        command.env(FSYNC_NONE_ENV.0, FSYNC_NONE_ENV.1);
        if stdin_bytes.is_some() {
            command.stdin(Stdio::piped());
        } else {
            command.stdin(Stdio::null());
        }
        command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = command.spawn().unwrap();
        if let Some(bytes) = stdin_bytes
            && let Some(mut stdin) = child.stdin.take()
        {
            stdin.write_all(bytes).unwrap();
        }
        let output = child.wait_with_output().unwrap();
        assert!(
            output.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        output.stdout
    }

    #[test]
    fn sha1_matches_nist_vectors() {
        let empty = Sha1::new().finalize();
        assert_eq!(
            hex_encode(&empty),
            "da39a3ee5e6b4b0d3255bfef95601890afd80709"
        );

        let mut h = Sha1::new();
        h.update(b"abc");
        assert_eq!(
            hex_encode(&h.finalize()),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );

        let mut h = Sha1::new();
        h.update(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq");
        assert_eq!(
            hex_encode(&h.finalize()),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
    }

    #[test]
    fn pure_rust_fast_import_matches_real_git_bit_for_bit() {
        let script = concat!(
            "blob\nmark :1\ndata 11\nblob-alpha\n\n",
            "commit refs/heads/main\nmark :2\n",
            "author Alice <alice@example.invalid> 1700000001 +0000\n",
            "committer Fixture <fixture@example.invalid> 1700000002 +0000\n",
            "data 12\ninitial root\n",
            "M 100644 :1 a/b/c.txt\n",
            "M 100755 inline bin/run.sh\ndata 10\n#!/bin/sh\n\n",
            "M 100644 inline dir-dash/x.txt\ndata 2\nx\n",
            "M 100644 inline dir/y.txt\ndata 2\ny\n",
            "M 100644 inline dir0/z.txt\ndata 2\nz\n",
            "M 100644 inline \"src/plan\\351/components/na\\357ve.rs\"\ndata 5\ntext\n\n",
            "commit refs/heads/main\nmark :3\n",
            "committer Fixture <fixture@example.invalid> 1700000003 +0000\n",
            "data 19\nomitted author+from\n",
            "D a/b/c.txt\n",
            "M 100644 inline a/keep.txt\ndata 5\nkeep\n\n",
            "commit refs/heads/side\nmark :4\n",
            "committer Fixture <fixture@example.invalid> 1700000004 +0000\n",
            "data 11\nside branch\n",
            "from :2\n",
            "M 100644 inline side.txt\ndata 5\nside\n\n",
            "commit refs/heads/main\nmark :5\n",
            "committer Fixture <fixture@example.invalid> 1700000005 +0000\n",
            "data 10\nmerge side\n",
            "merge :4\n\n",
            "reset refs/heads/orphan\n",
            "commit refs/heads/orphan\nmark :6\n",
            "committer Fixture <fixture@example.invalid> 1700000006 +0000\n",
            "data 11\norphan root\n",
            "M 100644 inline orphan.txt\ndata 7\norphan\n\n",
            "reset refs/heads/branched\nfrom :3\n",
            "tag v1.0\nfrom :5\ntagger Fixture <fixture@example.invalid> 1700000007 +0000\ndata 8\nrelease\n\n",
            "done\n",
        );

        let dir = tempfile::tempdir().unwrap();
        let rust_repo = dir.path().join("rust");
        let git_repo = dir.path().join("real");
        fs::create_dir_all(&git_repo).unwrap();

        import_fast_import_repo(&rust_repo, script.as_bytes()).unwrap();

        real_git(&git_repo, &["init", "-b", "main"], None);
        real_git(&git_repo, &["config", "user.name", "Fixture"], None);
        real_git(
            &git_repo,
            &["config", "user.email", "fixture@example.invalid"],
            None,
        );
        real_git(
            &git_repo,
            &["fast-import", "--quiet"],
            Some(script.as_bytes()),
        );

        real_git(&rust_repo, &["fsck", "--full"], None);
        assert_eq!(
            real_git(&rust_repo, &["for-each-ref"], None),
            real_git(&git_repo, &["for-each-ref"], None)
        );
        assert_eq!(
            real_git(&rust_repo, &["log", "--all", "--format=raw"], None),
            real_git(&git_repo, &["log", "--all", "--format=raw"], None)
        );
        assert_eq!(
            real_git(&rust_repo, &["config", "--local", "--list"], None),
            real_git(&git_repo, &["config", "--local", "--list"], None)
        );
        // Verify commit :5 inherited tip :3 as first parent and merged :4 without overwriting tree.
        let parents = String::from_utf8(real_git(
            &rust_repo,
            &["rev-list", "--parents", "-n", "1", "refs/heads/main"],
            None,
        ))
        .unwrap();
        assert_eq!(parents.split_whitespace().count(), 3);

        // Verify reflogs match real `git fast-import` ref structure (`HEAD`, branches, no tags).
        let head_reflog =
            String::from_utf8(real_git(&rust_repo, &["reflog", "HEAD"], None)).unwrap();
        assert!(head_reflog.contains("fast-import"), "{head_reflog}");
        let log_g = String::from_utf8(real_git(
            &rust_repo,
            &["log", "-g", "--format=%H %gs", "refs/heads/main"],
            None,
        ))
        .unwrap();
        assert!(log_g.contains("fast-import"), "{log_g}");
        assert!(!rust_repo.join(".git/logs/refs/tags/v1.0").exists());
    }

    #[cfg(unix)]
    #[test]
    fn populate_working_tree_unlinks_existing_symlink_before_writing() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("symlink_overwrite");
        let outside_target = dir.path().join("outside.txt");
        fs::write(&outside_target, b"untouched\n").unwrap();

        let target_bytes = outside_target.to_string_lossy().into_owned();
        let script = format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 7\nsymlink\nM 120000 inline link.txt\ndata {}\n{target_bytes}\nM 120000 inline link2.txt\ndata {}\n{target_bytes}\ndone\n",
            target_bytes.len(),
            target_bytes.len(),
        );
        import_fast_import_repo(&repo, script.as_bytes()).unwrap();

        populate_working_tree(
            &repo,
            &[("link.txt", b"staged regular\n")],
            &[("link2.txt", b"unstaged regular\n")],
        )
        .unwrap();

        assert_eq!(
            fs::read(&outside_target).unwrap(),
            b"untouched\n",
            "outside symlink target must never be overwritten"
        );
        assert!(
            !fs::symlink_metadata(repo.join("link.txt"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            !fs::symlink_metadata(repo.join("link2.txt"))
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(
            fs::read(repo.join("link.txt")).unwrap(),
            b"staged regular\n"
        );
        assert_eq!(
            fs::read(repo.join("link2.txt")).unwrap(),
            b"unstaged regular\n"
        );
        real_git(&repo, &["fsck", "--full"], None);
    }

    #[test]
    fn multi_block_zlib_large_blob_passes_git_fsck() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("large");
        let payload = vec![b'A'; 140_000];
        let mut script = b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 5\nlarge\nM 100644 inline big.bin\ndata 140000\n".to_vec();
        script.extend_from_slice(&payload);
        script.extend_from_slice(b"\ndone\n");

        import_fast_import_repo(&repo, &script).unwrap();
        real_git(&repo, &["fsck", "--full"], None);
        assert_eq!(
            real_git(&repo, &["cat-file", "blob", "HEAD:big.bin"], None),
            payload
        );
    }

    #[test]
    fn populate_working_tree_and_read_index_entries_handle_racy_git_and_padding() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("work");
        // Test entry padding across 8 different path lengths (covering pad 1..=8).
        let mut script = String::from(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 4\ninit\n",
        );
        for len in 1..=10 {
            let name = "a".repeat(len);
            script.push_str(&format!("M 100644 inline {name}\ndata 6\nsame!\n\n"));
        }
        script.push_str("M 100644 inline notes.txt\ndata 7\nbefore\n\ndone\n");
        import_fast_import_repo(&repo, script.as_bytes()).unwrap();

        // Overwrite `notes.txt` with same byte length (7 bytes!) in `unstaged` to test racy-git
        // stat-cache zeroing, plus stage two new files.
        populate_working_tree(
            &repo,
            &[("alpha.txt", b"alpha\n"), ("sub/beta.txt", b"beta\n")],
            &[("notes.txt", b"after!\n"), ("untracked.txt", b"fresh\n")],
        )
        .unwrap();

        real_git(&repo, &["fsck", "--full"], None);
        let status =
            String::from_utf8(real_git(&repo, &["status", "--porcelain=v2"], None)).unwrap();
        assert!(status.contains("1 A. N... "), "{status}");
        assert!(status.contains("alpha.txt"), "{status}");
        assert!(status.contains("sub/beta.txt"), "{status}");
        assert!(status.contains("1 .M N... "), "{status}");
        assert!(status.contains("notes.txt"), "{status}");
        assert!(status.contains("? untracked.txt"), "{status}");

        let index_entries = read_index_entries(&repo).unwrap();
        let diff_cached =
            String::from_utf8(real_git(&repo, &["ls-files", "--stage"], None)).unwrap();
        let expected: Vec<(String, String)> = diff_cached
            .lines()
            .map(|line| {
                let mut parts = line.split_whitespace();
                let _mode = parts.next().unwrap();
                let oid = parts.next().unwrap().to_owned();
                let _stage = parts.next().unwrap();
                let path = parts.next().unwrap().to_owned();
                (path, oid)
            })
            .collect();
        let actual: Vec<(String, String)> = index_entries
            .into_iter()
            .map(|(p, oid)| (p, hex_encode(&oid)))
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn unsupported_directive_falls_back_to_git_fast_import() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("fallback");
        let script = b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata <<EOF\nhello\nEOF\nM 100644 inline a.txt\ndata 2\nx\n\ndone\n";
        import_fast_import_repo(&repo, script).unwrap();
        real_git(&repo, &["fsck", "--full"], None);
        assert_eq!(
            String::from_utf8(real_git(&repo, &["log", "-1", "--format=%s"], None))
                .unwrap()
                .trim(),
            "hello"
        );
    }

    #[test]
    fn populate_working_tree_preserves_modes_and_prunes_empty_ancestors() {
        let dir = tempfile::tempdir().unwrap();
        let rust_repo = dir.path().join("rust");
        let git_repo = dir.path().join("real");
        fs::create_dir_all(&git_repo).unwrap();

        let symlink_line = if cfg!(unix) {
            "M 120000 inline link_keep\ndata 11\nbin/keep.sh\n"
        } else {
            ""
        };
        let script = format!(
            concat!(
                "commit refs/heads/main\nmark :1\n",
                "committer Fixture <fixture@example.invalid> 1700000000 +0000\n",
                "data 4\nroot\n",
                "M 100644 inline x/y/z.txt\ndata 2\nz\n",
                "M 100755 inline bin/run.sh\ndata 15\n#!/bin/sh\necho\n\n",
                "M 100755 inline bin/keep.sh\ndata 15\n#!/bin/sh\necho\n\n",
                "{symlink_line}",
                "commit refs/heads/main\n",
                "committer Fixture <fixture@example.invalid> 1700000001 +0000\n",
                "data 12\nprune nested\n",
                "D x/y/z.txt\n\n",
                "done\n",
            ),
            symlink_line = symlink_line,
        );

        import_fast_import_repo(&rust_repo, script.as_bytes()).unwrap();
        real_git(&git_repo, &["init", "-b", "main"], None);
        real_git(&git_repo, &["config", "user.name", "Fixture"], None);
        real_git(
            &git_repo,
            &["config", "user.email", "fixture@example.invalid"],
            None,
        );
        real_git(
            &git_repo,
            &["fast-import", "--quiet"],
            Some(script.as_bytes()),
        );

        assert_eq!(
            real_git(&rust_repo, &["rev-parse", "HEAD^{tree}"], None),
            real_git(&git_repo, &["rev-parse", "HEAD^{tree}"], None),
            "deleting last file in multi-level directory must prune all empty ancestors"
        );
        assert!(
            real_git(&rust_repo, &["ls-tree", "-r", "HEAD"], None)
                .windows(5)
                .all(|w| w != b"x/y/z"),
        );

        populate_working_tree(
            &rust_repo,
            &[("bin/run.sh", b"#!/bin/sh\necho staged\n")],
            // Exact same 15-byte length as HEAD's `bin/keep.sh` to exercise racy-git on 100755.
            &[("bin/keep.sh", b"#!/bin/sh\nexit\n")],
        )
        .unwrap();

        real_git(&rust_repo, &["fsck", "--full"], None);
        let status =
            String::from_utf8(real_git(&rust_repo, &["status", "--porcelain=v2"], None)).unwrap();
        assert!(
            status.contains("1 M. N... 100755 100755 100755") && status.contains("bin/run.sh"),
            "{status}"
        );
        assert!(
            status.contains("1 .M N... 100755 100755 100755") && status.contains("bin/keep.sh"),
            "{status}"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let run_mode = fs::metadata(rust_repo.join("bin/run.sh"))
                .unwrap()
                .permissions()
                .mode();
            let keep_mode = fs::metadata(rust_repo.join("bin/keep.sh"))
                .unwrap()
                .permissions()
                .mode();
            assert_ne!(run_mode & 0o111, 0, "staged 100755 stays executable");
            assert_ne!(keep_mode & 0o111, 0, "unstaged 100755 stays executable");

            let link_meta = fs::symlink_metadata(rust_repo.join("link_keep")).unwrap();
            assert!(link_meta.file_type().is_symlink());
            assert_eq!(
                fs::read_link(rust_repo.join("link_keep")).unwrap(),
                Path::new("bin/keep.sh")
            );
            assert!(
                !status.contains("link_keep"),
                "untouched 120000 symlink must read clean: {status}"
            );
        }
    }

    #[test]
    fn populate_working_tree_handles_unborn_head_and_colliding_staged_unstaged() {
        let dir = tempfile::tempdir().unwrap();
        let unborn = dir.path().join("unborn");
        init_fixture_repo(&unborn).unwrap();

        // Same path in both `staged` and `unstaged` with identical 7-byte length.
        populate_working_tree(
            &unborn,
            &[("a/collide.txt", b"staged1")],
            &[("a/collide.txt", b"unstag1"), ("untracked.txt", b"u\n")],
        )
        .unwrap();

        let status =
            String::from_utf8(real_git(&unborn, &["status", "--porcelain=v2"], None)).unwrap();
        assert!(
            status.contains("1 AM N... ") && status.contains("a/collide.txt"),
            "{status}"
        );
        assert!(status.contains("? untracked.txt"), "{status}");
        assert_eq!(read_index_entries(&unborn).unwrap().len(), 1);

        // `reset` without `from` clears an existing branch back to unborn before populate.
        let reset_repo = dir.path().join("reset_unborn");
        let script = concat!(
            "commit refs/heads/main\n",
            "committer Fixture <fixture@example.invalid> 1700000000 +0000\n",
            "data 4\ninit\n",
            "M 100644 inline old.txt\ndata 4\nold\n\n",
            "reset refs/heads/main\n",
            "done\n",
        );
        import_fast_import_repo(&reset_repo, script.as_bytes()).unwrap();
        populate_working_tree(&reset_repo, &[("fresh.txt", b"hi\n")], &[]).unwrap();
        let reset_status =
            String::from_utf8(real_git(&reset_repo, &["status", "--porcelain=v2"], None)).unwrap();
        assert!(
            reset_status.contains("1 A. N... ") && reset_status.contains("fresh.txt"),
            "{reset_status}"
        );
        assert!(
            !reset_status.contains("old.txt"),
            "cleared unborn HEAD must not materialize old.txt: {reset_status}"
        );
    }

    #[test]
    fn fallback_populate_working_tree_materializes_compressed_and_packed_repos() {
        let dir = tempfile::tempdir().unwrap();
        let repo = dir.path().join("packed_fallback");
        let script = b"commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata <<EOF\nhello\nEOF\nM 100644 inline a.txt\ndata 7\nbefore\n\ndone\n";
        import_fast_import_repo(&repo, script).unwrap();
        // Pack objects and prune loose files so `read_stored_loose_object` returns None.
        real_git(&repo, &["repack", "-a", "-d", "-q"], None);

        populate_working_tree(
            &repo,
            &[("sub/added.txt", b"staged\n")],
            &[("a.txt", b"after!\n")],
        )
        .unwrap();

        real_git(&repo, &["fsck", "--full"], None);
        let status =
            String::from_utf8(real_git(&repo, &["status", "--porcelain=v2"], None)).unwrap();
        assert!(
            status.contains("1 A. N... ") && status.contains("sub/added.txt"),
            "{status}"
        );
        assert!(
            status.contains("1 .M N... ") && status.contains("a.txt"),
            "{status}"
        );
        assert_eq!(read_index_entries(&repo).unwrap().len(), 2);
    }
}
