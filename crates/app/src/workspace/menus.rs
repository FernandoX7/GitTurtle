use super::*;
use gitturtle_core::{ChangeArea, StatusEntry};
use gpui_kit::component::menu::PopupMenu;
use std::cell::RefCell;

/// What the Git action bar's text ([`GitActionsText`]) is made of, borrowed
/// from the window's state, so a frame compares it with what each kept text
/// was built from without building anything: the bar formatted its edge's
/// lines or its counts with their tooltip, Fetch's, Pull's and Push's
/// tooltips and names, the operation in progress and the branch and target
/// they name in every frame, and copied Targets' fields to read them, only
/// to draw the same text. The text is built again only when one of these
/// changes (`GitTurtle::render_git_actions`); it reads no font, size or
/// width, and holds every form a frame can draw, so a resize, a text size
/// or the compact bar builds nothing. Each field is everything one of the
/// text's builders reads, so a change any of them would show changes this.
#[derive(PartialEq)]
pub(super) struct GitActionsInputs<'a> {
    /// The working status, once read.
    pub(super) status: Option<SyncInputs<'a>>,
    /// Whether a remote is configured, which decides the edge with the
    /// status (`RepositoryEdge::of`).
    pub(super) remotes: bool,
    /// Targets' remote and remote branch, trimmed, which Fetch, Pull and
    /// Push act on.
    pub(super) remote: Cow<'a, str>,
    pub(super) remote_branch: Cow<'a, str>,
    /// The push URL of the configured remote `remote` names, if one does:
    /// Fetch, Pull and Push wait for one, and Targets says where Push goes.
    pub(super) push_url: Option<Cow<'a, str>>,
    /// The running write's label once its spell looks busy, which Fetch,
    /// Pull and Push say in place of their own tooltips.
    pub(super) busy: Option<&'static str>,
    /// Whether the shown tab is marked, which Fetch, Pull and Push refuse
    /// for, saying the mark ahead of any remote or branch from before.
    pub(super) unavailable: bool,
    /// Whether the working status is not read yet, which Fetch, Pull and
    /// Push wait for, saying so (`GitTurtle::working_status_unread`).
    pub(super) reading: bool,
    /// Whether it is not read and no read of it runs, which Fetch, Pull and
    /// Push refuse for, saying so (`GitTurtle::working_status_not_read`).
    pub(super) not_read: bool,
}

/// The parts of the working status the action bar's text shows
/// ([`GitActionsInputs`]).
#[derive(PartialEq)]
pub(super) struct SyncInputs<'a> {
    pub(super) branch: Option<Cow<'a, str>>,
    /// Whether HEAD has a commit, which an unborn branch's edge reads, and
    /// the commit where no branch is checked out, which a detached HEAD's
    /// edge names; another commit on a branch changes neither.
    pub(super) head: bool,
    pub(super) detached: Option<Cow<'a, str>>,
    pub(super) upstream: Option<Cow<'a, str>>,
    pub(super) ahead: u64,
    pub(super) behind: u64,
    pub(super) operation: Option<Cow<'a, str>>,
}

impl GitActionsInputs<'_> {
    /// These inputs as a key a cache keeps, owning what they borrowed.
    pub(super) fn owned(&self) -> GitActionsInputs<'static> {
        let text = |text: &Cow<str>| Cow::Owned(String::from(&**text));
        GitActionsInputs {
            status: self.status.as_ref().map(|status| SyncInputs {
                branch: status.branch.as_ref().map(text),
                head: status.head,
                detached: status.detached.as_ref().map(text),
                upstream: status.upstream.as_ref().map(text),
                ahead: status.ahead,
                behind: status.behind,
                operation: status.operation.as_ref().map(text),
            }),
            remotes: self.remotes,
            remote: text(&self.remote),
            remote_branch: text(&self.remote_branch),
            push_url: self.push_url.as_ref().map(text),
            busy: self.busy,
            unavailable: self.unavailable,
            reading: self.reading,
            not_read: self.not_read,
        }
    }
}

/// What Changes, and Fetch, Pull and Push, say while the shown tab's
/// working status is not read yet ([`GitTurtle::working_status_unread`]).
pub(crate) const READING_WORKING_TREE: &str = "Reading the working tree…";
/// Why Fetch, Pull and Push refuse where the working status is not read and
/// no read of it runs (`GitTurtle::working_status_not_read`), and the way
/// back.
pub(crate) const NOT_READ_REASON: &str = "Working tree not read · Refresh";

