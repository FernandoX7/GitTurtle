use gitturtle_core::{GitRepository, WorktreeCommand, WorktreeDetails, WriteCommand};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use tempfile::TempDir;

struct Fixture {
    _temp: TempDir,
    root: PathBuf,
}
impl Fixture {
    fn new() -> Self {
        let temp = TempDir::new().unwrap();
        let root = temp.path().join("main");
        GitRepository::init(&root, "main").unwrap();
        let root = GitRepository::open(&root).unwrap().path().to_owned();
        let f = Self { _temp: temp, root };
        f.git(&["config", "user.name", "Recovery Fixture"]);
        f.git(&["config", "user.email", "fixture@example.invalid"]);
        f.git(&["config", "commit.gpgSign", "false"]);
        fs::write(f.root.join("tracked"), "base\n").unwrap();
        f.git(&["add", "."]);
        f.git(&["commit", "-m", "Initial"]);
        f
    }
    fn repo(&self) -> GitRepository {
        GitRepository::open(&self.root).unwrap()
    }
    fn git(&self, args: &[&str]) -> String {
        git_at(&self.root, args)
    }
    fn destination(&self, name: &str) -> PathBuf {
        self.root.parent().unwrap().join(name)
    }
    fn create(&self, branch: &str) -> PathBuf {
        let repo = self.repo();
        let destination = self.destination(branch);
        let plan = repo
            .create_worktree_plan(&destination, branch, true, "HEAD")
            .unwrap();
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(
            plan,
        ))))
        .unwrap();
        destination
    }
    fn removal_plan(&self, destination: &Path) -> WorktreeDetails {
        let repo = self.repo();
        let tree = repo
            .worktrees()
            .unwrap()
            .into_iter()
            .find(|tree| tree.path == destination)
            .unwrap();
        repo.worktree_details(&tree).unwrap()
    }
}

fn remove(plan: WorktreeDetails) -> WriteCommand {
    WriteCommand::Worktree(Arc::new(WorktreeCommand::Remove(plan)))
}

fn force(plan: WorktreeDetails) -> WriteCommand {
    WriteCommand::Worktree(Arc::new(WorktreeCommand::ForceRemove(plan)))
}

fn git_at(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .env("GIT_CONFIG_PARAMETERS", "'core.fsync=none'")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim_end().into()
}

#[test]
fn worktree_creation_preserves_source_index_work_and_private_config() {
    let f = Fixture::new();
    let repo = f.repo();
    f.git(&["config", "extensions.worktreeConfig", "true"]);
    f.git(&["config", "--worktree", "user.name", "Private Main"]);
    fs::write(f.root.join("tracked"), "staged\n").unwrap();
    f.git(&["add", "tracked"]);
    fs::write(f.root.join("tracked"), "unstaged\n").unwrap();
    let head = f.git(&["rev-parse", "HEAD"]);
    let index = f.git(&["write-tree"]);
    let destination = f.create("parallel");
    assert_eq!(git_at(&destination, &["rev-parse", "HEAD"]), head);
    assert_eq!(f.git(&["write-tree"]), index);
    assert_eq!(fs::read(f.root.join("tracked")).unwrap(), b"unstaged\n");
    // Git initializes the new worktree's config from the source; subsequent
    // private edits stay separate, matching native worktree semantics.
    git_at(
        &destination,
        &["config", "--worktree", "user.name", "Private Linked"],
    );
    assert_eq!(
        git_at(&destination, &["config", "user.name"]),
        "Private Linked"
    );
    assert_eq!(f.git(&["config", "user.name"]), "Private Main");
    assert_eq!(
        repo.git_directories().unwrap().1,
        GitRepository::open(&destination)
            .unwrap()
            .git_directories()
            .unwrap()
            .1
    );
    assert!(
        repo.create_worktree_plan(&f.destination("occupied"), "parallel", false, "HEAD")
            .is_err()
    );
    assert!(
        repo.create_worktree_plan(&f.destination("occupied-main"), "main", false, "HEAD")
            .is_err()
    );
}

#[test]
fn existing_branch_creation_refuses_moving_ref_and_occupied_destination() {
    let f = Fixture::new();
    let repo = f.repo();
    f.git(&["branch", "ready"]);
    let destination = f.destination("ready-tree");
    let plan = repo
        .create_worktree_plan(&destination, "ready", false, "HEAD")
        .unwrap();
    fs::write(f.root.join("tracked"), "next\n").unwrap();
    f.git(&["commit", "-am", "Next"]);
    f.git(&["branch", "-f", "ready", "HEAD"]);
    assert!(
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(
            plan
        ))))
        .is_err()
    );
    assert!(!destination.exists());
    let plan = repo
        .create_worktree_plan(&destination, "ready", false, "HEAD")
        .unwrap();
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("unrelated"), "preserve").unwrap();
    assert!(
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(
            plan
        ))))
        .is_err()
    );
    assert_eq!(
        fs::read(destination.join("unrelated")).unwrap(),
        b"preserve"
    );
    let other = f.destination("ready-again");
    let plan = repo
        .create_worktree_plan(&other, "ready", false, "HEAD")
        .unwrap();
    repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(
        plan,
    ))))
    .unwrap();
    assert_eq!(
        git_at(&other, &["symbolic-ref", "--short", "HEAD"]),
        "ready"
    );
}

#[cfg(unix)]
#[test]
fn failed_checkout_hook_reports_retained_branch_without_cleanup_or_retry() {
    use std::os::unix::fs::PermissionsExt;
    let f = Fixture::new();
    let repo = f.repo();
    let original = f.git(&["rev-parse", "HEAD"]);
    let hook = f.root.join(".git/hooks/post-checkout");
    fs::write(&hook, "#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o700)).unwrap();
    let plan = repo
        .create_worktree_plan(&f.destination("hook-failed"), "hook-branch", true, "HEAD")
        .unwrap();
    let error = repo
        .execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(
            plan,
        ))))
        .unwrap_err()
        .to_string();
    assert!(error.contains("Branch 'hook-branch' remains"));
    assert_eq!(f.git(&["rev-parse", "hook-branch"]), original);
    assert_eq!(f.git(&["rev-parse", "HEAD"]), original);
    assert!(repo.status().unwrap().entries.is_empty());
}

