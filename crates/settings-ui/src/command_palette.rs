//! A bounded registry of native workflows. Highlighting a command is inert;
//! activation rechecks the current context before invoking its existing handler.

use crate::shortcuts::{self, Listed, ShortcutId};
use gitturtle_core::{ChangeArea, FileChange, StatusEntry};
use gitturtle_ui::{
    ClearSearch,
    a11y::{self as native_accessibility, LiveRegion as _},
    actions::*,
    appearance::{self, palette},
    controls::button,
    menu,
};
use gpui_kit::{
    component::{
        Disableable, Theme, WindowExt,
        dialog::DialogFooter,
        input::{Input, InputEvent, InputState},
        tooltip::Tooltip,
    },
    prelude::FluentBuilder,
    *,
};
use std::{path::PathBuf, rc::Rc};

#[cfg(test)]
#[path = "command_palette_tests.rs"]
mod command_palette_tests;

pub const UNAVAILABLE_REASON: &str = "Repository unavailable";
pub const READING_WORKING_TREE: &str = "Reading the working tree…";
pub const NOT_READ_REASON: &str = "Working tree not read · Refresh";
pub const REFRESHING_ROWS_REASON: &str = "Wait for the file list to refresh";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandId {
    NextRepositoryTab,
    PreviousRepositoryTab,
    CloseRepositoryTab,
    MoveRepositoryTabLeft,
    MoveRepositoryTabRight,
    LocalWorkspaces,
    PinRepository,
    Projects,
    Open,
    History,
    Changes,
    QuickOpen,
    Compare,
    JumpToHead,
    JumpToRevision,
    FetchPrune,
    FetchAll,
    FetchAllPrune,
    PullWithOptions,
    CommitAndPush,
    ApplyPatch,
    ExportRangePatch,
    StartBisect,
    SearchPdfDocument,
    ToggleDiffWordWrap,
    DiffAlgorithmPatience,
    DiffAlgorithmMyers,
    DiffAlgorithmHistogram,
    TabWidth2,
    TabWidth4,
    TabWidth8,
    RunCustomCommand,
    Branch,
    Worktrees,
    Tags,
    Stashes,
    GitHub,
    Reflog,
    Rebase,
    RewriteReview,
    FileHistory,
    Blame,
    Profiles,
    Appearance,
    Settings,
    RecoveryDrafts,
    Activity,
    Refresh,
    Search,
    Sidebar,
    ProjectPane,
    EarlierGraphLanes,
    LaterGraphLanes,
    Editor,
    Terminal,
    Reveal,
    Help,
    Palette,
    About,
    CheckForUpdates,
}

#[derive(Clone, Copy)]
pub struct CommandSpec {
    pub id: CommandId,
    pub label: &'static str,
    keywords: &'static str,
    pub shortcut: Option<ShortcutId>,
}

macro_rules! command {
    ($id:ident, $label:literal, $keywords:literal, $shortcut:expr) => {
        CommandSpec {
            id: CommandId::$id,
            label: $label,
            keywords: $keywords,
            shortcut: $shortcut,
        }
    };
}