/// The Git action bar's text, as [`GitActionsInputs`] make it, each string
/// shared, so a frame hands it to its element without copying it.
pub(super) struct GitActionsText {
    /// The edge's lines, where the repository is at one.
    pub(super) edge: Option<EdgeText>,
    /// The counts' text, where no edge takes their place.
    pub(super) sync: Option<SyncText>,
    /// "… in progress", where an operation is.
    pub(super) operation: Option<SharedString>,
    /// Fetch's, Pull's and Push's, in that order.
    pub(super) actions: [ActionText; 3],
    /// What Targets says under its fields: where Push goes, or that no
    /// remote is configured.
    pub(super) destination: SharedString,
}

/// An edge's lines in each form the bar draws, its glyph and its action
/// (`empty_state::RepositoryEdge`).
pub(super) struct EdgeText {
    pub(super) line: SharedString,
    pub(super) short_line: SharedString,
    pub(super) compact_line: SharedString,
    pub(super) explanation: SharedString,
    pub(super) glyph: Option<&'static str>,
    pub(super) action: Option<crate::empty_state::EdgeAction>,
}

/// The counts' state: its accessible name, its tooltip in the full and the
/// compact bar, and each count in both forms the counts fit in.
pub(super) struct SyncText {
    pub(super) summary: SharedString,
    pub(super) tooltip: SharedString,
    pub(super) compact_tooltip: SharedString,
    pub(super) ahead: Count,
    pub(super) behind: Count,
}

/// A count as a number, and with its word.
pub(super) struct Count {
    pub(super) number: SharedString,
    pub(super) words: SharedString,
}

/// Fetch's, Pull's or Push's tooltip in the full and the compact bar, and
/// its accessible name.
pub(super) struct ActionText {
    pub(super) tooltip: SharedString,
    pub(super) compact_tooltip: SharedString,
    pub(super) name: SharedString,
}

impl GitActionsText {
    /// The text `inputs` make, with the edge they put the repository at.
    pub(super) fn build(
        inputs: &GitActionsInputs,
        edge: Option<crate::empty_state::RepositoryEdge>,
    ) -> Self {
        #[cfg(test)]
        GIT_ACTIONS_TEXT_BUILT.with(|built| built.set(built.get() + 1));
        let status = inputs.status.as_ref();
        let detached = status.is_none_or(|status| status.branch.is_none());
        let branch = status
            .and_then(|status| status.branch.as_deref())
            .unwrap_or("Detached HEAD");
        let (remote, remote_branch) = (&*inputs.remote, &*inputs.remote_branch);
        let target = format!("{remote}/{remote_branch}");
        let edge = edge.map(|edge| EdgeText {
            line: edge.line().into(),
            short_line: edge.short_line().into(),
            compact_line: edge.compact_line().into(),
            explanation: edge.explanation().into(),
            glyph: edge.glyph(),
            action: edge.action(),
        });
        let sync = status.filter(|_| edge.is_none()).map(|status| {
            let explanation = status.upstream.as_ref().map_or_else(
                || "No upstream is configured.".to_owned(),
                |upstream| {
                    format!("Compared with local {upstream}. Fetch to update remote information.")
                },
            );
            let summary = if status.upstream.is_some() {
                format!("{} ahead, {} behind", status.ahead, status.behind)
            } else {
                "No upstream".into()
            };
            let count = |value: u64, word: &str| Count {
                number: value.to_string().into(),
                words: format!("{value} {word}").into(),
            };
            SyncText {
                compact_tooltip: format!("{summary} · {explanation}").into(),
                tooltip: explanation.into(),
                summary: summary.into(),
                ahead: count(status.ahead, "ahead"),
                behind: count(status.behind, "behind"),
            }
        });
        let actions =
            [("fetch", "Fetch"), ("pull", "Pull"), ("push", "Push")].map(|(id, label)| {
                let tooltip: SharedString = if let Some(busy) = inputs.busy {
                    busy.into()
                } else if inputs.unavailable {
                    // The mark's word, as the branch picker says it: the
                    // status is absent, which read as a detached HEAD, and
                    // Fetch named the remote from before.
                    crate::branch_actions::UNAVAILABLE_REASON.into()
                } else if inputs.reading {
                    // No status read yet, which read as a detached HEAD,
                    // and no remotes, as no remote configured.
                    READING_WORKING_TREE.into()
                } else if inputs.not_read {
                    // No status read and none being read, as after a read
                    // that failed, which read as a detached HEAD too.
                    NOT_READ_REASON.into()
                } else if inputs.push_url.is_none() {
                    "No configured remote selected · Check Targets".into()
                } else if id != "fetch" && detached {
                    "Switch to a local branch before pulling or pushing".into()
                } else if id != "fetch" && remote_branch.is_empty() {
                    "Choose a remote branch in Targets".into()
                } else {
                    match id {
                        "fetch" => format!("Fetch from {remote}"),
                        "pull" => format!("Pull {target} into {branch} · fast-forward only"),
                        _ => format!("Push {branch} to {target}"),
                    }
                    .into()
                };
                ActionText {
                    compact_tooltip: format!("{label} · {tooltip}").into(),
                    name: format!("{label}: {tooltip}").into(),
                    tooltip,
                }
            });
        Self {
            operation: (status.and_then(|status| status.operation.as_deref()))
                .map(|operation| format!("{operation} in progress").into()),
            // A marked tab's remote and branch are those from before, which
            // the line once named as where Push goes. With no status read
            // yet, it said "No remote configured" before the read.
            destination: if inputs.unavailable {
                crate::branch_actions::UNAVAILABLE_REASON.into()
            } else if inputs.reading {
                READING_WORKING_TREE.into()
            } else if inputs.not_read {
                NOT_READ_REASON.into()
            } else {
                inputs.push_url.as_deref().map_or_else(
                    || {
                        "No remote configured · branch and commit actions are available locally"
                            .into()
                    },
                    |url| format!("Push to {target} · {}", display_remote_url(url)).into(),
                )
            },
            edge,
            sync,
            actions,
        }
    }
}