#[test]
fn worktree_removal_refuses_dirty_ignored_locked_main_missing_and_stale_identity() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("parallel");
    let trees = repo.worktrees().unwrap();
    assert!(
        repo.worktree_details(&trees[0])
            .unwrap()
            .removal_blocked
            .is_some()
    );
    let tree = trees.iter().find(|tree| tree.path == destination).unwrap();
    let clean = repo.worktree_details(tree).unwrap();
    assert!(clean.removal_blocked.is_none());
    fs::write(destination.join("tracked"), "valuable tracked edits\n").unwrap();
    assert!(repo.execute(&remove(clean.clone())).is_err());
    git_at(&destination, &["add", "tracked"]);
    assert!(repo.execute(&remove(clean.clone())).is_err());
    assert_eq!(
        fs::read(destination.join("tracked")).unwrap(),
        b"valuable tracked edits\n"
    );
    assert_eq!(
        git_at(&destination, &["show", ":tracked"]),
        "valuable tracked edits"
    );
    git_at(
        &destination,
        &["restore", "--staged", "--worktree", "--", "tracked"],
    );
    f.git(&["config", "status.showUntrackedFiles", "no"]);
    fs::write(destination.join("untracked"), "precious\n").unwrap();
    assert!(
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Remove(
            clean.clone()
        ))))
        .is_err()
    );
    assert_eq!(
        fs::read(destination.join("untracked")).unwrap(),
        b"precious\n"
    );
    fs::remove_file(destination.join("untracked")).unwrap();
    f.git(&["config", "core.excludesFile", "/dev/null"]);
    fs::write(f.root.join(".git/info/exclude"), "ignored\n").unwrap();
    fs::write(destination.join("ignored"), "ignored but valuable\n").unwrap();
    let dirty = repo.worktree_details(tree).unwrap();
    assert_eq!(dirty.ignored_files, 1);
    assert!(dirty.removal_blocked.is_some());
    assert!(repo.execute(&remove(clean.clone())).is_err());
    assert!(repo.execute(&remove(dirty)).is_err());
    assert_eq!(
        fs::read(destination.join("ignored")).unwrap(),
        b"ignored but valuable\n"
    );
    fs::remove_file(destination.join("ignored")).unwrap();
    f.git(&["worktree", "lock", destination.to_str().unwrap()]);
    assert!(
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Remove(
            clean.clone()
        ))))
        .is_err()
    );
    let locked = repo
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|tree| tree.path == destination)
        .unwrap();
    assert!(
        repo.worktree_details(&locked)
            .unwrap()
            .removal_blocked
            .unwrap()
            .contains("locked")
    );
    f.git(&["worktree", "unlock", destination.to_str().unwrap()]);
    let moved = f.destination("temporarily-away");
    fs::rename(&destination, &moved).unwrap();
    let missing = repo
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|tree| tree.path == destination)
        .unwrap();
    assert!(repo.worktree_details(&missing).unwrap().missing);
    assert!(
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Remove(
            clean
        ))))
        .is_err()
    );
    fs::rename(moved, &destination).unwrap();
    let tree = repo
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|tree| tree.path == destination)
        .unwrap();
    let clean = repo.worktree_details(&tree).unwrap();
    repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Remove(
        clean,
    ))))
    .unwrap();
    assert!(!destination.exists());
    assert_eq!(
        f.git(&["rev-parse", "parallel"]),
        f.git(&["rev-parse", "HEAD"])
    );
}

#[test]
fn worktree_removal_cleans_registration_private_metadata_and_folder_preserving_other_work() {
    let f = Fixture::new();
    let repo = f.repo();
    f.git(&["config", "extensions.worktreeConfig", "true"]);
    f.git(&["config", "--worktree", "user.name", "Private Main"]);
    let destination = f.create("remove-target");
    let sibling = f.create("sibling");
    for (path, name) in [(&destination, "Target"), (&sibling, "Sibling")] {
        git_at(path, &["config", "--worktree", "user.name", name]);
    }
    // Source and sibling worktrees can both contain independent staged and
    // unstaged work. Removal must touch only the reviewed linked worktree.
    for path in [&f.root, &sibling] {
        fs::write(path.join("tracked"), "staged\n").unwrap();
        git_at(path, &["add", "tracked"]);
        fs::write(path.join("tracked"), "unstaged\n").unwrap();
        fs::write(path.join("untracked"), "keep me\n").unwrap();
    }
    let target_private = GitRepository::open(&destination)
        .unwrap()
        .git_directories()
        .unwrap()
        .0;
    assert!(target_private.join("index").is_file());
    assert!(target_private.join("logs/HEAD").is_file());
    assert!(target_private.join("config.worktree").is_file());
    let refs = f.git(&["show-ref"]);
    let config = fs::read(f.root.join(".git/config")).unwrap();
    let mut preserved = Vec::new();
    for path in [&f.root, &sibling] {
        let private = GitRepository::open(path)
            .unwrap()
            .git_directories()
            .unwrap()
            .0;
        for file in ["HEAD", "index", "config.worktree", "logs/HEAD"] {
            let path = private.join(file);
            preserved.push((path.clone(), fs::read(path).unwrap()));
        }
        for file in ["tracked", "untracked", ".git"] {
            let path = path.join(file);
            if path.is_file() {
                preserved.push((path.clone(), fs::read(path).unwrap()));
            }
        }
    }
    let outcome = repo.execute(&remove(f.removal_plan(&destination))).unwrap();
    assert!(outcome.message.contains("branch remains available"));
    assert_eq!(
        fs::symlink_metadata(&destination).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(
        fs::symlink_metadata(&target_private).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    let trees = repo.worktrees().unwrap();
    assert_eq!(trees.len(), 2);
    assert!(trees.iter().any(|tree| tree.path == f.root));
    assert!(trees.iter().any(|tree| tree.path == sibling));
    assert_eq!(f.git(&["show-ref"]), refs);
    assert_eq!(fs::read(f.root.join(".git/config")).unwrap(), config);
    for (path, bytes) in preserved {
        assert_eq!(fs::read(&path).unwrap(), bytes, "{}", path.display());
    }
}

#[test]
fn worktree_removal_and_force_refuse_hidden_changes_and_preserve_index_flags() {
    for flag in ["--assume-unchanged", "--skip-worktree"] {
        let f = Fixture::new();
        let repo = f.repo();
        let destination = f.create("hidden-changes");
        let reviewed = f.removal_plan(&destination);
        git_at(&destination, &["update-index", flag, "tracked"]);
        fs::write(destination.join("tracked"), "hidden valuable work\n").unwrap();
        let linked = GitRepository::open(&destination).unwrap();
        let index = linked.git_directories().unwrap().0.join("index");
        let index_before = fs::read(&index).unwrap();
        // These flags suppress the very status checks used by non-force Git
        // removal; the additional guard must independently detect them.
        assert!(linked.status().unwrap().entries.is_empty());
        let blocked = f.removal_plan(&destination);
        assert!(
            blocked
                .removal_blocked
                .as_deref()
                .unwrap()
                .contains("assume-unchanged or skip-worktree")
        );
        assert!(
            blocked
                .force_removal_blocked
                .as_deref()
                .unwrap()
                .contains("assume-unchanged or skip-worktree")
        );
        assert!(repo.execute(&remove(reviewed.clone())).is_err());
        assert!(repo.execute(&force(reviewed)).is_err());
        assert!(repo.execute(&remove(blocked.clone())).is_err());
        assert!(repo.execute(&force(blocked.clone())).is_err());
        // Further hidden edits cannot become deletable through an old dialog.
        fs::write(destination.join("tracked"), "newer hidden valuable work\n").unwrap();
        assert!(repo.execute(&force(blocked)).is_err());
        assert_eq!(
            fs::read(destination.join("tracked")).unwrap(),
            b"newer hidden valuable work\n"
        );
        assert_eq!(fs::read(index).unwrap(), index_before);
        assert_eq!(repo.worktrees().unwrap().len(), 2);
    }
}

#[test]
fn worktree_removal_cleans_detached_worktree_without_claiming_a_branch_was_retained() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("detached-target");
    git_at(&destination, &["checkout", "--detach"]);
    let private = GitRepository::open(&destination)
        .unwrap()
        .git_directories()
        .unwrap()
        .0;
    let refs = f.git(&["show-ref"]);
    let outcome = repo.execute(&remove(f.removal_plan(&destination))).unwrap();
    assert!(outcome.message.contains("Removed detached worktree"));
    assert!(!outcome.message.contains("branch remains"));
    assert!(!destination.exists());
    assert!(!private.exists());
    assert_eq!(repo.worktrees().unwrap().len(), 1);
    assert_eq!(f.git(&["show-ref"]), refs);
}

#[test]
fn worktree_removal_refuses_private_locks_and_operation_state_without_cleanup() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("private-state");
    let reviewed = f.removal_plan(&destination);
    let private = GitRepository::open(&destination)
        .unwrap()
        .git_directories()
        .unwrap()
        .0;
    for file in [
        "index.lock",
        "HEAD.lock",
        "config.worktree.lock",
        "BISECT_START",
        "MERGE_HEAD",
        "CHERRY_PICK_HEAD",
        "REVERT_HEAD",
    ] {
        let path = private.join(file);
        let contents = format!("{}\n", f.git(&["rev-parse", "HEAD"]));
        fs::write(&path, &contents).unwrap();
        let blocked = f.removal_plan(&destination);
        assert!(blocked.removal_blocked.is_some(), "{file}");
        assert!(repo.execute(&remove(reviewed.clone())).is_err(), "{file}");
        assert!(repo.execute(&remove(blocked)).is_err(), "{file}");
        assert_eq!(fs::read_to_string(&path).unwrap(), contents);
        assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
        fs::remove_file(path).unwrap();
    }
    for name in ["sequencer", "rebase-merge", "rebase-apply"] {
        let directory = private.join(name);
        fs::create_dir(&directory).unwrap();
        let blocked = f.removal_plan(&destination);
        assert!(blocked.removal_blocked.is_some(), "{name}");
        assert!(repo.execute(&remove(reviewed.clone())).is_err(), "{name}");
        assert!(repo.execute(&remove(blocked)).is_err(), "{name}");
        assert!(directory.is_dir());
        fs::remove_dir(directory).unwrap();
    }
    assert_eq!(repo.worktrees().unwrap().len(), 2);
}