pub const COMMANDS: &[CommandSpec] = &[
    command!(
        NextRepositoryTab,
        "Next repository tab",
        "tabs switch worktree",
        Some(ShortcutId::NextTab)
    ),
    command!(
        PreviousRepositoryTab,
        "Previous repository tab",
        "tabs switch worktree",
        Some(ShortcutId::PreviousTab)
    ),
    command!(
        CloseRepositoryTab,
        "Close repository tab",
        "tabs close",
        Some(ShortcutId::CloseTab)
    ),
    command!(
        MoveRepositoryTabLeft,
        "Move repository tab left",
        "tabs reorder earlier",
        None
    ),
    command!(
        MoveRepositoryTabRight,
        "Move repository tab right",
        "tabs reorder later",
        None
    ),
    command!(
        LocalWorkspaces,
        "Local workspaces and pinned repositories…",
        "tabs groups organize pin library",
        None
    ),
    command!(
        PinRepository,
        "Pin or unpin this repository",
        "tabs library favorite",
        None
    ),
    command!(
        GitHub,
        "GitHub pull requests…",
        "github collaboration PR review comment create draft account",
        None
    ),
    command!(
        EarlierGraphLanes,
        "Show earlier graph lanes",
        "graph horizontal left overflow",
        None
    ),
    command!(
        LaterGraphLanes,
        "Show later graph lanes",
        "graph horizontal right overflow",
        None
    ),
    command!(
        Projects,
        "Go to Projects",
        "hub home repositories recent",
        Some(ShortcutId::Projects)
    ),
    command!(
        Open,
        "Open a repository…",
        "folder project choose browse",
        Some(ShortcutId::Open)
    ),
    command!(
        History,
        "Go to History",
        "commits graph log",
        Some(ShortcutId::History)
    ),
    command!(
        Changes,
        "Go to Working Changes",
        "status stage unstage commit composer",
        Some(ShortcutId::Changes)
    ),
    command!(
        QuickOpen,
        "Quick Open File…",
        "find path source tracked",
        Some(ShortcutId::QuickOpen)
    ),
    command!(
        Compare,
        "Compare revisions…",
        "diff branch tag commit before after",
        Some(ShortcutId::Compare)
    ),
    command!(
        JumpToHead,
        "Jump to HEAD",
        "head current commit tip jump",
        Some(ShortcutId::JumpToHead)
    ),
    command!(
        JumpToRevision,
        "Jump to commit or ref…",
        "goto sha hash branch tag revision commit",
        Some(ShortcutId::JumpToRevision)
    ),
    command!(
        FetchPrune,
        "Fetch remote (prune)",
        "fetch remote prune stale tracking branches",
        None
    ),
    command!(
        FetchAll,
        "Fetch all remotes",
        "fetch all remotes sync network",
        None
    ),
    command!(
        FetchAllPrune,
        "Fetch all remotes (prune)",
        "fetch all remotes prune stale tracking branches",
        None
    ),
    command!(
        Branch,
        "Manage current branch…",
        "rename delete upstream tracking checkout switch",
        None
    ),
    command!(
        Worktrees,
        "Manage worktrees…",
        "linked create add remove open",
        None
    ),
    command!(
        Tags,
        "Browse and manage tags…",
        "annotate release create delete push",
        None
    ),
    // Named as the Working Changes Actions menu's item, which opens the
    // same Stashes.
    command!(
        Stashes,
        "Browse stashes…",
        "stash saved shelve apply pop drop restore",
        None
    ),
    command!(
        Reflog,
        "Browse reflog and recover a commit…",
        "lost undo history recovery",
        None
    ),
    command!(
        Rebase,
        "Review an interactive rebase…",
        "rewrite reorder squash fixup drop reword",
        None
    ),
    command!(
        RewriteReview,
        "Review rewritten branch series…",
        "rebase original changed commits publish force lease push",
        None
    ),
    command!(
        FileHistory,
        "Open selected file history",
        "path log rename previous revisions",
        None
    ),
    command!(
        Blame,
        "Show selected file attribution",
        "blame author annotate line history",
        None
    ),
    command!(
        Profiles,
        "Manage Git profiles…",
        "personal work author name email identity signing",
        None
    ),
    command!(
        Appearance,
        "Change appearance and themes…",
        "braden daylight light dark density interface code text size",
        None
    ),
    command!(
        Settings,
        "Open Settings",
        "preferences editor default branch configuration",
        Some(ShortcutId::Settings)
    ),
    command!(
        RecoveryDrafts,
        "Recover saved conflict and rebase drafts…",
        "unfinished text restart restore copy",
        None
    ),
    command!(
        Activity,
        "Show GitTurtle activity…",
        "operations errors cancelled outcomes",
        Some(ShortcutId::Activity)
    ),
    command!(
        Refresh,
        "Refresh local repository state",
        "reload status refs files",
        Some(ShortcutId::Refresh)
    ),
    command!(
        Search,
        "Search commits",
        "find message author email hash",
        Some(ShortcutId::Search)
    ),
    command!(
        Sidebar,
        "Toggle repository sidebar",
        "navigation branches references hide show",
        Some(ShortcutId::Sidebar)
    ),
    command!(
        ProjectPane,
        "Show or hide the project list",
        "projects pane groups library sidebar toggle",
        Some(ShortcutId::ProjectPane)
    ),
    command!(
        Editor,
        "Open repository in editor",
        "external ide code omarchy",
        None
    ),
    command!(
        Terminal,
        "Open repository in terminal",
        "shell console command line",
        None
    ),
    command!(
        Reveal,
        "Reveal repository in file manager",
        "finder folder external",
        None
    ),
    command!(
        Help,
        "Show keyboard shortcuts",
        "help keys commands",
        Some(ShortcutId::Help)
    ),
    command!(
        Palette,
        "Command Palette…",
        "search all commands actions",
        Some(ShortcutId::Palette)
    ),
    command!(
        About,
        "About GitTurtle",
        "version build native git client",
        None
    ),
    command!(
        CheckForUpdates,
        "Check for Updates…",
        "update upgrade version release new latest check",
        None
    ),
    command!(
        PullWithOptions,
        "Pull with options…",
        "pull strategy merge rebase fast-forward remote sync",
        None
    ),
    command!(
        CommitAndPush,
        "Commit & Push",
        "commit staged push remote sync",
        None
    ),
    command!(
        ApplyPatch,
        "Apply .patch file…",
        "patch apply diff three-way index import",
        None
    ),
    command!(
        ExportRangePatch,
        "Export comparison as .patch…",
        "format-patch export diff range save",
        None
    ),
    command!(
        StartBisect,
        "Start git bisect…",
        "bisect regression good bad binary search",
        None
    ),
    command!(
        SearchPdfDocument,
        "Search PDF document…",
        "pdf find search pages text",
        None
    ),
    command!(
        ToggleDiffWordWrap,
        "Toggle diff word wrap",
        "diff wrap lines soft wrap editor",
        None
    ),
    command!(
        DiffAlgorithmPatience,
        "Use Patience diff",
        "diff patience line matching",
        None
    ),
    command!(
        DiffAlgorithmMyers,
        "Use Myers diff",
        "diff myers line matching",
        None
    ),
    command!(
        DiffAlgorithmHistogram,
        "Use Histogram diff",
        "diff histogram line matching",
        None
    ),
    command!(
        TabWidth2,
        "Tab width: 2 spaces",
        "tab size indent 2 code diff",
        None
    ),
    command!(
        TabWidth4,
        "Tab width: 4 spaces",
        "tab size indent 4 code diff",
        None
    ),
    command!(
        TabWidth8,
        "Tab width: 8 spaces",
        "tab size indent 8 code diff",
        None
    ),
    command!(
        RunCustomCommand,
        "Run custom command…",
        "custom command tool script external",
        None
    ),
];

