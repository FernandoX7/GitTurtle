//! Explicit working-copy operations, kept separate from passive object inspection.
use super::*;
use std::path::Component;

mod integration;
pub use integration::*;
mod branches;
pub use branches::*;
mod authentication;
mod diagnostics;
pub use authentication::{
    AuthenticationPrompt, OperationControl, redact_diagnostic, run_askpass_if_requested,
    run_controlled,
};
mod tags;
pub use tags::*;
mod ignore;
pub use ignore::*;
mod discard;
pub use discard::*;
mod recovery;
pub use recovery::*;
mod worktrees;
pub use worktrees::*;
mod reflog;
pub use reflog::*;
mod lfs_download;
pub use lfs_download::*;
mod interactive_rebase;
pub use interactive_rebase::*;
mod rewrite_review;
pub use rewrite_review::*;
mod profiles;
pub use profiles::*;
mod bisect;
pub use bisect::*;
mod submodules;
pub use submodules::*;

const WRITE_TIMEOUT: Duration = Duration::from_secs(90);
const NETWORK_TIMEOUT: Duration = Duration::from_secs(180);
const WRITE_OUTPUT_LIMIT: usize = 4 * 1024 * 1024;
const MAX_WRITE_INPUT: usize = 32 * 1024 * 1024;
const MAX_EXPANDED_UNTRACKED_DIRS: usize = 256;
const MAX_EXPANDED_UNTRACKED_FILES: usize = 5_000;
const MAX_EXPANDED_UNTRACKED_BYTES: usize = 4 * 1024 * 1024;
const MAX_UNTRACKED_PROBE_DEPTH: usize = 128;
const MAX_UNTRACKED_PROBE_TIME: Duration = Duration::from_millis(250);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeArea {
    Staged,
    Unstaged,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusEntry {
    pub path: PathBuf,
    pub original_path: Option<PathBuf>,
    pub staged: Option<ChangeStatus>,
    pub unstaged: Option<ChangeStatus>,
    pub untracked: bool,
    pub conflicted: bool,
    head_oid: Option<String>,
    index_oid: Option<String>,
    head_mode: String,
    index_mode: String,
    worktree_mode: String,
}
impl StatusEntry {
    /// Both paths belong to a rename. Always pass both when staging/unstaging it.
    pub fn paths(&self) -> Vec<PathBuf> {
        let mut paths = vec![self.path.clone()];
        if let Some(old) = &self.original_path {
            paths.push(old.clone());
        }
        paths
    }

    /// The index blob object ID captured when status was read, if tracked in the index.
    pub fn index_oid(&self) -> Option<&str> {
        self.index_oid.as_deref()
    }

    /// Whether this entry is a collapsed untracked directory or nested
    /// repository (Git emits untracked directory entries with a trailing `/`).
    pub fn is_untracked_directory(&self) -> bool {
        self.untracked && self.path.as_os_str().as_encoded_bytes().ends_with(b"/")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RepositoryStatus {
    pub entries: Vec<StatusEntry>,
    pub branch: Option<String>,
    pub head: Option<String>,
    pub upstream: Option<String>,
    pub ahead: u64,
    pub behind: u64,
    pub operation: Option<String>,
    /// True when one or more large untracked directories exceeded the bounded
    /// expansion budget and were kept collapsed as directory rows.
    pub untracked_directories_collapsed: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GitProfile {
    pub name: String,
    pub email: String,
    pub signing: bool,
    pub tag_signing: bool,
    pub annotated_tag_signing: bool,
    pub signing_key: Option<String>,
    pub signing_format: Option<String>,
    pub commit_template: Option<String>,
    pub private_worktree: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PullStrategy {
    #[default]
    FastForwardOnly,
    Merge,
    Rebase,
    RebaseAutostash,
}

impl PullStrategy {
    pub const ALL: [Self; 4] = [
        Self::FastForwardOnly,
        Self::Merge,
        Self::Rebase,
        Self::RebaseAutostash,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            Self::FastForwardOnly => "Fast-forward only (--ff-only)",
            Self::Merge => "Merge (--no-rebase)",
            Self::Rebase => "Rebase (--rebase)",
            Self::RebaseAutostash => "Rebase + Autostash",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CloneOptions {
    pub depth: Option<u32>,
    pub branch: Option<String>,
    pub recurse_submodules: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecentCommitMessage {
    pub oid: String,
    pub subject: String,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PatchApplyPlan {
    pub root: PathBuf,
    pub apply_to_index: bool,
    pub three_way: bool,
    pub stat_summary: String,
    head_oid: Option<String>,
    patch_digest: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    pub name: String,
    pub url: String,
    pub push_url: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorktreePreview {
    pub file: FileChange,
    /// Bounded raw bytes (up to MAX_BLOB_BYTES per side), also suitable for images.
    /// Absence is represented by the corresponding file path being None.
    pub old: Vec<u8>,
    pub new: Vec<u8>,
    pub preview: TextPreview,
    /// A bounded, owned selection model. Working snapshots must not be cached.
    pub partial: Option<PartialDiff>,
    pub partial_unavailable: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PartialLineKind {
    Context,
    Addition,
    Deletion,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialLine {
    pub kind: PartialLineKind,
    pub old_line: Option<usize>,
    pub new_line: Option<usize>,
    /// Exact source text, including the terminating newline when present.
    pub text: String,
    /// Stable within this snapshot. Context lines cannot be selected.
    pub change_id: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialHunk {
    pub header: String,
    pub lines: Vec<PartialLine>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PartialSelection {
    /// Zero-based hunk positions from this snapshot.
    Hunks(Vec<usize>),
    /// Changed-line IDs, including both removed and added lines for a replacement.
    Lines(Vec<usize>),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartialDiff {
    pub path: PathBuf,
    pub area: ChangeArea,
    pub hunks: Vec<PartialHunk>,
    snapshot: PartialSnapshot,
    edits: Vec<PartialEdit>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PartialSnapshot {
    root: PathBuf,
    file: FileChange,
    old: Vec<u8>,
    new: Vec<u8>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PartialEdit {
    kind: PartialLineKind,
    old_index: Option<usize>,
    new_index: Option<usize>,
    change_id: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckoutDetachedPlan {
    pub target_oid: String,
    pub target_subject: String,
    pub current_branch: Option<String>,
    pub current_head: Option<String>,
    root: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WriteCommand {
    DownloadLfs(Arc<LfsDownloadPlan>),
    Worktree(Arc<WorktreeCommand>),
    RecoverReflog(Arc<ReflogRecoveryPlan>),
    InteractiveRebase(Arc<InteractiveRebaseCommand>),
    PublishRewrite(Arc<LeasedPublishPlan>),
    Tag(Arc<TagCommand>),
    Ignore(Arc<IgnorePlan>),
    Discard(Arc<DiscardPlan>),
    DiscardMany(Arc<MultiDiscardPlan>),
    RestoreFile(Arc<RestoreFilePlan>),
    CheckoutDetached(Arc<CheckoutDetachedPlan>),
    Recovery(Arc<RecoveryCommand>),
    Branch(Arc<BranchCommand>),
    Integration(IntegrationCommand),
    ApplyPartial {
        diff: Arc<PartialDiff>,
        selection: PartialSelection,
    },
    DiscardPartial {
        diff: Arc<PartialDiff>,
        selection: PartialSelection,
    },
    Stage {
        paths: Vec<PathBuf>,
    },
    StageAll,
    Unstage {
        paths: Vec<PathBuf>,
    },
    UnstageAll,
    Commit {
        message: String,
    },
    CommitWithOptions {
        message: String,
        signoff: bool,
    },
    Checkout {
        branch: String,
    },
    CreateBranch {
        name: String,
        start_point: Option<String>,
    },
    Fetch {
        remote: String,
        prune: bool,
    },
    FetchAll {
        prune: bool,
    },
    Pull {
        remote: String,
        branch: String,
    },
    PullWithStrategy {
        remote: String,
        branch: String,
        strategy: PullStrategy,
    },
    Push {
        remote: String,
        local_branch: String,
        remote_branch: String,
    },
    SetIdentity {
        name: String,
        email: String,
    },
    ApplyProfile(Arc<ProfilePlan>),
    ApplyPatch {
        plan: Arc<PatchApplyPlan>,
        patch_bytes: Vec<u8>,
    },
    Bisect(Arc<BisectCommand>),
    Submodule(Arc<SubmoduleCommand>),
    CheckoutPullRequest {
        remote: String,
        number: u64,
        local_branch: String,
        expected_head_sha: String,
        expected_github_repo: Option<String>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WriteOutcome {
    pub message: String,
    pub commit_oid: Option<String>,
    /// A Fetch or Pull that brought nothing new, decided by reading refs
    /// before and after Git ran rather than from its output: a Fetch left
    /// every ref, and the commits FETCH_HEAD lists that no ref names, as they
    /// were, and a Pull left HEAD on the same commit. False for every other
    /// write, and whenever either read fails, so it never claims that nothing
    /// changed without having seen it.
    pub up_to_date: bool,
}

impl GitRepository {
    /// No index refresh, filesystem-monitor invocation, or automatic network access.
    pub fn status(&self) -> Result<RepositoryStatus> {
        self.status_with_untracked_limits(
            MAX_EXPANDED_UNTRACKED_DIRS,
            MAX_EXPANDED_UNTRACKED_FILES,
            MAX_UNTRACKED_PROBE_TIME,
        )
    }

    fn status_with_untracked_limits(
        &self,
        max_dirs: usize,
        max_files: usize,
        max_probe_time: Duration,
    ) -> Result<RepositoryStatus> {
        ensure!(!self.bare, "A bare repository has no working copy");
        let mut command = passive_status_command(self.target())?;
        command.args([
            "-c",
            "diff.renameLimit=1000",
            "status",
            "--porcelain=v2",
            "--branch",
            "--untracked-files=normal",
            "--renames",
            "--ignore-submodules=dirty",
            "-z",
        ]);
        let output = bounded_output(command, GIT_TIMEOUT)?;
        if !output.status.success() {
            return Err(git_failure(
                &output.stderr,
                format!(
                    "Unable to read working-copy status: {}",
                    reported(&output.stderr).trim()
                ),
            ));
        }
        let bytes = output.stdout;
        let mut status = parse_status(&bytes)?;
        self.expand_bounded_untracked_directories(
            &mut status,
            max_dirs,
            max_files,
            max_probe_time,
        )?;
        let git_dir = if matches!(self.verify_at_path()?, super::FoundAtPath::Same) {
            self.git_dir().to_path_buf()
        } else {
            self.git_directories()?.0
        };
        for (file, name) in [
            ("rebase-merge", "Rebase"),
            ("rebase-apply", "Rebase"),
            ("MERGE_HEAD", "Merge"),
            ("CHERRY_PICK_HEAD", "Cherry-pick"),
            ("REVERT_HEAD", "Revert"),
            ("BISECT_START", "Bisect"),
        ] {
            if std::fs::symlink_metadata(git_dir.join(file)).is_ok() {
                status.operation = Some(name.into());
                break;
            }
        }
        Ok(status)
    }

    fn expand_bounded_untracked_directories(
        &self,
        status: &mut RepositoryStatus,
        max_dirs: usize,
        max_files: usize,
        max_probe_time: Duration,
    ) -> Result<()> {
        let dir_indices: Vec<usize> = status
            .entries
            .iter()
            .enumerate()
            .filter_map(|(idx, entry)| entry.is_untracked_directory().then_some(idx))
            .collect();
        if dir_indices.is_empty() {
            return Ok(());
        }
        let deadline = Instant::now() + max_probe_time;
        let mut remaining_dirs = max_dirs;
        let mut remaining_files = max_files;
        let mut expandable: Vec<(usize, PathBuf, Vec<u8>)> = Vec::new();
        for idx in dir_indices {
            if (remaining_dirs == 0 || Instant::now() >= deadline)
                && status.untracked_directories_collapsed
            {
                // Budget/deadline already exhausted and collapse notice armed:
                // stop issuing further filesystem syscalls immediately.
                break;
            }
            let raw_bytes = status.entries[idx].path.as_os_str().as_encoded_bytes();
            let trimmed_bytes = raw_bytes.strip_suffix(b"/").unwrap_or(raw_bytes);
            let trimmed = path_from_bytes(trimmed_bytes);
            if validate_path(&trimmed).is_err() {
                continue;
            }
            if remaining_dirs == 0 || Instant::now() >= deadline {
                // Still check whether this directory is a nested Git repository
                // so nested repos alone never trigger the collapsed-folder notice.
                if !is_nested_git_dir(&self.path, &trimmed) {
                    status.untracked_directories_collapsed = true;
                }
                continue;
            }
            match probe_untracked_dir(
                &self.path,
                &trimmed,
                remaining_dirs,
                remaining_files,
                deadline,
            ) {
                UntrackedProbe::NestedRepo => {}
                UntrackedProbe::Bounded { dirs, files } => {
                    remaining_dirs = remaining_dirs.saturating_sub(dirs);
                    remaining_files = remaining_files.saturating_sub(files);
                    expandable.push((idx, trimmed, raw_bytes.to_vec()));
                }
                UntrackedProbe::Exceeded => {
                    status.untracked_directories_collapsed = true;
                }
            }
        }
        if expandable.is_empty() {
            return Ok(());
        }
        let mut command = passive_status_command(self.target())?;
        command.arg("--literal-pathspecs").args([
            "ls-files",
            "--others",
            "--exclude-standard",
            "-z",
            "--",
        ]);
        for (_, dir, _) in &expandable {
            command.arg(dir);
        }
        // Stream `ls-files` with strict byte and entry caps so a decoy `.git`
        // entry or concurrent directory population never buffers unbounded
        // output or fails `status()`.
        let mut raw_output = Vec::new();
        let mut expanded_count = 0usize;
        let mut exceeded = false;
        let cancellation = HistoryCancellation::default();
        let stream_result =
            crate::history::stream_history(command, None, &cancellation, GIT_TIMEOUT, |chunk| {
                if raw_output.len().saturating_add(chunk.len()) > MAX_EXPANDED_UNTRACKED_BYTES {
                    exceeded = true;
                    return Ok(false);
                }
                expanded_count += chunk.iter().filter(|&&b| b == 0).count();
                if expanded_count > max_files {
                    exceeded = true;
                    return Ok(false);
                }
                raw_output.extend_from_slice(chunk);
                Ok(true)
            });
        match stream_result {
            Ok(crate::history::ReadEnd::Complete) if !exceeded => {}
            _ => {
                status.untracked_directories_collapsed = true;
                return Ok(());
            }
        }
        // Untracked directory prefixes from `--untracked-files=normal` are
        // mutually disjoint; sort once so each expanded file matches in
        // O(log D) via `partition_point`.
        expandable.sort_by(|a, b| a.2.cmp(&b.2));
        let mut buckets: Vec<Vec<StatusEntry>> =
            (0..expandable.len()).map(|_| Vec::new()).collect();
        let mut matched_total = 0usize;
        for raw in raw_output
            .split(|byte| *byte == 0)
            .filter(|raw| !raw.is_empty())
        {
            matched_total += 1;
            if matched_total > max_files {
                status.untracked_directories_collapsed = true;
                return Ok(());
            }
            let pos = expandable.partition_point(|(_, _, prefix)| prefix.as_slice() <= raw);
            if let Some(bucket_idx) = pos.checked_sub(1)
                && raw.starts_with(expandable[bucket_idx].2.as_slice())
            {
                buckets[bucket_idx].push(StatusEntry {
                    path: path_from_bytes(raw),
                    original_path: None,
                    staged: None,
                    unstaged: Some(ChangeStatus::Added),
                    untracked: true,
                    conflicted: false,
                    head_oid: None,
                    index_oid: None,
                    head_mode: "000000".into(),
                    index_mode: "000000".into(),
                    worktree_mode: "100644".into(),
                });
            }
        }
        let mut by_entry_index: std::collections::HashMap<usize, Vec<StatusEntry>> =
            std::collections::HashMap::with_capacity(expandable.len());
        for ((entry_idx, _, _), children) in expandable.into_iter().zip(buckets) {
            by_entry_index.insert(entry_idx, children);
        }
        let old_entries = std::mem::take(&mut status.entries);
        let mut new_entries = Vec::with_capacity(old_entries.len());
        for (idx, entry) in old_entries.into_iter().enumerate() {
            if let Some(children) = by_entry_index.remove(&idx) {
                new_entries.extend(children);
            } else {
                new_entries.push(entry);
            }
        }
        status.entries = new_entries;
        Ok(())
    }

    fn status_for_path(&self, path: &Path) -> Result<RepositoryStatus> {
        ensure!(!self.bare, "A bare repository has no working tree");
        let mut command = passive_status_command(self.target())?;
        command
            .arg("--literal-pathspecs")
            .args([
                "status",
                "--porcelain=v2",
                "--branch",
                "--untracked-files=all",
                "--renames",
                "--ignore-submodules=dirty",
                "-z",
                "--",
            ])
            .arg(path);
        let output = bounded_output(command, GIT_TIMEOUT)?;
        if !output.status.success() {
            return Err(git_failure(
                &output.stderr,
                format!(
                    "Unable to read working-copy status: {}",
                    reported(&output.stderr).trim()
                ),
            ));
        }
        parse_status(&output.stdout)
    }

    /// Effective identity, including normal Git global/include/worktree configuration.
    /// Unlike object inspection, this command intentionally reads normal Git config.
    pub fn profile(&self) -> Result<GitProfile> {
        let mut profile = self.profile_config()?;
        let mut command = normal_command(self.target());
        command.args(["var", "GIT_AUTHOR_IDENT"]);
        let output = bounded_write_output(command, None, GIT_TIMEOUT)?;
        if output.status.success() {
            let identity = text(trim_line(&output.stdout));
            if let Some((identity, _)) = identity.rsplit_once("> ")
                && let Some((name, email)) = identity.rsplit_once(" <")
            {
                profile.name = name.into();
                profile.email = email.into();
            }
        }
        Ok(profile)
    }

    pub fn remotes(&self) -> Result<Vec<Remote>> {
        let (git_dir, common_dir) = if matches!(self.verify_at_path()?, super::FoundAtPath::Same) {
            (
                self.git_dir().to_path_buf(),
                self.common_dir().to_path_buf(),
            )
        } else {
            self.git_directories()?
        };
        let has_legacy = |dir: &Path| dir.join("remotes").is_dir() || dir.join("branches").is_dir();
        if has_legacy(&git_dir) || (common_dir != git_dir && has_legacy(&common_dir)) {
            return self.remotes_legacy();
        }
        let mut command = normal_command(self.target());
        command
            .arg("--no-optional-locks")
            .env("GIT_OPTIONAL_LOCKS", "0")
            .args([
                "config",
                "--null",
                "--get-regexp",
                r"^(remote\..+\.(url|pushurl)|url\..+\.(insteadof|pushinsteadof))$",
            ]);
        let output = bounded_write_output(command, None, GIT_TIMEOUT)?;
        if output.status.code() == Some(1) && output.stderr.is_empty() {
            return Ok(Vec::new());
        }
        if !output.status.success() {
            return Err(git_failure(
                &output.stderr,
                format!(
                    "Unable to read remotes: {}",
                    reported(&output.stderr).trim()
                ),
            ));
        }
        parse_remotes_config(&output.stdout)
    }

    fn remotes_legacy(&self) -> Result<Vec<Remote>> {
        let mut command = normal_command(self.target());
        command.args(["remote"]);
        let bytes = checked_write_output(command, None, GIT_TIMEOUT)?.stdout;
        text(&bytes)
            .lines()
            .map(|name| {
                validate_remote_name(name)?;
                let read = |push: bool| -> Result<String> {
                    let mut command = normal_command(self.target());
                    command.args(["remote", "get-url"]);
                    if push {
                        command.arg("--push");
                    }
                    command.args(["--", name]);
                    Ok(text(trim_line(
                        &checked_write_output(command, None, GIT_TIMEOUT)?.stdout,
                    )))
                };
                Ok(Remote {
                    name: name.into(),
                    url: read(false)?,
                    push_url: read(true)?,
                })
            })
            .collect()
    }

    fn normal_config(&self, key: &str) -> Result<Option<String>> {
        normal_config_at(self.target(), key)
    }

    fn read_worktree_sides(
        &self,
        entry: &StatusEntry,
        area: ChangeArea,
    ) -> Result<(FileChange, Vec<u8>, Vec<u8>)> {
        ensure!(
            !entry.conflicted,
            "This path has unresolved conflicts. Resolve it in your editor, then stage the resolved file."
        );
        validate_path(&entry.path)?;
        let (old_oid, new_oid, old_mode, new_mode, status, old_path, new_path) = match area {
            ChangeArea::Staged => {
                let status = entry.staged.context("This file has no staged change")?;
                (
                    entry.head_oid.clone(),
                    entry.index_oid.clone(),
                    entry.head_mode.clone(),
                    entry.index_mode.clone(),
                    status,
                    (status != ChangeStatus::Added).then(|| {
                        entry
                            .original_path
                            .clone()
                            .unwrap_or_else(|| entry.path.clone())
                    }),
                    (status != ChangeStatus::Deleted).then(|| entry.path.clone()),
                )
            }
            ChangeArea::Unstaged => {
                let status = entry.unstaged.context("This file has no unstaged change")?;
                (
                    entry.index_oid.clone(),
                    None,
                    entry.index_mode.clone(),
                    entry.worktree_mode.clone(),
                    status,
                    (status != ChangeStatus::Added).then(|| entry.path.clone()),
                    (status != ChangeStatus::Deleted).then(|| entry.path.clone()),
                )
            }
        };
        let mut file = FileChange {
            old_oid,
            new_oid,
            old_mode,
            new_mode,
            status,
            old_path,
            new_path,
        };
        if file.old_path.is_none() {
            file.old_mode = "000000".into();
        }
        if file.new_path.is_none() {
            file.new_mode = "000000".into();
        }
        let old_is_blob = file.old_oid.is_some() && file.old_mode != "160000";
        let new_is_staged_blob =
            area == ChangeArea::Staged && file.new_oid.is_some() && file.new_mode != "160000";
        let (old, new) = if old_is_blob && new_is_staged_blob {
            self.read_blob_pair(file.old_oid.as_deref(), file.new_oid.as_deref())?
        } else {
            let old = file
                .old_oid
                .as_deref()
                .map(|oid| self.preview_side_bytes(oid, &file.old_mode))
                .transpose()?
                .unwrap_or_default();
            let new = match area {
                ChangeArea::Staged => file
                    .new_oid
                    .as_deref()
                    .map(|oid| self.preview_side_bytes(oid, &file.new_mode))
                    .transpose()?
                    .unwrap_or_default(),
                ChangeArea::Unstaged if file.new_path.is_none() => Vec::new(),
                ChangeArea::Unstaged if file.new_mode == "160000" => {
                    b"Submodule working copy changed. Open the submodule to inspect its working files.\n".to_vec()
                }
                ChangeArea::Unstaged => {
                    let (mode, bytes) =
                        read_worktree_file(&self.path, &entry.path, &file.new_mode)?;
                    file.new_mode = mode;
                    bytes
                }
            };
            (old, new)
        };
        Ok((file, old, new))
    }

    /// Worktree reads never run clean/smudge filters and never follow stored symlinks.
    /// Index/HEAD sides use immutable object IDs from the status snapshot. A changed
    /// working file is reread on activation; callers should refresh after writes.
    pub fn worktree_preview(
        &self,
        entry: &StatusEntry,
        area: ChangeArea,
    ) -> Result<WorktreePreview> {
        self.worktree_preview_with_algorithm(entry, area, DiffAlgorithm::Patience)
    }

    pub fn worktree_preview_with_algorithm(
        &self,
        entry: &StatusEntry,
        area: ChangeArea,
        algorithm: DiffAlgorithm,
    ) -> Result<WorktreePreview> {
        let (file, old, new) = self.read_worktree_sides(entry, area)?;
        let (preview, computed_edits) = if area == ChangeArea::Unstaged && file.new_mode == "160000"
        {
            (
                TextPreview::Patch(format!(
                    "Submodule working copy changed.\nIndex commit: {}\nOpen the submodule repository to inspect its checked-out commit and working files.\n",
                    file.old_oid.as_deref().unwrap_or("(not present in index)")
                )),
                None,
            )
        } else {
            preview_bytes_with_edits_algo(&file, &old, &new, true, algorithm)
        };
        let mut result = WorktreePreview {
            file,
            old,
            new,
            preview,
            partial: None,
            partial_unavailable: None,
        };
        match self.partial_diff(entry, area, &result, computed_edits) {
            Ok(diff) => result.partial = Some(diff),
            Err(error) => result.partial_unavailable = Some(error.to_string()),
        }
        Ok(result)
    }

    /// Passive read comparing a revision blob against the current working file.
    /// Never runs filters and never follows stored symlinks.
    pub fn preview_revision_vs_working(&self, file: &FileChange) -> Result<WorktreePreview> {
        self.preview_revision_vs_working_with_algorithm(file, DiffAlgorithm::Patience)
    }

    /// Passive read comparing a revision blob against the current working file
    /// using the requested diff matching algorithm.
    pub fn preview_revision_vs_working_with_algorithm(
        &self,
        file: &FileChange,
        algorithm: DiffAlgorithm,
    ) -> Result<WorktreePreview> {
        ensure!(
            !self.bare,
            "Bare repositories do not have a working tree to compare against."
        );
        let mut file = file.clone();
        let old = file
            .old_oid
            .as_deref()
            .map(|oid| self.preview_side_bytes(oid, &file.old_mode))
            .transpose()?
            .unwrap_or_default();
        let new = if let Some(new_path) = file.new_path.as_deref() {
            if file.new_mode == "160000" {
                b"Submodule working copy changed. Open the submodule to inspect its checked-out commit and working files.\n".to_vec()
            } else {
                let (mode, bytes) = read_worktree_file(&self.path, new_path, &file.new_mode)?;
                file.new_mode = mode;
                bytes
            }
        } else {
            Vec::new()
        };
        let (preview, _) = if file.new_mode == "160000" {
            (
                TextPreview::Submodule {
                    old_oid: file.old_oid.clone(),
                    new_oid: file.new_oid.clone(),
                },
                None,
            )
        } else {
            preview_bytes_with_edits_algo(&file, &old, &new, true, algorithm)
        };
        Ok(WorktreePreview {
            file,
            old,
            new,
            preview,
            partial: None,
            partial_unavailable: None,
        })
    }

    fn check_partial_attributes(
        &self,
        path: &Path,
        area: ChangeArea,
        new_bytes: &[u8],
    ) -> Result<()> {
        // check-attr is a passive read of normal attributes; it never invokes a
        // filter or a diff driver. Keep display bytes raw, and disclose cases in
        // which combining those bytes with index contents would be misleading.
        let mut command = normal_command(self.target());
        command.env("GIT_OPTIONAL_LOCKS", "0").args([
            "check-attr",
            "-z",
            "--stdin",
            "filter",
            "working-tree-encoding",
            "ident",
            "text",
            "eol",
            "diff",
        ]);
        let attributes = checked_write_output(
            command,
            Some(path_input(&[path.to_path_buf()])?),
            GIT_TIMEOUT,
        )?
        .stdout;
        let fields: Vec<_> = attributes.split(|byte| *byte == 0).collect();
        let attribute = |name: &[u8]| -> &[u8] {
            fields
                .as_chunks::<3>()
                .0
                .iter()
                .find_map(|item| (item[1] == name).then_some(item[2]))
                .unwrap_or(b"unspecified")
        };
        let enabled = |value: &[u8]| !matches!(value, b"unset" | b"unspecified");
        ensure!(
            attribute(b"diff") != b"unset",
            "Git marks this file as binary; use the whole-file action."
        );
        if area == ChangeArea::Unstaged {
            ensure!(
                ![b"filter".as_slice(), b"working-tree-encoding", b"ident"]
                    .iter()
                    .any(|name| enabled(attribute(name))),
                "This file uses Git content conversion; stage it as a whole file to respect that configuration."
            );
            if new_bytes.windows(2).any(|pair| pair == b"\r\n") && attribute(b"text") != b"unset" {
                let autocrlf = self.normal_config("core.autocrlf")?.unwrap_or_default();
                ensure!(
                    !enabled(attribute(b"text"))
                        && !enabled(attribute(b"eol"))
                        && !matches!(autocrlf.to_ascii_lowercase().as_str(), "true" | "input"),
                    "Git normalizes this file's line endings; stage it as a whole file."
                );
            }
        }
        Ok(())
    }

    fn partial_diff(
        &self,
        entry: &StatusEntry,
        area: ChangeArea,
        preview: &WorktreePreview,
        computed_edits: Option<(Vec<PartialEdit>, usize)>,
    ) -> Result<PartialDiff> {
        let file = &preview.file;
        ensure!(
            entry.original_path.is_none() && file.status != ChangeStatus::Renamed,
            "Stage or unstage this rename as a whole file."
        );
        ensure!(
            [&file.old_mode, &file.new_mode]
                .iter()
                .all(|mode| matches!(mode.as_str(), "100644" | "100755" | "000000")),
            "Use the whole-file action for symbolic links, submodules, or type changes."
        );
        ensure!(
            file.old_mode == file.new_mode || file.old_path.is_none() || file.new_path.is_none(),
            "Use the whole-file action to preserve this file's permission change."
        );
        ensure!(
            matches!(&preview.preview, TextPreview::Patch(_)),
            "Partial staging is available for text within the diff size limits."
        );
        self.check_partial_attributes(&entry.path, area, &preview.new)?;
        PartialDiff::from_edits(
            self.path.clone(),
            entry.path.clone(),
            area,
            preview,
            computed_edits,
        )
    }

    fn apply_partial(
        &self,
        diff: &PartialDiff,
        selection: &PartialSelection,
    ) -> Result<WriteOutcome> {
        ensure!(
            diff.snapshot.root == self.path,
            "This selection belongs to another working copy; refresh first."
        );
        validate_path(&diff.path)?;
        let (bytes, remove) = diff.selected_contents(selection)?;
        // Holding the real index.lock prevents other cooperating Git writers
        // from changing the target between validation and atomic publication.
        let index = path_from_bytes(trim_line(&run_git(
            self.target(),
            &["rev-parse", "--path-format=absolute", "--git-path", "index"],
        )?));
        let transaction = PartialIndex::acquire(index)?;
        // Narrow status to `-- <path>` under `.git/index.lock` to avoid scanning
        // the full working tree. Fall back to full status whenever a staged
        // Added or Deleted side could have paired into a rename with another path.
        let mut current = if diff.area == ChangeArea::Staged
            && matches!(
                diff.snapshot.file.status,
                ChangeStatus::Added | ChangeStatus::Deleted
            ) {
            self.status()?
        } else {
            self.status_for_path(&diff.path)?
        };
        if diff.area == ChangeArea::Unstaged
            && current.entries.iter().any(|entry| {
                entry.path == diff.path
                    && matches!(
                        entry.staged,
                        Some(ChangeStatus::Added | ChangeStatus::Deleted)
                    )
            })
        {
            current = self.status()?;
        }
        let entry = current
            .entries
            .iter()
            .find(|entry| entry.path == diff.path)
            .context("This change is no longer present; refresh before selecting changes again.")?;
        ensure!(
            !entry.conflicted,
            "This file has become conflicted; refresh and resolve it first."
        );
        // Verify snapshot identity directly from raw sides + current attributes
        // instead of re-running the full Patience diff while holding index.lock.
        let unchanged = entry.original_path.is_none()
            && self
                .read_worktree_sides(entry, diff.area)
                .ok()
                .is_some_and(|(file, old, new)| {
                    file == diff.snapshot.file
                        && old == diff.snapshot.old
                        && new == diff.snapshot.new
                        && self
                            .check_partial_attributes(&diff.path, diff.area, &new)
                            .is_ok()
                });
        ensure!(
            unchanged,
            "This file, its staged contents, or its Git attributes changed; refresh and select changes again."
        );
        let mut input = if remove {
            // The object-ID width is repository-dependent (SHA-1 or SHA-256).
            let oid = diff
                .snapshot
                .file
                .old_oid
                .as_ref()
                .or(diff.snapshot.file.new_oid.as_ref())
                .context("Missing object identity for file removal")?;
            format!("0 {}\t", "0".repeat(oid.len())).into_bytes()
        } else {
            let mut hash = normal_command(self.target());
            hash.args(["hash-object", "-w", "--stdin"]);
            if diff.area == ChangeArea::Unstaged {
                hash.arg("--path").arg(&diff.path);
            } else {
                hash.arg("--no-filters");
            }
            let oid = text(trim_line(
                &checked_write_output(hash, Some(bytes.clone()), WRITE_TIMEOUT)?.stdout,
            ));
            validate_oid(&oid)?;
            if diff.area == ChangeArea::Unstaged {
                let mut raw_hash = normal_command(self.target());
                raw_hash.args(["hash-object", "--stdin", "--no-filters"]);
                let raw_oid = checked_write_output(raw_hash, Some(bytes), WRITE_TIMEOUT)?.stdout;
                ensure!(
                    trim_line(&raw_oid) == oid.as_bytes(),
                    "Git content conversion changed this selection; use whole-file staging to preserve Git's configured behavior."
                );
            }
            let mode = if diff.snapshot.file.old_mode != "000000" {
                &diff.snapshot.file.old_mode
            } else {
                &diff.snapshot.file.new_mode
            };
            format!("{mode} {oid}\t").into_bytes()
        };
        input.extend_from_slice(diff.path.as_os_str().as_encoded_bytes());
        input.push(0);
        transaction.prepare(self)?;
        let mut update = normal_command(self.target());
        update.env("GIT_INDEX_FILE", &transaction.lock).args([
            "update-index",
            "-z",
            "--index-info",
        ]);
        checked_write_output(update, Some(input), WRITE_TIMEOUT)?;
        transaction.publish()?;
        Ok(WriteOutcome {
            message: if diff.area == ChangeArea::Unstaged {
                "Selected changes staged"
            } else {
                "Selected changes unstaged"
            }
            .into(),
            commit_oid: None,
            up_to_date: false,
        })
    }

    fn discard_partial(
        &self,
        diff: &PartialDiff,
        selection: &PartialSelection,
    ) -> Result<WriteOutcome> {
        ensure!(
            diff.snapshot.root == self.path,
            "This selection belongs to another working copy; refresh first."
        );
        ensure!(
            diff.area == ChangeArea::Unstaged,
            "Discard hunk or lines applies only to unstaged changes."
        );
        validate_path(&diff.path)?;
        let discarded = diff.discarded_contents(selection)?;
        let current = self.status_for_path(&diff.path)?;
        let entry = current
            .entries
            .iter()
            .find(|entry| entry.path == diff.path)
            .context("This change is no longer present; refresh before discarding again.")?;
        ensure!(
            !entry.conflicted,
            "This file has become conflicted; refresh and resolve it first."
        );
        let unchanged = entry.original_path.is_none()
            && self
                .read_worktree_sides(entry, ChangeArea::Unstaged)
                .ok()
                .is_some_and(|(file, old, new)| {
                    file == diff.snapshot.file
                        && old == diff.snapshot.old
                        && new == diff.snapshot.new
                        && self
                            .check_partial_attributes(&diff.path, ChangeArea::Unstaged, &new)
                            .is_ok()
                });
        ensure!(
            unchanged,
            "This file, its staged contents, or its Git attributes changed; refresh and select changes again."
        );
        write_partial_discard_file(
            &self.path,
            &diff.path,
            &diff.snapshot.file.new_mode,
            &diff.snapshot.new,
            &discarded,
        )?;
        Ok(WriteOutcome {
            message: format!("Discarded selected changes in {}", diff.path.display()),
            commit_oid: None,
            up_to_date: false,
        })
    }

    /// Capture one commit target for an explicit detached-HEAD checkout.
    pub fn checkout_detached_plan(&self, target_oid: &str) -> Result<CheckoutDetachedPlan> {
        ensure!(!self.bare, "Open a working copy to check out a commit.");
        validate_oid(target_oid)?;
        let status = self.status()?;
        ensure!(
            status.operation.is_none() && !status.entries.iter().any(|entry| entry.conflicted),
            "Finish the current Git operation and resolve conflicts before checking out a commit."
        );
        let verified_oid = text(trim_line(&run_git(
            self.target(),
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{target_oid}^{{commit}}"),
            ],
        )?));
        validate_oid(&verified_oid)?;
        let commit = self.recovery_commit(&verified_oid)?;
        Ok(CheckoutDetachedPlan {
            target_oid: verified_oid,
            target_subject: commit.subject,
            current_branch: status.branch,
            current_head: status.head,
            root: self.path.clone(),
        })
    }

    /// Must be called from the application's serialized explicit-operation worker.
    /// Never place this in a replaceable preview queue or automatically retry it.
    ///
    /// Every write's outcome passes here, so its message is Git's output as
    /// a terminal leaves it (`as_terminal_leaves`) for every surface that
    /// shows it: the status line, the notice banner and their accessible text.
    pub fn execute(&self, operation: &WriteCommand) -> Result<WriteOutcome> {
        // A command the confinement stopped (its `.git` gone mid-write) says
        // what Git finds there now; the diagnosis runs only after a failure.
        let mut outcome = self
            .execute_inner(operation)
            .map_err(|error| self.word_gone(error))?;
        outcome.message =
            as_terminal_leaves(&authentication::redact_current(&outcome.message)).into_owned();
        Ok(outcome)
    }

    fn execute_inner(&self, operation: &WriteCommand) -> Result<WriteOutcome> {
        ensure!(!self.bare, "Open a working copy to perform Git operations");
        // Every write runs at the repository's path, confined to it: with its
        // `.git` gone, each command fails before it changes anything, the
        // first of a multi-command write included, rather than write to the
        // work tree enclosing it. Checked here first from the filesystem,
        // with no process, so a write that cannot run never starts Git;
        // where the commands cannot be confined, Git is asked instead.
        self.ensure_found_at_path()?;
        let mut command = normal_command(self.target());
        let mut input = None;
        let mut timeout = WRITE_TIMEOUT;
        match operation {
            WriteCommand::ApplyProfile(plan) => return self.execute_profile(plan),
            WriteCommand::Bisect(command) => return self.execute_bisect(command),
            WriteCommand::Submodule(command) => return self.execute_submodule(command),
            WriteCommand::CheckoutPullRequest {
                remote,
                number,
                local_branch,
                expected_head_sha,
                expected_github_repo,
            } => {
                ensure!(*number >= 1, "Pull request number must be positive.");
                self.validate_remote(remote)?;
                self.validate_branch(local_branch)?;
                validate_oid(expected_head_sha)?;
                let status = self.status()?;
                ensure!(
                    status.operation.is_none() && !status.entries.iter().any(|e| e.conflicted),
                    "Finish the current Git operation and resolve conflicts before checking out a pull request."
                );
                if let Some(expected_slug) = expected_github_repo.as_deref() {
                    let remote_info = self
                        .remotes()?
                        .into_iter()
                        .find(|r| r.name == *remote)
                        .with_context(|| format!("Remote '{remote}' no longer exists"))?;
                    ensure!(
                        github_url_matches_slug(&remote_info.url, expected_slug),
                        "Remote “{remote}” does not point to GitHub repository {expected_slug}."
                    );
                }
                let existing = run_git(
                    self.target(),
                    &[
                        "show-ref",
                        "--verify",
                        "--quiet",
                        &format!("refs/heads/{local_branch}"),
                    ],
                );
                ensure!(
                    existing.is_err(),
                    "Local branch “{local_branch}” already exists. Switch to it directly or choose a different branch name."
                );
                let mut fetch = normal_command(self.target());
                configure_network(&mut fetch, self)?;
                fetch.args([
                    "fetch",
                    "--no-recurse-submodules",
                    "--",
                    remote,
                    &format!("refs/pull/{number}/head"),
                ]);
                checked_write_output(fetch, None, NETWORK_TIMEOUT)?;
                let fetched_oid = text(trim_line(&run_git(
                    self.target(),
                    &["rev-parse", "--verify", "FETCH_HEAD^{commit}"],
                )?));
                ensure!(
                    fetched_oid.eq_ignore_ascii_case(expected_head_sha),
                    "Pull request #{number} moved on the remote (fetched {}, expected {}). Refresh the pull request and review it again before checking out.",
                    fetched_oid.chars().take(10).collect::<String>(),
                    expected_head_sha.chars().take(10).collect::<String>()
                );
                let mut switch = normal_command(self.target());
                switch.args([
                    "switch",
                    "--no-recurse-submodules",
                    "-c",
                    local_branch,
                    expected_head_sha,
                ]);
                let output = checked_write_output(switch, None, GIT_TIMEOUT)?;
                let stdout_clean = redact_stream(&text(&output.stdout));
                let stderr_clean = redact_stream(&text(&output.stderr));
                let message = format!("{stdout_clean}{stderr_clean}").trim().to_owned();
                return Ok(WriteOutcome {
                    message: if message.is_empty() {
                        format!("Checked out PR #{number} into {local_branch}")
                    } else {
                        message
                    },
                    commit_oid: Some(fetched_oid),
                    up_to_date: false,
                });
            }
            WriteCommand::ApplyPatch { plan, patch_bytes } => {
                ensure!(
                    plan.root == self.path,
                    "This patch plan belongs to another working copy."
                );
                let digest = crate::lower_hex(Sha256::digest(patch_bytes));
                ensure!(
                    digest == plan.patch_digest,
                    "The patch content changed since validation; preview the patch again."
                );
                let fresh =
                    self.plan_apply_patch(patch_bytes, plan.apply_to_index, plan.three_way)?;
                ensure!(
                    fresh == **plan,
                    "Working copy changed since patch validation; review the patch again."
                );
                command.args(["apply"]);
                if plan.apply_to_index {
                    command.arg("--index");
                }
                if plan.three_way {
                    command.arg("--3way");
                }
                command.arg("-");
                input = Some(patch_bytes.clone());
            }
            WriteCommand::DownloadLfs(plan) => return self.execute_lfs_download(plan),
            WriteCommand::Worktree(command) => return self.execute_worktree(command),
            WriteCommand::RecoverReflog(plan) => return self.execute_reflog_recovery(plan),
            WriteCommand::InteractiveRebase(command) => {
                return self.execute_interactive_rebase(command);
            }
            WriteCommand::PublishRewrite(plan) => return self.execute_leased_publish(plan),
            WriteCommand::Tag(command) => return self.execute_tag(command),
            WriteCommand::Ignore(plan) => return self.execute_ignore(plan),
            WriteCommand::Discard(plan) => return self.execute_discard(plan),
            WriteCommand::DiscardMany(plan) => return self.execute_multi_discard(plan),
            WriteCommand::RestoreFile(plan) => return self.execute_restore_file(plan),
            WriteCommand::CheckoutDetached(plan) => {
                ensure!(
                    plan.root == self.path,
                    "This checkout plan belongs to another working copy."
                );
                let fresh = self.checkout_detached_plan(&plan.target_oid)?;
                ensure!(
                    fresh == **plan,
                    "The current branch or HEAD changed after review. Review checkout again."
                );
                command.args([
                    "switch",
                    "--detach",
                    "--no-guess",
                    "--no-recurse-submodules",
                    "--",
                    &plan.target_oid,
                ]);
            }
            WriteCommand::Recovery(command) => return self.execute_recovery(command),
            WriteCommand::Branch(command) => return self.execute_branch(command),
            WriteCommand::Integration(command) => return self.execute_integration(command),
            WriteCommand::ApplyPartial { diff, selection } => {
                return self.apply_partial(diff, selection);
            }
            WriteCommand::DiscardPartial { diff, selection } => {
                return self.discard_partial(diff, selection);
            }
            WriteCommand::Stage { paths } => {
                input = Some(path_input(paths)?);
                command.args([
                    "--literal-pathspecs",
                    "add",
                    "--all",
                    "--pathspec-from-file=-",
                    "--pathspec-file-nul",
                ]);
            }
            WriteCommand::StageAll => {
                command.args(["--literal-pathspecs", "add", "--all", "--", "."]);
            }
            WriteCommand::Unstage { paths } => {
                input = Some(path_input(paths)?);
                if self.has_head()? {
                    command.args([
                        "--literal-pathspecs",
                        "restore",
                        "--staged",
                        "--source=HEAD",
                        "--pathspec-from-file=-",
                        "--pathspec-file-nul",
                    ]);
                } else {
                    command.args([
                        "--literal-pathspecs",
                        "rm",
                        "--cached",
                        "-r",
                        "--force",
                        "--ignore-unmatch",
                        "--pathspec-from-file=-",
                        "--pathspec-file-nul",
                    ]);
                }
            }
            WriteCommand::UnstageAll => {
                if self.has_head()? {
                    command.args([
                        "--literal-pathspecs",
                        "restore",
                        "--staged",
                        "--source=HEAD",
                        "--",
                        ".",
                    ]);
                } else {
                    command.args([
                        "--literal-pathspecs",
                        "rm",
                        "--cached",
                        "-r",
                        "--force",
                        "--ignore-unmatch",
                        "--",
                        ".",
                    ]);
                }
            }
            WriteCommand::Commit { message }
            | WriteCommand::CommitWithOptions {
                message,
                signoff: false,
            } => {
                ensure!(!message.trim().is_empty(), "Enter a commit message");
                ensure!(
                    message.len() <= 64 * 1024 && !message.contains('\0'),
                    "Commit message must be at most 64 KiB and contain no NUL bytes"
                );
                command.args(["commit", "--cleanup=verbatim", "--file=-"]);
                input = Some(message.as_bytes().to_vec());
            }
            WriteCommand::CommitWithOptions {
                message,
                signoff: true,
            } => {
                ensure!(!message.trim().is_empty(), "Enter a commit message");
                ensure!(
                    message.len() <= 64 * 1024 && !message.contains('\0'),
                    "Commit message must be at most 64 KiB and contain no NUL bytes"
                );
                command.args(["commit", "--signoff", "--cleanup=verbatim", "--file=-"]);
                input = Some(message.as_bytes().to_vec());
            }
            WriteCommand::Checkout { branch } => {
                self.validate_branch(branch)?;
                run_git(
                    self.target(),
                    &["show-ref", "--verify", &format!("refs/heads/{branch}")],
                )?;
                command.args(["switch", "--no-guess", "--", branch]);
            }
            WriteCommand::CreateBranch { name, start_point } => {
                self.validate_branch(name)?;
                command.args(["switch", "--no-guess", "--create", name]);
                if let Some(start) = start_point {
                    let oid = self.resolve_start(start)?;
                    command.arg(oid);
                }
            }
            WriteCommand::Fetch { remote, prune } => {
                self.validate_remote(remote)?;
                configure_network(&mut command, self)?;
                command.args([
                    "fetch",
                    "--progress",
                    "--no-recurse-submodules",
                    if *prune { "--prune" } else { "--no-prune" },
                    "--",
                    remote,
                ]);
                timeout = NETWORK_TIMEOUT;
            }
            WriteCommand::FetchAll { prune } => {
                ensure!(
                    !self.remotes()?.is_empty(),
                    "No remotes are configured in this repository."
                );
                configure_network(&mut command, self)?;
                command.args([
                    "fetch",
                    "--progress",
                    "--no-recurse-submodules",
                    if *prune { "--prune" } else { "--no-prune" },
                    "--all",
                ]);
                timeout = NETWORK_TIMEOUT;
            }
            WriteCommand::Pull { remote, branch } => {
                self.configure_pull_command(
                    &mut command,
                    remote,
                    branch,
                    PullStrategy::FastForwardOnly,
                )?;
                timeout = NETWORK_TIMEOUT;
            }
            WriteCommand::PullWithStrategy {
                remote,
                branch,
                strategy,
            } => {
                self.configure_pull_command(&mut command, remote, branch, *strategy)?;
                timeout = NETWORK_TIMEOUT;
            }
            WriteCommand::Push {
                remote,
                local_branch,
                remote_branch,
            } => {
                self.validate_remote(remote)?;
                self.validate_branch(local_branch)?;
                self.validate_branch(remote_branch)?;
                let mut urls = normal_command(self.target());
                urls.args(["remote", "get-url", "--push", "--all", "--", remote]);
                ensure!(
                    text(&checked_write_output(urls, None, GIT_TIMEOUT)?.stdout)
                        .lines()
                        .count()
                        == 1,
                    "This remote has multiple push destinations. Configure a remote with one push URL so the visible destination is unambiguous."
                );
                run_git(
                    self.target(),
                    &[
                        "show-ref",
                        "--verify",
                        &format!("refs/heads/{local_branch}"),
                    ],
                )?;
                // Like Git's push.autoSetupRemote, record the destination as the
                // upstream only for a branch without one. A configuration change
                // between this read and the push is accepted: at worst an upstream
                // added concurrently is replaced, as before this check existed.
                let set_upstream = !branch_upstream_configured(self.target(), local_branch)?;
                configure_network(&mut command, self)?;
                command.args(push_arguments(
                    remote,
                    local_branch,
                    remote_branch,
                    set_upstream,
                ));
                timeout = NETWORK_TIMEOUT;
            }
            WriteCommand::SetIdentity { name, email } => {
                let plan = self.profile_plan(ProfileIdentity {
                    name: name.clone(),
                    email: email.clone(),
                    signing: None,
                })?;
                return self.execute_profile(&plan);
            }
        }
        let before = self.sync_snapshot(operation);
        let output = checked_write_output(command, input, timeout)?;
        // Read after the write only once Git reported success; a failed read
        // leaves `up_to_date` false rather than turning the write into a
        // failure.
        let up_to_date = before.is_some() && before == self.sync_snapshot(operation);
        let message = format!("{}{}", text(&output.stdout), text(&output.stderr))
            .trim()
            .to_owned();
        let commit_oid = if matches!(
            operation,
            WriteCommand::Commit { .. } | WriteCommand::CommitWithOptions { .. }
        ) {
            Some(text(trim_line(&run_git(
                self.target(),
                &["rev-parse", "--verify", "HEAD"],
            )?)))
        } else {
            None
        };
        Ok(WriteOutcome {
            message: if message.is_empty() {
                "Git operation completed".into()
            } else {
                message
            },
            commit_oid,
            up_to_date,
        })
    }

    /// A SHA-256 digest of what decides whether `operation` brought anything
    /// new, read passively, so the network write holds 32 bytes rather than
    /// the state itself. For a Fetch: every ref with its commit, since
    /// configured refspecs and followed tags can update refs outside the
    /// remote's own namespace, and the commits FETCH_HEAD lists that no ref
    /// names, which is all a fetch that stores no ref (a remote without
    /// `remote.<name>.fetch`, or a refspec without a destination) leaves
    /// behind. For a Pull: the commit HEAD names. `None` for other writes and
    /// whenever a read fails, which leaves `up_to_date` false: on an unborn
    /// branch, whose successful Pull always brings commits, or where
    /// FETCH_HEAD cannot be read safely.
    fn sync_snapshot(&self, operation: &WriteCommand) -> Option<[u8; 32]> {
        let mut digest = Sha256::new();
        match operation {
            WriteCommand::Fetch { .. } | WriteCommand::FetchAll { .. } => {
                let records = run_git(
                    self.target(),
                    &[
                        "for-each-ref",
                        "--format=%(symref)%00%(objectname) %(refname)",
                    ],
                )
                .ok()?;
                // A symbolic ref names a ref compared here itself, and Git's
                // fetch creates `refs/remotes/<remote>/HEAD` where a remote
                // was added rather than cloned (`followRemoteHEAD`), which
                // brings nothing new.
                let records: Vec<_> = records
                    .split(|byte| *byte == b'\n')
                    .filter_map(|record| record.strip_prefix(b"\0"))
                    .collect();
                for record in &records {
                    digest.update(record);
                    digest.update(b"\n");
                }
                // FETCH_HEAD also lists what the last fetch or pull stored in
                // refs, and which lines are for merging follows the current
                // branch, so only the commits no ref names count: those a
                // fetch brought without storing them.
                let named: std::collections::HashSet<&[u8]> = records
                    .iter()
                    .filter_map(|record| record.split(|byte| *byte == b' ').next())
                    .collect();
                let mut unnamed = self.fetched_commits()?;
                unnamed.retain(|oid| !named.contains(oid.as_bytes()));
                unnamed.sort_unstable();
                unnamed.dedup();
                // No ref record holds a NUL, so the commits start after one.
                digest.update(b"\0");
                for oid in unnamed {
                    digest.update(oid);
                    digest.update(b"\n");
                }
            }
            WriteCommand::Pull { .. } | WriteCommand::PullWithStrategy { .. } => {
                digest.update(run_git(self.target(), &["rev-parse", "--verify", "HEAD"]).ok()?);
            }
            _ => return None,
        }
        Some(digest.finalize().into())
    }

    /// The object IDs FETCH_HEAD lists, each line's first field, none where
    /// there is no FETCH_HEAD yet, or `None` where it cannot be read safely
    /// or holds a line without an object ID. Git names its place
    /// (`rev-parse --git-path`, a worktree's own). Its directory is reached
    /// following symbolic links, as Git reaches it, where `.git` is a link to
    /// the directory; FETCH_HEAD itself is read without following one, only
    /// as a regular file within [`MAX_BLOB_BYTES`] (`read_worktree_file`).
    fn fetched_commits(&self) -> Option<Vec<String>> {
        let location = run_git(self.target(), &["rev-parse", "--git-path", "FETCH_HEAD"]).ok()?;
        let location = self.path.join(path_from_bytes(trim_line(&location)));
        // `read_worktree_file` opens the directory it is given without
        // following a link, which a linked `.git` refuses.
        let directory = location.parent()?.canonicalize().ok()?;
        let name = location.file_name()?;
        let bytes = match read_worktree_file(&directory, Path::new(name), "100644") {
            // A symbolic link's stored target: Git writes through the link.
            Ok((mode, _)) if mode == "120000" => return None,
            Ok((_, bytes)) => bytes,
            Err(_) => {
                let missing = location
                    .symlink_metadata()
                    .is_err_and(|error| error.kind() == std::io::ErrorKind::NotFound);
                return missing.then(Vec::new);
            }
        };
        bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .map(|line| {
                let oid = std::str::from_utf8(line.split(|byte| *byte == b'\t').next()?).ok()?;
                validate_oid(oid).ok()?;
                Some(oid.to_owned())
            })
            .collect()
    }

    pub fn init(destination: impl AsRef<Path>, initial_branch: &str) -> Result<Self> {
        let destination = fresh_destination(destination.as_ref())?;
        let parent = destination
            .parent()
            .context("Choose a destination inside an existing folder")?;
        validate_branch_at(GitTarget::unconfined(parent), initial_branch)?;
        let mut command = normal_command(GitTarget::unconfined(parent));
        command
            .args(["init", "--initial-branch", initial_branch, "--"])
            .arg(&destination);
        checked_write_output(command, None, WRITE_TIMEOUT)?;
        Self::open(destination)
    }

    fn configure_pull_command(
        &self,
        command: &mut Command,
        remote: &str,
        branch: &str,
        strategy: PullStrategy,
    ) -> Result<()> {
        self.validate_remote(remote)?;
        self.validate_branch(branch)?;
        let status = self.status()?;
        ensure!(status.branch.is_some(), "Check out a branch before pulling");
        ensure!(
            status.operation.is_none() && !status.entries.iter().any(|e| e.conflicted),
            "Finish the current Git operation and resolve conflicts before pulling"
        );
        configure_network(command, self)?;
        command.args(["pull", "--progress"]);
        match strategy {
            PullStrategy::FastForwardOnly => {
                command.args(["--ff-only", "--no-rebase", "--no-autostash"]);
            }
            PullStrategy::Merge => {
                command.args(["--no-rebase", "--no-autostash", "--ff", "--no-edit"]);
            }
            PullStrategy::Rebase => {
                command.args(["--rebase", "--no-autostash"]);
            }
            PullStrategy::RebaseAutostash => {
                command.args(["--rebase", "--autostash"]);
            }
        }
        command.args([
            "--no-recurse-submodules",
            "--",
            remote,
            &format!("refs/heads/{branch}"),
        ]);
        Ok(())
    }

    /// Passively read the configured `commit.template`, capped at 64 KiB without
    /// following symlinks. Repository-local/worktree values are confined strictly
    /// inside the working tree via descriptor-relative `O_NOFOLLOW` traversal;
    /// global/system values open with `O_NOFOLLOW` and `fstat` regular-file checks.
    /// Comment lines starting with `#` are stripped so the text is ready for editing.
    pub fn commit_template_text(&self) -> Result<Option<String>> {
        const MAX_TEMPLATE_BYTES: usize = 64 * 1024;
        let mut cfg = normal_command(self.target());
        cfg.env("GIT_OPTIONAL_LOCKS", "0").args([
            "-c",
            "protocol.allow=never",
            "config",
            "--show-scope",
            "--null",
            "--get",
            "commit.template",
        ]);
        let output = bounded_output(cfg, GIT_TIMEOUT)?;
        if !output.status.success() {
            return Ok(None);
        }
        let mut fields = output.stdout.split(|b| *b == 0);
        let scope = std::str::from_utf8(fields.next().unwrap_or(&[]))
            .unwrap_or("")
            .trim();
        let raw_path = std::str::from_utf8(fields.next().unwrap_or(&[]))
            .unwrap_or("")
            .trim();
        if raw_path.is_empty() {
            return Ok(None);
        }

        let bytes = if matches!(scope, "local" | "worktree") {
            let rel = Path::new(raw_path);
            if rel.is_absolute() || raw_path.starts_with("~/") || validate_path(rel).is_err() {
                bail!(
                    "Repository-local commit.template must be a regular file inside the working copy."
                );
            }
            let (mode, data) = read_worktree_file(&self.path, rel, "100644")?;
            ensure!(
                mode != "120000",
                "Configured commit.template must be a regular file (symlinks are refused)."
            );
            ensure!(
                data.len() <= MAX_TEMPLATE_BYTES,
                "Configured commit.template exceeds the 64 KiB limit."
            );
            data
        } else {
            let resolved = if let Some(rest) = raw_path.strip_prefix("~/") {
                let Some(home) = std::env::var_os("HOME") else {
                    return Ok(None);
                };
                PathBuf::from(home).join(rest)
            } else {
                let candidate = PathBuf::from(raw_path);
                if candidate.is_absolute() {
                    candidate
                } else {
                    self.path.join(candidate)
                }
            };
            #[cfg(unix)]
            let mut file = {
                use rustix::fs::{Mode, OFlags, open};
                match open(
                    &resolved,
                    OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                ) {
                    Ok(fd) => std::fs::File::from(fd),
                    Err(err) if err == rustix::io::Errno::NOENT => return Ok(None),
                    Err(err) if err == rustix::io::Errno::LOOP => {
                        bail!(
                            "Configured commit.template must be a regular file (symlinks are refused)."
                        )
                    }
                    Err(err) => {
                        return Err(anyhow::Error::from(std::io::Error::from(err))).with_context(
                            || format!("Unable to open commit.template at {}", resolved.display()),
                        );
                    }
                }
            };
            #[cfg(not(unix))]
            let mut file = {
                let Ok(meta) = std::fs::symlink_metadata(&resolved) else {
                    return Ok(None);
                };
                ensure!(
                    meta.file_type().is_file(),
                    "Configured commit.template must be a regular file (symlinks are refused)."
                );
                std::fs::File::open(&resolved).with_context(|| {
                    format!("Unable to open commit.template at {}", resolved.display())
                })?
            };
            let meta = file.metadata()?;
            ensure!(
                meta.file_type().is_file(),
                "Configured commit.template must be a regular file."
            );
            ensure!(
                meta.len() <= MAX_TEMPLATE_BYTES as u64,
                "Configured commit.template exceeds the 64 KiB limit."
            );
            let mut data = Vec::with_capacity((meta.len() as usize).min(MAX_TEMPLATE_BYTES));
            std::io::Read::by_ref(&mut file)
                .take((MAX_TEMPLATE_BYTES + 1) as u64)
                .read_to_end(&mut data)?;
            data
        };
        ensure!(
            bytes.len() <= MAX_TEMPLATE_BYTES && !bytes.contains(&0),
            "Configured commit.template must be plain UTF-8 text of at most 64 KiB."
        );
        let raw =
            std::str::from_utf8(&bytes).context("Configured commit.template is not valid UTF-8")?;
        let cleaned: Vec<&str> = raw
            .lines()
            .filter(|line| !line.trim_start().starts_with('#'))
            .collect();
        let joined = cleaned.join("\n").trim().to_owned();
        Ok((!joined.is_empty()).then_some(joined))
    }

    /// Passively read up to `limit` (capped at 20) recent commit messages from `HEAD`.
    pub fn recent_commit_messages(&self, limit: usize) -> Result<Vec<RecentCommitMessage>> {
        let count = limit.clamp(1, 20);
        if !self.has_head()? {
            return Ok(Vec::new());
        }
        let limit_arg = count.to_string();
        let output = run_git(
            self.target(),
            &[
                "log",
                "-n",
                &limit_arg,
                "--no-show-signature",
                "--format=%H%x1f%s%x1f%B%x1e",
            ],
        )?;
        let mut results = Vec::new();
        for record in output.split(|b| *b == 0x1e).filter(|r| !r.is_empty()) {
            let mut fields = record.splitn(3, |b| *b == 0x1f);
            let Some(oid_bytes) = fields.next() else {
                continue;
            };
            let Some(subject_bytes) = fields.next() else {
                continue;
            };
            let body_bytes = fields.next().unwrap_or(&[]);
            let oid = text(trim_line(oid_bytes));
            let subject = text(trim_line(subject_bytes));
            let full = text(body_bytes).trim().to_owned();
            let body = full
                .strip_prefix(&subject)
                .map(|rest| rest.trim().to_owned())
                .unwrap_or_default();
            if !oid.is_empty() && !subject.is_empty() {
                results.push(RecentCommitMessage { oid, subject, body });
            }
        }
        Ok(results)
    }

    /// Passively validate a plain-text patch (`<= 4 MiB`, no NUL bytes) using
    /// `git apply --check --stat` without modifying the working copy or index.
    pub fn plan_apply_patch(
        &self,
        patch_bytes: &[u8],
        apply_to_index: bool,
        three_way: bool,
    ) -> Result<PatchApplyPlan> {
        const MAX_PATCH_BYTES: usize = 4 * 1024 * 1024;
        ensure!(!self.bare, "Open a working copy to apply a patch.");
        ensure!(
            !patch_bytes.is_empty() && patch_bytes.len() <= MAX_PATCH_BYTES,
            "Patch must be between 1 byte and 4 MiB."
        );
        ensure!(
            !patch_bytes.contains(&0),
            "Binary or NUL-containing patches cannot be applied here."
        );
        let status = self.status()?;
        ensure!(
            status.operation.is_none() && !status.entries.iter().any(|e| e.conflicted),
            "Finish the current Git operation and resolve conflicts before applying a patch."
        );
        let head_oid = run_git_output(self.target(), &["rev-parse", "--verify", "--quiet", "HEAD"])
            .ok()
            .filter(|o| o.status.success())
            .map(|o| text(trim_line(&o.stdout)))
            .filter(|s| !s.is_empty());
        let mut check_cmd = passive_filter_free_command(self.target())?;
        check_cmd.args(["apply", "--check"]);
        if apply_to_index {
            check_cmd.arg("--index");
        }
        if three_way {
            check_cmd.arg("--3way");
        }
        check_cmd.arg("-");
        let check_out = bounded_write_output(check_cmd, Some(patch_bytes.to_vec()), GIT_TIMEOUT)?;
        if !check_out.status.success() {
            return Err(git_failure(
                &check_out.stderr,
                format!(
                    "Patch cannot be applied cleanly: {}",
                    reported(&check_out.stderr).trim()
                ),
            ));
        }
        let mut stat_cmd = passive_filter_free_command(self.target())?;
        stat_cmd.args(["apply", "--stat", "-"]);
        let stat_out = bounded_write_output(stat_cmd, Some(patch_bytes.to_vec()), GIT_TIMEOUT)?;
        let stat_summary = text(&stat_out.stdout).trim().to_owned();
        Ok(PatchApplyPlan {
            root: self.path.clone(),
            apply_to_index,
            three_way,
            stat_summary,
            head_oid,
            patch_digest: crate::lower_hex(Sha256::digest(patch_bytes)),
        })
    }

    pub fn clone_repository(source: &str, destination: impl AsRef<Path>) -> Result<Self> {
        Self::clone_repository_with_options(source, destination, &CloneOptions::default())
    }

    pub fn clone_repository_with_options(
        source: &str,
        destination: impl AsRef<Path>,
        options: &CloneOptions,
    ) -> Result<Self> {
        ensure!(
            !source.trim().is_empty()
                && !source.starts_with('-')
                && !source.contains(['\0', '\n', '\r']),
            "Enter a Git URL or local repository path"
        );
        ensure!(source.len() <= 16 * 1024, "Repository address is too long");
        authentication::validate_clone_address(source)?;
        // ext transport runs arbitrary commands. Native Git's usual SSH/HTTPS,
        // file, and git transports remain available only on this explicit action.
        ensure!(
            !source
                .trim_start()
                .to_ascii_lowercase()
                .starts_with("ext::"),
            "The executable ext transport is not supported"
        );
        if let Some(depth) = options.depth {
            ensure!(
                (1..=1_000_000).contains(&depth),
                "Clone depth must be a positive integer between 1 and 1,000,000."
            );
        }
        let branch = options
            .branch
            .as_deref()
            .map(str::trim)
            .filter(|b| !b.is_empty());
        if let Some(branch) = branch {
            ensure!(
                branch.len() <= 255
                    && !branch.starts_with('-')
                    && !branch.contains(['\0', '\n', '\r'])
                    && !branch.bytes().any(|b| b <= b' ' || b == 0x7f),
                "Enter a valid branch or tag name for clone."
            );
        }
        let destination = fresh_destination(destination.as_ref())?;
        let parent = destination
            .parent()
            .context("Choose a destination inside an existing folder")?;
        let mut command = normal_command(GitTarget::unconfined(parent));
        authentication::configure_askpass(
            &mut command,
            normal_config_at(GitTarget::unconfined(parent), "core.askPass")?.is_some(),
        )?;
        if normal_config_at(GitTarget::unconfined(parent), "core.sshCommand")?.is_none() {
            configure_default_network(&mut command);
        }
        if options.recurse_submodules {
            command.args(["-c", "protocol.file.allow=user"]);
        }
        command.args(["clone", "--progress"]);
        if let Some(depth) = options.depth {
            command.args(["--depth", &depth.to_string()]);
        }
        if let Some(branch) = branch {
            command.args(["--branch", branch]);
        }
        if options.recurse_submodules {
            command.arg("--recurse-submodules");
        } else {
            command.arg("--no-recurse-submodules");
        }
        command.args(["--", source]).arg(&destination);
        checked_write_output(command, None, NETWORK_TIMEOUT)?;
        Self::open(destination)
    }

    fn has_head(&self) -> Result<bool> {
        let result = run_git_output(self.target(), &["rev-parse", "--verify", "--quiet", "HEAD"])?;
        if !(result.status.success() || result.status.code() == Some(1)) {
            return Err(git_failure(
                &result.stderr,
                format!("Unable to resolve HEAD: {}", reported(&result.stderr)),
            ));
        }
        Ok(result.status.success())
    }
    fn validate_branch(&self, name: &str) -> Result<()> {
        validate_branch_at(self.target(), name)
    }
    fn validate_remote(&self, name: &str) -> Result<()> {
        validate_remote_name(name)?;
        ensure!(
            self.remotes()?.iter().any(|r| r.name == name),
            "Remote '{name}' no longer exists; refresh and choose a remote"
        );
        Ok(())
    }
    fn resolve_start(&self, name: &str) -> Result<String> {
        if validate_oid(name).is_err() {
            ensure!(
                name.starts_with("refs/heads/") || name.starts_with("refs/remotes/"),
                "Choose an existing branch or commit as the starting point"
            );
            run_git(self.target(), &["check-ref-format", name])?;
        }
        Ok(text(trim_line(&run_git(
            self.target(),
            &[
                "rev-parse",
                "--verify",
                "--end-of-options",
                &format!("{name}^{{commit}}"),
            ],
        )?)))
    }
}

impl PartialDiff {
    fn from_edits(
        root: PathBuf,
        path: PathBuf,
        area: ChangeArea,
        preview: &WorktreePreview,
        computed_edits: Option<(Vec<PartialEdit>, usize)>,
    ) -> Result<Self> {
        let old = std::str::from_utf8(&preview.old)?;
        let new = std::str::from_utf8(&preview.new)?;
        let (edits, next_id) = match computed_edits {
            Some(edits) => edits,
            None => {
                let diff = TextDiff::configure()
                    .algorithm(Algorithm::Patience)
                    .timeout(Duration::from_millis(250))
                    .diff_lines(old, new);
                collect_partial_edits(&diff)
            }
        };
        ensure!(next_id > 0, "There are no text changes to select.");
        // Merge changed ranges whenever their three lines of context overlap.
        let mut ranges: Vec<std::ops::Range<usize>> = Vec::new();
        for (index, _) in edits
            .iter()
            .enumerate()
            .filter(|(_, edit)| edit.change_id.is_some())
        {
            let range = index.saturating_sub(3)..(index + 4).min(edits.len());
            if let Some(previous) = ranges
                .last_mut()
                .filter(|previous| previous.end >= range.start)
            {
                previous.end = range.end;
            } else {
                ranges.push(range);
            }
        }
        let old_lines: Vec<_> = old.split_inclusive('\n').collect();
        let new_lines: Vec<_> = new.split_inclusive('\n').collect();
        let mut old_before = 0;
        let mut new_before = 0;
        let mut cursor = 0;
        let mut hunks = Vec::with_capacity(ranges.len());
        for range in ranges {
            for edit in &edits[cursor..range.start] {
                old_before += usize::from(edit.old_index.is_some());
                new_before += usize::from(edit.new_index.is_some());
            }
            let old_count = edits[range.clone()]
                .iter()
                .filter(|edit| edit.old_index.is_some())
                .count();
            let new_count = edits[range.clone()]
                .iter()
                .filter(|edit| edit.new_index.is_some())
                .count();
            let header = format!(
                "@@ -{},{} +{},{} @@",
                old_before + usize::from(old_count > 0),
                old_count,
                new_before + usize::from(new_count > 0),
                new_count
            );
            let lines = edits[range.clone()]
                .iter()
                .map(|edit| PartialLine {
                    kind: edit.kind,
                    old_line: edit.old_index.map(|index| index + 1),
                    new_line: edit.new_index.map(|index| index + 1),
                    text: edit
                        .old_index
                        .map(|index| old_lines[index])
                        .unwrap_or_else(|| new_lines[edit.new_index.expect("added line index")])
                        .into(),
                    change_id: edit.change_id,
                })
                .collect();
            hunks.push(PartialHunk { header, lines });
            old_before += old_count;
            new_before += new_count;
            cursor = range.end;
        }
        Ok(Self {
            path,
            area,
            hunks,
            snapshot: PartialSnapshot {
                root,
                file: preview.file.clone(),
                old: preview.old.clone(),
                new: preview.new.clone(),
            },
            edits,
        })
    }

    /// Retained allocation estimate for worker/UI memory accounting.
    pub fn bytes(&self) -> usize {
        self.path.capacity()
            + self.snapshot.root.capacity()
            + self
                .snapshot
                .file
                .old_path
                .as_ref()
                .map_or(0, PathBuf::capacity)
            + self
                .snapshot
                .file
                .new_path
                .as_ref()
                .map_or(0, PathBuf::capacity)
            + self
                .snapshot
                .file
                .old_oid
                .as_ref()
                .map_or(0, String::capacity)
            + self
                .snapshot
                .file
                .new_oid
                .as_ref()
                .map_or(0, String::capacity)
            + self.snapshot.file.old_mode.capacity()
            + self.snapshot.file.new_mode.capacity()
            + self.snapshot.old.capacity()
            + self.snapshot.new.capacity()
            + self.edits.capacity() * std::mem::size_of::<PartialEdit>()
            + self.hunks.capacity() * std::mem::size_of::<PartialHunk>()
            + self
                .hunks
                .iter()
                .map(|hunk| {
                    hunk.header.capacity()
                        + hunk.lines.capacity() * std::mem::size_of::<PartialLine>()
                        + hunk
                            .lines
                            .iter()
                            .map(|line| line.text.capacity())
                            .sum::<usize>()
                })
                .sum::<usize>()
    }

    fn selected_contents(&self, selection: &PartialSelection) -> Result<(Vec<u8>, bool)> {
        let count = self
            .edits
            .iter()
            .filter(|edit| edit.change_id.is_some())
            .count();
        let mut chosen = vec![false; count];
        let mut select = |id: usize| -> Result<()> {
            *chosen
                .get_mut(id)
                .context("This selection is invalid; refresh and select changes again.")? = true;
            Ok(())
        };
        match selection {
            PartialSelection::Hunks(indices) => {
                for index in indices {
                    let hunk = self
                        .hunks
                        .get(*index)
                        .context("This hunk no longer exists; refresh the preview.")?;
                    for id in hunk.lines.iter().filter_map(|line| line.change_id) {
                        select(id)?;
                    }
                }
            }
            PartialSelection::Lines(ids) => {
                for id in ids {
                    select(*id)?;
                }
            }
        }
        ensure!(
            chosen.iter().any(|selected| *selected),
            "Select at least one changed line or hunk."
        );
        let old_lines: Vec<_> = self
            .snapshot
            .old
            .split_inclusive(|byte| *byte == b'\n')
            .collect();
        let new_lines: Vec<_> = self
            .snapshot
            .new
            .split_inclusive(|byte| *byte == b'\n')
            .collect();
        let mut result = Vec::with_capacity(self.snapshot.old.len().max(self.snapshot.new.len()));
        for edit in &self.edits {
            let selected = edit.change_id.is_some_and(|id| chosen[id]);
            let use_new = if self.area == ChangeArea::Unstaged {
                selected
            } else {
                !selected
            };
            let line = match edit.kind {
                PartialLineKind::Context => Some(old_lines[edit.old_index.expect("context index")]),
                PartialLineKind::Deletion if !use_new => {
                    Some(old_lines[edit.old_index.expect("deleted index")])
                }
                PartialLineKind::Addition if use_new => {
                    Some(new_lines[edit.new_index.expect("added index")])
                }
                _ => None,
            };
            if let Some(line) = line {
                // A retained EOF fragment followed by an addition would silently
                // join two lines. Require both sides of that newline replacement.
                ensure!(
                    result.is_empty() || result.ends_with(b"\n"),
                    "This selection changes the final newline; select both replacement lines or the whole hunk."
                );
                result.extend_from_slice(line);
            }
        }
        let all = chosen.iter().all(|selected| *selected);
        let remove = all
            && match self.area {
                ChangeArea::Unstaged => self.snapshot.file.new_path.is_none(),
                ChangeArea::Staged => self.snapshot.file.old_path.is_none(),
            };
        Ok((result, remove))
    }

    /// Whether partial hunk/line discard is supported for this snapshot (tracked
    /// unstaged modifications with both index and working-tree sides present).
    pub fn can_discard(&self) -> bool {
        self.area == ChangeArea::Unstaged
            && self.snapshot.file.old_path.is_some()
            && self.snapshot.file.new_path.is_some()
    }

    /// Reconstruct working-tree bytes with the selected unstaged edits reverted
    /// back to the index snapshot while leaving all unselected edits intact.
    pub fn discarded_contents(&self, selection: &PartialSelection) -> Result<Vec<u8>> {
        ensure!(
            self.area == ChangeArea::Unstaged,
            "Discard hunk or lines applies only to unstaged changes."
        );
        ensure!(
            self.snapshot.file.old_path.is_some() && self.snapshot.file.new_path.is_some(),
            "Use whole-file discard to revert an added or deleted file."
        );
        let count = self
            .edits
            .iter()
            .filter(|edit| edit.change_id.is_some())
            .count();
        let mut chosen = vec![false; count];
        let mut select = |id: usize| -> Result<()> {
            *chosen
                .get_mut(id)
                .context("This selection is invalid; refresh and select changes again.")? = true;
            Ok(())
        };
        match selection {
            PartialSelection::Hunks(indices) => {
                for index in indices {
                    let hunk = self
                        .hunks
                        .get(*index)
                        .context("This hunk no longer exists; refresh the preview.")?;
                    for id in hunk.lines.iter().filter_map(|line| line.change_id) {
                        select(id)?;
                    }
                }
            }
            PartialSelection::Lines(ids) => {
                for id in ids {
                    select(*id)?;
                }
            }
        }
        ensure!(
            chosen.iter().any(|selected| *selected),
            "Select at least one changed line or hunk."
        );
        let old_lines: Vec<_> = self
            .snapshot
            .old
            .split_inclusive(|byte| *byte == b'\n')
            .collect();
        let new_lines: Vec<_> = self
            .snapshot
            .new
            .split_inclusive(|byte| *byte == b'\n')
            .collect();
        let mut result = Vec::with_capacity(self.snapshot.old.len().max(self.snapshot.new.len()));
        for edit in &self.edits {
            let selected = edit.change_id.is_some_and(|id| chosen[id]);
            // Inverse of staging: keep unselected working-tree edits, revert
            // selected edits back to the index snapshot.
            let use_new = !selected;
            let line = match edit.kind {
                PartialLineKind::Context => Some(old_lines[edit.old_index.expect("context index")]),
                PartialLineKind::Deletion if !use_new => {
                    Some(old_lines[edit.old_index.expect("deleted index")])
                }
                PartialLineKind::Addition if use_new => {
                    Some(new_lines[edit.new_index.expect("added index")])
                }
                _ => None,
            };
            if let Some(line) = line {
                ensure!(
                    result.is_empty() || result.ends_with(b"\n"),
                    "This selection changes the final newline; select both replacement lines or the whole hunk."
                );
                result.extend_from_slice(line);
            }
        }
        Ok(result)
    }
}

/// Descriptor-pinned in-place working-tree write for partial discard. Traverses
/// every component with `O_NOFOLLOW`, re-verifies the regular file's mode and
/// exact raw bytes through that open descriptor before rewriting, and truncates
/// and syncs atomically on the same descriptor (zero symlink escape, zero TOCTOU).
#[cfg(unix)]
fn write_partial_discard_file(
    root: &Path,
    path: &Path,
    expected_mode: &str,
    expected_bytes: &[u8],
    new_bytes: &[u8],
) -> Result<()> {
    use rustix::fs::{Mode, OFlags, open, openat};
    use std::io::{Read, Seek, SeekFrom, Write};
    use std::os::unix::fs::PermissionsExt;

    validate_path(path)?;
    ensure!(
        matches!(expected_mode, "100644" | "100755"),
        "Partial discard applies to regular files only."
    );
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut directory = open(root, dir_flags, Mode::empty())?;
    let components: Vec<_> = path.components().collect();
    for component in &components[..components.len() - 1] {
        directory = openat(&directory, component.as_os_str(), dir_flags, Mode::empty())
            .context("Partial discard cannot follow a symbolic-link directory")?;
    }
    let name = components.last().context("Missing filename")?.as_os_str();
    let fd = openat(
        &directory,
        name,
        OFlags::RDWR | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .context("Unable to open the working file safely without following symlinks")?;
    let mut file = std::fs::File::from(fd);
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file(),
        "Partial discard requires a regular file."
    );
    let mode = if metadata.permissions().mode() & 0o111 != 0 {
        "100755"
    } else {
        "100644"
    };
    ensure!(
        mode == expected_mode,
        "The working file mode changed; refresh before discarding."
    );
    let mut actual = Vec::new();
    (&mut file)
        .take(MAX_BLOB_BYTES as u64 + 1)
        .read_to_end(&mut actual)?;
    ensure!(
        actual == expected_bytes,
        "The working file changed; refresh before discarding."
    );
    file.seek(SeekFrom::Start(0))?;
    file.write_all(new_bytes)?;
    file.set_len(new_bytes.len() as u64)?;
    file.sync_all()?;
    Ok(())
}

#[cfg(not(unix))]
fn write_partial_discard_file(
    _root: &Path,
    _path: &Path,
    _expected_mode: &str,
    _expected_bytes: &[u8],
    _new_bytes: &[u8],
) -> Result<()> {
    bail!("Safe partial discard is currently supported on macOS and Linux")
}

struct PartialIndex {
    index: PathBuf,
    lock: PathBuf,
    nested_lock: PathBuf,
    published: bool,
}

impl PartialIndex {
    fn acquire(index: PathBuf) -> Result<Self> {
        let mut lock = index.as_os_str().to_os_string();
        lock.push(".lock");
        let lock = PathBuf::from(lock);
        let mut nested_lock = lock.as_os_str().to_os_string();
        nested_lock.push(".lock");
        let nested_lock = PathBuf::from(nested_lock);
        match std::fs::symlink_metadata(&nested_lock) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
            Ok(_) => bail!(
                "A partial-staging lock already exists; inspect the prior operation before retrying."
            ),
        }
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&lock)
            .context("Git's index is locked by another operation; let it finish, then refresh.")?;
        Ok(Self {
            index,
            lock,
            nested_lock,
            published: false,
        })
    }

    fn prepare(&self, repository: &GitRepository) -> Result<()> {
        match std::fs::symlink_metadata(&self.index) {
            Ok(metadata) => {
                ensure!(
                    metadata.file_type().is_file(),
                    "Partial staging requires a regular Git index."
                );
                ensure!(
                    metadata.len() <= MAX_COMMAND_OUTPUT as u64,
                    "This index exceeds the partial-staging size limit; use whole-file staging."
                );
                std::fs::copy(&self.index, &self.lock)
                    .context("Unable to prepare the staged selection")?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let mut command = normal_command(repository.target());
                command
                    .env("GIT_INDEX_FILE", &self.lock)
                    .args(["read-tree", "--empty"]);
                checked_write_output(command, None, WRITE_TIMEOUT)?;
            }
            Err(error) => return Err(error.into()),
        }
        Ok(())
    }

    fn publish(mut self) -> Result<()> {
        std::fs::File::open(&self.lock)?.sync_all()?;
        std::fs::rename(&self.lock, &self.index)
            .context("Unable to publish selected changes; the previous index was preserved")?;
        self.published = true;
        Ok(())
    }
}

impl Drop for PartialIndex {
    fn drop(&mut self) {
        if !self.published {
            // Clean our nested lock while the real lock is still held. The Git
            // process has exited or been reaped; unpublished bytes can be dropped.
            let _ = std::fs::remove_file(&self.nested_lock);
            let _ = std::fs::remove_file(&self.lock);
        }
    }
}

enum UntrackedProbe {
    NestedRepo,
    Bounded { dirs: usize, files: usize },
    Exceeded,
}

#[cfg(unix)]
fn open_dir_nofollow(root: &Path, dir_rel: &Path) -> Option<std::os::fd::OwnedFd> {
    use rustix::fs::{Mode, OFlags, open, openat};
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut current = open(root, flags, Mode::empty()).ok()?;
    for component in dir_rel.components() {
        let Component::Normal(part) = component else {
            return None;
        };
        current = openat(&current, part, flags, Mode::empty()).ok()?;
    }
    Some(current)
}

#[cfg(unix)]
fn is_nested_git_dir(root: &Path, dir_rel: &Path) -> bool {
    use rustix::fs::{AtFlags, statat};
    let Some(dir_fd) = open_dir_nofollow(root, dir_rel) else {
        return false;
    };
    statat(&dir_fd, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok()
}

#[cfg(not(unix))]
fn is_nested_git_dir(root: &Path, dir_rel: &Path) -> bool {
    let mut current = root.to_path_buf();
    for component in dir_rel.components() {
        current.push(component.as_os_str());
        let Ok(meta) = std::fs::symlink_metadata(&current) else {
            return false;
        };
        if meta.is_symlink() || !meta.is_dir() {
            return false;
        }
    }
    std::fs::symlink_metadata(current.join(".git")).is_ok()
}

/// Bounded, descriptor-relative, non-symlink-following probe of one untracked
/// directory reported by `git status --untracked-files=normal`. Returns
/// `NestedRepo` if the directory itself contains `.git`, `Exceeded` if
/// expanding it would exceed the file, directory, depth, or time cap, or
/// `Bounded` with its counted footprint.
#[cfg(unix)]
fn probe_untracked_dir(
    root: &Path,
    dir_rel: &Path,
    max_dirs: usize,
    max_files: usize,
    deadline: Instant,
) -> UntrackedProbe {
    use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags, openat, statat};
    let Some(top_fd) = open_dir_nofollow(root, dir_rel) else {
        return UntrackedProbe::Exceeded;
    };
    if statat(&top_fd, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok() {
        return UntrackedProbe::NestedRepo;
    }
    if max_dirs == 0 {
        return UntrackedProbe::Exceeded;
    }
    let dir_flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    let mut dirs = 1usize;
    let mut files = 0usize;
    let mut stack = vec![(top_fd, 0usize)];
    while let Some((dir_fd, depth)) = stack.pop() {
        if Instant::now() >= deadline || depth > MAX_UNTRACKED_PROBE_DEPTH {
            return UntrackedProbe::Exceeded;
        }
        let Ok(mut reader) = Dir::read_from(&dir_fd) else {
            return UntrackedProbe::Exceeded;
        };
        let mut child_dirs = Vec::new();
        let mut seen = 0usize;
        while let Some(item) = reader.read() {
            seen += 1;
            if seen & 0x3F == 0 && Instant::now() >= deadline {
                return UntrackedProbe::Exceeded;
            }
            let Ok(entry) = item else {
                return UntrackedProbe::Exceeded;
            };
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            let ft = entry.file_type();
            let is_dir = match ft {
                FileType::Directory => true,
                FileType::Unknown => statat(&dir_fd, name, AtFlags::SYMLINK_NOFOLLOW)
                    .ok()
                    .is_some_and(|st| FileType::from_raw_mode(st.st_mode) == FileType::Directory),
                _ => false,
            };
            if is_dir {
                child_dirs.push(name.to_owned());
            } else {
                files += 1;
                if files > max_files {
                    return UntrackedProbe::Exceeded;
                }
            }
        }
        drop(reader);
        for name in child_dirs {
            if Instant::now() >= deadline {
                return UntrackedProbe::Exceeded;
            }
            let Ok(child_fd) = openat(&dir_fd, name.as_c_str(), dir_flags, Mode::empty()) else {
                return UntrackedProbe::Exceeded;
            };
            if statat(&child_fd, ".git", AtFlags::SYMLINK_NOFOLLOW).is_ok() {
                // Nested repository inside an untracked folder: Git reports it
                // as a single directory entry without descending.
                files += 1;
                if files > max_files {
                    return UntrackedProbe::Exceeded;
                }
                continue;
            }
            dirs += 1;
            if dirs > max_dirs {
                return UntrackedProbe::Exceeded;
            }
            stack.push((child_fd, depth + 1));
        }
    }
    UntrackedProbe::Bounded { dirs, files }
}

#[cfg(not(unix))]
fn probe_untracked_dir(
    root: &Path,
    dir_rel: &Path,
    max_dirs: usize,
    max_files: usize,
    deadline: Instant,
) -> UntrackedProbe {
    let mut current = root.to_path_buf();
    for component in dir_rel.components() {
        current.push(component.as_os_str());
        let Ok(meta) = std::fs::symlink_metadata(&current) else {
            return UntrackedProbe::Exceeded;
        };
        if meta.is_symlink() || !meta.is_dir() {
            return UntrackedProbe::Exceeded;
        }
    }
    if std::fs::symlink_metadata(current.join(".git")).is_ok() {
        return UntrackedProbe::NestedRepo;
    }
    if max_dirs == 0 {
        return UntrackedProbe::Exceeded;
    }
    let mut dirs = 1usize;
    let mut files = 0usize;
    let mut stack = vec![(current, 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        if Instant::now() >= deadline || depth > MAX_UNTRACKED_PROBE_DEPTH {
            return UntrackedProbe::Exceeded;
        }
        let Ok(read_dir) = std::fs::read_dir(&dir) else {
            return UntrackedProbe::Exceeded;
        };
        for item in read_dir {
            if Instant::now() >= deadline {
                return UntrackedProbe::Exceeded;
            }
            let Ok(entry) = item else {
                return UntrackedProbe::Exceeded;
            };
            let Ok(ft) = entry.file_type() else {
                return UntrackedProbe::Exceeded;
            };
            if ft.is_dir() {
                let child = entry.path();
                if std::fs::symlink_metadata(child.join(".git")).is_ok() {
                    files += 1;
                    if files > max_files {
                        return UntrackedProbe::Exceeded;
                    }
                    continue;
                }
                dirs += 1;
                if dirs > max_dirs {
                    return UntrackedProbe::Exceeded;
                }
                stack.push((child, depth + 1));
            } else {
                files += 1;
                if files > max_files {
                    return UntrackedProbe::Exceeded;
                }
            }
        }
    }
    UntrackedProbe::Bounded { dirs, files }
}

fn parse_status(bytes: &[u8]) -> Result<RepositoryStatus> {
    let mut result = RepositoryStatus::default();
    let mut records = bytes.split(|b| *b == 0);
    while let Some(record) = records.next() {
        if record.is_empty() {
            continue;
        }
        if let Some(value) = record.strip_prefix(b"# branch.oid ") {
            if value != b"(initial)" {
                result.head = Some(text(value));
            }
        } else if let Some(value) = record.strip_prefix(b"# branch.head ") {
            if value != b"(detached)" {
                result.branch = Some(text(value));
            }
        } else if let Some(value) = record.strip_prefix(b"# branch.upstream ") {
            result.upstream = Some(text(value));
        } else if let Some(value) = record.strip_prefix(b"# branch.ab ") {
            let value = text(value);
            if let Some((ahead, behind)) = value.split_once(' ') {
                result.ahead = ahead.trim_start_matches('+').parse()?;
                result.behind = behind.trim_start_matches('-').parse()?;
            }
        } else if record[0] == b'1' || record[0] == b'2' {
            let rename = record[0] == b'2';
            let fields: Vec<_> = record
                .splitn(if rename { 10 } else { 9 }, |b| *b == b' ')
                .collect();
            ensure!(
                fields.len() == if rename { 10 } else { 9 },
                "Malformed Git status entry"
            );
            ensure!(fields[1].len() == 2, "Malformed status code");
            let path = path_from_bytes(fields[if rename { 9 } else { 8 }]);
            let original_path = if rename {
                Some(path_from_bytes(
                    records.next().context("Missing rename source")?,
                ))
            } else {
                None
            };
            result.entries.push(StatusEntry {
                path,
                original_path,
                staged: status_code(fields[1][0])?,
                unstaged: status_code(fields[1][1])?,
                untracked: false,
                conflicted: false,
                head_oid: status_oid(fields[6]),
                index_oid: status_oid(fields[7]),
                head_mode: text(fields[3]),
                index_mode: text(fields[4]),
                worktree_mode: text(fields[5]),
            });
        } else if let Some(path) = record.strip_prefix(b"? ") {
            result.entries.push(StatusEntry {
                path: path_from_bytes(path),
                original_path: None,
                staged: None,
                unstaged: Some(ChangeStatus::Added),
                untracked: true,
                conflicted: false,
                head_oid: None,
                index_oid: None,
                head_mode: "000000".into(),
                index_mode: "000000".into(),
                worktree_mode: "100644".into(),
            });
        } else if record[0] == b'u' {
            let fields: Vec<_> = record.splitn(11, |b| *b == b' ').collect();
            ensure!(fields.len() == 11, "Malformed conflicted status entry");
            result.entries.push(StatusEntry {
                path: path_from_bytes(fields[10]),
                original_path: None,
                staged: None,
                unstaged: None,
                untracked: false,
                conflicted: true,
                head_oid: status_oid(fields[7]),
                index_oid: None,
                head_mode: text(fields[3]),
                index_mode: "000000".into(),
                worktree_mode: text(fields[6]),
            });
        } else if !record.starts_with(b"# ") {
            bail!("Unsupported Git status entry");
        }
    }
    Ok(result)
}
fn status_code(value: u8) -> Result<Option<ChangeStatus>> {
    Ok(match value {
        b'.' => None,
        b'A' => Some(ChangeStatus::Added),
        b'M' => Some(ChangeStatus::Modified),
        b'D' => Some(ChangeStatus::Deleted),
        b'R' | b'C' => Some(ChangeStatus::Renamed),
        b'T' => Some(ChangeStatus::TypeChanged),
        _ => bail!("Unsupported Git status code: {}", value as char),
    })
}
fn status_oid(value: &[u8]) -> Option<String> {
    (!value.iter().all(|b| *b == b'0')).then(|| text(value))
}

fn validate_path(path: &Path) -> Result<()> {
    ensure!(
        !path.as_os_str().is_empty()
            && path.components().all(|c| matches!(c, Component::Normal(_))),
        "Choose a repository-relative file path"
    );
    ensure!(
        !path.as_os_str().as_encoded_bytes().contains(&0),
        "File path contains NUL"
    );
    Ok(())
}
fn path_input(paths: &[PathBuf]) -> Result<Vec<u8>> {
    ensure!(!paths.is_empty(), "Select files first");
    let mut input = Vec::new();
    for path in paths {
        validate_path(path)?;
        ensure!(
            input
                .len()
                .saturating_add(path.as_os_str().len())
                .saturating_add(1)
                <= MAX_WRITE_INPUT,
            "Too many selected paths; select fewer files or use the all-files action"
        );
        input.extend_from_slice(path.as_os_str().as_encoded_bytes());
        input.push(0);
    }
    Ok(input)
}
fn validate_branch_at(target: GitTarget<'_>, name: &str) -> Result<()> {
    const INVALID_NAME: &str = "Invalid branch name. Use a name such as feature/my-change; avoid spaces, a leading '-' and Git-special characters.";
    ensure!(
        !name.is_empty()
            && name.len() <= 1024
            && !name.starts_with('-')
            && name != "HEAD"
            && !name.contains('\0'),
        INVALID_NAME
    );
    let output = run_git_output(target, &["check-ref-format", &format!("refs/heads/{name}")])
        .context("Unable to validate the branch name")?;
    if !output.status.success() {
        let stderr = reported(&output.stderr);
        let stdout = reported(&output.stdout);
        let diagnostics = [stderr.trim(), stdout.trim()]
            .into_iter()
            .filter(|message| !message.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        ensure!(!diagnostics.is_empty(), INVALID_NAME);
        bail!("{INVALID_NAME}\nGit: {diagnostics}");
    }
    Ok(())
}
fn validate_remote_name(name: &str) -> Result<()> {
    ensure!(
        !name.is_empty()
            && name.len() <= 1024
            && !name.starts_with('-')
            && !name.contains(['\0', '\n', '\r', ':', '='])
            && !name.chars().any(char::is_whitespace),
        "Choose a configured remote name"
    );
    Ok(())
}
fn config_bool(value: Option<&str>) -> bool {
    value.is_some_and(|value| {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "true" | "yes" | "on" | "1" | ""
        )
    })
}
fn validate_identity(name: &str, email: &str) -> Result<()> {
    ensure!(
        !name.trim().is_empty()
            && name.len() <= 512
            && !name.contains(['\n', '\r', '\0', '<', '>']),
        "Enter a valid commit author name"
    );
    ensure!(
        !email.trim().is_empty()
            && email.len() <= 512
            && !email.chars().any(char::is_whitespace)
            && !email.contains(['\0', '<', '>']),
        "Enter a valid commit email address"
    );
    Ok(())
}
fn fresh_destination(path: &Path) -> Result<PathBuf> {
    ensure!(path.is_absolute(), "Choose an absolute destination path");
    let name = path.file_name().context("Choose a new repository folder")?;
    let parent = path
        .parent()
        .context("Choose a parent folder")?
        .canonicalize()
        .context("The destination's parent folder must already exist")?;
    let destination = parent.join(name);
    match std::fs::symlink_metadata(&destination) {
        Ok(metadata) => {
            ensure!(
                metadata.is_dir() && !metadata.file_type().is_symlink(),
                "Destination must be a new or empty directory"
            );
            // Enumeration only validates occupancy; its result must remain
            // separate from the destination path returned to the caller.
            let mut entries = match std::fs::read_dir(&destination) {
                Ok(entries) => entries,
                Err(error) => return Err(error).context("Unable to inspect destination folder"),
            };
            ensure!(
                entries.next().is_none(),
                "Destination is not empty; choose a new folder"
            );
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => return Err(error).context("Unable to inspect destination"),
    }
    Ok(destination)
}

/// Status may otherwise execute clean/process filters while verifying a dirty
/// stat entry. Disable every configured local filter driver without touching the
/// repository's config. Raw worktree bytes are also what our preview displays.
pub(crate) fn passive_status_command(target: GitTarget<'_>) -> Result<Command> {
    passive_filter_command(target, "^filter\\..*\\.(clean|process|required)$")
}

/// Passive command builder disabling clean, smudge, process, and required filters
/// (used by passive `git apply --check` / `--stat` which may invoke smudge conversion).
fn passive_filter_free_command(target: GitTarget<'_>) -> Result<Command> {
    passive_filter_command(target, "^filter\\..*\\.(clean|smudge|process|required)$")
}

fn passive_filter_command(target: GitTarget<'_>, pattern: &str) -> Result<Command> {
    let result = run_git_output(
        target,
        &[
            "config",
            "--includes",
            "--null",
            "--name-only",
            "--get-regexp",
            pattern,
        ],
    )?;
    // Typed as every configuration read is (`git_failure`): in a linked
    // worktree whose administration directory is gone, this is where status
    // and worktree removal's inspection first find no repository.
    if !(result.status.success() || result.status.code() == Some(1)) {
        return Err(git_failure_summarized(
            &result.stderr,
            Some("Unable to inspect configured filters".into()),
            "Unable to inspect configured filters".into(),
        ));
    }
    let mut command = git_command(target);
    for key in result
        .stdout
        .split(|b| *b == 0)
        .filter(|key| !key.is_empty())
    {
        let key = std::str::from_utf8(key).context("Filter configuration key is not UTF-8")?;
        ensure!(
            !key.contains(['\n', '\r', '=']),
            "Unsupported filter configuration key"
        );
        command.arg("-c").arg(format!(
            "{key}={}",
            if key.ends_with(".required") {
                "false"
            } else {
                ""
            }
        ));
    }
    Ok(command)
}

fn github_url_matches_slug(remote_url: &str, expected_slug: &str) -> bool {
    let trimmed = remote_url.trim().trim_end_matches('/');
    let rest = if let Some(s) = trimmed
        .strip_prefix("https://github.com/")
        .or_else(|| trimmed.strip_prefix("http://github.com/"))
        .or_else(|| trimmed.strip_prefix("ssh://git@github.com/"))
        .or_else(|| trimmed.strip_prefix("git://github.com/"))
        .or_else(|| trimmed.strip_prefix("git@github.com:"))
    {
        s
    } else if let Some(after_scheme) = trimmed.strip_prefix("https://")
        && let Some(after_at) = after_scheme.split_once('@').map(|(_, rhs)| rhs)
        && let Some(s) = after_at.strip_prefix("github.com/")
    {
        s
    } else {
        return false;
    };
    let slug = rest.strip_suffix(".git").unwrap_or(rest);
    slug.eq_ignore_ascii_case(expected_slug.trim())
}
/// Passive read of whether `branch` already records an upstream branch.
/// Git treats a branch without `branch.<name>.merge` as having no upstream,
/// which is also the condition `push.autoSetupRemote` uses.
fn branch_upstream_configured(target: GitTarget<'_>, branch: &str) -> Result<bool> {
    let output = run_git_output(
        target,
        &[
            "config",
            "--null",
            "--get-all",
            &format!("branch.{branch}.merge"),
        ],
    )?;
    if output.status.code() == Some(1) {
        return Ok(false);
    }
    if !output.status.success() {
        return Err(git_failure(
            &output.stderr,
            format!(
                "Unable to read the branch's upstream configuration: {}",
                reported(&output.stderr).trim()
            ),
        ));
    }
    Ok(!output.stdout.is_empty())
}
/// Ordinary branch push arguments. The explicit refspec and disabled
/// mirror/follow-tags prevent normal push configuration from expanding the
/// visible target.
fn push_arguments(
    remote: &str,
    local_branch: &str,
    remote_branch: &str,
    set_upstream: bool,
) -> Vec<String> {
    let mut args = [
        "-c",
        &format!("remote.{remote}.mirror=false"),
        "-c",
        "push.followTags=false",
        "push",
        "--progress",
        "--porcelain",
        "--no-force",
        "--no-force-with-lease",
        "--no-follow-tags",
        "--recurse-submodules=no",
    ]
    .map(str::to_owned)
    .to_vec();
    if set_upstream {
        args.push("--set-upstream".into());
    }
    args.extend([
        "--".into(),
        remote.into(),
        format!("refs/heads/{local_branch}:refs/heads/{remote_branch}"),
    ]);
    args
}
fn normal_config_at(target: GitTarget<'_>, key: &str) -> Result<Option<String>> {
    let mut command = normal_command(target);
    command.args(["config", "--null", "--get", key]);
    let output = bounded_write_output(command, None, GIT_TIMEOUT)?;
    if output.status.code() == Some(1) {
        return Ok(None);
    }
    if !output.status.success() {
        return Err(git_failure(
            &output.stderr,
            format!(
                "Unable to read Git configuration: {}",
                reported(&output.stderr).trim()
            ),
        ));
    }
    Ok(Some(text(
        output.stdout.strip_suffix(&[0]).unwrap_or(&output.stdout),
    )))
}

pub(super) fn normal_command(target: GitTarget<'_>) -> Command {
    let mut command = Command::new("git");
    crate::apply_platform_path(&mut command);
    target.confine(&mut command);
    command
        .args([
            "--no-pager",
            "-c",
            "gc.auto=0",
            "-c",
            "maintenance.auto=false",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "protocol.ext.allow=never",
        ])
        .arg("-C")
        .arg(target.directory())
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    authentication::configure_environment(&mut command);
    // Preserve identity, hooks, signing, filters, credential helpers, SSH settings,
    // includes, and normal system/global config, but never an inherited target.
    for key in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_PREFIX",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_CONFIG_COUNT",
        "GIT_CONFIG_PARAMETERS",
        "GIT_NAMESPACE",
        "GIT_SHALLOW_FILE",
        "GIT_REPLACE_REF_BASE",
        "GIT_OPTIONAL_LOCKS",
        "GIT_EXTERNAL_DIFF",
        "GIT_DIFF_OPTS",
    ] {
        command.env_remove(key);
    }
    command
}

/// Passive Git command for reading global/system user config outside any
/// repository (e.g., `gpg.ssh.allowedSignersFile`) without loading repo config
/// or invoking helpers/filters/locks.
pub(crate) fn passive_user_config_command(workdir: &Path) -> Command {
    let mut command = Command::new("git");
    crate::apply_platform_path(&mut command);
    crate::isolate_process_group(&mut command);
    command
        .current_dir(workdir)
        .args([
            "--no-pager",
            "--no-optional-locks",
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
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "")
        .env("SSH_ASKPASS", "")
        .env("LC_ALL", "C")
        .stdin(Stdio::null());
    for key in [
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
        command.env_remove(key);
    }
    command
}
fn configure_default_network(command: &mut Command) {
    if std::env::var_os("GIT_SSH_COMMAND").is_none() && std::env::var_os("GIT_SSH").is_none() {
        // Configured core.sshCommand is checked by repository-aware caller.
        command.env(
            "GIT_SSH_COMMAND",
            if authentication::is_controlled() {
                "ssh -o ConnectTimeout=15"
            } else {
                "ssh -o BatchMode=yes -o ConnectTimeout=15"
            },
        );
    }
}
fn configure_network(command: &mut Command, repo: &GitRepository) -> Result<()> {
    authentication::configure_askpass(command, repo.normal_config("core.askPass")?.is_some())?;
    if repo.normal_config("core.sshCommand")?.is_none() {
        configure_default_network(command);
    }
    Ok(())
}

/// `value`, a Git stream a failure's summary reads, always redacted, even
/// where the report embedding it is not (`git_failure_line`).
pub(crate) fn redact_stream(value: &str) -> String {
    authentication::redact_current(value)
}

fn checked_write_output(
    command: Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Output> {
    let creates_commit = command.get_args().any(|arg| {
        matches!(
            arg.to_str(),
            Some("commit" | "merge" | "rebase" | "cherry-pick" | "revert" | "tag")
        )
    });
    let fast_forward_pull = command.get_args().any(|arg| arg == "pull")
        && command.get_args().any(|arg| arg == "--ff-only");
    let output = bounded_write_output(command, input, timeout)?;
    // Git's own streams, redacted and then as a terminal leaves them, before
    // any words of ours join them; the guidance below and the failure's type
    // (`git_failure`, so `execute` words a repository gone mid-write as gone)
    // read the raw bytes.
    let stderr = reported_redacted(&output.stderr, authentication::redact_current);
    let stdout = reported_redacted(&output.stdout, authentication::redact_current);
    if !output.status.success()
        && let Some(headline) =
            diagnostics::pull_refusal_headline(&output.stderr, &output.stdout, fast_forward_pull)
    {
        return Err(git_failure_summarized(
            &output.stderr,
            Some(headline.to_owned()),
            format!("{headline}\n\nGit stderr:\n{stderr}\n\nGit stdout:\n{stdout}"),
        ));
    }
    if !output.status.success() {
        return Err(git_failure_summarized(
            &output.stderr,
            git_failure_line(&output.stderr, &output.stdout),
            format!(
                "Git operation failed: {}{}{}",
                if stderr.trim().is_empty() {
                    stdout.trim()
                } else {
                    stderr.trim()
                },
                if stdout.trim().is_empty() || stderr.trim().is_empty() {
                    String::new()
                } else {
                    format!("\n{}", stdout.trim())
                },
                diagnostics::guidance(&output.stderr, &output.stdout, creates_commit)
                    .map_or(String::new(), |help| format!("\n\n{help}"))
            ),
        ));
    }
    Ok(output)
}

/// How often the write wait wakes to look, while it has something to look for:
/// an explicit cancellation token on a controlled operation, or the exit where
/// nothing reports it.
const WRITE_WAIT_TICK: Duration = Duration::from_millis(1);

/// The write wait's own order, judged after every wake whatever woke it: a
/// cancelled operation is cancelled even where it had completed, a failed wait
/// comes before completion, and the deadline ends only a write that is not
/// complete.
fn write_wait_step(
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

/// Drain pipes concurrently, retaining bounded output. Observe pipe completion as
/// well as child exit so hooks/SSH descendants cannot hold the UI operation open.
pub(crate) fn bounded_write_output(
    command: Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
) -> Result<Output> {
    bounded_write_output_inner(
        command,
        input,
        timeout,
        WaitSeam::new(WRITE_WAIT_TICK),
        None,
    )
}

pub(crate) fn bounded_write_output_cancellable(
    command: Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
    cancellation: &HistoryCancellation,
) -> Result<Output> {
    bounded_write_output_inner(
        command,
        input,
        timeout,
        WaitSeam::new(WRITE_WAIT_TICK),
        Some(cancellation),
    )
}

/// [`bounded_write_output`], run with `seam`'s tick and way of seeing the exit.
///
/// The calling thread blocks in one timed wait, which a pipe worker's end and
/// the reported exit end at once. Its timeout is the time left to the deadline,
/// and no more than a tick only while there is something to look for: explicit
/// cancellation on a controlled operation, or the exit where nothing reports
/// it.
#[cfg(test)]
fn bounded_write_output_with(
    command: Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
    seam: WaitSeam,
) -> Result<Output> {
    bounded_write_output_inner(command, input, timeout, seam, None)
}

fn bounded_write_output_inner(
    mut command: Command,
    input: Option<Vec<u8>>,
    timeout: Duration,
    seam: WaitSeam,
    extra_cancel: Option<&HistoryCancellation>,
) -> Result<Output> {
    let control = authentication::current_control();
    if control.as_ref().is_some_and(OperationControl::is_cancelled)
        || extra_cancel.is_some_and(HistoryCancellation::is_cancelled)
    {
        bail!("Git operation cancelled before starting. It was not retried.");
    }
    isolate_process_group(&mut command);
    if input.is_some() {
        command.stdin(Stdio::piped());
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = crate::process_io::spawn_child(&mut command)
        .context("Unable to start Git; install Git and ensure it is on PATH")?;
    // A helper can create a new session and retain our pipe descriptors. Killing
    // Git's process group then cannot close those descriptors. Nonblocking I/O
    // with readiness polling lets every owned reader/writer observe shutdown and
    // be joined promptly. Where `ChildPipes::take` fails it kills and reaps the
    // child itself; from here to the last join nothing returns early.
    let pipes = ChildPipes::take(&mut child).context("Unable to configure bounded Git pipe I/O")?;
    let (signals, mut events) = process_io::wait_events(&seam);
    let read = |part, pipe: Option<Box<dyn Read + Send>>, progress: Option<OperationControl>| {
        let mut pipe = pipe.ok_or_else(|| std::io::Error::other("its pipe is missing"))?;
        signals.start(part, move || -> std::io::Result<(Vec<u8>, bool)> {
            let mut bytes = Vec::new();
            let mut overflow = false;
            let mut chunk = [0u8; 8192];
            let mut scanner = progress
                .as_ref()
                .map(|_| authentication::ProgressScanner::default());
            loop {
                let count = pipe.read(&mut chunk)?;
                if count == 0 {
                    break;
                }
                if let (Some(control), Some(scanner)) = (&progress, &mut scanner) {
                    scanner.feed(&chunk[..count], control);
                }
                let keep = count.min(WRITE_OUTPUT_LIMIT.saturating_sub(bytes.len()));
                bytes.extend_from_slice(&chunk[..keep]);
                overflow |= keep < count;
            }
            Ok((bytes, overflow))
        })
    };
    let stdout = read(WaitPart::Output, Some(Box::new(pipes.output)), None);
    let stderr = read(
        WaitPart::Error,
        pipes
            .error
            .map(|pipe| Box::new(pipe) as Box<dyn Read + Send>),
        control.clone(),
    );
    let has_input = input.is_some();
    let stdin = input.map(|bytes| {
        let mut pipe = pipes
            .input
            .ok_or_else(|| std::io::Error::other("its pipe is missing"))?;
        signals.start(WaitPart::Input, move || -> std::io::Result<()> {
            let mut written = 0;
            while written < bytes.len() {
                let end = (written + 8192).min(bytes.len());
                match pipe.write(&bytes[written..end])? {
                    0 => return Err(std::io::ErrorKind::WriteZero.into()),
                    count => written += count,
                }
            }
            Ok(())
        })
    });
    // A reader or writer that cannot start must not leave the child running:
    // the operation fails through the same clean-up as a deadline.
    let unstarted = stdout
        .as_ref()
        .err()
        .or_else(|| stderr.as_ref().err())
        .map(|error| anyhow::anyhow!("Unable to start a Git pipe reader: {error}"))
        .or_else(|| {
            stdin
                .as_ref()
                .and_then(|writer| writer.as_ref().err())
                .map(|error| anyhow::anyhow!("Unable to start a Git pipe writer: {error}"))
        });
    let _cancel = control.as_ref().map(|token| {
        let sender = signals.cancel_sender();
        token.on_cancel(move || {
            let _ = sender.send(WaitPart::Cancelled);
        })
    });
    let mut exit = ExitWatcher::start(&child, signals, &seam);
    let start = Instant::now();
    let mut status = None;
    let result = if let Some(error) = unstarted {
        Err(error)
    } else {
        loop {
            let cancelled = control.as_ref().is_some_and(OperationControl::is_cancelled)
                || extra_cancel.is_some_and(HistoryCancellation::is_cancelled);
            let streams_ended = events.ended(WaitPart::Output)
                && events.ended(WaitPart::Error)
                && (!has_input || events.ended(WaitPart::Input));
            // A cancelled operation asks for no status, so that its kill comes
            // before the reap.
            let waited = if cancelled || status.is_some() {
                Ok(())
            } else {
                exit.try_status(&mut child, &events, streams_ended)
                    .map(|taken| status = taken)
            };
            let left = timeout.saturating_sub(start.elapsed());
            let step = write_wait_step(
                cancelled,
                waited.is_err(),
                status.is_some() && streams_ended,
                left.is_zero(),
            );
            match (step, status, waited) {
                (WaitStep::Wait, ..) => {}
                (WaitStep::Complete, Some(status), _) => break Ok(status),
                (WaitStep::Cancelled, ..) => {
                    break Err(anyhow::anyhow!(
                        "Git operation cancelled. Its result may have applied partially or remotely; inspect local state and explicitly check the remote before retrying. It was not retried."
                    ));
                }
                (WaitStep::TimedOut, ..) => {
                    break Err(anyhow::anyhow!(
                        "Git operation exceeded its {} second time limit. Its result may have applied partially or remotely; refresh and inspect before retrying. It was not retried.",
                        timeout.as_secs()
                    ));
                }
                (_, _, Err(error)) => break Err(error.into()),
                _ => break Err(anyhow::anyhow!("Missing Git exit status")),
            }
            let looking = exit.polling() || extra_cancel.is_some();
            events.next(if looking { left.min(seam.tick) } else { left });
        }
    };
    drop(_cancel);
    if result.is_err() {
        // No status was taken on the way here, whether a helper watched or the
        // wait polled, so the reap is the last thing done to the child or to
        // its group: it comes after both kills and after the helper has ended.
        pipes.control.stop();
        terminate_process_group(&child);
        let _ = child.kill();
        exit.join();
        let _ = child.wait();
    }
    // Join every started thread before propagating any error, and retain the
    // deadline/cancellation/wait error instead of the resulting stopped-pipe
    // error.
    let stdout = stdout.ok().map(JoinHandle::join);
    let stderr = stderr.ok().map(JoinHandle::join);
    let stdin = stdin
        .and_then(std::result::Result::ok)
        .map(JoinHandle::join);
    let status = result?;
    type PipeRead = std::io::Result<(Vec<u8>, bool)>;
    let joined = |reader: Option<thread::Result<PipeRead>>,
                  stopped: &'static str|
     -> Result<(Vec<u8>, bool)> {
        Ok(reader
            .context(stopped)?
            .map_err(|_| anyhow::anyhow!(stopped))??)
    };
    let stdout = joined(stdout, "Git output reader stopped")?;
    let stderr = joined(stderr, "Git error reader stopped")?;
    if let Some(stdin) = stdin {
        let _ = stdin.map_err(|_| anyhow::anyhow!("Git input writer stopped"))?;
    } // Rejected Git may close stdin early; stderr is authoritative.
    ensure!(
        !stdout.1 && !stderr.1,
        "Git output exceeded its limit. The operation may have completed; refresh and inspect before retrying."
    );
    Ok(Output {
        status,
        stdout: stdout.0,
        stderr: stderr.0,
    })
}

#[cfg(unix)]
pub(super) fn read_worktree_file(
    root: &Path,
    path: &Path,
    expected_mode: &str,
) -> Result<(String, Vec<u8>)> {
    use rustix::fs::{Mode, OFlags, open, openat, readlinkat};
    use std::os::unix::fs::PermissionsExt;
    validate_path(path)?;
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    // GitRepository::open returns the actual absolute worktree root. Traversal
    // beneath it stays descriptor-relative even if another tool renames folders.
    let mut directory =
        open(root, flags, Mode::empty()).context("Unable to safely open working copy")?;
    let components: Vec<_> = path.components().collect();
    for component in &components[..components.len() - 1] {
        directory = openat(&directory, component.as_os_str(), flags, Mode::empty())
            .context("Preview cannot follow a symbolic-link directory")?;
    }
    let name = components.last().context("Missing filename")?.as_os_str();
    // readlinkat reads the stored target, not the destination. It also handles an
    // untracked symlink whose porcelain record does not carry a mode.
    if let Ok(target) = readlinkat(&directory, name, Vec::new()) {
        return Ok(("120000".into(), target.into_bytes()));
    }
    ensure!(
        expected_mode != "120000",
        "Symbolic link changed; refresh the working copy"
    );
    let fd = openat(
        &directory,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .context("Unable to read working file safely; refresh if it changed")?;
    let mut file = std::fs::File::from(fd);
    let metadata = file.metadata()?;
    ensure!(
        metadata.is_file(),
        "Preview is available only for regular files or stored symlinks"
    );
    ensure!(
        metadata.len() <= MAX_BLOB_BYTES as u64,
        "Working file exceeds the {} MiB preview limit",
        MAX_BLOB_BYTES / 1024 / 1024
    );
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    (&mut file)
        .take(MAX_BLOB_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    ensure!(
        bytes.len() <= MAX_BLOB_BYTES,
        "Working file grew beyond the preview limit"
    );
    Ok((
        if metadata.permissions().mode() & 0o111 != 0 {
            "100755"
        } else {
            "100644"
        }
        .into(),
        bytes,
    ))
}
#[cfg(not(unix))]
pub(super) fn read_worktree_file(
    _root: &Path,
    _path: &Path,
    _expected_mode: &str,
) -> Result<(String, Vec<u8>)> {
    bail!("Safe working-copy preview is currently supported on macOS and Linux")
}

fn collect_partial_edits(diff: &TextDiff<'_, '_, str>) -> (Vec<PartialEdit>, usize) {
    let mut next_id = 0;
    let edits = diff
        .iter_all_changes()
        .map(|change| {
            let kind = match change.tag() {
                similar::ChangeTag::Equal => PartialLineKind::Context,
                similar::ChangeTag::Insert => PartialLineKind::Addition,
                similar::ChangeTag::Delete => PartialLineKind::Deletion,
            };
            let change_id = (kind != PartialLineKind::Context).then(|| {
                let id = next_id;
                next_id += 1;
                id
            });
            PartialEdit {
                kind,
                old_index: change.old_index(),
                new_index: change.new_index(),
                change_id,
            }
        })
        .collect();
    (edits, next_id)
}

fn preview_bytes(file: &FileChange, old: &[u8], new: &[u8]) -> TextPreview {
    preview_bytes_with_edits(file, old, new, false).0
}

fn preview_bytes_with_edits(
    file: &FileChange,
    old: &[u8],
    new: &[u8],
    collect_edits: bool,
) -> (TextPreview, Option<(Vec<PartialEdit>, usize)>) {
    preview_bytes_with_edits_algo(file, old, new, collect_edits, DiffAlgorithm::Patience)
}

fn preview_bytes_with_edits_algo(
    file: &FileChange,
    old: &[u8],
    new: &[u8],
    collect_edits: bool,
    algorithm: DiffAlgorithm,
) -> (TextPreview, Option<(Vec<PartialEdit>, usize)>) {
    if file.is_submodule()
        && (file.old_path.is_none() || file.old_mode == "160000")
        && (file.new_path.is_none() || file.new_mode == "160000")
    {
        return (
            TextPreview::Submodule {
                old_oid: file.old_oid.clone(),
                new_oid: file.new_oid.clone(),
            },
            None,
        );
    }
    if old.len() > MAX_DIFF_BYTES
        || new.len() > MAX_DIFF_BYTES
        || old.iter().filter(|b| **b == b'\n').count() > MAX_DIFF_LINES
        || new.iter().filter(|b| **b == b'\n').count() > MAX_DIFF_LINES
    {
        return (
            TextPreview::TooLarge {
                old_bytes: old.len(),
                new_bytes: new.len(),
            },
            None,
        );
    }
    let (Ok(old_text), Ok(new_text)) = (std::str::from_utf8(old), std::str::from_utf8(new)) else {
        return (TextPreview::Binary, None);
    };
    if old.contains(&0) || new.contains(&0) {
        return (TextPreview::Binary, None);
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
    let edits = collect_edits.then(|| collect_partial_edits(&diff));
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
    (TextPreview::Patch(patch), edits)
}

fn push_rewrite_rule(groups: &mut Vec<(String, Vec<String>)>, base: String, prefix: String) {
    if let Some((_, prefixes)) = groups.iter_mut().find(|(existing, _)| *existing == base) {
        prefixes.push(prefix);
    } else {
        groups.push((base, vec![prefix]));
    }
}

fn rewrite_url(raw: &str, groups: &[(String, Vec<String>)]) -> Option<String> {
    let mut best: Option<(&str, &str)> = None;
    for (base, prefixes) in groups {
        for prefix in prefixes {
            if raw.starts_with(prefix.as_str())
                && best.is_none_or(|(best_prefix, _)| prefix.len() > best_prefix.len())
            {
                best = Some((prefix.as_str(), base.as_str()));
            }
        }
    }
    best.map(|(prefix, base)| format!("{base}{}", &raw[prefix.len()..]))
}

fn parse_remotes_config(stdout: &[u8]) -> Result<Vec<Remote>> {
    #[derive(Default)]
    struct RawRemote {
        url: Option<String>,
        push_url: Option<String>,
    }

    let mut by_name: std::collections::BTreeMap<String, RawRemote> =
        std::collections::BTreeMap::new();
    let mut instead_of: Vec<(String, Vec<String>)> = Vec::new();
    let mut push_instead_of: Vec<(String, Vec<String>)> = Vec::new();

    for record in stdout.split(|byte| *byte == 0) {
        if record.is_empty() {
            continue;
        }
        let Some(split) = record.iter().position(|byte| *byte == b'\n') else {
            continue;
        };
        let key = &record[..split];
        let value = &record[split + 1..];
        if let Some(rest) = key.strip_prefix(b"remote.") {
            let Some(dot) = rest.iter().rposition(|byte| *byte == b'.') else {
                continue;
            };
            if dot == 0 {
                continue;
            }
            let name = text(&rest[..dot]);
            let field = &rest[dot + 1..];
            let val = text(value);
            let entry = by_name.entry(name).or_default();
            match field {
                b"url" => {
                    if val.is_empty() {
                        entry.url = None;
                    } else if entry.url.is_none() {
                        entry.url = Some(val);
                    }
                }
                b"pushurl" => {
                    if val.is_empty() {
                        entry.push_url = None;
                    } else if entry.push_url.is_none() {
                        entry.push_url = Some(val);
                    }
                }
                _ => {}
            }
        } else if let Some(rest) = key.strip_prefix(b"url.") {
            let Some(dot) = rest.iter().rposition(|byte| *byte == b'.') else {
                continue;
            };
            if dot == 0 {
                continue;
            }
            let base = text(&rest[..dot]);
            let field = &rest[dot + 1..];
            let prefix = text(value);
            match field {
                b"insteadof" => push_rewrite_rule(&mut instead_of, base, prefix),
                b"pushinsteadof" => push_rewrite_rule(&mut push_instead_of, base, prefix),
                _ => {}
            }
        }
    }

    let mut remotes = Vec::with_capacity(by_name.len());
    for (name, entry) in by_name {
        let Some(raw_url) = entry.url else {
            continue;
        };
        validate_remote_name(&name)?;
        let url = rewrite_url(&raw_url, &instead_of).unwrap_or_else(|| raw_url.clone());
        let push_url = match entry.push_url {
            Some(raw_push) => rewrite_url(&raw_push, &instead_of).unwrap_or(raw_push),
            None => rewrite_url(&raw_url, &push_instead_of).unwrap_or_else(|| url.clone()),
        };
        remotes.push(Remote {
            name,
            url,
            push_url,
        });
    }
    Ok(remotes)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Git's output reads as a terminal leaves it: progress overwritten by
    /// the outcome, `\r\n` line ends, a trailing carriage return, lines left
    /// blank, and text around the returns in other scripts; output without a
    /// carriage return is unchanged, blank lines and all.
    #[test]
    fn write_output_reads_as_a_terminal_leaves_it() {
        for (output, shown) in [
            (
                "Rebasing (1/3)\rRebasing (2/3)\rRebasing (3/3)\rSuccessfully rebased and updated refs/heads/main.\n",
                "Successfully rebased and updated refs/heads/main.\n",
            ),
            ("Updated 2 paths\r\nDone.\r\n", "Updated 2 paths\nDone.\n"),
            ("Rebasing (3/3)\r", "Rebasing (3/3)"),
            ("Counting 1\rCounting 2\r\r", "Counting 2"),
            ("first\n\r\n  \rlast", "first\nlast"),
            ("\n \r\nRebasing (1/1)\rDone.\n", "Done.\n"),
            ("Étape 1/2\r🐢 fini ✓\r\nΩ", "🐢 fini ✓\nΩ"),
            ("no return\n\n  spaced \n", "no return\n\n  spaced \n"),
            ("", ""),
        ] {
            assert_eq!(as_terminal_leaves(output), shown, "{output:?}");
        }
        assert!(matches!(
            as_terminal_leaves("unchanged\n"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    /// A rebase run as a write reports its outcome line alone, where Git
    /// wrote each step's progress before it on the same line.
    #[test]
    fn a_rebase_reports_its_outcome_without_its_progress() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("work");
        let repo = GitRepository::init(&root, "main").unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args([
                    "-c",
                    "user.name=Fixture",
                    "-c",
                    "user.email=f@example.invalid",
                ])
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'")
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
            output
        };
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "f@example.invalid"]);
        git(&["commit", "-q", "--allow-empty", "-m", "base"]);
        git(&["branch", "side"]);
        for step in ["one", "two", "three"] {
            std::fs::write(root.join(step), step).unwrap();
            git(&["add", step]);
            git(&["commit", "-q", "-m", step]);
        }
        git(&["switch", "-q", "side"]);
        std::fs::write(root.join("side"), "side").unwrap();
        git(&["add", "side"]);
        git(&["commit", "-q", "-m", "side"]);
        git(&["switch", "-q", "main"]);
        let plan = repo.integration_plan("side").unwrap();
        let outcome = repo
            .execute(&WriteCommand::Integration(IntegrationCommand::Rebase {
                plan,
            }))
            .unwrap();
        assert_eq!(
            outcome.message,
            "Successfully rebased and updated refs/heads/main."
        );
        let log = git(&["log", "--format=%s", "main"]);
        assert_eq!(
            String::from_utf8_lossy(&log.stdout),
            "three\ntwo\none\nside\nbase\n",
            "the three commits were replayed onto side"
        );
    }

    /// A write that fails reports Git's own output as a terminal leaves it,
    /// after our words: a pre-commit hook writes two steps' progress, each
    /// ended by a carriage return, then its error on the same line, and the
    /// failure reads "Git operation failed: error: …" with no step before
    /// the error. Applied to the composed text instead, the rule would keep
    /// only the error and lose our words before it.
    #[cfg(unix)]
    #[test]
    fn a_failing_write_reports_its_error_without_its_progress() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("work");
        let repo = GitRepository::init(&root, "main").unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'")
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
        };
        let hooks = temp.path().join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        let hook = hooks.join("pre-commit");
        std::fs::write(
            &hook,
            "#!/bin/sh\nprintf 'Checking (1/2)\\rChecking (2/2)\\rerror: notes.txt is not formatted\\n' >&2\nexit 1\n",
        )
        .unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        // The repository's own settings, over whatever the caller's global
        // configuration says.
        git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
        git(&["config", "commit.gpgSign", "false"]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "f@example.invalid"]);
        std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
        git(&["add", "notes.txt"]);

        let error = repo
            .execute(&WriteCommand::Commit {
                message: "notes".into(),
            })
            .expect_err("the hook refuses the commit");
        let report = format!("{error:#}");
        assert_eq!(
            report.lines().next(),
            Some("Git operation failed: error: notes.txt is not formatted"),
            "{report:?}"
        );
        assert!(
            !report.contains("Checking") && !report.contains('\r'),
            "no progress before the error: {report:?}"
        );
        assert!(!repo.has_head().unwrap(), "nothing was committed");
    }

    /// A failed write's report as core writes it, from Git's own streams, and
    /// the line typed onto it for the banner. Core's words open the report's
    /// first line, so no line of Git's first output ever starts one, and a
    /// reading of the report found only the second marker: `git fetch nope`
    /// lost "'nope' does not appear to be a git repository". A diverged Pull
    /// keeps core's own headline; a report with no marker carries no summary
    /// and the app shows its first line; a credential URL stays redacted.
    #[cfg(unix)]
    #[test]
    fn a_failed_writes_summary_is_the_line_that_says_what_went_wrong() {
        const NO_REPOSITORY: &str = "fatal: 'nope' does not appear to be a git repository\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\nand the repository exists.\n";
        let credential_url = "fatal: unable to access 'https://oauth2:s3cr3t-t0k3n@git.example.invalid/org/repo.git/': The requested URL returned error: 403\n";
        type Case<'a> = (&'a str, &'a str, &'a str, &'a [&'a str], Option<&'a str>);
        let cases: &[Case] = &[
            (
                "git fetch nope",
                NO_REPOSITORY,
                "",
                &[],
                Some("fatal: 'nope' does not appear to be a git repository"),
            ),
            (
                "a push of a missing ref, error: then error:",
                "error: src refspec nope does not match any\nerror: failed to push some refs to 'origin'\n",
                "",
                &[],
                Some("error: src refspec nope does not match any"),
            ),
            (
                "a dirty pull --rebase",
                "error: cannot pull with rebase: You have unstaged changes.\nerror: Please commit or stash them.\n",
                "",
                &[],
                Some("error: cannot pull with rebase: You have unstaged changes."),
            ),
            (
                "SSH Permission denied then fatal:",
                "git@host.example.invalid: Permission denied (publickey).\nfatal: Could not read from remote repository.\n\nPlease make sure you have the correct access rights\n",
                "",
                &[],
                Some("fatal: Could not read from remote repository."),
            ),
            (
                "an RPC failed line",
                "error: RPC failed; HTTP 500 curl 22 The requested URL returned error: 500\nsend-pack: unexpected disconnect while reading sideband packet\nfatal: the remote end hung up unexpectedly\n",
                "",
                &[],
                Some("error: RPC failed; HTTP 500 curl 22 The requested URL returned error: 500"),
            ),
            (
                "hints before the marker",
                "hint: Updates were rejected\nhint: pull first\nfatal: the remote hung up\n",
                "",
                &[],
                Some("fatal: the remote hung up"),
            ),
            (
                "the marker in stdout alone",
                "",
                "Merge progress\nerror: only stdout says so\n",
                &[],
                Some("error: only stdout says so"),
            ),
            (
                "stderr before stdout",
                "fatal: stderr says so\n",
                "error: stdout says so\n",
                &[],
                Some("fatal: stderr says so"),
            ),
            (
                "the diverged pull's headline",
                "hint: Diverging branches cannot be fast-forwarded.\nfatal: Not possible to fast-forward, aborting.\n",
                "",
                &["pull", "--ff-only"],
                Some("Branches have diverged; choose Merge or Rebase to continue."),
            ),
            ("no marker", "some hook refused\nmore\n", "", &[], None),
            (
                "a credential URL stays redacted",
                credential_url,
                "",
                &[],
                Some(
                    "fatal: unable to access 'https://[redacted]@git.example.invalid/org/repo.git/': The requested URL returned error: 403",
                ),
            ),
        ];
        for (case, stderr, stdout, words, expected) in cases {
            let mut command = Command::new("sh");
            command
                .args(["-c", "printf %s \"$0\" >&2; printf %s \"$1\"; exit 1"])
                .arg(stderr)
                .arg(stdout)
                .args(*words);
            let error = checked_write_output(command, None, WRITE_TIMEOUT)
                .expect_err("the fake command fails");
            let report = format!("{error:#}");
            assert_eq!(
                failure_summary(&error).as_deref(),
                *expected,
                "{case}: {report}"
            );
            assert!(!report.contains("s3cr3t-t0k3n"), "{case}: {report}");
            if let Some(line) = expected {
                assert!(!line.contains("s3cr3t-t0k3n"), "{case}: {line}");
                assert!(
                    !report.contains("oauth2") && !line.contains("oauth2"),
                    "{case}: {report}"
                );
            }
        }
        // Words of ours around a typed failure lead its line, as they lead
        // its report.
        let contexted = checked_write_output(
            {
                let mut command = Command::new("sh");
                command.args(["-c", "printf 'fatal: disk full\n' >&2; exit 1"]);
                command
            },
            None,
            WRITE_TIMEOUT,
        )
        .expect_err("the fake command fails")
        .context("The resolution may be saved but not staged; refresh and inspect before retrying");
        assert_eq!(
            failure_summary(&contexted).as_deref(),
            Some(
                "The resolution may be saved but not staged; refresh and inspect before retrying: fatal: disk full"
            )
        );
    }

    /// A failure that redacts Git's output redacts each stream before it is
    /// read as a terminal leaves it: a pre-commit hook that writes a
    /// credential marker, a carriage return and then its secret fails with
    /// the secret redacted, where reading it so first left "Git operation
    /// failed: SECRET1", the secret alone, which no marker names. Every
    /// failure that redacts reads Git's streams the same way
    /// (`reported_redacted`), with the redaction it uses: the interactive
    /// rebase's stop and Git LFS's tooling checks too.
    #[cfg(unix)]
    #[test]
    fn a_failing_write_never_shows_a_secret_after_a_carriage_return() {
        use std::os::unix::fs::PermissionsExt;
        let cases = [
            (
                b"password=\rSECRET1\n".as_slice(),
                "SECRET1",
                "Git operation failed: password=[redacted]",
            ),
            (
                b"Authorization: Bearer \rSECRET2\n",
                "SECRET2",
                "Git operation failed: Authorization:[redacted]",
            ),
        ];
        for (written, secret, first) in cases {
            for redact in [
                authentication::redact_current as fn(&str) -> String,
                redact_diagnostic,
            ] {
                let shown = reported_redacted(written, redact);
                assert!(!shown.contains(secret), "{shown:?}");
                assert!(shown.ends_with("[redacted]"), "{shown:?}");
            }

            let temp = tempfile::TempDir::new().unwrap();
            let root = temp.path().join("work");
            let repo = GitRepository::init(&root, "main").unwrap();
            let git = |args: &[&str]| {
                let output = Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(args)
                    .env("GIT_CONFIG_NOSYSTEM", "1")
                    .env("GIT_CONFIG_GLOBAL", "/dev/null")
                    .env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'")
                    .output()
                    .unwrap();
                assert!(output.status.success(), "git {args:?}: {output:?}");
            };
            let hooks = temp.path().join("hooks");
            std::fs::create_dir(&hooks).unwrap();
            let bytes = temp.path().join("written");
            std::fs::write(&bytes, written).unwrap();
            let hook = hooks.join("pre-commit");
            std::fs::write(
                &hook,
                format!("#!/bin/sh\ncat '{}' >&2\nexit 1\n", bytes.display()),
            )
            .unwrap();
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
            git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
            git(&["config", "commit.gpgSign", "false"]);
            git(&["config", "user.name", "Fixture"]);
            git(&["config", "user.email", "f@example.invalid"]);
            std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
            git(&["add", "notes.txt"]);

            let error = repo
                .execute(&WriteCommand::Commit {
                    message: "notes".into(),
                })
                .expect_err("the hook refuses the commit");
            let report = format!("{error:#}");
            assert!(!report.contains(secret), "{report:?}");
            assert_eq!(report.lines().next(), Some(first), "{report:?}");
            assert!(!repo.has_head().unwrap(), "nothing was committed");
        }
    }

    /// A write whose `.git` goes away while it runs, its Git saying so where
    /// the path it names holds a carriage return: here a pre-commit hook
    /// that writes a credential marker, a return and its secret, then Git's
    /// words, and removes the `.git`. The failure carries the type Git's raw
    /// words decide, so `execute` words it as the repository gone
    /// (`word_gone`), its own message as it was, redacted and then read as
    /// a terminal leaves it, with no secret. Told apart by that message,
    /// which keeps none of "not a git repository", the write said only "Git
    /// operation failed: …".
    #[cfg(unix)]
    #[test]
    fn a_write_finding_no_repository_is_worded_gone_whatever_its_message_keeps() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("work");
        let repo = GitRepository::init(&root, "main").unwrap();
        let git = |args: &[&str]| {
            let output = Command::new("git")
                .arg("-C")
                .arg(&root)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'")
                .output()
                .unwrap();
            assert!(output.status.success(), "git {args:?}: {output:?}");
        };
        let hooks = temp.path().join("hooks");
        std::fs::create_dir(&hooks).unwrap();
        let written = temp.path().join("written");
        std::fs::write(
            &written,
            b"password=\rSECRET1\nfatal: not a git repository: /a\rb/.git/worktrees/x\n",
        )
        .unwrap();
        let hook = hooks.join("pre-commit");
        std::fs::write(
            &hook,
            format!(
                "#!/bin/sh\ncat '{}' >&2\nrm -rf '{}'\nexit 1\n",
                written.display(),
                root.join(".git").display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).unwrap();
        git(&["config", "core.hooksPath", hooks.to_str().unwrap()]);
        git(&["config", "commit.gpgSign", "false"]);
        git(&["config", "user.name", "Fixture"]);
        git(&["config", "user.email", "f@example.invalid"]);
        std::fs::write(root.join("notes.txt"), "notes\n").unwrap();
        git(&["add", "notes.txt"]);

        let error = repo
            .execute(&WriteCommand::Commit {
                message: "notes".into(),
            })
            .expect_err("the hook refuses the commit");
        assert!(!root.join(".git").exists(), "the hook removed the `.git`");
        // The write's own message, as before the type: redacted, then as a
        // terminal leaves it.
        let failed = "Git operation failed: password=[redacted]\nb/.git/worktrees/x\n\nReview Git's output and the current repository state. For a commit, check the configured hooks, identity and signing program. GitTurtle preserves that configuration and does not bypass failures or retry automatically.";
        assert_eq!(error.root_cause().to_string(), failed);
        assert!(
            matches!(
                CoreError::from_anyhow(&error),
                Some(CoreError::NotARepository { .. })
            ),
            "{error:#}"
        );
        assert!(finds_no_repository(&error), "{error:#}");
        assert_eq!(
            format!("{error:#}"),
            format!(
                "The repository at {} is gone: Git finds no repository there: {failed}",
                repo.path().display()
            )
        );
        assert!(!format!("{error:#}").contains("SECRET1"), "{error:#}");
    }

    #[test]
    fn push_passes_set_upstream_only_for_a_branch_without_one() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("work");
        GitRepository::init(&root, "main").unwrap();
        let git = |args: &[&str]| {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&root)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        let flagged = |set: bool| {
            push_arguments("lan", "main", "main", set)
                .iter()
                .filter(|arg| *arg == "--set-upstream")
                .count()
        };
        // A branch.remote alone is not an upstream for Git either.
        git(&["config", "branch.main.remote", "origin"]);
        let set = !branch_upstream_configured(GitTarget::unconfined(&root), "main").unwrap();
        assert!(set);
        assert_eq!(flagged(set), 1);
        git(&["config", "branch.main.merge", "refs/heads/main"]);
        let set = !branch_upstream_configured(GitTarget::unconfined(&root), "main").unwrap();
        assert!(!set);
        assert_eq!(flagged(set), 0);
        let args = push_arguments("lan", "main", "trunk", set);
        assert_eq!(
            args[args.len() - 3..],
            ["--", "lan", "refs/heads/main:refs/heads/trunk"]
        );
        assert!(!branch_upstream_configured(GitTarget::unconfined(&root), "other").unwrap());
    }
    #[test]
    fn mutation_deadline_includes_pipe_holding_hook_descendant_after_parent_exit() {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 10 & exit 0"]);
        let start = Instant::now();
        let error = bounded_write_output(command, None, Duration::from_millis(35)).unwrap_err();
        assert!(error.to_string().contains("may have applied"));
        assert!(start.elapsed() < Duration::from_secs(2));
    }

    /// A write whose operation is already cancelled starts no process: this
    /// program does not exist, and starting it would fail in other words.
    #[test]
    fn a_cancelled_operation_starts_no_process() {
        let control = OperationControl::default();
        let inside = control.clone();
        let error = run_controlled(control, || {
            inside.cancel();
            bounded_write_output(
                Command::new("/nonexistent/gitturtle-fixture"),
                None,
                WRITE_TIMEOUT,
            )
        })
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Git operation cancelled before starting. It was not retried."
        );
    }

    /// The control shows a transfer's progress while its write still runs:
    /// this one ends only once the test has read it.
    #[cfg(unix)]
    #[test]
    fn a_running_write_s_progress_reaches_its_control() {
        let temp = tempfile::tempdir().unwrap();
        let release = temp.path().join("release");
        let control = OperationControl::default();
        let worker = {
            let control = control.clone();
            let mut command = crate::process_io::fixtures::shell(
                "printf 'Receiving objects:  42%% (42/100)\\r' >&2; while [ ! -e \"$1\" ]; do sleep 0.01; done",
            );
            command.arg(&release);
            thread::spawn(move || {
                run_controlled(control, || {
                    bounded_write_output(command, None, WRITE_TIMEOUT)
                })
            })
        };
        let started = Instant::now();
        while control.progress().is_none() && started.elapsed() < Duration::from_secs(3) {
            thread::sleep(Duration::from_millis(2));
        }
        let progress = control.progress();
        // Released whatever was read, so a write that showed nothing ends too.
        std::fs::write(&release, "").unwrap();
        let output = worker.join().unwrap().unwrap();
        assert_eq!(
            progress.as_deref(),
            Some("Receiving objects:  42% (42/100)")
        );
        assert!(output.status.success());
    }

    /// A write leaves no child behind to wait for, whether it succeeded, ran
    /// out of time or was cancelled; and a child that closes both streams and
    /// lingers is not complete: its write ends at the deadline, in the words
    /// a sub-second limit has.
    #[cfg(unix)]
    #[test]
    fn a_write_leaves_no_child_to_wait_for() {
        use crate::process_io::fixtures::{shell, still_a_child, written_line};
        let output = bounded_write_output(shell("echo $$"), None, WRITE_TIMEOUT).unwrap();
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
        let error = bounded_write_output(command, None, Duration::from_millis(300)).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Git operation exceeded its 0 second time limit. Its result may have applied partially or remotely; refresh and inspect before retrying. It was not retried."
        );
        assert!(started.elapsed() >= Duration::from_millis(300));
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!still_a_child(&written_line(&pid)));

        let (pid, command) = lingering("cancel");
        let control = OperationControl::default();
        let worker = {
            let control = control.clone();
            thread::spawn(move || {
                run_controlled(control, || {
                    bounded_write_output(command, None, WRITE_TIMEOUT)
                })
            })
        };
        let child = written_line(&pid);
        let started = Instant::now();
        control.cancel();
        let error = worker.join().unwrap().unwrap_err();
        assert_eq!(
            error.to_string(),
            "Git operation cancelled. Its result may have applied partially or remotely; inspect local state and explicitly check the remote before retrying. It was not retried."
        );
        assert!(started.elapsed() < Duration::from_secs(2));
        assert!(!still_a_child(&child));
    }

    /// A deadline and a cancel kill the child's whole group, not the child
    /// alone: the descendant never gets to leave its marker.
    #[cfg(unix)]
    #[test]
    fn a_write_deadline_and_a_cancel_kill_the_child_s_descendants() {
        let temp = tempfile::tempdir().unwrap();
        let with_descendant = |name: &str| {
            let marker = temp.path().join(name);
            let mut command =
                crate::process_io::fixtures::shell("(sleep 0.3; touch \"$1\") & wait");
            command.arg(&marker);
            (marker, command)
        };
        let (after_deadline, command) = with_descendant("deadline");
        let error = bounded_write_output(command, None, Duration::from_millis(30)).unwrap_err();
        assert!(error.to_string().contains("time limit"), "{error}");

        let (after_cancel, command) = with_descendant("cancel");
        let control = OperationControl::default();
        let trigger = {
            let control = control.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(30));
                control.cancel();
            })
        };
        let error = run_controlled(control, || {
            bounded_write_output(command, None, WRITE_TIMEOUT)
        })
        .unwrap_err();
        trigger.join().unwrap();
        assert!(error.to_string().contains("cancelled"), "{error}");

        thread::sleep(Duration::from_millis(350));
        assert!(!after_deadline.exists());
        assert!(!after_cancel.exists());
    }

    /// A write is not complete while its input is unwritten: a helper in
    /// another session that holds the input pipe without reading it keeps the
    /// write waiting to its deadline, and the blocked writer is stopped then.
    #[cfg(unix)]
    #[test]
    fn a_write_deadline_covers_a_detached_holder_of_its_input() {
        let (fixture, command) = crate::process_io::fixtures::DetachedPipeHolder::command(true);
        let started = Instant::now();
        let error = bounded_write_output(
            command,
            Some(vec![b'x'; 1024 * 1024]),
            Duration::from_millis(300),
        )
        .unwrap_err();
        fixture.wait_ready();
        assert!(
            error
                .to_string()
                .contains("exceeded its 0 second time limit"),
            "{error}"
        );
        assert!(started.elapsed() < Duration::from_secs(2));
    }

    /// Input larger than a pipe holds reaches a reader that starts late,
    /// every byte of it in order. A pipe holds sixteen pages, 64 KiB to
    /// 1 MiB by the host's page size, so the writer here has to wait.
    #[cfg(unix)]
    #[test]
    fn a_large_write_input_reaches_a_slow_reader_whole() {
        let input: Vec<u8> = (0..2 * 1024 * 1024u32)
            .map(|index| (index % 251) as u8)
            .collect();
        let command = crate::process_io::fixtures::shell("sleep 0.2; cat");
        let output = bounded_write_output(command, Some(input.clone()), WRITE_TIMEOUT).unwrap();
        assert!(output.status.success());
        assert!(output.stderr.is_empty());
        assert_eq!(output.stdout.len(), input.len());
        assert!(output.stdout == input, "input arrived reordered or changed");
    }

    #[cfg(unix)]
    #[test]
    fn status_and_write_input_preserve_non_utf8_paths_even_on_utf8_only_filesystems() {
        let state = parse_status(b"? non-\xff\npath\0").unwrap();
        assert_eq!(
            state.entries[0].path.as_os_str().as_encoded_bytes(),
            b"non-\xff\npath"
        );
        assert_eq!(
            path_input(&state.entries[0].paths()).unwrap(),
            b"non-\xff\npath\0"
        );
    }
    #[test]
    fn literal_path_validation_preserves_weird_bytes_but_rejects_escaping_paths() {
        assert!(path_input(&[PathBuf::from("-odd[abc]\nfile")]).is_ok());
        for path in ["../escape", "/absolute", "", "a/../b"] {
            assert!(path_input(&[PathBuf::from(path)]).is_err());
        }
    }

    /// The order of the write wait, matching the passive wait's table:
    /// cancelled, a failed wait, complete, and past the deadline.
    #[test]
    fn the_write_wait_judges_a_cancel_then_its_failure_then_completion_then_the_deadline() {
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
                write_wait_step(cancelled, wait_failed, complete, timed_out),
                step,
                "cancelled {cancelled}, wait failed {wait_failed}, complete {complete}, past the deadline {timed_out}"
            );
        }
    }

    #[cfg(unix)]
    fn write_seam(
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

    /// An uncontrolled write with no polling wakes only on its events: with
    /// both its tick and its deadline at ten seconds it still completes as its
    /// child, streams, and optional stdin finish.
    #[cfg(unix)]
    #[test]
    fn a_write_ends_with_its_child_and_streams_at_no_tick() {
        use crate::process_io::fixtures::shell;
        let long = Duration::from_secs(10);
        for (script, input, shown, code) in [
            ("printf done; exit 3", None, "done", 3),
            ("printf early; exec >&- 2>&-; sleep 0.2", None, "early", 0),
            (
                "(sleep 0.2; printf late) & printf first",
                None,
                "firstlate",
                0,
            ),
            ("cat", Some(b"piped-input".to_vec()), "piped-input", 0),
            ("cat", Some(Vec::new()), "", 0),
            ("exit 0", Some(vec![b'x'; 2 * 1024 * 1024]), "", 0),
        ] {
            let (seam, owned) = write_seam(long, process_io::ExitWatch::Readiness, None);
            let started = Instant::now();
            let output = bounded_write_output_with(shell(script), input, long, seam).unwrap();
            let elapsed = started.elapsed();
            assert!(elapsed < Duration::from_secs(2), "{script}: {elapsed:?}");
            assert_eq!(output.status.code(), Some(code), "{script}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), shown, "{script}");
            assert_eq!(Arc::strong_count(&owned), 1, "{script}");
        }
    }

    /// A false exit report, polling mode, or an exit helper that cannot start
    /// falls back to polling for the child's status and still returns its code.
    #[cfg(unix)]
    #[test]
    fn a_write_false_exit_report_leaves_the_wait_polling_for_the_status() {
        use crate::process_io::{ExitWatch, Fault, fixtures::shell};
        for (exit, fault) in [
            (ExitWatch::ReportsEarly, None),
            (ExitWatch::Poll, None),
            (
                ExitWatch::Readiness,
                Some(Fault::CannotStart(WaitPart::Exit)),
            ),
        ] {
            let (seam, owned) = write_seam(WRITE_WAIT_TICK, exit, fault);
            let started = Instant::now();
            let command = shell("printf kept; exec >&- 2>&-; sleep 0.2; exit 3");
            let output = bounded_write_output_with(command, None, WRITE_TIMEOUT, seam).unwrap();
            let elapsed = started.elapsed();
            assert!(elapsed < Duration::from_secs(2), "{exit:?}: {elapsed:?}");
            assert_eq!(output.status.code(), Some(3), "{exit:?}");
            assert_eq!(String::from_utf8_lossy(&output.stdout), "kept", "{exit:?}");
            assert_eq!(Arc::strong_count(&owned), 1, "{exit:?}");
        }
    }

    /// A stopped child never blocks the write wait: the wait runs to its
    /// deadline, kills and reaps the child, and joins every owned thread.
    #[cfg(unix)]
    #[test]
    fn a_write_report_for_a_stopped_child_leaves_the_wait_to_its_deadline() {
        use crate::process_io::fixtures::{shell, still_a_child, written_line};
        use rustix::process::{Pid, Signal, kill_process};
        for exit in [
            process_io::ExitWatch::ReportsEarly,
            process_io::ExitWatch::Readiness,
        ] {
            let temp = tempfile::tempdir().unwrap();
            let pid = temp.path().join("pid");
            let mut command = shell("echo $$ > \"$1\"; exec >&- 2>&-; kill -STOP $$; sleep 10");
            command.arg(&pid);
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
            let (seam, owned) = write_seam(WRITE_WAIT_TICK, exit, None);
            let started = Instant::now();
            let result = bounded_write_output_with(command, None, Duration::from_millis(400), seam);
            let elapsed = started.elapsed();
            drop(returned);
            release.join().unwrap();
            assert_eq!(
                result.unwrap_err().to_string(),
                "Git operation exceeded its 0 second time limit. Its result may have applied partially or remotely; refresh and inspect before retrying. It was not retried.",
                "{exit:?}"
            );
            assert!(elapsed < Duration::from_secs(2), "{exit:?}: {elapsed:?}");
            assert!(!still_a_child(&written_line(&pid)), "{exit:?}");
            assert_eq!(Arc::strong_count(&owned), 1, "{exit:?}");
        }
    }

    /// The write wait keeps an exited child unreaped until every required
    /// stream has ended, across readiness, poll, and helper-start failure.
    #[cfg(unix)]
    #[test]
    fn a_write_reaps_its_exited_child_only_once_it_is_complete() {
        use crate::process_io::{
            ExitWatch, Fault,
            fixtures::{ChildState, child_state, shell, written_line},
        };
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
            let (seam, _) = write_seam(WRITE_WAIT_TICK, exit, fault);
            let worker = thread::spawn(move || {
                bounded_write_output_with(command, None, WRITE_TIMEOUT, seam)
            });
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
        assert_eq!(
            seen,
            modes.map(|(exit, fault)| (exit, fault, ChildState::Exited, ChildState::Reaped))
        );
    }

    /// An exited child stays unreaped until the deadline's group kill finishes,
    /// so descendants outliving the child are terminated before reap.
    #[cfg(unix)]
    #[test]
    fn a_write_deadline_kills_the_descendants_of_a_child_that_has_exited() {
        use crate::process_io::fixtures::{ChildState, child_state, shell, written_line};
        let temp = tempfile::tempdir().unwrap();
        let (pid, marker) = (temp.path().join("pid"), temp.path().join("marker"));
        let mut command = shell("echo $$ > \"$1\"; (sleep 0.4; touch \"$2\") & exit 0");
        command.arg(&pid).arg(&marker);
        let error = bounded_write_output(command, None, Duration::from_millis(150)).unwrap_err();
        assert!(error.to_string().contains("time limit"), "{error}");
        assert_eq!(child_state(&written_line(&pid)), ChildState::Reaped);
        thread::sleep(Duration::from_millis(450));
        assert!(!marker.exists());
    }

    /// Every owned thread has ended before `bounded_write_output_with` returns,
    /// after deadlines with detached output or input holders and after cancel.
    #[cfg(unix)]
    #[test]
    fn a_write_has_ended_every_thread_it_started_when_it_returns() {
        use crate::process_io::fixtures::{DetachedPipeHolder, shell};
        for input_held in [false, true] {
            let (fixture, command) = DetachedPipeHolder::command(input_held);
            let (waited, owned) =
                write_seam(WRITE_WAIT_TICK, process_io::ExitWatch::Readiness, None);
            let error = bounded_write_output_with(
                command,
                input_held.then(|| vec![b'x'; 1024 * 1024]),
                Duration::from_millis(300),
                waited,
            )
            .unwrap_err();
            let held = Arc::strong_count(&owned);
            fixture.wait_ready();
            assert!(error.to_string().contains("time limit"), "{error}");
            assert_eq!(held, 1, "input_held={input_held}");
        }

        let (waited, owned) = write_seam(WRITE_WAIT_TICK, process_io::ExitWatch::Readiness, None);
        let control = OperationControl::default();
        let trigger = {
            let control = control.clone();
            thread::spawn(move || {
                thread::sleep(Duration::from_millis(30));
                control.cancel();
            })
        };
        let started = Instant::now();
        let error = run_controlled(control, || {
            bounded_write_output_with(shell("sleep 10"), None, WRITE_TIMEOUT, waited)
        })
        .unwrap_err();
        let held = Arc::strong_count(&owned);
        trigger.join().unwrap();
        assert!(error.to_string().contains("cancelled"), "{error}");
        assert!(started.elapsed() < Duration::from_secs(2));
        assert_eq!(held, 1);
    }

    /// A reader or writer that cannot start kills and reaps the child and ends
    /// every thread that did start.
    #[cfg(unix)]
    #[test]
    fn a_write_worker_that_cannot_start_leaves_no_child_running() {
        use crate::process_io::fixtures::shell;
        let temp = tempfile::tempdir().unwrap();
        let mut markers = Vec::new();
        for (name, part, input, expected_prefix) in [
            (
                "output",
                WaitPart::Output,
                None,
                "Unable to start a Git pipe reader: ",
            ),
            (
                "error",
                WaitPart::Error,
                None,
                "Unable to start a Git pipe reader: ",
            ),
            (
                "input",
                WaitPart::Input,
                Some(b"payload".to_vec()),
                "Unable to start a Git pipe writer: ",
            ),
        ] {
            let marker = temp.path().join(name);
            let mut command = shell("sleep 0.3; touch \"$1\"");
            command.arg(&marker);
            markers.push(marker);
            let (seam, owned) = write_seam(
                WRITE_WAIT_TICK,
                process_io::ExitWatch::Readiness,
                Some(process_io::Fault::CannotStart(part)),
            );
            let error = bounded_write_output_with(command, input, WRITE_TIMEOUT, seam).unwrap_err();
            assert!(
                error.to_string().starts_with(expected_prefix),
                "{name}: {error}"
            );
            assert_eq!(Arc::strong_count(&owned), 1, "{name}");
        }
        thread::sleep(Duration::from_millis(350));
        for marker in markers {
            assert!(!marker.exists(), "{}", marker.display());
        }
    }

    /// A panicking reader or writer signals its end through its drop guard so
    /// the write completes promptly and reports that worker.
    #[cfg(unix)]
    #[test]
    fn a_write_worker_s_panic_ends_the_wait_and_is_its_error() {
        use crate::process_io::fixtures::shell;
        let long = Duration::from_secs(10);
        for (part, input, stopped) in [
            (WaitPart::Output, None, "Git output reader stopped"),
            (WaitPart::Error, None, "Git error reader stopped"),
            (
                WaitPart::Input,
                Some(b"payload".to_vec()),
                "Git input writer stopped",
            ),
        ] {
            let (seam, owned) = write_seam(
                long,
                process_io::ExitWatch::Readiness,
                Some(process_io::Fault::Panics(part)),
            );
            let started = Instant::now();
            let error =
                bounded_write_output_with(shell("sleep 0.2"), input, long, seam).unwrap_err();
            let elapsed = started.elapsed();
            assert_eq!(error.to_string(), stopped);
            assert!(elapsed < Duration::from_secs(2), "{stopped}: {elapsed:?}");
            assert_eq!(Arc::strong_count(&owned), 1, "{stopped}");
        }
    }

    /// Output up to `WRITE_OUTPUT_LIMIT` is retained whole; one byte past it
    /// drains to completion and fails with the uncertain-outcome message.
    #[cfg(unix)]
    #[test]
    fn a_write_keeps_output_up_to_its_limit_and_refuses_overflow() {
        use crate::process_io::fixtures::shell;
        let kept =
            bounded_write_output(shell("head -c 4194304 /dev/zero"), None, WRITE_TIMEOUT).unwrap();
        assert!(kept.status.success());
        assert_eq!(kept.stdout.len(), WRITE_OUTPUT_LIMIT);

        let error =
            bounded_write_output(shell("head -c 4194305 /dev/zero >&2"), None, WRITE_TIMEOUT)
                .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Git output exceeded its limit. The operation may have completed; refresh and inspect before retrying."
        );
    }

    #[test]
    fn parse_remotes_config_handles_dotted_names_rewrites_and_pushurl() {
        let mut raw = Vec::new();
        for (k, v) in [
            ("remote.origin.url", "gh:org/repo.git"),
            (
                "remote.origin.url",
                "https://ignored-second.example/repo.git",
            ),
            ("remote.my.dotted.url", "https://git.example/a/b.git"),
            ("remote.my.dotted.pushurl", "gh:org/push.git"),
            ("remote.orphan.fetch", "+refs/heads/*:refs/remotes/orphan/*"),
            ("remote.reset.url", "https://first.example/a.git"),
            ("remote.reset.url", ""),
            ("remote.reset.url", "https://after-reset.example/a.git"),
            ("url.https://github.com/.insteadof", "gh:"),
            ("url.ssh://git@github.com/.pushinsteadof", "gh:"),
        ] {
            raw.extend_from_slice(k.as_bytes());
            raw.push(b'\n');
            raw.extend_from_slice(v.as_bytes());
            raw.push(0);
        }
        let remotes = parse_remotes_config(&raw).unwrap();
        assert_eq!(remotes.len(), 3);
        assert_eq!(remotes[0].name, "my.dotted");
        assert_eq!(remotes[0].url, "https://git.example/a/b.git");
        // Explicit pushurl rewrites via insteadOf, not pushInsteadOf.
        assert_eq!(remotes[0].push_url, "https://github.com/org/push.git");
        assert_eq!(remotes[1].name, "origin");
        assert_eq!(remotes[1].url, "https://github.com/org/repo.git");
        assert_eq!(remotes[1].push_url, "ssh://git@github.com/org/repo.git");
        assert_eq!(remotes[2].name, "reset");
        assert_eq!(remotes[2].url, "https://after-reset.example/a.git");
        assert_eq!(remotes[2].push_url, "https://after-reset.example/a.git");

        // Equal-length prefixes follow first-seen base order (matching Git
        // `remote.c`), and empty prefixes match when no longer rule applies.
        let mut grouped = Vec::new();
        for (k, v) in [
            ("remote.tied.url", "bar:x"),
            ("remote.empty.url", "rel/path"),
            ("url.A/.insteadof", "foo:"),
            ("url.B/.insteadof", "bar:"),
            ("url.A/.insteadof", "bar:"),
            ("url.EMPTY/.insteadof", ""),
        ] {
            grouped.extend_from_slice(k.as_bytes());
            grouped.push(b'\n');
            grouped.extend_from_slice(v.as_bytes());
            grouped.push(0);
        }
        let grouped = parse_remotes_config(&grouped).unwrap();
        assert_eq!(grouped.len(), 2);
        assert_eq!(grouped[0].name, "empty");
        assert_eq!(grouped[0].url, "EMPTY/rel/path");
        assert_eq!(grouped[1].name, "tied");
        assert_eq!(grouped[1].url, "A/x");
    }

    #[cfg(unix)]
    #[test]
    fn operation_cancel_wakes_write_wait_without_tick_polling() {
        use crate::process_io::fixtures::shell;
        let control = OperationControl::default();
        let trigger = control.clone();
        let canceller = thread::spawn(move || {
            thread::sleep(Duration::from_millis(40));
            trigger.cancel();
        });
        let long = Duration::from_secs(10);
        let (seam, owned) = write_seam(long, process_io::ExitWatch::Readiness, None);
        let started = Instant::now();
        let err = authentication::run_controlled(control, || {
            bounded_write_output_with(shell("sleep 5"), None, long, seam)
        })
        .unwrap_err();
        let elapsed = started.elapsed();
        canceller.join().unwrap();
        assert!(err.to_string().contains("cancelled"), "{err}");
        assert!(
            elapsed < Duration::from_secs(2),
            "cancel should wake immediately without waiting for 10s tick: {elapsed:?}"
        );
        assert_eq!(Arc::strong_count(&owned), 1);
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig {
            cases: 64,
            failure_persistence: None,
            rng_seed: proptest::test_runner::RngSeed::Fixed(0x5A17_C0DE_0003),
            ..proptest::prelude::ProptestConfig::default()
        })]

        #[test]
        fn proptest_status_and_remotes_parsers_never_panic(
            bytes in proptest::collection::vec(proptest::prelude::any::<u8>(), 0..512),
        ) {
            let _ = parse_status(&bytes);
            let _ = parse_remotes_config(&bytes);
        }
    }

    #[test]
    fn bounded_untracked_expansion_collapses_large_dirs_preserves_small_and_nested_repos() {
        let temp = tempfile::TempDir::new().unwrap();
        let root = temp.path().join("repo");
        let repo = GitRepository::init(&root, "main").unwrap();
        std::fs::write(root.join("tracked.txt"), "base\n").unwrap();
        let run = |dir: &Path, args: &[&str]| {
            let status = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args([
                    "-c",
                    "user.name=Work",
                    "-c",
                    "user.email=work@example.invalid",
                    "-c",
                    "commit.gpgsign=false",
                    "-c",
                    "core.hooksPath=/dev/null",
                ])
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'")
                .args(args)
                .status()
                .unwrap();
            assert!(status.success());
        };
        run(&root, &["add", "."]);
        run(&root, &["commit", "-q", "-m", "initial"]);

        // 1. Nested repo alone stays collapsed without setting untracked_directories_collapsed.
        let nested = root.join("nested_repo");
        std::fs::create_dir_all(&nested).unwrap();
        run(&nested, &["init", "-q", "-b", "main"]);
        std::fs::write(nested.join("inner.txt"), "hi\n").unwrap();
        let status = repo
            .status_with_untracked_limits(8, 8, Duration::from_secs(2))
            .unwrap();
        assert!(!status.untracked_directories_collapsed);
        assert!(
            status
                .entries
                .iter()
                .any(|e| { e.path == Path::new("nested_repo/") && e.is_untracked_directory() })
        );

        // 2. Small untracked dir expands while a giant dir (> max_files) collapses.
        let small = root.join("small_dir");
        std::fs::create_dir_all(&small).unwrap();
        std::fs::write(small.join("a.txt"), "a\n").unwrap();
        std::fs::write(small.join("b.txt"), "b\n").unwrap();
        let huge = root.join("huge_dir");
        std::fs::create_dir_all(&huge).unwrap();
        for i in 0..8 {
            std::fs::write(huge.join(format!("f{i}.txt")), "x\n").unwrap();
        }
        let status = repo
            .status_with_untracked_limits(8, 4, Duration::from_secs(2))
            .unwrap();
        assert!(status.untracked_directories_collapsed);
        assert!(
            status
                .entries
                .iter()
                .any(|e| e.path == Path::new("small_dir/a.txt")),
            "small sibling dir should still expand: {:?}",
            status.entries
        );
        assert!(
            status
                .entries
                .iter()
                .any(|e| e.path == Path::new("small_dir/b.txt")),
            "small sibling dir should still expand: {:?}",
            status.entries
        );
        let huge_entry = status
            .entries
            .iter()
            .find(|e| e.path == Path::new("huge_dir/"))
            .expect("huge_dir should remain collapsed");
        assert!(huge_entry.is_untracked_directory());

        // 3. Discard refuses collapsed untracked directory explicitly.
        assert!(repo.discard_plan(huge_entry).is_err());

        // 4. Stash with include_untracked refuses collapsed dirs (nested_repo is present too);
        // stashing tracked edits with include_untracked = false still works!
        std::fs::write(root.join("tracked.txt"), "edited\n").unwrap();
        assert!(repo.stash_create_plan(true).is_err());
        assert!(repo.stash_create_plan(false).is_ok());

        // 5. Ignore plan for a collapsed directory writes a clean single-slash `/dir/` rule.
        let nested_plan = repo
            .ignore_plan(Path::new("nested_repo/"), false, IgnoreDestination::Shared)
            .unwrap();
        assert!(nested_plan.directory);
        assert_eq!(nested_plan.rule, b"/nested_repo/");
        repo.execute(&WriteCommand::Ignore(Arc::new(nested_plan)))
            .unwrap();
        let gitignore = std::fs::read_to_string(root.join(".gitignore")).unwrap();
        assert!(gitignore.contains("/nested_repo/\n"), "{gitignore:?}");
        let after = repo.status().unwrap();
        assert!(
            after
                .entries
                .iter()
                .all(|e| e.path != Path::new("nested_repo/"))
        );
    }

    #[test]
    fn write_and_push_command_policies_preserve_user_config_and_disable_force() {
        let dir = tempfile::tempdir().unwrap();
        let cmd = normal_command(GitTarget::unconfined(dir.path()));
        let args: Vec<&str> = cmd.get_args().filter_map(|a| a.to_str()).collect();
        assert!(args.contains(&"--no-pager"));
        assert!(args.contains(&"core.fsmonitor=false"));
        assert!(args.contains(&"protocol.ext.allow=never"));
        assert!(
            !args.contains(&"credential.helper="),
            "explicit write command must preserve user credential helpers"
        );
        let envs: std::collections::HashMap<&std::ffi::OsStr, Option<&std::ffi::OsStr>> =
            cmd.get_envs().collect();
        assert_eq!(
            envs.get(std::ffi::OsStr::new("GIT_TERMINAL_PROMPT")),
            Some(&Some(std::ffi::OsStr::new("0")))
        );
        assert!(
            !envs.contains_key(std::ffi::OsStr::new("GIT_CONFIG_NOSYSTEM")),
            "explicit write command must preserve system/global Git config, identity, hooks, and signing"
        );
        for scrubbed in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_OPTIONAL_LOCKS",
        ] {
            assert_eq!(
                envs.get(std::ffi::OsStr::new(scrubbed)),
                Some(&None),
                "write command must scrub inherited {scrubbed}"
            );
        }

        let push = push_arguments("origin", "main", "main", false);
        assert!(push.iter().any(|a| a == "--no-force"));
        assert!(push.iter().any(|a| a == "--no-force-with-lease"));
        assert!(push.iter().any(|a| a == "--no-follow-tags"));
        assert!(push.iter().any(|a| a == "--recurse-submodules=no"));
        assert!(push.iter().any(|a| a == "remote.origin.mirror=false"));
        assert!(push.iter().any(|a| a == "push.followTags=false"));
        assert!(!push.iter().any(|a| a == "--set-upstream"));

        let push_up = push_arguments("origin", "feat", "feat", true);
        assert!(push_up.iter().any(|a| a == "--set-upstream"));

        let passive_cfg = passive_user_config_command(dir.path());
        let passive_args: Vec<&str> = passive_cfg.get_args().filter_map(|a| a.to_str()).collect();
        assert!(passive_args.contains(&"--no-pager"));
        assert!(passive_args.contains(&"--no-optional-locks"));
        assert!(passive_args.contains(&"core.fsmonitor=false"));
        assert!(passive_args.contains(&"gc.auto=0"));
        assert!(passive_args.contains(&"maintenance.auto=false"));
        assert!(passive_args.contains(&"protocol.allow=never"));
        assert!(passive_args.contains(&"credential.helper="));
        let passive_envs: std::collections::HashMap<&std::ffi::OsStr, Option<&std::ffi::OsStr>> =
            passive_cfg.get_envs().collect();
        assert_eq!(
            passive_envs.get(std::ffi::OsStr::new("GIT_OPTIONAL_LOCKS")),
            Some(&Some(std::ffi::OsStr::new("0")))
        );
        assert_eq!(
            passive_envs.get(std::ffi::OsStr::new("GIT_NO_LAZY_FETCH")),
            Some(&Some(std::ffi::OsStr::new("1")))
        );
        assert_eq!(
            passive_envs.get(std::ffi::OsStr::new("GIT_TERMINAL_PROMPT")),
            Some(&Some(std::ffi::OsStr::new("0")))
        );
        assert_eq!(
            passive_envs.get(std::ffi::OsStr::new("GIT_ASKPASS")),
            Some(&Some(std::ffi::OsStr::new("")))
        );
        assert_eq!(
            passive_envs.get(std::ffi::OsStr::new("SSH_ASKPASS")),
            Some(&Some(std::ffi::OsStr::new("")))
        );
        for scrubbed in [
            "GIT_DIR",
            "GIT_WORK_TREE",
            "GIT_COMMON_DIR",
            "GIT_INDEX_FILE",
            "GIT_CONFIG_COUNT",
            "GIT_CONFIG_PARAMETERS",
        ] {
            assert_eq!(
                passive_envs.get(std::ffi::OsStr::new(scrubbed)),
                Some(&None),
                "passive user-config command must scrub inherited {scrubbed}"
            );
        }
    }
}