/// [`GitActionsText`] by what it was made of, for the inputs drawn lately,
/// so windows and repository tabs drawn in turn, and a state drawn again,
/// such as the one before a write, keep their own.
type GitActionsTextCache =
    RefCell<crate::views::Measured<GitActionsInputs<'static>, Rc<GitActionsText>>>;

thread_local! {
    pub(super) static GIT_ACTIONS_TEXT: GitActionsTextCache = const { RefCell::new(crate::views::Measured::new()) };
}

#[cfg(test)]
thread_local! {
    /// How many times the Git action bar's text was built
    /// ([`GitActionsText::build`]), for a test.
    pub(super) static GIT_ACTIONS_TEXT_BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The line Targets last drew under its fields, for a test to read back.
    pub(crate) static TARGETS_DESTINATION: std::cell::RefCell<Option<SharedString>> =
        const { std::cell::RefCell::new(None) };
}

/// What the composer says it commits to (`GitTurtle::composer_branch`).
#[derive(Clone, Copy)]
pub(super) enum ComposerBranch<'a> {
    /// The branch checked out, or "detached HEAD" where the status read
    /// found none; while that read runs, the branch the accepted snapshot
    /// found checked out.
    Named(&'a str),
    /// The status not read yet and the accepted snapshot found no branch
    /// checked out: no branch and no detached HEAD, as the branch picker
    /// reads "Reading…".
    Reading,
    /// The status not read and no read of it running, as after a read that
    /// failed: no branch and no detached HEAD, as the branch picker reads
    /// "Not read" (`GitTurtle::working_status_not_read`).
    NotRead,
    /// A marked tab, whose branch would be the one from the last read.
    Unavailable,
}

impl<'a> ComposerBranch<'a> {
    /// The branch named, if any.
    pub(super) fn name(self) -> Option<&'a str> {
        match self {
            Self::Named(branch) => Some(branch),
            Self::Reading | Self::NotRead | Self::Unavailable => None,
        }
    }

    /// The heading where it names its branch: "Commit to" that branch; one
    /// that claims none while the status is read; on a marked tab, the
    /// mark's reason as the branch picker says it.
    pub(super) fn heading(self) -> String {
        match self {
            Self::Named(branch) => format!("Commit to {branch}"),
            Self::Reading | Self::NotRead => "Create a commit".to_owned(),
            Self::Unavailable => crate::branch_actions::UNAVAILABLE_REASON.to_owned(),
        }
    }

    /// The wide composer's branch line, in the branch picker's word.
    pub(super) fn line(self) -> &'a str {
        match self {
            Self::Named(branch) => branch,
            Self::Reading => crate::branch_actions::READING,
            Self::NotRead => crate::branch_actions::NOT_READ,
            Self::Unavailable => crate::branch_actions::UNAVAILABLE,
        }
    }

    /// Commit's detail: where it commits, or why it says nowhere.
    pub(super) fn detail(self) -> String {
        match self {
            Self::Named(branch) => format!("Commit staged changes to {branch}"),
            Self::Reading => READING_WORKING_TREE.to_owned(),
            Self::NotRead => NOT_READ_REASON.to_owned(),
            Self::Unavailable => crate::branch_actions::UNAVAILABLE_REASON.to_owned(),
        }
    }
}