#[test]
fn worktree_removal_refuses_stale_branch_commit_and_replaced_repository() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("stale-target");
    let reviewed = f.removal_plan(&destination);
    git_at(&destination, &["checkout", "--detach"]);
    assert!(repo.execute(&remove(reviewed)).is_err());
    let reviewed = f.removal_plan(&destination);
    git_at(&destination, &["commit", "--allow-empty", "-m", "Moved"]);
    assert!(repo.execute(&remove(reviewed)).is_err());
    let reviewed = f.removal_plan(&destination);
    let moved = f.destination("original-folder");
    fs::rename(&destination, &moved).unwrap();
    let replacement = Fixture::new();
    fs::rename(&replacement.root, &destination).unwrap();
    let replacement_head = git_at(&destination, &["rev-parse", "HEAD"]);
    assert!(repo.execute(&remove(reviewed)).is_err());
    assert_eq!(
        git_at(&destination, &["rev-parse", "HEAD"]),
        replacement_head
    );
    assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
    assert_eq!(fs::read(moved.join("tracked")).unwrap(), b"base\n");
    assert_eq!(repo.worktrees().unwrap().len(), 2);
}

#[test]
fn worktree_removal_refuses_replaced_directories_at_the_same_paths() {
    for replace_private in [false, true] {
        let f = Fixture::new();
        let repo = f.repo();
        let destination = f.create("same-path");
        let private = GitRepository::open(&destination)
            .unwrap()
            .git_directories()
            .unwrap()
            .0;
        let reviewed = f.removal_plan(&destination);
        let replaced = if replace_private {
            &private
        } else {
            &destination
        };
        let saved = f.destination("original-directory");
        let retained_file = if replace_private { "index" } else { "tracked" };
        let retained_bytes = fs::read(replaced.join(retained_file)).unwrap();
        fs::rename(replaced, &saved).unwrap();
        fs::create_dir(replaced).unwrap();
        // Reconstruct the known fixture with unchanged Git metadata and working
        // bytes, without recursively copying discovered filesystem paths.
        let files: &[&str] = if replace_private {
            for directory in ["logs", "refs"] {
                if saved.join(directory).is_dir() {
                    fs::create_dir(replaced.join(directory)).unwrap();
                }
            }
            &[
                "HEAD",
                "ORIG_HEAD",
                "commondir",
                "gitdir",
                "index",
                "logs/HEAD",
            ]
        } else {
            &[".git", "tracked"]
        };
        for file in files {
            // Git versions/configurations can omit these auxiliary files.
            if matches!(*file, "ORIG_HEAD" | "logs/HEAD") && !saved.join(file).is_file() {
                continue;
            }
            fs::copy(saved.join(file), replaced.join(file)).unwrap();
        }
        // Branch, commit, registration, clean status, and all path strings are
        // unchanged, but this is a different checkout/administration directory.
        assert_eq!(f.removal_plan(&destination).tree, reviewed.tree);
        let error = repo.execute(&remove(reviewed)).unwrap_err();
        assert!(error.to_string().contains("changed after review"));
        assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
        assert_eq!(
            fs::read(replaced.join(retained_file)).unwrap(),
            retained_bytes
        );
        assert!(private.is_dir());
        assert!(saved.is_dir());
        assert_eq!(repo.worktrees().unwrap().len(), 2);

        repo.execute(&remove(f.removal_plan(&destination))).unwrap();
        assert!(!destination.exists());
        assert!(!private.exists());
        assert!(saved.is_dir());
        assert_eq!(fs::read(saved.join(retained_file)).unwrap(), retained_bytes);
    }
}