#[derive(Clone, Default)]
pub struct Availability {
    pub repository: bool,
    pub workspace: bool,
    /// While the busy spell runs, why the commands it refuses wait
    /// (`GitTurtle::busy_reason`).
    pub busy: Option<&'static str>,
    /// Whether that spell is only a review being prepared or a wait for a
    /// dropped review's read, which Projects ends as it opens
    /// (`GitTurtle::projects_refusal`).
    pub projects_ends_busy: bool,
    /// Whether a write runs or the reload after it has yet to land, for
    /// which the Working Changes Actions menu's items wait
    /// (`GitTurtle::write_unsettled`, `GitTurtle::menu_wait`).
    pub unsettled: bool,
    /// Whether the shown tab is marked, whose branch would be the one from
    /// before (`GitTurtle::header_status`).
    pub unavailable: bool,
    /// Whether the shown tab's working status is not read yet, which says
    /// whether a branch is checked out (`GitTurtle::working_status_unread`).
    pub reading: bool,
    /// Whether it is not read and no read of it runs, as after a read that
    /// failed (`GitTurtle::working_status_not_read`).
    pub not_read: bool,
    pub branch: bool,
    pub file: bool,
    pub working_file: bool,
    pub working: bool,
    pub file_history: bool,
    pub blame: bool,
    pub integration: bool,
    pub profile_saving: bool,
    /// History in a window too narrow for its navigation.
    pub narrow_history: bool,
    /// The project pane on where the window holds it back
    /// (`GitTurtle::project_pane_drawn`).
    pub project_pane_held_back: bool,
    /// The GitHub panel can open now, whatever the busy spell says: a read
    /// of its own that closing cancelled is still draining
    /// (`GitTurtle::github_open_refusal`).
    pub github_opens: bool,
    pub updater_draining: bool,
}

impl CommandId {
    pub fn workspace(self) -> bool {
        matches!(
            self,
            Self::QuickOpen
                | Self::Compare
                | Self::JumpToHead
                | Self::JumpToRevision
                | Self::FetchPrune
                | Self::FetchAll
                | Self::FetchAllPrune
                | Self::PullWithOptions
                | Self::CommitAndPush
                | Self::ApplyPatch
                | Self::ExportRangePatch
                | Self::StartBisect
                | Self::SearchPdfDocument
                | Self::ToggleDiffWordWrap
                | Self::DiffAlgorithmPatience
                | Self::DiffAlgorithmMyers
                | Self::DiffAlgorithmHistogram
                | Self::TabWidth2
                | Self::TabWidth4
                | Self::TabWidth8
                | Self::RunCustomCommand
                | Self::Branch
                | Self::Worktrees
                | Self::GitHub
                | Self::Tags
                | Self::Stashes
                | Self::Reflog
                | Self::Rebase
                | Self::RewriteReview
                | Self::FileHistory
                | Self::Blame
                | Self::Refresh
                | Self::Search
                | Self::Sidebar
                | Self::EarlierGraphLanes
                | Self::LaterGraphLanes
        )
    }

    pub fn selected_file(self) -> bool {
        matches!(self, Self::FileHistory | Self::Blame)
    }

    pub fn reason(self, context: &Availability) -> Option<&'static str> {
        // Going to History, Changes or Settings only reads, so it stays
        // available while a write runs, as their shortcuts and the header's
        // toggle do; the palette and the Linux Main Menu once refused them.
        // Projects waits: every action it offers starts another operation,
        // but not for a review being prepared or a dropped review's wait,
        // which it ends as it opens.
        if let Some(reason) = context.busy
            && !(self == Self::Projects && context.projects_ends_busy)
            && !(self == Self::GitHub && context.github_opens)
            && !matches!(
                self,
                Self::History
                    | Self::Changes
                    | Self::Settings
                    | Self::Appearance
                    | Self::Activity
                    | Self::Help
                    | Self::About
                    | Self::CheckForUpdates
                    | Self::Palette
                    | Self::NextRepositoryTab
                    | Self::PreviousRepositoryTab
                    | Self::CloseRepositoryTab
                    | Self::LocalWorkspaces
                    | Self::MoveRepositoryTabLeft
                    | Self::MoveRepositoryTabRight
            )
        {
            return Some(reason);
        }
        if (self.workspace()
            || matches!(
                self,
                Self::History | Self::Changes | Self::Editor | Self::Terminal | Self::Reveal
            ))
            && !context.repository
        {
            return Some("Open a repository first");
        }
        if self.workspace() && !context.workspace {
            return Some("Return to the repository workspace first");
        }
        // Said as Branch says it below: a marked tab's repository is the one
        // read before the mark, which the tab can no longer open, so what
        // these open reads it or writes to it. They opened dialogs whose
        // reads named the replaced repository and whose every write Git core
        // then refused (security re-check of FU39-A, probe Q3). Recovery
        // drafts stay offered: they are the app's own data, read and kept in
        // its data directory, which the mark says nothing of (decided
        // 2026-11-11: an entry is offered only where it can act, and there
        // it can).
        if context.unavailable
            && matches!(
                self,
                Self::Tags
                    | Self::Stashes
                    | Self::Worktrees
                    | Self::Reflog
                    | Self::RewriteReview
                    | Self::Profiles
                    | Self::FetchPrune
                    | Self::FetchAll
                    | Self::FetchAllPrune
                    | Self::PullWithOptions
                    | Self::CommitAndPush
                    | Self::ApplyPatch
                    | Self::ExportRangePatch
                    | Self::StartBisect
                    | Self::RunCustomCommand
            )
        {
            return Some(UNAVAILABLE_REASON);
        }
        // Browse stashes… waits where the Actions menu's item does, through
        // the reload after a write as well, and says so as the menu's
        // "Refreshing…" does.
        if self == Self::Stashes && context.unsettled {
            return Some(REFRESHING_ROWS_REASON);
        }
        // Said as the branch picker says it, which opens no menu there.
        if self == Self::Branch && context.unavailable {
            return Some(UNAVAILABLE_REASON);
        }
        // With no status read yet, Branch opens the branch the accepted
        // snapshot found checked out, as the picker's "Current branch
        // settings…" does, and where it found none says the read as Fetch,
        // Pull and Push do: it said "Check out a named local branch first"
        // while the picker named the branch, and then refused the branch it
        // named.
        if self == Self::Branch && context.reading && !context.branch {
            return Some(READING_WORKING_TREE);
        }
        // With none read and none being read, as after a read that failed,
        // it says so as Fetch, Pull and Push do, the picker reading "Not
        // read": it said "Check out a named local branch first", as for a
        // detached HEAD.
        if self == Self::Branch && context.not_read {
            return Some(NOT_READ_REASON);
        }
        if self == Self::Branch && !context.branch {
            return Some("Check out a named local branch first");
        }
        if self == Self::Rebase && context.integration {
            return Some("Finish or abort the current Git operation first");
        }
        // Said as Branch says it, the picker's menu that offers it opening
        // none there: a marked tab's history is the last one read, of a
        // repository the tab can no longer open.
        if self == Self::Rebase && context.unavailable {
            return Some(UNAVAILABLE_REASON);
        }
        // Until the working status is read, which says whether an operation
        // is in progress, it waits for the read, as the picker's menu offers
        // no Edit local commits until then, and where none is read and none
        // is being read it says so, as Branch does: it was offered while the
        // status was read or after a read that failed (decided 2026-11-11).
        if self == Self::Rebase && context.reading {
            return Some(READING_WORKING_TREE);
        }
        if self == Self::Rebase && context.not_read {
            return Some(NOT_READ_REASON);
        }
        if self == Self::FileHistory && (context.working || context.file_history || !context.file) {
            return Some("Select a history file or open a tracked file first");
        }
        if self == Self::Blame && (context.blame || !(context.file || context.working_file)) {
            return Some("Select a file whose attribution is not already open");
        }
        if self == Self::Profiles && context.profile_saving {
            return Some("Wait for the profile save to finish");
        }
        if self == Self::Sidebar && context.narrow_history {
            return Some("Widen the window to show branches and worktrees");
        }
        if self == Self::CheckForUpdates && context.updater_draining {
            return Some("Finishing active work before restarting to update…");
        }
        None
    }

    /// What an available command's row says in its description's place, as
    /// an unavailable one's says why ([`Self::reason`]): the project list's
    /// command where the window holds the pane back, which it still turns
    /// on and off there.
    pub fn note(self, context: &Availability) -> Option<&'static str> {
        (self == Self::ProjectPane && context.project_pane_held_back)
            .then_some("Hidden: widen the window")
    }

    /// What a row's name and the status's reading say after the command: why
    /// the context cannot run it, after `separator`, or, where it runs, its
    /// note ([`Self::note`]), which never says "Unavailable", since the row
    /// still runs.
    pub fn spoken_state(self, separator: &str, context: &Availability) -> String {
        match (self.reason(context), self.note(context)) {
            (Some(reason), _) => format!("{separator}Unavailable: {reason}"),
            (None, Some(note)) => format!(". {note}"),
            (None, None) => String::new(),
        }
    }
}