/// `input`'s text without the whitespace around it, borrowed from its rope
/// where the rope keeps it in one piece, as it keeps a field's few words, so
/// a frame reads a field without the two copies `InputState::value` makes.
pub(super) fn field_text(input: &InputState) -> Cow<'_, str> {
    match input.text().as_str() {
        Some(text) => Cow::Borrowed(text.trim()),
        None => Cow::Owned(input.text().to_string().trim().to_owned()),
    }
}

/// The space beside a labelled toolbar action's content: the 0.75 rem it took
/// as `px_3` at the root rem the app sets, the interface text's 13 px.
/// The file row a Working Changes menu acts on: its status entry and whether
/// it is the staged row.
#[derive(Clone)]
pub(crate) struct MenuRow {
    pub(crate) entry: StatusEntry,
    pub(crate) staged: bool,
    pub(crate) selected_paths: Vec<PathBuf>,
}

impl MenuRow {
    pub(crate) fn area(&self) -> ChangeArea {
        if self.staged {
            ChangeArea::Staged
        } else {
            ChangeArea::Unstaged
        }
    }
}

/// The Working Changes row a keyboard menu acts on (`GitTurtle::file_menu_row`).
pub(crate) struct WorkingMenu {
    /// Its file as the menu's items were last built from it, by path and
    /// group.
    pub(crate) target: MenuRow,
    /// Why a write refused the items as they were last built, which each
    /// states (`GitTurtle::menu_wait`), or `None` where none did: built
    /// again as that changes, so an ended write is named no more once its
    /// status read is all the items wait for.
    pub(crate) wait: Option<native_accessibility::MenuWait>,
    /// Why the items were built refused while the rows were prepared, which
    /// each states (`GitTurtle::working_rows_wait`), or `None` where they
    /// were not: the rows' landing builds them again, and so does a change
    /// of that reason meanwhile.
    pub(crate) waiting: Option<&'static str>,
}

/// A Working Changes file row's element ID: its group and its path's bytes,
/// all of them, so `sub` and `sub/`, which `Path` holds equal, are two rows,
/// and a name that is not UTF-8 keeps every byte. The state GPUI keeps for
/// the row, its open right-click menu among it, stays with the file as rows
/// come or go around it, and goes with the row when the file leaves the
/// list. Keyed by the file's index in the status, a menu open on a row
/// passed to the next row when a refresh took an earlier file away, its
/// items still acting on the file it was opened on. The bytes are written
/// as text one way only: valid UTF-8 as itself with each backslash doubled,
/// and any other byte as `\xNN`.
pub(crate) fn working_row_id(path: &std::path::Path, area: ChangeArea) -> ElementId {
    use std::fmt::Write as _;
    let mut id = String::from(match area {
        ChangeArea::Staged => "staged-file:",
        ChangeArea::Unstaged => "unstaged-file:",
    });
    for chunk in path.as_os_str().as_encoded_bytes().utf8_chunks() {
        for c in chunk.valid().chars() {
            if c == '\\' {
                id.push('\\');
            }
            id.push(c);
        }
        for byte in chunk.invalid() {
            let _ = write!(id, "\\x{byte:02x}");
        }
    }
    ElementId::Name(id.into())
}

/// The element IDs of the rows of one status's files, made as the list
/// first draws each row and reused in every frame after, a clone of a
/// shared string, until the rows show another status
/// (`GitTurtle::working_row_key`). The status is held weakly, which keeps
/// its allocation, so another status never takes its address.
#[derive(Default)]
pub(crate) struct WorkingRowIds {
    status: std::sync::Weak<gitturtle_core::RepositoryStatus>,
    ids: HashMap<(usize, bool), ElementId>,
}

impl WorkingRowIds {
    /// The ID of the row of `status`'s `index`th file in `area`.
    pub(crate) fn get(
        &mut self,
        status: &Arc<gitturtle_core::RepositoryStatus>,
        index: usize,
        area: ChangeArea,
    ) -> ElementId {
        if !std::ptr::eq(self.status.as_ptr(), Arc::as_ptr(status)) {
            self.status = Arc::downgrade(status);
            self.ids.clear();
        }
        self.ids
            .entry((index, area == ChangeArea::Staged))
            .or_insert_with(|| working_row_id(&status.entries[index].path, area))
            .clone()
    }
}

/// What a Working row's menu item states beside it while the rows of a newer
/// status are prepared, as a read of it lands.
pub(crate) const REFRESHING_ROWS: &str = "Refreshing…";
/// What it states while the rows the filter's query or the Directories
/// grouping shows are prepared, as the list says "Filtering working paths…"
/// until the first of them land.
pub(crate) const FILTERING_ROWS: &str = "Filtering…";
/// Why a control acting on the listed files waits while a newer status's
/// rows are prepared, in its accessible name at once and its tooltip once
/// it dims (`GitTurtle::rows_wait`).
pub(crate) const REFRESHING_ROWS_REASON: &str = "Wait for the file list to refresh";
/// Why it waits while the rows of the filter's query or the Directories
/// grouping are prepared.
pub(crate) const FILTERING_ROWS_REASON: &str = "Wait for the filter to finish";