#[test]
#[cfg(unix)]
fn worktree_removal_refuses_redirected_administration_and_git_files() {
    use std::os::unix::fs::symlink;

    for redirect in ["private", "worktrees", "gitfile", "alias"] {
        let f = Fixture::new();
        let repo = f.repo();
        let destination = f.create("redirected");
        let reviewed = f.removal_plan(&destination);
        let private = GitRepository::open(&destination)
            .unwrap()
            .git_directories()
            .unwrap()
            .0;
        let external = f.destination("external-administration");
        let original_index = fs::read(private.join("index")).unwrap();
        let retained_index = match redirect {
            "private" => {
                fs::rename(&private, &external).unwrap();
                fs::write(
                    external.join("commondir"),
                    f.root.join(".git").as_os_str().as_encoded_bytes(),
                )
                .unwrap();
                symlink(&external, &private).unwrap();
                external.join("index")
            }
            "worktrees" => {
                let parent = private.parent().unwrap();
                fs::rename(parent, &external).unwrap();
                let moved = external.join(private.file_name().unwrap());
                fs::write(
                    moved.join("commondir"),
                    f.root.join(".git").as_os_str().as_encoded_bytes(),
                )
                .unwrap();
                symlink(&external, parent).unwrap();
                moved.join("index")
            }
            "gitfile" => {
                fs::rename(destination.join(".git"), &external).unwrap();
                symlink(&external, destination.join(".git")).unwrap();
                private.join("index")
            }
            "alias" => {
                symlink(&private, private.parent().unwrap().join("alias")).unwrap();
                private.join("index")
            }
            _ => unreachable!(),
        };
        // A plain non-force Git removal can follow an administration-root
        // symlink and empty its target. Refuse before dispatching that write.
        let tree = repo
            .worktrees()
            .unwrap()
            .into_iter()
            .find(|tree| tree.path == destination)
            .unwrap();
        assert!(repo.worktree_details(&tree).is_err(), "{redirect}");
        assert!(repo.execute(&remove(reviewed)).is_err(), "{redirect}");
        assert_eq!(
            fs::read(&retained_index).unwrap(),
            original_index,
            "{redirect}"
        );
        assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
        assert_eq!(
            git_at(&destination, &["rev-parse", "HEAD"]),
            f.git(&["rev-parse", "HEAD"])
        );
    }
}

#[test]
#[cfg(unix)]
fn worktree_removal_preserves_byte_paths_and_stored_symlink_targets() {
    #[cfg(target_os = "linux")]
    use std::os::unix::ffi::OsStringExt;
    use std::{ffi::OsString, os::unix::fs::symlink};

    let unicode = (
        OsString::from("linked-é\nname"),
        OsString::from(".é\nvaluable.keep"),
    );
    // APFS rejects invalid UTF-8 names. Keep Unicode/newline coverage on
    // every Unix platform and exercise arbitrary filename bytes on Linux.
    #[cfg(target_os = "linux")]
    let names = [
        unicode,
        (
            OsString::from_vec(b"linked-\xff\nname".to_vec()),
            OsString::from_vec(b".\xff\nvaluable.keep".to_vec()),
        ),
    ];
    #[cfg(not(target_os = "linux"))]
    let names = [unicode];

    for (directory_name, ignored_name) in names {
        let f = Fixture::new();
        let repo = f.repo();
        let external = f.destination("external-content");
        fs::write(&external, b"valuable outside content\n").unwrap();
        symlink(&external, f.root.join("stored-link")).unwrap();
        fs::write(f.root.join(".gitignore"), b"*.keep\n").unwrap();
        f.git(&["add", "stored-link", ".gitignore"]);
        f.git(&["commit", "-m", "Stored link and ignore rule"]);
        let destination = f.root.parent().unwrap().join(directory_name);
        let plan = repo
            .create_worktree_plan(&destination, "byte-path", true, "HEAD")
            .unwrap();
        repo.execute(&WriteCommand::Worktree(Arc::new(WorktreeCommand::Create(
            plan,
        ))))
        .unwrap();
        let reviewed = f.removal_plan(&destination);
        let ignored = destination.join(ignored_name);
        fs::write(&ignored, b"ignored local content\n").unwrap();
        let blocked = f.removal_plan(&destination);
        assert_eq!(blocked.ignored_files, 1);
        assert!(repo.execute(&remove(reviewed)).is_err());
        assert!(repo.execute(&remove(blocked)).is_err());
        assert_eq!(fs::read(&ignored).unwrap(), b"ignored local content\n");
        fs::remove_file(ignored).unwrap();
        repo.execute(&remove(f.removal_plan(&destination))).unwrap();
        assert!(!destination.exists());
        assert_eq!(fs::read(&external).unwrap(), b"valuable outside content\n");
        assert_eq!(repo.worktrees().unwrap().len(), 1);
    }
}

#[test]
fn worktree_removal_refuses_current_linked_tree_and_preserves_initialized_submodules() {
    let f = Fixture::new();
    let submodule = Fixture::new();
    f.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        submodule.root.to_str().unwrap(),
        "module",
    ]);
    f.git(&["commit", "-m", "Add submodule"]);
    let repo = f.repo();
    let destination = f.create("submodule-target");
    git_at(
        &destination,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "update",
            "--init",
        ],
    );
    let linked = GitRepository::open(&destination).unwrap();
    let tree = repo
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|tree| tree.path == destination)
        .unwrap();
    let current = linked.worktree_details(&tree).unwrap();
    assert!(current.current);
    assert!(
        current
            .removal_blocked
            .as_deref()
            .unwrap()
            .contains("currently open")
    );
    assert!(linked.execute(&remove(current)).is_err());
    let reviewed = f.removal_plan(&destination);
    assert!(
        reviewed
            .removal_blocked
            .as_deref()
            .unwrap()
            .contains("initialized submodule")
    );
    // Both commands protect the submodule and its private repository before
    // dispatch rather than relying on Git's final refusal.
    assert!(
        reviewed
            .force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("submodule")
    );
    assert!(repo.execute(&force(reviewed.clone())).is_err());
    let private = linked.git_directories().unwrap().0;
    let refs = f.git(&["show-ref"]);
    let error = repo.execute(&remove(reviewed)).unwrap_err();
    assert!(error.to_string().contains("initialized submodule"));
    assert!(private.join("index").is_file());
    assert_eq!(
        fs::read(destination.join("module/tracked")).unwrap(),
        b"base\n"
    );
    assert_eq!(repo.worktrees().unwrap().len(), 2);
    assert_eq!(f.git(&["show-ref"]), refs);
}