/// The description line of `spec`'s row: why it is unavailable, a note
/// ([`CommandId::note`]), or what kind of command it is.
pub fn row_description(spec: &CommandSpec, context: &Availability) -> &'static str {
    spec.id
        .reason(context)
        .or_else(|| spec.id.note(context))
        .unwrap_or(if spec.id.selected_file() {
            "Selected file · opens its existing inspection workflow"
        } else if spec.id.workspace() {
            "Current repository · opens the existing workflow"
        } else {
            "Application action"
        })
}

pub fn matches(query: &str) -> Vec<usize> {
    if query.len() > 4096 {
        return Vec::new();
    }
    let query = query.trim().to_lowercase();
    let terms: Vec<_> = query.split_whitespace().collect();
    let mut matches: Vec<_> = COMMANDS
        .iter()
        .enumerate()
        .filter_map(|(index, spec)| {
            let name = spec.label.to_lowercase();
            let haystack = format!("{name} {}", spec.keywords);
            terms.iter().all(|term| haystack.contains(term)).then_some((
                if name.starts_with(&query) {
                    0
                } else if name.contains(&query) {
                    1
                } else {
                    2
                },
                index,
            ))
        })
        .collect();
    matches.sort_unstable();
    matches
        .into_iter()
        .map(|(_, index)| index)
        .take(COMMANDS.len().max(64))
        .collect()
}

/// The position in `results` of the first command `availability` allows, or
/// 0 when it allows none.
pub fn first_available(results: &[usize], availability: &Availability) -> usize {
    results
        .iter()
        .position(|&index| COMMANDS[index].id.reason(availability).is_none())
        .unwrap_or(0)
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct FileScope {
    pub commit: Option<String>,
    pub file: Option<FileChange>,
    pub working: Option<(StatusEntry, ChangeArea)>,
}

impl FileScope {
    pub fn label(&self) -> String {
        if let Some((entry, _)) = &self.working {
            format!("Working file: {}", entry.path.display())
        } else if let Some(file) = &self.file {
            format!("Selected file: {}", file.path().display())
        } else {
            "No file selected".into()
        }
    }
}

#[derive(Clone)]
pub struct PaletteContext {
    pub availability: Availability,
    pub path: Option<PathBuf>,
    pub label: String,
}

impl PaletteContext {
    pub fn allows(&self, original_path: &Option<PathBuf>, command: CommandId) -> bool {
        original_path == &self.path && command.reason(&self.availability).is_none()
    }
}

#[derive(Default)]
pub struct Selection {
    pub index: usize,
    pub closed: bool,
}

impl Selection {
    pub fn move_by(&mut self, delta: i32, count: usize) {
        self.index = self
            .index
            .saturating_add_signed(delta as isize)
            .min(count.saturating_sub(1));
    }

    pub fn claim(&mut self, allowed: bool) -> bool {
        if self.closed || !allowed {
            return false;
        }
        self.closed = true;
        true
    }
}

/// Callback invoked when the host state observed by [`Palette`] changes.
pub type PaletteObserver = Rc<dyn Fn(&mut Palette, &mut Window, &mut Context<Palette>)>;

/// Host capabilities required by [`Palette`] and [`open_command_palette`].
/// Implemented by `AppCommandPaletteHost` in `crates/app` and by
/// `TestCommandPaletteHost` in standalone `crates/settings-ui` tests.
pub trait CommandPaletteHost: 'static {
    fn path(&self, cx: &App) -> Option<PathBuf>;
    fn file_scope(&self, cx: &App) -> FileScope;
    fn availability(&self, window: &Window, cx: &App) -> Availability;
    fn context(&self, window: &Window, cx: &App) -> PaletteContext;
    fn observe_changes(
        &self,
        window: &mut Window,
        cx: &mut Context<Palette>,
        on_change: PaletteObserver,
    ) -> Option<Subscription>;
    fn run_command(&self, id: CommandId, window: &mut Window, cx: &mut App);
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The command palette last opened, for a test to read its state.
    pub static OPENED_PALETTE: std::cell::RefCell<Option<WeakEntity<Palette>>> =
        const { std::cell::RefCell::new(None) };
}