/// A Working Changes file row's menu, which a right-click on the row and
/// Shift-F10 or the Menu key on the list's cursor row open alike. It leads
/// with Stage or Unstage at every width, whether or not the row draws that
/// control, so one row's menu reads the same however wide the window is.
/// Each item acts only on the repository the menu was built for, and
/// on its file by path: a Stage or Unstage departs from where the file's row
/// stands when it acts, which rows coming or going before it may have moved
/// since the menu opened. `wait`, a write or what it reads after it
/// (`GitTurtle::menu_wait`), refuses every item; so does `waiting`, while the
/// rows are prepared (`GitTurtle::working_rows_wait`), whatever else an item
/// waits for. Each item they refuse states why, as every menu's items do
/// (`native_accessibility::waiting_item`): the write's or the rows' label at
/// its row's end and, in its accessible name, "Stage, available when staging
/// file finishes" or "…, available when filtering finishes"; an item the row
/// cannot take states its own condition instead, as an item a row cannot take
/// does.
#[expect(clippy::too_many_arguments)]
pub(crate) fn working_row_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    target: MenuRow,
    wait: Option<native_accessibility::MenuWait>,
    waiting: Option<&'static str>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let MenuRow {
        entry,
        staged,
        selected_paths,
    } = target;
    let preparing = waiting.is_some();
    let wait = waiting.map(native_accessibility::MenuWait::named).or(wait);
    let item = |label: &'static str, refused: bool| {
        native_accessibility::waiting_item(label, refused && !preparing, wait)
    };
    let discard_owner = owner.clone();
    let discard_repository = repository.clone();
    let discard_entry = entry.clone();
    let stage_owner = owner.clone();
    let stage_repository = repository.clone();
    let paths = entry.paths();
    let path = entry.path.clone();
    let menu = menu.item(
        item(if staged { "Unstage" } else { "Stage" }, false).on_click(move |_, window, cx| {
            let _ = stage_owner.update(cx, |this, cx| {
                if this.path == stage_repository {
                    let area = if staged {
                        ChangeArea::Staged
                    } else {
                        ChangeArea::Unstaged
                    };
                    if let Some(row) = this.working_row_position(&path, area) {
                        if this.operation_busy.is_none() {
                            this.hold_still_pointer(row, window);
                        }
                        this.depart_working_row(row, window, cx);
                    }
                    this.stage_working_paths(paths.clone(), &path, staged, window, cx);
                }
            });
        }),
    );
    let ignore = if entry.untracked || preparing {
        item("Ignore…", staged)
    } else {
        native_accessibility::detailed_item("Ignore…", "Untracked files only")
    };
    let discard = if discard_entry.conflicted && !preparing {
        native_accessibility::detailed_item("Discard changes…", "After conflict resolution")
    } else if discard_entry.is_untracked_directory() {
        if preparing {
            item("Delete untracked folder…", false)
        } else {
            native_accessibility::detailed_item(
                "Delete untracked folder…",
                "Remove outside this app",
            )
        }
    } else if discard_entry.untracked {
        item("Delete untracked file…", false)
    } else {
        item("Discard changes…", false)
    };
    let ignore_owner = owner.clone();
    let ignore_repository = repository.clone();
    let ignore_entry = entry.clone();
    let sub_owner = owner;
    let sub_repo = repository;
    let sub_entry = entry;
    menu.item(ignore.on_click(move |_, window, cx| {
        let _ = ignore_owner.update(cx, |this, cx| {
            if this.path == ignore_repository {
                this.open_ignore(ignore_entry.clone(), window, cx);
            }
        });
    }))
    .item(discard.on_click(move |_, window, cx| {
        let _ = discard_owner.update(cx, |this, cx| {
            if this.path == discard_repository {
                this.open_discard(discard_entry.clone(), window, cx);
            }
        });
    }))
    .submenu("More", window, cx, move |mut sub, _, _| {
        let sub_item = |label: &'static str, refused: bool| {
            native_accessibility::waiting_item(label, refused && !preparing, wait)
        };
        if selected_paths.len() > 1 {
            let count = selected_paths.len();
            let stash_owner = sub_owner.clone();
            let stash_repo = sub_repo.clone();
            let stash_paths = selected_paths.clone();
            let multi_owner = sub_owner.clone();
            let multi_repo = sub_repo.clone();
            let multi_paths = selected_paths.clone();
            sub = sub
                .item(
                    native_accessibility::waiting_item(
                        format!("Stash {count} selected files…"),
                        false,
                        wait,
                    )
                    .on_click(move |_, window, cx| {
                        let _ = stash_owner.update(cx, |this, cx| {
                            if this.path == stash_repo && this.page == AppPage::Repository {
                                this.open_stash_selected(stash_paths.clone(), window, cx);
                            }
                        });
                    }),
                )
                .item(
                    native_accessibility::waiting_item(
                        format!("Discard {count} selected files…"),
                        false,
                        wait,
                    )
                    .on_click(move |_, window, cx| {
                        let _ = multi_owner.update(cx, |this, cx| {
                            if this.path == multi_repo
                                && this.page == AppPage::Repository
                                && let Some(status) = &this.work_status
                            {
                                let entries: Vec<StatusEntry> = status
                                    .entries
                                    .iter()
                                    .filter(|e| {
                                        multi_paths.iter().any(|p| {
                                            crate::working_selection::same_path(p, &e.path)
                                        })
                                    })
                                    .cloned()
                                    .collect();
                                if !entries.is_empty() {
                                    this.open_multi_discard(entries, window, cx);
                                }
                            }
                        });
                    }),
                )
                .separator();
        } else if !sub_entry.untracked && !sub_entry.conflicted {
            let stash_owner = sub_owner.clone();
            let stash_repo = sub_repo.clone();
            let stash_path = sub_entry.path.clone();
            sub = sub
                .item(
                    sub_item("Stash this file…", false).on_click(move |_, window, cx| {
                        let _ = stash_owner.update(cx, |this, cx| {
                            if this.path == stash_repo && this.page == AppPage::Repository {
                                this.open_stash_selected(vec![stash_path.clone()], window, cx);
                            }
                        });
                    }),
                )
                .separator();
        }
        {
            let open_owner = sub_owner.clone();
            let open_repo = sub_repo.clone();
            let open_path = sub_entry.path.clone();
            sub = sub.item(
                gpui_kit::component::menu::PopupMenuItem::new("Open in editor").on_click(
                    move |_, window, cx| {
                        let _ = open_owner.update(cx, |this, cx| {
                            if this.path == open_repo && this.page == AppPage::Repository {
                                this.open_repo_file_in_editor(open_path.clone(), None, window, cx);
                            }
                        });
                    },
                ),
            );
        }
        {
            let reveal_owner = sub_owner.clone();
            let reveal_repo = sub_repo.clone();
            let reveal_path = sub_entry.path.clone();
            let reveal_label = if cfg!(target_os = "macos") {
                "Reveal in Finder"
            } else {
                "Reveal in file manager"
            };
            sub = sub.item(
                gpui_kit::component::menu::PopupMenuItem::new(reveal_label).on_click(
                    move |_, window, cx| {
                        let _ = reveal_owner.update(cx, |this, cx| {
                            if this.path == reveal_repo && this.page == AppPage::Repository {
                                this.reveal_repo_file_in_manager(reveal_path.clone(), window, cx);
                            }
                        });
                    },
                ),
            );
        }
        {
            let copy_path = sub_entry.path.to_string_lossy().into_owned();
            sub = sub.item(
                gpui_kit::component::menu::PopupMenuItem::new("Copy path").on_click(
                    move |_, window, cx| {
                        crate::copy_feedback::copy(
                            window,
                            cx,
                            None,
                            "file path",
                            copy_path.clone(),
                        );
                    },
                ),
            );
        }
        if !sub_entry.untracked {
            let hist_owner = sub_owner.clone();
            let hist_repo = sub_repo.clone();
            let hist_path = sub_entry.path.clone();
            sub = sub
                .separator()
                .item(
                    sub_item("File history…", false).on_click(move |_, window, cx| {
                        let _ = hist_owner.update(cx, |this, cx| {
                            if this.path == hist_repo && this.page == AppPage::Repository {
                                let anchor = this
                                    .work_status
                                    .as_ref()
                                    .and_then(|s| s.head.clone())
                                    .unwrap_or_else(|| "HEAD".into());
                                this.open_file_history_at(anchor, hist_path.clone(), window, cx);
                            }
                        });
                    }),
                );
            let blame_owner = sub_owner.clone();
            let blame_repo = sub_repo.clone();
            let blame_path = sub_entry.path.clone();
            sub = sub.item(sub_item("Blame…", false).on_click(move |_, window, cx| {
                let _ = blame_owner.update(cx, |this, cx| {
                    if this.path == blame_repo
                        && this.page == AppPage::Repository
                        && let Some(index) = this
                            .work_status
                            .as_ref()
                            .and_then(|s| s.entries.iter().position(|e| e.path == blame_path))
                    {
                        this.open_blame(index, window, cx);
                    }
                });
            }));
        }
        sub
    })
}