#[test]
fn worktree_removal_preserves_retained_private_submodule_repositories() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("retained-submodule");
    let stale = f.removal_plan(&destination);
    assert!(stale.removal_blocked.is_none());
    let private = GitRepository::open(&destination)
        .unwrap()
        .git_directories()
        .unwrap()
        .0;
    let module = private.join("modules/local");
    fs::create_dir_all(module.parent().unwrap()).unwrap();
    f.git(&[
        "clone",
        "--bare",
        f.root.to_str().unwrap(),
        module.to_str().unwrap(),
    ]);
    git_at(&module, &["config", "user.name", "Retained Module Fixture"]);
    git_at(&module, &["config", "user.email", "module@example.invalid"]);
    git_at(&module, &["config", "commit.gpgSign", "false"]);
    let tree = git_at(&module, &["rev-parse", "HEAD^{tree}"]);
    let unique = git_at(
        &module,
        &["commit-tree", &tree, "-m", "Private module commit"],
    );
    git_at(&module, &["update-ref", "refs/heads/private-only", &unique]);
    assert!(
        !Command::new("git")
            .arg("-C")
            .arg(&f.root)
            .args(["cat-file", "-e", &unique])
            .output()
            .unwrap()
            .status
            .success()
    );
    let index = fs::read(private.join("index")).unwrap();
    let module_refs = git_at(&module, &["show-ref"]);
    let shared_refs = f.git(&["show-ref"]);
    assert!(repo.execute(&remove(stale.clone())).is_err());
    assert!(repo.execute(&force(stale)).is_err());

    let reviewed = f.removal_plan(&destination);
    assert_eq!(reviewed.changed_files, 0);
    assert_eq!(reviewed.ignored_files, 0);
    assert_eq!(reviewed.removal_blocked, reviewed.force_removal_blocked);
    assert!(
        reviewed
            .removal_blocked
            .as_deref()
            .unwrap()
            .contains("retains submodule repositories")
    );
    for command in [remove(reviewed.clone()), force(reviewed)] {
        let error = repo.execute(&command).unwrap_err().to_string();
        assert!(error.contains("retains submodule repositories"));
        assert!(!error.contains("did not report success"));
        assert_eq!(git_at(&module, &["cat-file", "-t", &unique]), "commit");
        assert_eq!(git_at(&module, &["show-ref"]), module_refs);
        assert_eq!(f.git(&["show-ref"]), shared_refs);
        assert_eq!(fs::read(private.join("index")).unwrap(), index);
        assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
        assert_eq!(repo.worktrees().unwrap().len(), 2);
    }
}