/// Whether the selected row's name, rather than the status, carries a
/// change of context that changes the selected command's reading (a write
/// starting or ending, or the reload after it landing): on Linux Orca speaks
/// each rename of the list's selected item, the item the AT-SPI adapter's
/// change of selection made the one it presents, even with focus in the
/// query.
pub const ROW_CARRIES_CONTEXT: bool = shortcuts::LIST_SPEAKS_SELECTION;

/// A row's accessible name in `context`: its command and, where the context
/// cannot run it, why ("Browse stashes…. Unavailable: Wait for the file list
/// to refresh"), or, where it runs, its note ("Show or hide the project
/// list. Hidden: widen the window").
pub fn row_name(spec: &CommandSpec, context: &Availability) -> String {
    format!("{}{}", spec.label, spec.id.spoken_state(". ", context))
}

pub struct Palette {
    host: Rc<dyn CommandPaletteHost>,
    path: Option<PathBuf>,
    file_scope: FileScope,
    context: PaletteContext,
    _owner_subscription: Option<Subscription>,
    _bounds_subscription: Subscription,
    return_focus: Option<FocusHandle>,
    #[cfg(any(test, feature = "test-support"))]
    pub query: Entity<InputState>,
    #[cfg(not(any(test, feature = "test-support")))]
    query: Entity<InputState>,
    results: Vec<usize>,
    #[cfg(any(test, feature = "test-support"))]
    pub selection: Selection,
    #[cfg(not(any(test, feature = "test-support")))]
    selection: Selection,
    status: SharedString,
    status_name: SharedString,
    #[cfg(any(test, feature = "test-support"))]
    pub listed: Listed,
    #[cfg(not(any(test, feature = "test-support")))]
    listed: Listed,
    quiet: bool,
    held: Option<(usize, Availability)>,
    queried: bool,
    #[cfg(any(test, feature = "test-support"))]
    pub settling: Option<Task<()>>,
    #[cfg(not(any(test, feature = "test-support")))]
    settling: Option<Task<()>>,
    rest_reads: bool,
    unheard: bool,
    status_node: usize,
    scroll: UniformListScrollHandle,
    drawn_rows: Option<std::ops::Range<usize>>,
    error: Option<String>,
    _subscription: Subscription,
}