pub(super) fn action_inset() -> Pixels {
    appearance::ui_text(13.) * 0.75
}

/// The Git writes that confirm on the control that asked for them
/// ([`GitTurtle::write_from`]): each control's icon at rest and the word it
/// reads once Git reports success, after the check or, in the action bar's
/// labelled Fetch, Pull and Push, alone (`copy_feedback::Fit`).
pub(crate) mod confirmations {
    use crate::copy_feedback::{Action, Mark};
    use gitturtle_core::{BranchCommand, ChangeArea, WriteCommand};
    use std::path::{Path, PathBuf};

    /// A file row's control in Staged, which unstages at rest and reads
    /// Staged once that file's Stage succeeded.
    pub(crate) const STAGED_FILE: Action = Action {
        icon: "minus",
        done: "Staged",
        state: "staged",
    };
    /// A file row's control in Unstaged, which stages at rest and reads
    /// Unstaged once that file's Unstage succeeded.
    pub(crate) const UNSTAGED_FILE: Action = Action {
        icon: "plus",
        done: "Unstaged",
        state: "unstaged",
    };
    pub(crate) const STAGE_ALL: Action = Action {
        icon: "plus",
        done: "Staged",
        state: "staged",
    };
    pub(crate) const UNSTAGE_ALL: Action = Action {
        icon: "minus",
        done: "Unstaged",
        state: "unstaged",
    };
    pub(crate) const FETCH: Action = Action {
        icon: "fetch",
        done: "Fetched",
        state: "fetched",
    };
    pub(crate) const PULL: Action = Action {
        icon: "pull",
        done: "Pulled",
        state: "pulled",
    };
    pub(crate) const PUSH: Action = Action {
        icon: "push",
        done: "Pushed",
        state: "pushed",
    };
    pub(crate) const CREATE: Action = Action {
        icon: "branch-add",
        done: "Created",
        state: "created",
    };
    pub(crate) const SWITCH: Action = Action {
        icon: "branch",
        done: "Switched",
        state: "switched",
    };