#[test]
fn force_removal_deletes_dirty_content_and_operation_state_after_fresh_review() {
    let f = Fixture::new();
    let repo = f.repo();
    f.git(&["config", "core.excludesFile", "/dev/null"]);
    fs::write(f.root.join(".git/info/exclude"), "ignored\n").unwrap();
    let destination = f.create("forced");
    let sibling = f.create("sibling");
    fs::write(destination.join("tracked"), "discarded staged edit\n").unwrap();
    git_at(&destination, &["add", "tracked"]);
    fs::write(destination.join("untracked"), "discarded\n").unwrap();
    fs::write(destination.join("ignored"), "discarded build output\n").unwrap();
    git_at(&destination, &["bisect", "start"]);
    // Unrelated work in the source and sibling worktrees must survive.
    fs::write(f.root.join("tracked"), "kept main edit\n").unwrap();
    fs::write(sibling.join("untracked"), "kept sibling file\n").unwrap();
    let target_private = GitRepository::open(&destination)
        .unwrap()
        .git_directories()
        .unwrap()
        .0;
    let reviewed = f.removal_plan(&destination);
    assert_eq!(reviewed.changed_files, 2);
    assert_eq!(reviewed.ignored_files, 1);
    assert!(
        reviewed
            .removal_blocked
            .as_deref()
            .unwrap()
            .contains("bisect")
    );
    assert!(reviewed.force_removal_blocked.is_none());
    assert_eq!(reviewed.changed_entries.len(), 2);
    assert_eq!(reviewed.ignored_paths, vec![PathBuf::from("ignored")]);
    assert_eq!(
        reviewed.operation_state,
        vec!["Bisect in progress".to_string()]
    );
    assert!(repo.execute(&remove(reviewed.clone())).is_err());
    assert_eq!(
        fs::read(destination.join("tracked")).unwrap(),
        b"discarded staged edit\n"
    );

    // Content that changes after review requires a fresh force review.
    fs::write(destination.join("late"), "late\n").unwrap();
    let error = repo.execute(&force(reviewed)).unwrap_err();
    assert!(error.to_string().contains("changed after review"));
    assert!(destination.join("late").is_file());
    assert!(target_private.join("BISECT_START").is_file());
    assert_eq!(repo.worktrees().unwrap().len(), 3);
    // A content change that keeps both counts equal also requires a fresh review.
    let reviewed = f.removal_plan(&destination);
    fs::write(destination.join("untracked"), "discarded, but longer now\n").unwrap();
    let error = repo.execute(&force(reviewed)).unwrap_err();
    assert!(error.to_string().contains("changed after review"));
    assert_eq!(repo.worktrees().unwrap().len(), 3);

    let branch_oid = f.git(&["rev-parse", "forced"]);
    let refs = f.git(&["show-ref"]);
    let outcome = repo.execute(&force(f.removal_plan(&destination))).unwrap();
    assert!(outcome.message.contains("Force removed worktree"));
    assert!(
        outcome
            .message
            .contains("3 changed or untracked and 1 ignored")
    );
    assert!(outcome.message.contains("branch remains available"));
    assert_eq!(
        fs::symlink_metadata(&destination).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    assert_eq!(
        fs::symlink_metadata(&target_private).unwrap_err().kind(),
        std::io::ErrorKind::NotFound
    );
    let trees = repo.worktrees().unwrap();
    assert_eq!(trees.len(), 2);
    assert!(trees.iter().all(|tree| tree.path != destination));
    assert_eq!(f.git(&["rev-parse", "forced"]), branch_oid);
    assert_eq!(f.git(&["show-ref"]), refs);
    assert_eq!(
        fs::read(f.root.join("tracked")).unwrap(),
        b"kept main edit\n"
    );
    assert_eq!(
        fs::read(sibling.join("untracked")).unwrap(),
        b"kept sibling file\n"
    );
    assert_eq!(f.git(&["show", ":tracked"]), "base");
}

#[test]
fn force_removal_revalidates_ignored_contents_and_replacements() {
    for replace in [false, true] {
        let f = Fixture::new();
        let repo = f.repo();
        fs::write(f.root.join(".git/info/exclude"), "ignored\n").unwrap();
        let destination = f.create("ignored-changes");
        let ignored = destination.join("ignored");
        fs::write(&ignored, "reviewed ignored content\n").unwrap();
        let private = GitRepository::open(&destination)
            .unwrap()
            .git_directories()
            .unwrap()
            .0;
        let index = fs::read(private.join("index")).unwrap();
        let refs = f.git(&["show-ref"]);
        let reviewed = f.removal_plan(&destination);
        assert!(reviewed.force_removal_blocked.is_none());
        assert_eq!(reviewed.ignored_paths, vec![PathBuf::from("ignored")]);
        if replace {
            fs::rename(&ignored, f.destination("old-ignored-file")).unwrap();
        }
        fs::write(&ignored, "new valuable ignored content after review\n").unwrap();
        assert!(repo.execute(&force(reviewed)).is_err());
        assert_eq!(
            fs::read(&ignored).unwrap(),
            b"new valuable ignored content after review\n"
        );
        assert_eq!(fs::read(private.join("index")).unwrap(), index);
        assert_eq!(f.git(&["show-ref"]), refs);
        assert_eq!(repo.worktrees().unwrap().len(), 2);
        // Once those exact bytes have been reviewed, force removal still works.
        repo.execute(&force(f.removal_plan(&destination))).unwrap();
        assert!(!destination.exists());
        assert!(!private.exists());
        assert_eq!(f.git(&["show-ref"]), refs);
        if replace {
            assert_eq!(
                fs::read(f.destination("old-ignored-file")).unwrap(),
                b"reviewed ignored content\n"
            );
        }
    }
}

#[test]
fn force_removal_revalidates_equal_size_contents_with_restored_timestamps() {
    for path in ["tracked", "untracked", "ignored"] {
        let f = Fixture::new();
        let repo = f.repo();
        fs::write(f.root.join(".git/info/exclude"), "ignored\n").unwrap();
        let destination = f.create("same-stat");
        let changed = destination.join(path);
        fs::write(&changed, "reviewed bytes\n").unwrap();
        let reviewed = f.removal_plan(&destination);
        assert!(reviewed.force_removal_blocked.is_none());
        let original = fs::metadata(&changed).unwrap();
        fs::write(&changed, "replaced bytes\n").unwrap();
        fs::File::options()
            .write(true)
            .open(&changed)
            .unwrap()
            .set_times(
                fs::FileTimes::new()
                    .set_accessed(original.accessed().unwrap())
                    .set_modified(original.modified().unwrap()),
            )
            .unwrap();
        let replacement = fs::metadata(&changed).unwrap();
        assert_eq!(original.len(), replacement.len());
        assert_eq!(
            original.modified().unwrap(),
            replacement.modified().unwrap()
        );
        assert!(repo.execute(&force(reviewed)).is_err(), "{path}");
        assert_eq!(fs::read(&changed).unwrap(), b"replaced bytes\n");
        assert_eq!(repo.worktrees().unwrap().len(), 2);
        assert_eq!(git_at(&destination, &["show", ":tracked"]), "base");
    }
}

#[test]
fn force_removal_preserves_nested_repository_inside_tracked_directory() {
    let f = Fixture::new();
    fs::create_dir(f.root.join("owned")).unwrap();
    fs::write(f.root.join("owned/existing"), "tracked outer file\n").unwrap();
    f.git(&["add", "owned/existing"]);
    f.git(&[
        "commit",
        "-m",
        "Track directory before adding nested repository",
    ]);
    let repo = f.repo();
    let destination = f.create("tracked-directory");
    fs::write(destination.join("tracked"), "valuable outer edit\n").unwrap();
    let before_nested = f.removal_plan(&destination);
    let nested = destination.join("owned");
    git_at(&nested, &["init", "-q"]);
    git_at(&nested, &["config", "user.name", "Nested Fixture"]);
    git_at(&nested, &["config", "user.email", "nested@example.invalid"]);
    git_at(&nested, &["config", "commit.gpgSign", "false"]);
    git_at(&nested, &["add", "existing"]);
    git_at(&nested, &["commit", "-qm", "Unique nested commit"]);
    let unique_commit = git_at(&nested, &["rev-parse", "HEAD"]);
    assert!(
        !Command::new("git")
            .arg("-C")
            .arg(&f.root)
            .args(["cat-file", "-e", &unique_commit])
            .output()
            .unwrap()
            .status
            .success()
    );
    let nested_index = fs::read(nested.join(".git/index")).unwrap();
    let reviewed = f.removal_plan(&destination);
    assert!(
        reviewed
            .force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("nested Git repository")
    );
    assert!(repo.execute(&force(before_nested)).is_err());
    assert!(repo.execute(&force(reviewed)).is_err());
    assert_eq!(git_at(&nested, &["rev-parse", "HEAD"]), unique_commit);
    assert_eq!(
        git_at(&nested, &["cat-file", "-t", &unique_commit]),
        "commit"
    );
    assert_eq!(fs::read(nested.join(".git/index")).unwrap(), nested_index);
    assert_eq!(
        fs::read(nested.join("existing")).unwrap(),
        b"tracked outer file\n"
    );
    assert_eq!(
        fs::read(destination.join("tracked")).unwrap(),
        b"valuable outer edit\n"
    );
    assert_eq!(repo.worktrees().unwrap().len(), 2);
}

#[test]
fn force_removal_preserves_ignored_and_untracked_bare_nested_repositories() {
    for ignored in [false, true] {
        let f = Fixture::new();
        let repo = f.repo();
        let destination = f.create("bare-nested");
        let before_nested = f.removal_plan(&destination);
        if ignored {
            fs::write(f.root.join(".git/info/exclude"), "nested.git/\n").unwrap();
        }
        let nested = destination.join("nested.git");
        git_at(
            &destination,
            &["init", "--bare", "-q", nested.to_str().unwrap()],
        );
        git_at(&nested, &["config", "user.name", "Nested Fixture"]);
        git_at(&nested, &["config", "user.email", "nested@example.invalid"]);
        git_at(&nested, &["config", "commit.gpgSign", "false"]);
        let tree = git_at(&nested, &["mktree"]);
        let unique_commit = git_at(
            &nested,
            &[
                "commit-tree",
                &tree,
                "-m",
                "Unique commit in nested bare repository",
            ],
        );
        git_at(
            &nested,
            &["update-ref", "refs/heads/valuable", &unique_commit],
        );
        assert!(
            !Command::new("git")
                .arg("-C")
                .arg(&f.root)
                .args(["cat-file", "-e", &unique_commit])
                .output()
                .unwrap()
                .status
                .success()
        );
        let reviewed = f.removal_plan(&destination);
        assert!(
            reviewed
                .force_removal_blocked
                .as_deref()
                .unwrap()
                .contains("nested Git repository"),
            "ignored={ignored}"
        );
        assert!(repo.execute(&force(before_nested)).is_err());
        assert!(repo.execute(&force(reviewed)).is_err());
        assert_eq!(
            git_at(&nested, &["rev-parse", "refs/heads/valuable"]),
            unique_commit
        );
        assert_eq!(
            git_at(&nested, &["cat-file", "-t", &unique_commit]),
            "commit"
        );
        assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
        assert_eq!(repo.worktrees().unwrap().len(), 2);
    }
}

#[test]
fn force_removal_preserves_case_variant_git_folders_and_ignored_content() {
    for with_repository in [true, false] {
        let f = Fixture::new();
        let repo = f.repo();
        let destination = f.create("case-variant-git");
        let alias = destination.join(".GIT");
        // On a case-insensitive filesystem this names the real .git file,
        // so a distinct .GIT directory cannot exist and this case cannot arise.
        if fs::symlink_metadata(&alias).is_ok() {
            continue;
        }
        let before = f.removal_plan(&destination);
        fs::create_dir(&alias).unwrap();
        fs::write(f.root.join(".git/info/exclude"), ".GIT/\n").unwrap();
        let valuable = alias.join("valuable.bin");
        fs::write(&valuable, b"ignored original bytes").unwrap();
        let nested = alias.join("backup.git");
        let unique_commit = if with_repository {
            git_at(&alias, &["init", "--bare", "-q", "backup.git"]);
            git_at(&nested, &["config", "user.name", "Case Variant Fixture"]);
            git_at(&nested, &["config", "user.email", "case@example.invalid"]);
            git_at(&nested, &["config", "commit.gpgSign", "false"]);
            let tree = git_at(&nested, &["mktree"]);
            let unique = git_at(
                &nested,
                &["commit-tree", &tree, "-m", "Unique case-variant commit"],
            );
            git_at(&nested, &["update-ref", "refs/heads/valuable", &unique]);
            assert!(
                !Command::new("git")
                    .arg("-C")
                    .arg(&f.root)
                    .args(["cat-file", "-e", &unique])
                    .output()
                    .unwrap()
                    .status
                    .success()
            );
            Some(unique)
        } else {
            None
        };
        let reviewed = f.removal_plan(&destination);
        assert!(
            reviewed.force_removal_blocked.is_some(),
            "root .GIT content must not be exempted from inspection; with_repository={with_repository}"
        );
        fs::write(&valuable, b"ignored replacement bytes").unwrap();
        for plan in [before, reviewed, f.removal_plan(&destination)] {
            assert!(repo.execute(&force(plan.clone())).is_err());
            assert!(repo.execute(&remove(plan)).is_err());
        }
        assert_eq!(fs::read(&valuable).unwrap(), b"ignored replacement bytes");
        if let Some(unique) = unique_commit {
            assert_eq!(
                git_at(&nested, &["rev-parse", "refs/heads/valuable"]),
                unique
            );
            assert_eq!(git_at(&nested, &["cat-file", "-t", &unique]), "commit");
        }
        assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
        assert_eq!(repo.worktrees().unwrap().len(), 2);
    }
}

#[cfg(unix)]
#[test]
fn force_removal_does_not_follow_directory_file_or_loop_symlinks() {
    use std::os::unix::fs::symlink;

    let f = Fixture::new();
    let repo = f.repo();
    let external = Fixture::new();
    let external_refs = external.git(&["show-ref"]);
    let external_index = fs::read(external.root.join(".git/index")).unwrap();
    let destination = f.create("symlinks");
    symlink(&external.root, destination.join("external-repository")).unwrap();
    symlink(
        external.root.join("tracked"),
        destination.join("external-file"),
    )
    .unwrap();
    symlink(&destination, destination.join("loop")).unwrap();
    symlink(
        f.destination("missing-target"),
        destination.join("dangling"),
    )
    .unwrap();
    let reviewed = f.removal_plan(&destination);
    assert!(reviewed.force_removal_blocked.is_none());
    // Changes outside the worktree are not part of this deletion and must
    // neither stale its review nor be followed while inspecting or removing it.
    fs::write(external.root.join("tracked"), "new external content\n").unwrap();
    repo.execute(&force(reviewed)).unwrap();
    assert!(!destination.exists());
    assert_eq!(
        fs::read(external.root.join("tracked")).unwrap(),
        b"new external content\n"
    );
    assert_eq!(external.git(&["show-ref"]), external_refs);
    assert_eq!(
        fs::read(external.root.join(".git/index")).unwrap(),
        external_index
    );
    assert_eq!(repo.worktrees().unwrap().len(), 1);
}

#[cfg(unix)]
#[test]
fn force_removal_refuses_special_files_without_opening_them() {
    use std::os::unix::{fs::FileTypeExt, net::UnixListener};

    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("special-file");
    let before_socket = f.removal_plan(&destination);
    let socket = destination.join("service.sock");
    let _listener = UnixListener::bind(&socket).unwrap();
    let reviewed = f.removal_plan(&destination);
    assert!(reviewed.force_removal_blocked.is_some());
    assert!(repo.execute(&force(before_socket)).is_err());
    assert!(repo.execute(&force(reviewed)).is_err());
    assert!(
        fs::symlink_metadata(&socket)
            .unwrap()
            .file_type()
            .is_socket()
    );
    assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
    assert_eq!(repo.worktrees().unwrap().len(), 2);
}

#[test]
fn force_removal_refuses_content_beyond_inspection_limit() {
    let f = Fixture::new();
    let repo = f.repo();
    fs::write(f.root.join(".git/info/exclude"), "large-ignored\n").unwrap();
    let destination = f.create("inspection-limit");
    let before_large_file = f.removal_plan(&destination);
    let large_file = destination.join("large-ignored");
    // A sparse file crosses the per-file review budget without allocating its
    // contents or making this regression expensive to run.
    let size = 64 * 1024 * 1024 + 1;
    fs::File::create(&large_file)
        .unwrap()
        .set_len(size)
        .unwrap();
    let reviewed = f.removal_plan(&destination);
    assert!(reviewed.force_removal_blocked.is_some());
    assert!(repo.execute(&force(before_large_file)).is_err());
    assert!(repo.execute(&force(reviewed)).is_err());
    assert_eq!(fs::metadata(&large_file).unwrap().len(), size);
    assert_eq!(fs::read(destination.join("tracked")).unwrap(), b"base\n");
    assert_eq!(repo.worktrees().unwrap().len(), 2);
}

#[test]
fn force_removal_refuses_main_current_locked_missing_and_held_lock_files() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("protected");
    fs::write(destination.join("untracked"), "kept\n").unwrap();
    let trees = repo.worktrees().unwrap();
    let main = repo.worktree_details(&trees[0]).unwrap();
    assert!(
        main.force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("main worktree")
    );
    assert!(repo.execute(&force(main)).is_err());
    let tree = trees
        .iter()
        .find(|tree| tree.path == destination)
        .unwrap()
        .clone();
    let linked = GitRepository::open(&destination).unwrap();
    let current = linked.worktree_details(&tree).unwrap();
    assert!(
        current
            .force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("currently open")
    );
    assert!(linked.execute(&force(current)).is_err());
    let private = linked.git_directories().unwrap().0;
    for file in ["index.lock", "HEAD.lock", "config.worktree.lock"] {
        let path = private.join(file);
        fs::write(&path, "").unwrap();
        let reviewed = f.removal_plan(&destination);
        assert!(
            reviewed
                .force_removal_blocked
                .as_deref()
                .unwrap()
                .contains("lock file"),
            "{file}"
        );
        assert!(repo.execute(&force(reviewed)).is_err(), "{file}");
        assert!(path.is_file(), "{file}");
        fs::remove_file(path).unwrap();
    }
    // Unfinished bisect state blocks ordinary removal only.
    fs::write(private.join("BISECT_START"), "protected\n").unwrap();
    let reviewed = f.removal_plan(&destination);
    assert!(reviewed.removal_blocked.is_some());
    assert!(reviewed.force_removal_blocked.is_none());
    fs::remove_file(private.join("BISECT_START")).unwrap();
    // A nested repository's commits exist nowhere else. Both an untracked and
    // an ignored nested repository block force removal.
    let nested = destination.join("nested");
    fs::create_dir(&nested).unwrap();
    git_at(&nested, &["init", "-q"]);
    let reviewed = f.removal_plan(&destination);
    assert!(
        reviewed
            .force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("nested Git repository")
    );
    assert!(repo.execute(&force(reviewed)).is_err());
    fs::remove_dir_all(&nested).unwrap();
    f.git(&["config", "core.excludesFile", "/dev/null"]);
    fs::write(f.root.join(".git/info/exclude"), "build/\n").unwrap();
    let ignored_nested = destination.join("build/dep");
    fs::create_dir_all(&ignored_nested).unwrap();
    git_at(&ignored_nested, &["init", "-q"]);
    let reviewed = f.removal_plan(&destination);
    assert_eq!(reviewed.ignored_paths, vec![PathBuf::from("build/dep/")]);
    assert!(
        reviewed
            .force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("nested Git repository")
    );
    assert!(repo.execute(&force(reviewed)).is_err());
    fs::remove_dir_all(destination.join("build")).unwrap();
    f.git(&["worktree", "lock", destination.to_str().unwrap()]);
    let locked = repo
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|tree| tree.path == destination)
        .unwrap();
    let reviewed = repo.worktree_details(&locked).unwrap();
    assert!(
        reviewed
            .force_removal_blocked
            .as_deref()
            .unwrap()
            .contains("locked")
    );
    assert!(repo.execute(&force(reviewed)).is_err());
    f.git(&["worktree", "unlock", destination.to_str().unwrap()]);
    let moved = f.destination("temporarily-away");
    fs::rename(&destination, &moved).unwrap();
    let missing = repo
        .worktrees()
        .unwrap()
        .into_iter()
        .find(|tree| tree.path == destination)
        .unwrap();
    let reviewed = repo.worktree_details(&missing).unwrap();
    assert!(reviewed.missing);
    assert!(reviewed.force_removal_blocked.is_some());
    assert!(repo.execute(&force(reviewed)).is_err());
    fs::rename(&moved, &destination).unwrap();
    assert_eq!(fs::read(destination.join("untracked")).unwrap(), b"kept\n");
    assert!(private.join("index").is_file());
    assert_eq!(repo.worktrees().unwrap().len(), 2);
}