impl Palette {
    fn new(
        host: Rc<dyn CommandPaletteHost>,
        path: Option<PathBuf>,
        file_scope: FileScope,
        context: PaletteContext,
        return_focus: Option<FocusHandle>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search commands, such as profiles, blame, or themes…")
        });
        let subscription = cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
            if let InputEvent::Change = event {
                let was = this.selected_command();
                this.results = matches(&this.query.read(cx).value());
                this.highlight_first_available();
                if this.selected_command() != was {
                    this.selection_moved();
                }
                this.error = None;
                this.queried = true;
                this.settle(true, cx);
                cx.notify();
            }
        });
        let owner_subscription = host.observe_changes(
            window,
            cx,
            Rc::new(move |this, window, cx| {
                this.follow_context(window, cx);
            }),
        );
        let bounds_subscription = cx.observe_window_bounds(window, |this, window, cx| {
            this.follow_context(window, cx);
        });
        let mut palette = Self {
            host,
            path,
            file_scope,
            context,
            _owner_subscription: owner_subscription,
            _bounds_subscription: bounds_subscription,
            return_focus,
            query,
            results: matches(""),
            selection: Selection::default(),
            status: SharedString::default(),
            status_name: SharedString::default(),
            listed: Listed::opened(),
            quiet: false,
            held: None,
            queried: false,
            settling: None,
            rest_reads: false,
            unheard: false,
            status_node: 0,
            scroll: UniformListScrollHandle::new(),
            drawn_rows: None,
            error: None,
            _subscription: subscription,
        };
        palette.highlight_first_available();
        palette.status = palette.reading();
        palette.status_name = palette.status.clone();
        palette
    }

    fn follow_context(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.closed {
            return;
        }
        let was = self.reading();
        let previous = std::mem::replace(&mut self.context, self.host.context(window, cx));
        if self.reading() != was {
            if let Some(command) = self.selected_command()
                && ROW_CARRIES_CONTEXT
                && self.held.as_ref().is_none_or(|(held, _)| *held != command)
            {
                self.held = Some((command, previous.availability));
            }
            self.settle(true, cx);
        }
        cx.notify();
    }

    fn highlight_first_available(&mut self) {
        self.selection.index = first_available(&self.results, &self.context.availability);
        self.scroll
            .scroll_to_item_strict(self.selection.index, ScrollStrategy::Bottom);
    }

    fn reading(&self) -> SharedString {
        self.selected_command()
            .zip(self.place())
            .map(|(index, place)| {
                format!(
                    "{} · {place}{}",
                    COMMANDS[index].label,
                    COMMANDS[index]
                        .id
                        .spoken_state(" · ", &self.context.availability)
                )
                .into()
            })
            .unwrap_or_else(|| "No matching commands".into())
    }

    fn place(&self) -> Option<String> {
        self.selected_command()
            .map(|_| format!("{} of {}", self.selection.index + 1, self.results.len()))
    }

    fn selected_command(&self) -> Option<usize> {
        self.results.get(self.selection.index).copied()
    }

    fn selection_moved(&mut self) {
        self.listed.changed();
        self.unheard = true;
        self.reached();
    }

    fn list_moved(&mut self, cx: &mut Context<Self>) {
        self.listed
            .moved(self.settling.is_some() && self.rest_reads);
        self.unheard = true;
        self.reached();
        if shortcuts::LIST_SPEAKS_SELECTION {
            self.settle(false, cx);
        }
    }

    fn take_move(&mut self, cx: &mut Context<Self>) {
        self.list_moved(cx);
        self.status = self.reading();
        self.status_name = self.status.clone();
        self.quiet = shortcuts::LIST_SPEAKS_SELECTION;
    }

    fn reached(&mut self) {
        if self
            .held
            .as_ref()
            .is_some_and(|(command, _)| Some(*command) == self.selected_command())
        {
            self.held = None;
        }
    }

    fn note_selected_row(&mut self, drawn: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.listed.laid_out(self.selected_command(), drawn) {
            self.list_moved(cx);
            self.listed.time(window, cx, |this| &mut this.listed);
        }
    }

    fn note_drawn_rows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(rows) = self.drawn_rows.take() {
            self.note_selected_row(rows.contains(&self.selection.index), window, cx);
        }
    }

    fn settle(&mut self, reads: bool, cx: &mut Context<Self>) {
        self.rest_reads |= reads;
        let rest = cx.background_executor().timer(shortcuts::COUNT_REST);
        self.settling = Some(cx.spawn(async move |this, cx| {
            rest.await;
            let _ = this.update(cx, |this, cx| {
                this.settling = None;
                this.rest_reads = false;
                let queried = std::mem::take(&mut this.queried);
                let held = this.held.take();
                let renames_row = held.as_ref().is_some_and(|(command, held)| {
                    let spec = COMMANDS[*command];
                    this.selected_command() == Some(*command)
                        && row_name(&spec, held) != row_name(&spec, &this.context.availability)
                });
                let reading = this.reading();
                let listed = this.listed.take_unread();
                let spoken = shortcuts::LIST_SPEAKS_SELECTION && this.listed.spoken();
                let unheard = std::mem::take(&mut this.unheard)
                    && shortcuts::LIST_SPEAKS_SELECTION
                    && !spoken;
                if reading != this.status {
                    this.status_name = match this.place() {
                        Some(place) if listed && spoken => place.into(),
                        _ => reading.clone(),
                    };
                    this.status = reading;
                    this.quiet = renames_row && !queried && !unheard;
                    cx.notify();
                } else if unheard {
                    if this.status_name == reading {
                        this.status_node += 1;
                    }
                    this.status_name = reading;
                    this.quiet = false;
                    cx.notify();
                } else if held.is_some() {
                    cx.notify();
                }
            });
        }));
    }

    fn can_activate(&self) -> bool {
        !self.selection.closed
            && self
                .results
                .get(self.selection.index)
                .is_some_and(|index| self.context.allows(&self.path, COMMANDS[*index].id))
    }

    fn cancel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.claim(true) {
            return;
        }
        self.settling = None;
        window.close_dialog(cx);
        window.refresh();
        if let Some(focus) = &self.return_focus {
            focus.focus(window, cx);
        }
    }

    fn activate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.closed {
            return;
        }
        let Some(index) = self.results.get(self.selection.index).copied() else {
            return;
        };
        let command = COMMANDS[index].id;
        if self.host.path(cx) != self.path {
            self.error =
                Some("The repository changed. Close and reopen the command palette.".into());
            cx.notify();
            return;
        }
        if command.selected_file() && self.host.file_scope(cx) != self.file_scope {
            self.error = Some("The selected file changed. Close and reopen the palette to review its current target.".into());
            cx.notify();
            return;
        }
        if let Some(reason) = command.reason(&self.host.availability(window, cx)) {
            self.error = Some(reason.into());
            cx.notify();
            return;
        }
        if !self.selection.claim(true) {
            return;
        }
        self.settling = None;
        window.close_dialog(cx);
        window.refresh();
        if let Some(focus) = &self.return_focus {
            focus.focus(window, cx);
        }
        self.host.run_command(command, window, cx);
        cx.notify();
    }
}