    /// The control of `path`'s row in `area` of `repository`'s working
    /// changes. A file staged arrives in Staged, so its Stage confirms on the
    /// control of its row there, the row it moved to, and an Unstage on its
    /// row in Unstaged.
    pub(crate) fn file(repository: &Option<PathBuf>, path: &Path, area: ChangeArea) -> Mark {
        Mark::per_subject(
            match area {
                ChangeArea::Staged => "staged-file-action",
                ChangeArea::Unstaged => "unstaged-file-action",
            },
            (repository, path),
        )
    }

    /// Stage all, or in Staged Unstage all, of `repository`.
    pub(crate) fn all(repository: &Option<PathBuf>, area: ChangeArea) -> Mark {
        Mark::new(
            match area {
                ChangeArea::Staged => "unstage-all",
                ChangeArea::Unstaged => "stage-all",
            },
            repository,
        )
    }

    /// The action bar's Fetch, Pull or Push (`id`) of `repository` toward
    /// `target`, its remote and branches, so changing Targets leaves the
    /// next target's control at rest.
    pub(crate) fn sync(id: &'static str, repository: &Option<PathBuf>, target: &[&str]) -> Mark {
        Mark::new(id, (repository, target))
    }

    /// Targets' Create (`create-branch`) or Switch (`checkout-branch`) of
    /// `repository`, whose name field empties once the branch is created.
    pub(crate) fn branch_form(id: &'static str, repository: &Option<PathBuf>) -> Mark {
        Mark::new(id, repository)
    }

    /// The branch picker while it shows `branch` of `repository`: a switch
    /// chosen from its menu confirms once the picker names that branch.
    pub(crate) fn picker(repository: &Option<PathBuf>, branch: &str) -> Mark {
        Mark::new("current-branch", (repository, branch))
    }

    /// The branch picker while it shows `branch` of `repository`, a tracking
    /// branch just created and switched to: it reads [`CREATE`]'s word
    /// rather than [`SWITCH`]'s.
    pub(crate) fn picker_created(repository: &Option<PathBuf>, branch: &str) -> Mark {
        Mark::new("current-branch", (repository, branch, CREATE.state))
    }

    /// Where a write confirms once Git reports success
    /// (`GitTurtle::write_from`); a write with none keeps the window-wide
    /// notice.
    #[derive(Clone, Debug)]
    pub(crate) enum Origin {
        /// The control that asked reads its word, the outcome is announced
        /// once and the status line records it.
        Control(Mark),
        /// No control reads anything: the outcome is announced once and the
        /// status line records it.
        StatusLine,
    }