#[test]
fn reflog_recovery_preserves_current_head_index_work_and_refuses_stale_entries() {
    let f = Fixture::new();
    let repo = f.repo();
    let initial = f.git(&["rev-parse", "HEAD"]);
    fs::write(f.root.join("tracked"), "second\n").unwrap();
    f.git(&["commit", "-am", "Second"]);
    let page = repo.reflog("HEAD").unwrap();
    assert_eq!(page.entries[1].oid, initial);
    let plan = repo
        .reflog_recovery_plan(&page.entries[1], "recovery/initial")
        .unwrap();
    fs::write(f.root.join("tracked"), "staged\n").unwrap();
    f.git(&["add", "tracked"]);
    fs::write(f.root.join("tracked"), "independent\n").unwrap();
    let head = f.git(&["rev-parse", "HEAD"]);
    let index = f.git(&["write-tree"]);
    repo.execute(&WriteCommand::RecoverReflog(Arc::new(plan)))
        .unwrap();
    assert_eq!(f.git(&["rev-parse", "recovery/initial"]), initial);
    assert_eq!(f.git(&["rev-parse", "HEAD"]), head);
    assert_eq!(f.git(&["write-tree"]), index);
    assert_eq!(fs::read(f.root.join("tracked")).unwrap(), b"independent\n");
    let plan = repo
        .reflog_recovery_plan(&page.entries[1], "stale-recovery")
        .unwrap();
    f.git(&[
        "update-ref",
        "-m",
        "External reflog update",
        "HEAD",
        &head,
        &head,
    ]);
    // update-ref on an unchanged value need not add an entry; a real commit does.
    f.git(&["commit", "-m", "Third"]);
    assert!(
        repo.execute(&WriteCommand::RecoverReflog(Arc::new(plan)))
            .is_err()
    );
    assert!(
        !repo
            .branches()
            .unwrap()
            .iter()
            .any(|branch| branch.name == "stale-recovery")
    );
}