impl Render for Palette {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.listed.time(window, cx, |this| &mut this.listed);
        self.drawn_rows = None;
        let p = palette(cx);
        let count = self.results.len();
        let desired_height = appearance::ui_size(if count == 0 {
            78.
        } else {
            54. * count.min(7) as f32 + 2.
        });
        let available_height = (window.viewport_size().height - appearance::ui_size(300.))
            .max(appearance::ui_size(54.));
        let context = self.context.availability.clone();
        let selected_file_command = self
            .results
            .get(self.selection.index)
            .is_some_and(|index| COMMANDS[*index].id.selected_file());
        let scope = self.context.label.clone();
        let scope = if selected_file_command {
            format!("{scope} · {}", self.file_scope.label())
        } else {
            scope
        };
        let list = uniform_list(
            "command-palette-list",
            count,
            cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                this.drawn_rows = Some(range.clone());
                let context = this.context.availability.clone();
                range
                    .map(|index| {
                        let colors = palette(cx);
                        let spec = COMMANDS[this.results[index]];
                        let disabled = spec.id.reason(&context);
                        let selected = this.selection.index == index;
                        let shortcut = spec.shortcut.map(shortcuts::label).unwrap_or_default();
                        let named = match &this.held {
                            Some((command, held)) if *command == this.results[index] => held,
                            _ => &context,
                        };
                        let row = div()
                            .id(("palette-command", this.results[index]))
                            .debug_selector(move || format!("palette-command-{index}"))
                            .role(Role::ListBoxOption)
                            .aria_label(row_name(&spec, named))
                            .aria_selected(selected)
                            .aria_position_in_set(index)
                            .w_full()
                            .h(appearance::ui_size(54.))
                            .px(appearance::FIELD_TEXT_PADDING)
                            .py_2()
                            .flex()
                            .flex_col()
                            .justify_center()
                            .gap_1()
                            .relative()
                            .when(selected, |row| {
                                row.bg(rgb(colors.selected))
                                    .child(appearance::cursor_marker(colors))
                            })
                            .text_color(if disabled.is_some() {
                                Theme::global(cx).disabled_foreground()
                            } else {
                                rgb(palette(cx).text).into()
                            })
                            .when(disabled.is_none(), |element| {
                                element
                                    .cursor_pointer()
                                    .hover(move |style| style.bg(rgb(colors.hover)))
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .flex_1()
                                            .truncate()
                                            .font_weight(if disabled.is_some() {
                                                FontWeight::NORMAL
                                            } else {
                                                FontWeight::MEDIUM
                                            })
                                            .child(spec.label)
                                            .children(appearance::text_probe(move || {
                                                format!("palette-command-title-{index}")
                                            })),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_size(appearance::ui_text(11.))
                                            .text_color(if disabled.is_some() {
                                                Theme::global(cx).disabled_foreground()
                                            } else {
                                                rgb(palette(cx).muted).into()
                                            })
                                            .child(shortcut),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(appearance::ui_text(11.))
                                    .text_color(rgb(palette(cx).muted))
                                    .truncate()
                                    .child(row_description(&spec, &context)),
                            )
                            .on_click(cx.listener(move |this, _, window, cx| {
                                let moved = this.selection.index != index;
                                this.selection.index = index;
                                if moved {
                                    this.take_move(cx);
                                }
                                this.activate(window, cx);
                            }));
                        native_accessibility::recorded(row).into_any_element()
                    })
                    .collect()
            }),
        )
        .track_scroll(&self.scroll)
        .size_full();
        let reason = self
            .results
            .get(self.selection.index)
            .and_then(|index| COMMANDS[*index].id.reason(&context));
        div()
            .id("command-palette-form")
            .debug_selector(|| "command-palette-form".into())
            .key_context("GitTurtlePalette")
            .flex()
            .flex_col()
            .gap_3()
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::input::Escape, window, cx| {
                    this.cancel(window, cx);
                    cx.stop_propagation();
                }),
            )
            .on_action(cx.listener(|this, _: &ClearSearch, window, cx| {
                this.cancel(window, cx);
                cx.stop_propagation();
            }))
            .on_action(cx.listener(
                |this, _: &gpui_kit::component::dialog::Cancel, window, cx| {
                    this.cancel(window, cx);
                    cx.stop_propagation();
                },
            ))
            .on_action(cx.listener(|this, _: &ShowCommandPalette, window, cx| {
                this.query.read(cx).focus_handle(cx).focus(window, cx);
                cx.stop_propagation();
            }))
            .on_action(|_: &QuickOpenFile, _, cx| cx.stop_propagation())
            .on_action(|_: &ShowProjects, _, cx| cx.stop_propagation())
            .on_action(|_: &ShowHistory, _, cx| cx.stop_propagation())
            .on_action(|_: &ShowChanges, _, cx| cx.stop_propagation())
            .on_action(|_: &ShowAbout, _, cx| cx.stop_propagation())
            .on_action(|_: &CheckForUpdates, _, cx| cx.stop_propagation())
            .on_action(|_: &ShowSettings, _, cx| cx.stop_propagation())
            .on_action(|_: &Refresh, _, cx| cx.stop_propagation())
            .on_action(|_: &CompareRevisions, _, cx| cx.stop_propagation())
            .on_action(|_: &JumpToHead, _, cx| cx.stop_propagation())
            .on_action(|_: &JumpToRevision, _, cx| cx.stop_propagation())
            .on_action(|_: &CommitStaged, _, cx| cx.stop_propagation())
            .on_action(|_: &ShowActivity, _, cx| cx.stop_propagation())
            .on_action(|_: &OpenRepository, _, cx| cx.stop_propagation())
            .on_action(|_: &BackHistory, _, cx| cx.stop_propagation())
            .on_action(|_: &ToggleSidebar, _, cx| cx.stop_propagation())
            .on_action(|_: &Search, _, cx| cx.stop_propagation())
            .on_action(|_: &ShortcutHelp, _, cx| cx.stop_propagation())
            .on_action(|_: &RevealRepository, _, cx| cx.stop_propagation())
            .on_action(|_: &OpenEditor, _, cx| cx.stop_propagation())
            .on_action(|_: &OpenTerminal, _, cx| cx.stop_propagation())
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let delta = match event.keystroke.key.as_str() {
                    "down" => 1,
                    "up" => -1,
                    _ => return,
                };
                let was = this.selection.index;
                this.selection.move_by(delta, this.results.len());
                if this.selection.index != was {
                    this.take_move(cx);
                }
                this.scroll
                    .scroll_to_item(this.selection.index, ScrollStrategy::Center);
                cx.stop_propagation();
                cx.notify();
            }))
            .child({
                let reading = self.status_name.clone();
                native_accessibility::static_text(
                    div()
                        .id(("command-palette-current-result", self.status_node))
                        .role(Role::Status)
                        .live_region(
                            if self.quiet {
                                gpui::accesskit::Live::Off
                            } else {
                                gpui::accesskit::Live::Polite
                            },
                            false,
                        )
                        .aria_value(reading.clone())
                        .h(px(1.))
                        .overflow_hidden(),
                    reading,
                )
            })
            .child(
                Input::new(&self.query)
                    .aria_label("Search app commands")
                    .cleanable(true),
            )
            .child(
                native_accessibility::static_text(div().id("command-palette-scope"), scope.clone())
                    .tooltip({
                        let scope = scope.clone();
                        move |window, cx| Tooltip::new(scope.clone()).build(window, cx)
                    })
                    .text_size(appearance::ui_text(12.))
                    .text_color(rgb(p.muted))
                    .truncate()
                    .child(scope),
            )
            .child(native_accessibility::clips_children(
                div()
                    .id("command-palette-results")
                    .debug_selector(|| "command-palette-results".into())
                    .role(Role::ListBox)
                    .aria_label("Matching commands")
                    .aria_size_of_set(self.results.len())
                    .h(desired_height.min(available_height))
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(p.raised_edge()))
                    .rounded(px(6.))
                    .when(count > 0, |element| {
                        let view = cx.weak_entity();
                        element.child(list).child(
                            gpui_kit::canvas(
                                move |_, window, cx| {
                                    let _ = view.update(cx, |this, cx| {
                                        this.note_drawn_rows(window, cx);
                                    });
                                },
                                |_, _, _, _| {},
                            )
                            .absolute()
                            .size_0(),
                        )
                    })
                    .when(count == 0, |element| {
                        element.child(
                            native_accessibility::text(
                                "command-palette-empty",
                                if self.query.read(cx).value().len() > 4096 {
                                    "The search is too long. Use up to 4,096 bytes."
                                } else {
                                    "No matching commands. Try profiles, compare, branches, or themes."
                                },
                            )
                            .p_4()
                            .text_color(rgb(p.muted)),
                        )
                    }),
            ))
            .child(
                shortcuts::dialog_help(
                    "command-palette-help",
                    reason.map_or_else(help_keys, str::to_owned),
                )
                .text_size(appearance::ui_text(11.))
                .text_color(rgb(p.muted)),
            )
            .children(self.error.as_ref().map(|error| {
                native_accessibility::text("command-palette-error", error.clone())
                    .text_color(rgb(p.warning))
            }))
    }
}