    impl Origin {
        pub(crate) fn mark(self) -> Option<Mark> {
            match self {
                Self::Control(mark) => Some(mark),
                Self::StatusLine => None,
            }
        }
    }

    impl From<Mark> for Origin {
        fn from(mark: Mark) -> Self {
            Self::Control(mark)
        }
    }

    /// Where a write confirmed in a review dialog (`confirm_git_write`)
    /// confirms in `repository`. A tracking branch, created from the branch
    /// picker's menu or a remote branch's details, confirms on the picker
    /// once the picker names it where Git switched to it, and otherwise in
    /// the status line; every other reviewed write keeps the window-wide
    /// notice (`None`).
    pub(crate) fn reviewed(repository: &Option<PathBuf>, command: &WriteCommand) -> Option<Origin> {
        match command {
            WriteCommand::Branch(branch) => match branch.as_ref() {
                BranchCommand::CreateTracking { plan } if plan.checkout => {
                    Some(picker_created(repository, &plan.name).into())
                }
                BranchCommand::CreateTracking { .. } => Some(Origin::StatusLine),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The action bar's labelled Fetch, Pull or Push frame, 34 px high, without
/// content: `copy_feedback::confirming` draws its icon and label, `gap_2`
/// apart as the kit's medium Button sets them.
pub(crate) fn action_frame(id: impl Into<ElementId>) -> Button {
    Button::new(id)
        .secondary()
        .h(crate::appearance::ui_size(34.))
        .px(action_inset())
        .text_size(crate::appearance::ui_text(12.))
        .font_weight(FontWeight::MEDIUM)
}

pub(super) fn action_field_label(label: &'static str, color: u32) -> impl IntoElement {
    div()
        .text_size(crate::appearance::ui_text(10.))
        .text_color(rgb(color))
        .font_weight(FontWeight::MEDIUM)
        .child(label)
}

/// How the Working list brings the selected file's row into view, where it
/// was in view, as the rows of a read that changed them land. A write's own
/// read centres it where the write moved it out of view, so it lands with
/// context around it, and the quiet read a write asks for leaves the list on
/// the rows being read. A read from outside the app, Refresh's or the local
/// watcher's, moves the list only as far as shows the row, whether or not
/// the rows' number changed: one file leaving Unstaged for Staged keeps it.
pub(crate) fn working_follow(quiet: bool, from_write: bool) -> Option<ScrollStrategy> {
    match (from_write, quiet) {
        (false, _) => Some(ScrollStrategy::Nearest),
        (true, false) => Some(ScrollStrategy::Center),
        (true, true) => None,
    }
}

pub(crate) fn retained_area(
    preferred: ChangeArea,
    staged: bool,
    unstaged: bool,
) -> Option<ChangeArea> {
    match preferred {
        ChangeArea::Staged if staged => Some(ChangeArea::Staged),
        ChangeArea::Unstaged if unstaged => Some(ChangeArea::Unstaged),
        _ if staged => Some(ChangeArea::Staged),
        _ if unstaged => Some(ChangeArea::Unstaged),
        _ => None,
    }
}

pub(super) fn remote_defaults(
    status: &gitturtle_core::RepositoryStatus,
    remotes: &[gitturtle_core::Remote],
) -> (String, String) {
    if let Some(upstream) = &status.upstream
        && let Some((remote, branch)) = remotes
            .iter()
            .filter_map(|remote| {
                upstream
                    .strip_prefix(&format!("{}/", remote.name))
                    .map(|branch| (remote, branch))
            })
            .max_by_key(|(remote, _)| remote.name.len())
    {
        return (remote.name.clone(), branch.into());
    }
    let remote = remotes
        .iter()
        .find(|remote| remote.name == "origin")
        .or(remotes.first())
        .map(|remote| remote.name.clone())
        .unwrap_or_default();
    (remote, status.branch.clone().unwrap_or_default())
}

pub(crate) fn display_remote_url(url: &str) -> String {
    let cleaned = gitturtle_core::strip_bidi_controls(url);
    let without_query = cleaned.split(['?', '#']).next().unwrap_or(cleaned.as_ref());
    if let Some((scheme, remainder)) = without_query.split_once("://") {
        let (authority, path) = remainder
            .split_once('/')
            .map(|(authority, path)| (authority, format!("/{path}")))
            .unwrap_or((remainder, String::new()));
        let host = authority
            .rsplit_once('@')
            .map_or(authority, |(_, host)| host);
        format!("{scheme}://{host}{path}")
    } else {
        without_query.into()
    }
}