#[test]
fn reflog_bounds_missing_objects_private_heads_and_symlink_safety() {
    let f = Fixture::new();
    let repo = f.repo();
    let destination = f.create("parallel");
    let linked = GitRepository::open(&destination).unwrap();
    assert_ne!(
        repo.reflog("HEAD").unwrap().entries[0].message,
        linked.reflog("HEAD").unwrap().entries[0].message
    );
    assert_eq!(
        repo.reflog("refs/heads/main").unwrap().entries[0].oid,
        linked.reflog("refs/heads/main").unwrap().entries[0].oid
    );
    assert!(repo.reflog("../../outside").is_err());
    let head = f.git(&["rev-parse", "HEAD"]);
    let missing = "1".repeat(head.len());
    let line = format!(
        "{head} {missing} Fixture <fixture@example.invalid> 1700000000 +0000\tMissing object\n"
    );
    fs::write(
        f.root.join(".git/logs/refs/heads/missing"),
        line.repeat(1001),
    )
    .unwrap();
    let page = repo.reflog("refs/heads/missing").unwrap();
    assert_eq!(page.entries.len(), 1000);
    assert!(page.truncated);
    assert!(
        repo.inspect_reflog_commit(&page.entries[0])
            .unwrap_err()
            .to_string()
            .contains("unavailable")
    );
    assert!(
        repo.reflog_recovery_plan(&page.entries[0], "cannot-recover")
            .is_err()
    );
    #[cfg(unix)]
    {
        fs::remove_file(f.root.join(".git/logs/refs/heads/missing")).unwrap();
        std::os::unix::fs::symlink(
            f.root.join("tracked"),
            f.root.join(".git/logs/refs/heads/missing"),
        )
        .unwrap();
        assert!(repo.reflog("refs/heads/missing").is_err());
    }
}