/// The palette's inline help where nothing keeps it from opening a command:
/// the keys its list takes, in the platform's key labels.
pub fn help_keys() -> String {
    format!(
        "↑ / ↓ select · {} opens · {}",
        shortcuts::ENTER,
        shortcuts::DialogKeys::Palette.escape_help()
    )
}

/// Opens the command palette alert dialog for `host`.
pub fn open_command_palette(
    host: Rc<dyn CommandPaletteHost>,
    path: Option<PathBuf>,
    file_scope: FileScope,
    context: PaletteContext,
    dialog_hints: &mut shortcuts::DialogHints,
    window: &mut Window,
    cx: &mut App,
) {
    if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
        return;
    }
    let return_focus = menu::pointer_menu_return(window, cx).unwrap_or_else(|| window.focused(cx));
    menu::close_tab_menus(window, cx);
    let form = cx.new(|cx| Palette::new(host, path, file_scope, context, return_focus, window, cx));
    #[cfg(any(test, feature = "test-support"))]
    OPENED_PALETTE.with_borrow_mut(|opened| *opened = Some(form.downgrade()));
    let query_focus = form.read(cx).query.read(cx).focus_handle(cx);
    dialog_hints.register(&query_focus, shortcuts::DialogKeys::Palette);
    window.open_alert_dialog(cx, move |dialog, window, cx| {
        let cancel = form.clone();
        let cancel_action = form.clone();
        let activate = form.clone();
        let submit = form.clone();
        let surface = palette(cx);
        dialog
            .title("Command palette")
            .width(appearance::dialog_width(px(660.), window))
            .max_h(appearance::dialog_max_height(
                window,
                crate::theme_editor::status_bar_top(window),
            ))
            .bg(rgb(surface.raised()))
            .border_color(rgb(surface.raised_edge()))
            .child(form.clone())
            .footer(
                DialogFooter::new()
                    .child(
                        shortcuts::DialogKeys::Palette
                            .dismiss_button("cancel-command-palette", false)
                            .on_click(move |_, window, cx| {
                                cancel.update(cx, |form, cx| form.cancel(window, cx))
                            }),
                    )
                    .child({
                        let disabled = !form.read(cx).can_activate();
                        button("run-palette-command", "Open command", "", true)
                            .debug_selector(|| "run-palette-command".into())
                            .disabled(disabled)
                            .on_click(move |_, window, cx| {
                                activate.update(cx, |form, cx| form.activate(window, cx))
                            })
                    }),
            )
            .on_ok(move |_, window, cx| {
                submit.update(cx, |form, cx| form.activate(window, cx));
                false
            })
            .on_cancel(move |_, window, cx| {
                cancel_action.update(cx, |form, cx| form.cancel(window, cx));
                false
            })
    });
    query_focus.focus(window, cx);
    window.refresh();
}
