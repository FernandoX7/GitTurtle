mod activity;
mod appearance;
#[cfg(test)]
pub(crate) use appearance::ThemeChoiceExt as _;
pub(crate) use appearance::{PaletteExt as _, ResolvedThemeExt as _, ThemeSelectionExt as _};
pub(crate) use preferences::AppSettingsExt as _;
mod authentication;
mod automatic_refresh;
mod blame;
mod branch_actions;
mod build_info;
#[cfg(test)]
mod caret_focus_tests;
pub(crate) use gitturtle_prefs::columns;
mod command_palette;
mod commit_drafts;
mod commit_message;
mod conflicts;
mod copy_feedback;
mod desktop_text;
#[cfg(test)]
mod dialog_close_tests;
#[cfg(test)]
mod dialog_sides;
mod diff_view;
mod discard;
mod editor_find;
mod empty_state;
mod file_history;
#[cfg(test)]
mod find_bench;
mod focus_reveal;
mod focus_ring;
mod folder_picker;
mod gif_playback;
pub(crate) use gitturtle_github as github;
mod github_view;
mod graph;
mod history_paging;
#[cfg(test)]
mod history_range_tests;
mod history_search;
mod history_updates;
mod ignore;
mod image_compare;
// Preview images: AVIF and JPEG 2000 in the confined helper on Linux, every
// other image (and every image on other targets) through `decode_image`.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[doc(hidden)]
pub mod image_helper;
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
mod image_helper;
mod image_lifetime;
mod in_frame;
#[cfg(test)]
mod inspector_bench;
mod integration;
mod interactive_rebase;
#[cfg(test)]
mod layout_grid;
mod lfs_download;
mod local_refresh;
mod markdown_view;
// Confined 3D mesh decoders (`ufbx` and GLB `meshopt`) on Linux x86-64/AArch64.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[doc(hidden)]
pub mod mesh_helper;
#[cfg(not(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
)))]
mod mesh_helper;
mod model_view;
mod motion;
mod native_accessibility;
mod navigation;
mod operations;
mod page_navigation;
pub(crate) use gitturtle_diff_model::partial_view;
mod path_filter;
// The confined helper process, its runner and the PDF client, which `pdf_view`
// renders Linux PDF pages through; `image_helper` shares the runner.
#[cfg(all(
    target_os = "linux",
    any(target_arch = "x86_64", target_arch = "aarch64")
))]
#[doc(hidden)]
pub mod pdf_helper;
mod pdf_view;
mod platform_polish;
mod preferences;
mod profiles;
pub(crate) use gitturtle_prefs::project_library;
mod project_pane;
mod projects;
#[cfg(test)]
mod read_only_text_tests;
mod recovery;
mod recovery_drafts;
mod reflog;
mod repository_access;
mod repository_tabs;
mod revision_inspection;
mod rewrite_review;
mod rich_preview;
#[cfg(test)]
mod scroll_tests;
mod settings;
mod shortcuts;
#[cfg(target_os = "linux")]
mod single_instance;
mod split_diff;
mod structured_view;
mod system_preview;
#[cfg(test)]
mod tab_order_tests;
mod tags;
#[cfg(test)]
mod test_support;
mod text;
pub(crate) mod text_cut {
    #[cfg(test)]
    pub(crate) use gitturtle_theme::text_cut::test_support as tests;
    pub(crate) use gitturtle_theme::text_cut::*;
}
mod text_review;
mod theme_editor;
pub(crate) mod updater;
mod views;
#[cfg(test)]
mod width_walk;
#[cfg(target_os = "linux")]
mod window_chrome;
mod worker;
mod working_selection;
mod workspace;
mod worktrees;

use appearance::palette;
use empty_state::EmptyState;
use gitturtle_core::{Branch, Commit, FileChange, GitRepository, Worktree};
use gpui_kit::component::{
    Disableable, Icon, Root, Selectable, Sizable, WindowExt,
    button::{Button, ButtonVariants},
    dialog::DialogKind,
    input::{EditorState, Input, InputEvent, InputState, Textarea, TextareaState},
    resizable::{ResizableState, h_resizable, resizable_panel},
    tooltip::Tooltip,
};
use gpui_kit::*;
use native_accessibility::{AppContextMenu, AppMenu};
use operations::SerialExecutor;
use platform_polish::*;
use preferences::{AppSettings, CommitDraft, Preferences};
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::Arc,
    time::Instant,
};
use worker::{Content, Job, Output, Worker};

gpui_kit::actions!(
    gitturtle,
    [
        CloseRepositoryTab,
        NextRepositoryTab,
        PreviousRepositoryTab,
        SelectRepositoryTab1,
        SelectRepositoryTab2,
        SelectRepositoryTab3,
        SelectRepositoryTab4,
        SelectRepositoryTab5,
        SelectRepositoryTab6,
        SelectRepositoryTab7,
        SelectRepositoryTab8,
        Quit,
        OpenRepository,
        Refresh,
        Search,
        FindInComparison,
        NextRow,
        PreviousRow,
        FirstRow,
        LastRow,
        NextPane,
        NextTextChange,
        PreviousTextChange,
        ClearSearch,
        ToggleSidebar,
        ToggleProjectPane,
        BackHistory,
        ShowProjects,
        ShowAbout,
        CheckForUpdates,
        ShowSettings,
        ShowChanges,
        QuickOpenFile,
        ShowCommandPalette,
        ShowActivity,
        ExtendNextWorking,
        ExtendPreviousWorking,
        SelectAllWorking,
        CompareRevisions,
        JumpToHead,
        JumpToRevision,
        CommitStaged,
        NewTab,
        NewWindow,
        ToggleFullScreen,
        BringAllToFront,
        NoRecentRepositories,
        ClearRecentRepositories,
        OpenRecentRepository0,
        OpenRecentRepository1,
        OpenRecentRepository2,
        OpenRecentRepository3,
        OpenRecentRepository4,
        OpenRecentRepository5,
        OpenRecentRepository6,
        OpenRecentRepository7,
        OpenRecentRepository8,
        OpenRecentRepository9
    ]
);

#[derive(rust_embed::RustEmbed)]
#[folder = "../../assets/icons/"]
struct EmbeddedAssets;
const APP_ICON_PATH: &str = "branding/app-icon.png";
/// The status of a History file's preview read, which Back abandons.
const PREVIEW_LABEL: &str = "Loading preview…";
const SPLIT_PREPARING_LABEL: &str = "Preparing split comparison…";
/// The status of a captured comparison's preview read as its tab is
/// restored (`restore_captured_tab_comparison`), which Back abandons too.
const RESTORED_PREVIEW_LABEL: &str = "Restoring captured comparison…";

/// A preview read the window asked its repository worker for
/// ([`GitTurtle::request`]): a comparison's, a restored comparison's, a
/// tracked file's, a working file's, or a text review's preparation of the
/// comparison shown. Only one whose generation is still the window's, and
/// still loading, is in flight ([`GitTurtle::preview_in_flight`]): any other
/// read moves the generation on, and its own reply clears `loading`.
struct PreviewRead {
    generation: u64,
    /// What a comparison's read (`Job::Preview`) reads, the whole of its
    /// input: the repository, the changed file and the revision pair its
    /// documents resolve against. Text mode, zoom and the review's options
    /// apply as the reply is shown, not to the read. The other preview
    /// reads have none.
    target: Option<PreviewTarget>,
}

/// A comparison read's input ([`PreviewRead::target`]).
#[derive(PartialEq)]
struct PreviewTarget {
    repository: PathBuf,
    file: FileChange,
    origins: markdown_view::Origins,
}

impl PreviewRead {
    /// The preview read `job` is, if it is one, asked for at `generation`.
    fn of(job: &Job, generation: u64) -> Option<Self> {
        let target = match job {
            Job::Preview {
                repo,
                file,
                origins,
                ..
            } => Some(PreviewTarget {
                repository: repo.path().to_owned(),
                file: file.clone(),
                origins: origins.clone(),
            }),
            Job::TrackedPreview { .. }
            | Job::WorkingPreview { .. }
            | Job::ReviewText { .. }
            | Job::PrepareSplit { .. } => None,
            _ => return None,
        };
        Some(Self { generation, target })
    }
}
struct Assets;
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == APP_ICON_PATH {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../../assets/branding/app-icon.png"
            ))));
        }
        if let Some(asset) = path.strip_prefix("icons/").and_then(EmbeddedAssets::get) {
            return Ok(Some(asset.data));
        }
        gpui_kit::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        let mut result: Vec<SharedString> = EmbeddedAssets::iter()
            .map(|s| format!("icons/{s}"))
            .filter(|s| s.starts_with(path))
            .map(Into::into)
            .collect();
        if APP_ICON_PATH.starts_with(path) {
            result.push(APP_ICON_PATH.into());
        }
        result.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(result)
    }
}

#[derive(Clone)]
enum NavRow {
    Section(&'static str, usize),
    SectionToggle {
        key: &'static str,
        label: &'static str,
        count: usize,
        truncated: bool,
        expanded: bool,
    },
    All,
    Folder {
        key: String,
        label: String,
        depth: usize,
        count: usize,
        expanded: bool,
    },
    Branch(usize, usize),
    Tag(usize),
    Stash(usize),
    Submodule(usize),
    Worktree(usize),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum WorkspaceMode {
    History,
    Compare,
    Working,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AppPage {
    Repository,
    Projects,
    Settings,
}
#[derive(Clone, Copy, PartialEq)]
enum Pane {
    History,
    Files,
}
#[derive(Clone, Copy, PartialEq)]
enum TextMode {
    Unified,
    Split,
    Before,
    After,
    Diagrams,
    Markdown,
    Table,
    Formatted,
}
impl TextMode {
    const COUNT: usize = 8;
    fn index(self) -> usize {
        match self {
            Self::Unified => 0,
            Self::Split => 1,
            Self::Before => 2,
            Self::After => 3,
            Self::Diagrams => 4,
            Self::Markdown => 5,
            Self::Table => 6,
            Self::Formatted => 7,
        }
    }
}
#[derive(Clone, Copy, PartialEq)]
enum NavMode {
    Local,
    Remote,
    Worktrees,
}

/// Branch filters and write targets belong to the last successfully opened
/// worktree, which can differ from an in-flight requested path or its alias.
#[derive(Default)]
struct BranchInputScope {
    repository: Option<PathBuf>,
}

impl BranchInputScope {
    /// Called only for a successful, generation-accepted Open snapshot.
    fn opened(&mut self, repository: &std::path::Path) -> bool {
        let changed = self
            .repository
            .as_deref()
            .is_some_and(|previous| previous != repository);
        self.repository = Some(repository.to_owned());
        changed
    }
}

/// A two-endpoint commit comparison range selected directly in History via
/// Shift+Click or Shift+Up/Down. Endpoints are stored by OID so paging,
/// sorting, quiet refreshes, or tab switches never misidentify them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct HistoryRange {
    /// Commit where the range selection began (anchor for further Shift+Click / Shift+Up/Down).
    pub(crate) anchor_oid: String,
    /// Active moving endpoint (most recently clicked or stepped to).
    pub(crate) target_oid: String,
    /// "Before" revision passed to `compare_revisions` (older commit by default, flipped when swapped).
    pub(crate) before_oid: String,
    /// "After" revision passed to `compare_revisions` (newer commit by default, flipped when swapped).
    pub(crate) after_oid: String,
    pub(crate) before_subject: String,
    pub(crate) after_subject: String,
    /// Inclusive visible row count between endpoints when selected (at least 2).
    pub(crate) commit_count: usize,
    /// Whether the user inverted comparison direction with Swap.
    pub(crate) swapped: bool,
}

/// Per-repository tab state owned by the active window and swapped cleanly into
/// [`repository_tabs::WarmTab`] on tab switch. Window-level chrome, executors,
/// focus handles, and active inspection widgets stay directly on [`GitTurtle`].
pub(crate) struct RepositoryWorkspace {
    pub(crate) repository: Option<GitRepository>,
    pub(crate) scope: Option<(String, worker::Scope)>,
    pub(crate) file_history: file_history::State,
    pub(crate) revision_inspection: revision_inspection::State,
    pub(crate) blame: blame::State,
    pub(crate) history_search: history_search::State,
    pub(crate) history_paging: history_paging::State,
    pub(crate) history_updates: history_updates::State,
    pub(crate) branches: Vec<Branch>,
    pub(crate) tags: Vec<gitturtle_core::Tag>,
    pub(crate) tags_truncated: bool,
    pub(crate) stashes: Vec<gitturtle_core::StashEntry>,
    pub(crate) submodules: Vec<gitturtle_core::SubmoduleSummary>,
    pub(crate) worktrees: Vec<Worktree>,
    pub(crate) selected_compare_commit: Option<String>,
    pub(crate) history_range: Option<HistoryRange>,
    pub(crate) nav_rows: Vec<NavRow>,
    pub(crate) nav_ids: Vec<ElementId>,
    pub(crate) nav_mode: NavMode,
    pub(crate) nav_cursor: Option<usize>,
    pub(crate) expanded_folders: HashSet<String>,
    pub(crate) commits: Vec<Commit>,
    pub(crate) visible: Vec<usize>,
    pub(crate) graph: Vec<graph::GraphRow>,
    pub(crate) graph_lanes: usize,
    pub(crate) graph_offset: usize,
    pub(crate) graph_notice: Option<String>,
    pub(crate) refs: worker::HistoryReferences,
    pub(crate) selected_commit: Option<usize>,
    pub(crate) parent: usize,
    pub(crate) history_scroll: UniformListScrollHandle,
    pub(crate) file_scroll: UniformListScrollHandle,
    pub(crate) history_list_layout: Option<(Size<Pixels>, Pixels)>,
    pub(crate) working_layout: std::cell::Cell<Option<Entity<workspace::WorkingInspectorLayout>>>,
    pub(crate) file_list_layout: Option<(Size<Pixels>, Pixels)>,
    pub(crate) nav_scroll: UniformListScrollHandle,
    pub(crate) history_horizontal: ScrollHandle,
    pub(crate) content_panels: Entity<ResizableState>,
    pub(crate) history_panels: Entity<ResizableState>,
    pub(crate) retained_history_files: Option<(Vec<FileChange>, Option<usize>)>,
    pub(crate) work_status: Option<Arc<gitturtle_core::RepositoryStatus>>,
    pub(crate) working_identity: Option<worker::GitDirectories>,
    pub(crate) integration_state: Option<gitturtle_core::OperationState>,
    pub(crate) bisect_state: Option<gitturtle_core::BisectState>,
    pub(crate) profile: Option<gitturtle_core::GitProfile>,
    pub(crate) remotes: Vec<gitturtle_core::Remote>,
    pub(crate) working_rows: Vec<workspace::WorkingRow>,
    pub(crate) working_selected: Option<(usize, gitturtle_core::ChangeArea)>,
    pub(crate) working_scroll: UniformListScrollHandle,
    pub(crate) working_selection: working_selection::Selection,
    pub(crate) operation_notice: Option<String>,
    pub(crate) operation_error: Option<views::OperationFailure>,
}

impl RepositoryWorkspace {
    pub(crate) fn empty(cx: &mut Context<GitTurtle>) -> Self {
        Self {
            repository: None,
            scope: None,
            file_history: file_history::State::default(),
            revision_inspection: revision_inspection::State::default(),
            blame: blame::State::default(),
            history_search: history_search::State::default(),
            history_paging: history_paging::State::default(),
            history_updates: history_updates::State::default(),
            branches: Vec::new(),
            tags: Vec::new(),
            tags_truncated: false,
            stashes: Vec::new(),
            submodules: Vec::new(),
            worktrees: Vec::new(),
            selected_compare_commit: None,
            history_range: None,
            nav_rows: Vec::new(),
            nav_ids: Vec::new(),
            nav_mode: NavMode::Local,
            nav_cursor: Some(0),
            expanded_folders: HashSet::new(),
            commits: Vec::new(),
            visible: Vec::new(),
            graph: Vec::new(),
            graph_lanes: 1,
            graph_offset: 0,
            graph_notice: None,
            refs: Default::default(),
            selected_commit: None,
            parent: 0,
            history_scroll: UniformListScrollHandle::new(),
            file_scroll: UniformListScrollHandle::new(),
            history_list_layout: None,
            working_layout: Default::default(),
            file_list_layout: None,
            nav_scroll: UniformListScrollHandle::new(),
            history_horizontal: ScrollHandle::new(),
            content_panels: cx.new(|_| ResizableState::default()),
            history_panels: cx.new(|_| ResizableState::default()),
            retained_history_files: None,
            work_status: None,
            working_identity: None,
            integration_state: None,
            bisect_state: None,
            profile: None,
            remotes: Vec::new(),
            working_rows: Vec::new(),
            working_selected: None,
            working_scroll: UniformListScrollHandle::new(),
            working_selection: working_selection::Selection::default(),
            operation_notice: None,
            operation_error: None,
        }
    }
}

impl std::ops::Deref for GitTurtle {
    type Target = RepositoryWorkspace;
    fn deref(&self) -> &Self::Target {
        &self.workspace
    }
}

impl std::ops::DerefMut for GitTurtle {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.workspace
    }
}

struct GitTurtle {
    workspace: RepositoryWorkspace,
    activity: activity::State,
    working_filter: Entity<InputState>,
    file_filter: Entity<InputState>,
    file_paths: path_filter::State,
    authentication: authentication::State,
    tag_actions: tags::State,
    worktree_management: worktrees::State,
    interactive_rebase: interactive_rebase::State,
    ignore_actions: ignore::State,
    discard_actions: discard::State,
    /// What the native menus were last built for
    /// (`GitTurtle::update_native_menus`).
    menu_state: Option<platform_polish::MenuState>,
    /// Last applied window title and proxy-icon document path, cached so
    /// AppKit / AccessKit metadata is updated only on actual changes.
    window_title: Option<String>,
    window_document_path: Option<Option<PathBuf>>,
    _window_geometry_save: Option<Task<()>>,
    #[cfg(not(test))]
    pending_window_geometry: Option<preferences::WindowGeometry>,
    #[cfg(target_os = "linux")]
    primary_menu: Entity<PrimaryMenu>,
    dialog_layer_subscription: Option<Subscription>,
    /// The window this view draws in, for work that needs it asked for
    /// with none at hand: Stashes cancels Review restore…'s preparation from
    /// its own listeners and as it is released
    /// (`GitTurtle::cancel_recovery_preparation`).
    window_handle: AnyWindowHandle,
    modal_was_open: bool,
    modal_return_focus: Option<FocusHandle>,
    /// The control the open modal would give focus back to as it opened,
    /// where the page behind it was restored while it showed: a control of
    /// the replaced page, which its close gives way to `modal_return_focus`
    /// (`GitTurtle::return_modal_to`).
    modal_replaced_focus: Option<FocusHandle>,
    modal_focus_generation: u64,
    /// Settings page view and its four text inputs, created lazily on first
    /// entry to Settings so startup into a repository allocates none of them.
    settings_ui: Option<settings::SettingsUi>,
    /// Where the Settings page's last build placed the picker cards, whose
    /// bodies `settings::CardLayer` draws after the page every frame.
    picker_cards: settings::CardSlots,
    automatic: automatic_refresh::State,
    branch_actions: branch_actions::State,
    recovery: recovery::State,
    page_return_focus: Option<FocusHandle>,
    page_origin: AppPage,
    project_panels: Entity<ResizableState>,
    commit_drafts: HashMap<PathBuf, CommitDraft>,
    /// Client-only project names, keyed by canonical worktree root. The Git
    /// repository and its folder never see these.
    project_names: HashMap<PathBuf, String>,
    rename_project: Option<Entity<projects::RenameProjectForm>>,
    /// Known projects and their user-defined groups, shown by the left pane.
    project_library: project_library::ProjectLibrary,
    /// Saved custom themes, which a custom `settings.theme` selection resolves against.
    custom_themes: Vec<appearance::custom::CustomTheme>,
    /// Whether the theme picker's retained miniature, body, and focus entities
    /// have been initialized (deferred until Settings is first opened).
    theme_cards_ready: bool,
    /// One miniature per picker card, built-in and custom, so the Settings
    /// picker can reuse the preview bodies that a palette change does not
    /// alter (`settings::ThemePreviewBody`). Each is stored with the selection
    /// it draws and found through `GitTurtle::theme_preview_body`, never by
    /// position: `ThemeChoice::ALL` is in display order, not discriminant
    /// order, and a custom id is not an index. `GitTurtle::set_custom_themes`
    /// is the only writer of `custom_themes` and keeps the custom entries in
    /// step: a saved palette is pushed into its existing body, which notifies
    /// only when it changed, and a deleted theme's body is dropped.
    theme_previews: Vec<(
        appearance::custom::ThemeSelection,
        Entity<settings::ThemePreviewBody>,
    )>,
    /// The picker cards' focus handles, one per built-in and one per saved
    /// custom theme, each stored with the selection its card draws. The app
    /// owns them, as it owns the miniatures, so they outlive a replayed page,
    /// and each card's button tracks its own (the patched kit
    /// `Button::track_focus`), so the picker finds the focused card for its
    /// focus ring;
    /// `GitTurtle::set_custom_themes` keeps the custom entries in step.
    theme_card_focus: Vec<(appearance::custom::ThemeSelection, FocusHandle)>,
    /// The picker cards' cached bodies (`settings::ThemeCardBody`), one per
    /// built-in and one per saved custom theme, each stored with the
    /// selection its card draws and kept in step as `theme_card_focus` is.
    /// `GitTurtle::sync_theme_cards` sets what each shows.
    theme_card_bodies: Vec<(
        appearance::custom::ThemeSelection,
        Entity<settings::ThemeCardBody>,
    )>,
    /// Test-only: the debug selector and accessible name of every card the
    /// last picker render built, in order
    /// (`theme_editor::tests::custom_themes_form_a_third_picker_group`).
    #[cfg(test)]
    card_names: std::cell::RefCell<Vec<(String, String)>>,
    /// Linux: the `appearance::omarchy` revision this window last took, or
    /// `None` before it took any (`GitTurtle::omarchy_changed`).
    #[cfg(target_os = "linux")]
    omarchy_revision: Option<u64>,
    /// Linux: the Omarchy card's choice waiting for its read
    /// (`GitTurtle::choose_omarchy`).
    #[cfg(target_os = "linux")]
    omarchy_choice: settings::OmarchyChoice,
    /// Test-only: whether the last Settings build drew Follow system on, off
    /// and disabled for the Omarchy theme, and its description
    /// (`settings::picker_tests::the_omarchy_card_selects_and_locks_follow_system`).
    #[cfg(test)]
    follow_system_row: std::cell::RefCell<Option<(bool, bool, SharedString)>>,
    /// Test-only: the debug selector and accessible name of every Your themes
    /// action the last Settings build drew: New theme…, Import… and each drawn
    /// row's Edit…, Export… and Delete…
    /// (`theme_editor::tests::your_themes_actions_carry_their_accessible_names`).
    #[cfg(test)]
    theme_action_names: std::cell::RefCell<Vec<(String, String)>>,
    /// Test-only: the debug selector and tooltip of New theme… and Import…
    /// as the last Settings build drew them
    /// (`settings::picker_tests::bound_tooltips_say_what_to_delete`).
    #[cfg(test)]
    theme_action_tooltips: std::cell::RefCell<[(String, String); 2]>,
    /// Test-only: the accessible name, tooltip and disabled state of the
    /// History rail's navigation button as the last draw built it
    /// (`views::tests::narrow_history_keeps_the_navigation_choice`).
    #[cfg(test)]
    rail_navigation: std::cell::Cell<Option<(&'static str, &'static str, bool)>>,
    /// Test-only: the refusal count and accessible name of the History rail's
    /// polite status node as the last draw of the rail built it, or `None`
    /// when it drew none
    /// (`views::tests::narrow_history_announces_the_refused_toggle`).
    #[cfg(test)]
    rail_announcement: std::cell::Cell<Option<(usize, &'static str)>>,
    /// Test-only: a line drawn above the Working inspector's list/composer
    /// body, as "Filtering working paths…" once was, and where each frame
    /// lays the list and the composer out (`workspace::WorkingProbe`,
    /// `motion::tests::the_list_keeps_its_bounds_in_every_frame_of_a_write`).
    #[cfg(test)]
    working_probe: workspace::WorkingProbe,
    /// Test-only: the palette every draw of this view saw. A Settings theme
    /// switch and a live-preview edit each cost exactly one draw, which
    /// already shows the new palette; see
    /// `theme_editor::tests::an_edit_and_a_switch_each_draw_the_window_once`.
    #[cfg(test)]
    draws: Vec<appearance::Palette>,
    project_pane: project_pane::State,
    draft_saver: commit_drafts::DraftSaver,
    recovery_drafts: recovery_drafts::State,
    draft_save_error: Option<String>,
    draft_repository: Option<PathBuf>,
    settings: AppSettings,
    preferences_writer: SerialExecutor,
    operations: SerialExecutor,
    operation_busy: Option<&'static str>,
    /// The look of the current busy spell, which waits a moment
    /// (`workspace::BusyLook`).
    busy_look: workspace::BusyLook,
    /// The look of the shown tab's working status not read, which waits as
    /// the busy spell's does while it is read
    /// (`GitTurtle::track_unread_look`).
    unread_look: workspace::BusyLook,
    /// What the shown repository's last working read failed with, which the
    /// branch picker says while no status is read and none is being read
    /// (`GitTurtle::working_status_not_read`).
    working_read_failure: Option<SharedString>,
    operation_repository: Option<PathBuf>,
    pending_push_after_commit: Option<(PathBuf, String, String, String)>,
    operation_outcomes: operations::RepositoryOutcomes,
    /// Refusals and failures reported in the window's error: a refusal while
    /// paused (`GitTurtle::refuse_while_paused`), Ignore… refused before its
    /// form opens, and every failure the shown tab's write reports
    /// (`GitTurtle::tab_operation_feedback`). Each draws the error's line as
    /// a fresh node, which assistive technology announces as it is added, so
    /// the same refusal asked for again is heard again: the line kept its
    /// node and its text, and a second Enter in a paused commit menu was
    /// silent. A refused write's box opens at its top for each
    /// (`views::RefusalBox`). Window-lived; it names the node and the box's
    /// scroll.
    error_refusals: usize,
    /// This showing of the preview, which a line beneath an open control
    /// belongs to: [`Self::clear_preview`] and a restored inspection start a
    /// new one, so the line goes when another file is shown.
    preview_showing: system_preview::Showing,
    operation_task: Option<Task<()>>,
    status_task: Option<Task<()>>,
    /// The status reads waiting in the operation executor's queue, one for
    /// each repository at most, whichever tab or route asked
    /// (`GitTurtle::refresh_worktree`). Window-lived, as the executor is.
    status_reads: operations::WaitingReads<PathBuf, worker::WorkingState>,
    /// The `work_generation` of the status read a write that changes only
    /// the working state asked for as it ended (Stage, Unstage, Discard,
    /// Ignore, Delete untracked file…, Resolve, a stash's recovery), or of
    /// the read that replaced it, as Refresh does (`refresh_worktree`):
    /// menus refuse writes while that read runs
    /// (`GitTurtle::write_unsettled`).
    status_after_write: Option<u64>,
    /// The repository whose working-state read was asked for while a write
    /// or a review's preparation ran, and waits for it to end
    /// (`GitTurtle::read_deferred_working`).
    working_read_deferred: Option<PathBuf>,
    work_generation: u64,
    /// The working-state reads this window has asked for, explicit and
    /// quiet alike: each takes the next number, which its reply carries
    /// (`GitTurtle::request_status_read`), so a read asked for before a
    /// refusal is told from one asked for after it. Window-lived, as the
    /// readers are, so numbers only grow across tabs.
    status_requests: u64,
    working_paths: working_selection::FilterState,
    quick_open_cache: Arc<std::sync::Mutex<worker::TrackedPathCache>>,
    integration_task: Option<Task<()>>,
    /// The busy state of a review's preparation that a page or tab switch
    /// dropped while its read may still run on the operation executor, and
    /// the wait for a marker queued behind that read
    /// (`GitTurtle::end_preparations`): reads asked for meanwhile are noted
    /// rather than queued behind it, and the marker's end reads them.
    dropped_preparation: Option<page_navigation::DroppedPreparation>,
    profiles: profiles::State,
    theme_editor: theme_editor::State,
    /// Last prepainted vertical offset of `working_scroll`, for nested wheel chaining.
    working_scroll_rest: std::rc::Rc<std::cell::Cell<Pixels>>,
    /// Nested wheel-chaining scroll state for Working Changes' selection bar.
    working_selection_scroll: tags::NestedScroll,
    /// The Working inspector's list and composer as one scrolling area,
    /// where the body cannot hold the list's floor and the composer with its
    /// Description section: Tab and Shift+Tab reveal each composer stop whole
    /// (`GitTurtle::render_working_body`).
    working_body: focus_reveal::FocusReveal,
    /// A row moving between Staged and Unstaged after its Stage or Unstage.
    working_travel: motion::RowTravel,
    /// The pointer where a row's Stage or Unstage was pressed, until it moves.
    still_pointer: Option<motion::StillPointer>,
    page: AppPage,
    /// The page the last frame drew, which a frame drawing another hides the window's tooltip
    /// for ([`GitTurtle::hide_tooltip_on_page_change`]).
    drawn_page: Option<AppPage>,
    hub: Entity<projects::ProjectHub>,
    commit_title: Entity<InputState>,
    commit_message: Entity<TextareaState>,
    branch_name: Entity<InputState>,
    branch_input_scope: BranchInputScope,
    remote_name: Entity<InputState>,
    remote_branch: Entity<InputState>,
    settings_drafts: settings::DraftState,
    column_drag: Option<(columns::ColumnId, Pixels, f32)>,
    column_menu: bool,
    /// The Columns button's focus, which Escape closing its panel gives
    /// focus back to (`clear_search`).
    columns_focus: FocusHandle,
    /// The Columns panel's own focus, around its controls: a press on the
    /// button that closes the panel asks whether focus is inside it.
    columns_panel_focus: FocusHandle,
    /// Stable focus handles for Compare's text-mode toggle buttons and its
    /// collapsed mode menu so resizing between them transfers focus cleanly.
    text_mode_focus: [FocusHandle; TextMode::COUNT],
    text_mode_menu_focus: FocusHandle,
    git_actions_open: bool,
    layout_trace: Option<(
        Size<Pixels>,
        appearance::custom::ThemeSelection,
        appearance::Density,
        u8,
        u8,
        bool,
    )>,
    worker: Worker,
    task: Option<Task<()>>,
    generation: u64,
    /// The generation of the preview read that the person's explicit choice
    /// of its file started or waits on: a click on its row, or Enter on the
    /// row selected. Only its landing activates the preview, where a
    /// conflict's result draft takes focus ([`Self::ensure_conflict_view`]);
    /// any other landing, as a write's status read selecting the row again
    /// or an arrow key moving the selection, leaves focus where it is.
    preview_activation: Option<u64>,
    /// The last preview read asked for, which Back abandons whatever its
    /// label while it is in flight, and which choosing its file again keeps
    /// (`Self::preview_in_flight`).
    preview_read: Option<PreviewRead>,
    path: Option<PathBuf>,
    limit: usize,
    repository_tabs: repository_tabs::State,
    nav_focus: FocusHandle,
    /// The shown tab's way back from its mark, Refresh or Open…, where the
    /// page draws it: the navigation's Refresh on History, the rail's Open
    /// repository where the rail stands in its place. Focus goes there from
    /// a menu the mark closes (`GitTurtle::close_menus_for_the_mark`), and
    /// back there as a Refresh it held leaves the tab marked
    /// (`GitTurtle::return_to_the_way_back`).
    mark_way_back: FocusHandle,
    seed_folders: bool,
    selected_file: Option<usize>,
    files: Vec<FileChange>,
    content: Option<Arc<Content>>,
    patch_editor: Option<Entity<EditorState>>,
    patch_decoration: Option<editor_find::PatchDecorations>,
    patch_view: Option<Entity<diff_view::DiffView>>,
    partial_subscription: Option<Subscription>,
    split_view: Option<Entity<split_diff::SplitView>>,
    split_partial_subscription: Option<Subscription>,
    markdown_view: Option<Entity<markdown_view::View>>,
    conflict_view: Option<Entity<conflicts::ConflictView>>,
    conflict_subscription: Option<Subscription>,
    conflict_drafts: HashMap<(PathBuf, PathBuf), conflicts::Draft>,
    before_editor: Option<Entity<EditorState>>,
    after_editor: Option<Entity<EditorState>>,
    formatted_editor: Option<Entity<EditorState>>,
    tabular_scroll: ScrollHandle,
    images: [Option<Arc<RenderImage>>; 2],
    text_mode: TextMode,
    review: text_review::State,
    signature_executor: SerialExecutor,
    signature_task: Option<Task<()>>,
    signature_generation: u64,
    signature_cancel: gitturtle_core::HistoryCancellation,
    commit_signature: Option<(String, gitturtle_core::CommitSignature)>,
    zoom: f32,
    image_comparison: image_compare::State,
    image_scroll: ScrollHandle,
    image_drag: Option<(Point<Pixels>, Point<Pixels>)>,
    search: Entity<InputState>,
    nav_search: Entity<InputState>,
    subscriptions: Vec<Subscription>,
    _display_preferences_task: Option<Task<()>>,
    /// Whether More contrast was on when this window last applied its theme
    /// (`apply_appearance`), so a change of it, from any path, applies the
    /// theme again once (`GitTurtle::show_display_preferences`).
    applied_contrast: bool,
    app_focus: FocusHandle,
    focus: FocusHandle,
    file_focus: FocusHandle,
    /// Quick source's "Tracked source information", which stands where the
    /// changed files would and holds the focus that lands on them there
    /// while the file is read (`GitTurtle::files_focus`), so the window's
    /// shortcuts reach it. The source text takes it as it lands
    /// (`GitTurtle::focus_quick_source_text`).
    source_focus: FocusHandle,
    /// The cursor row's menu in the changed-file or Working Changes list,
    /// opened from the keyboard (`native_accessibility::RowActions`).
    file_menu: Option<native_accessibility::KeyboardMenu>,
    /// The Working Changes row `file_menu` was opened on, while the menu is
    /// that list's: the file its items were last built from, by path and
    /// group, whether the row had its Stage or Unstage control, and whether
    /// they were built refusing writes. Installed rows move the menu with the
    /// row, build it again where the file's status changed, or close it where
    /// the row went, and a write's start or end builds it again from the file
    /// as it then stands (`follow_working_menu`).
    file_menu_row: Option<workspace::WorkingMenu>,
    /// The Working Changes file rows' element IDs, made once per row of the
    /// status the rows show (`working_row_key`).
    working_row_ids: std::cell::RefCell<workspace::WorkingRowIds>,
    /// The selected commit's menu in History's list, opened from the
    /// keyboard (`native_accessibility::RowActions`).
    commit_menu: Option<native_accessibility::KeyboardMenu>,
    /// The cursor row's menu in the navigator, opened from the keyboard
    /// (`native_accessibility::ManageNavigation`).
    nav_menu: Option<native_accessibility::KeyboardMenu>,
    /// The header's Pull requests button, full or compact: the GitHub panel it
    /// opens returns focus to it on close.
    pull_requests_focus: FocusHandle,
    /// Which list draws its keyboard focus ring.
    focus_ring: focus_ring::FocusRing,
    /// The line Compare's failing Git LFS sides say above the comparison.
    lfs_failure_line: lfs_download::FailureLine,
    /// Who asked for the LFS download whose confirmation is open or whose
    /// write runs, and how the last ended (`lfs_download::Downloads`).
    lfs_downloads: lfs_download::Downloads,
    /// The dialog controls whose keys the status bar names.
    dialog_hints: shortcuts::DialogHints,
    /// A press of Pull requests that could not open the panel, which the
    /// status bar says while it is fresh.
    github_refusal: github_view::OpenRefusal,
    pane: Pane,
    loading: Option<&'static str>,
    error: Option<String>,
    status: String,
    /// The parts the status was last joined from where one comes from user
    /// text (`views::StatusParts`): the status line reads them only while
    /// it still says that text, so a status set since, or restored, as File
    /// History's return restores one, needs nothing reset here.
    status_parts: views::StatusParts,
    /// A Git write's outcome, which the status line keeps over the reads
    /// that follow it for as long as a control confirms in place
    /// (`workspace::StatusOutcome`).
    status_outcome: Option<workspace::StatusOutcome>,
    sidebar: bool,
    history_sidebar: bool,
    /// Toggle Sidebar presses refused because History is too narrow for its
    /// navigation. The rail announces each one with a fresh polite status
    /// node, so a repeated press is heard again. Window-lived and never
    /// retained: render clears it once narrow History is not drawn, so
    /// returning there announces nothing stale.
    navigation_refusals: usize,
    history_width: f32,
    /// History's table insets and narrow History's subject floor, measured
    /// from the window's font and sizes by the last History render
    /// (`views::HistoryMetrics`), so the lane commands between frames lay the
    /// columns out as that frame did. Never saved or retained by a tab, and
    /// zero until History first renders.
    history_metrics: std::cell::Cell<views::HistoryMetrics>,
    mode: WorkspaceMode,
    restore_commit: Option<String>,
    preferred_file: Option<PathBuf>,
    interaction_started: Option<Instant>,
    inspector_message: commit_message::State,
}

impl GitTurtle {
    fn new(
        initial: Option<PathBuf>,
        preferences: Preferences,
        tab_session: repository_tabs::Session,
        activity: activity::State,
        recovery_drafts: recovery_drafts::State,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // Register window-wide action forwarding above Root's sibling layers so
        // Refresh and window controls still dispatch while a dialog or sheet
        // holds focus.
        gpui_kit::base::Root::register_plugin(cx, |_, _| views::WindowActionHost);
        let search =
            cx.new(|cx| InputState::new(window, cx).placeholder(views::SEARCH_PLACEHOLDERS[0]));
        let nav_search =
            cx.new(|cx| InputState::new(window, cx).placeholder(views::NAV_FILTER_PLACEHOLDERS[0]));
        let settings = preferences.settings.clone();
        appearance::apply_text_sizes(
            settings.interface_text_size,
            settings.code_text_size,
            window,
            cx,
        );
        let hub = cx.new(|cx| {
            projects::ProjectHub::new(
                preferences.recent_repositories.clone(),
                preferences.project_names.clone(),
                settings.default_branch.clone(),
                window,
                cx,
            )
        });
        let commit_title =
            cx.new(|cx| InputState::new(window, cx).placeholder(workspace::TITLE_PLACEHOLDER));
        let commit_message = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(workspace::DESCRIPTION_PLACEHOLDER)
                .rows(5)
        });
        let branch_name = cx.new(|cx| InputState::new(window, cx).placeholder("feature/my-change"));
        let remote_name = cx.new(|cx| InputState::new(window, cx).placeholder("Remote"));
        let remote_branch = cx.new(|cx| InputState::new(window, cx).placeholder("Remote branch"));
        let settings_drafts = settings::DraftState::new(settings.default_branch.clone());
        let file_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(views::CHANGED_FILTER_PLACEHOLDER));
        let working_filter =
            cx.new(|cx| InputState::new(window, cx).placeholder(workspace::FILTER_PLACEHOLDER));
        let mut this = Self {
            workspace: RepositoryWorkspace::empty(cx),
            activity,
            recovery_drafts,
            working_filter: working_filter.clone(),
            file_filter: file_filter.clone(),
            file_paths: path_filter::State::default(),
            authentication: authentication::State::default(),
            tag_actions: tags::State::default(),
            worktree_management: worktrees::State::default(),
            interactive_rebase: interactive_rebase::State::default(),
            ignore_actions: ignore::State::default(),
            discard_actions: discard::State::default(),
            menu_state: None,
            window_title: None,
            window_document_path: None,
            _window_geometry_save: None,
            #[cfg(not(test))]
            pending_window_geometry: None,
            #[cfg(target_os = "linux")]
            primary_menu: {
                let owner = cx.entity().downgrade();
                cx.new(|_| PrimaryMenu::new(owner))
            },
            dialog_layer_subscription: None,
            window_handle: window.window_handle(),
            modal_was_open: false,
            modal_return_focus: None,
            modal_replaced_focus: None,
            modal_focus_generation: 0,
            settings_ui: None,
            picker_cards: settings::CardSlots::default(),
            automatic: automatic_refresh::State::default(),
            branch_actions: branch_actions::State::default(),
            recovery: recovery::State::default(),
            page_return_focus: None,
            page_origin: AppPage::Projects,
            project_panels: cx.new(|_| ResizableState::default()),
            commit_drafts: preferences.commit_drafts,
            project_names: preferences.project_names.clone(),
            project_library: preferences.project_library.clone(),
            custom_themes: preferences.custom_themes.clone(),
            theme_cards_ready: false,
            theme_previews: Vec::new(),
            theme_card_focus: Vec::new(),
            theme_card_bodies: Vec::new(),
            #[cfg(test)]
            draws: Vec::new(),
            #[cfg(test)]
            card_names: Default::default(),
            #[cfg(target_os = "linux")]
            omarchy_revision: None,
            #[cfg(target_os = "linux")]
            omarchy_choice: Default::default(),
            #[cfg(test)]
            follow_system_row: Default::default(),
            #[cfg(test)]
            theme_action_names: Default::default(),
            #[cfg(test)]
            theme_action_tooltips: Default::default(),
            #[cfg(test)]
            rail_navigation: Default::default(),
            #[cfg(test)]
            rail_announcement: Default::default(),
            #[cfg(test)]
            working_probe: Default::default(),
            project_pane: project_pane::State::new(cx),
            rename_project: None,
            draft_saver: commit_drafts::DraftSaver::default(),
            draft_save_error: None,
            draft_repository: None,
            settings,
            preferences_writer: shared_preferences_writer(cx),
            operations: SerialExecutor::new_write("gitturtle-operations"),
            operation_busy: None,
            busy_look: workspace::BusyLook::default(),
            unread_look: workspace::BusyLook::default(),
            working_read_failure: None,
            operation_repository: None,
            pending_push_after_commit: None,
            operation_outcomes: operations::RepositoryOutcomes::default(),
            error_refusals: 0,
            preview_showing: system_preview::Showing::next(),
            operation_task: None,
            status_task: None,
            status_reads: Default::default(),
            status_after_write: None,
            working_read_deferred: None,
            work_generation: 0,
            status_requests: 0,
            working_paths: working_selection::FilterState::default(),
            quick_open_cache: Arc::new(std::sync::Mutex::new(worker::TrackedPathCache::default())),
            integration_task: None,
            dropped_preparation: None,
            profiles: profiles::State::default(),
            theme_editor: theme_editor::State::default(),
            working_scroll_rest: std::rc::Rc::default(),
            working_selection_scroll: tags::NestedScroll::default(),
            working_body: focus_reveal::FocusReveal::new(focus_reveal::Trigger::Keyboard),
            working_travel: motion::RowTravel::Idle,
            still_pointer: None,
            page: if initial.is_some() {
                AppPage::Repository
            } else {
                AppPage::Projects
            },
            drawn_page: None,
            hub: hub.clone(),
            commit_title,
            commit_message,
            branch_name,
            branch_input_scope: BranchInputScope::default(),
            remote_name,
            remote_branch,
            settings_drafts,
            column_drag: None,
            column_menu: false,
            columns_focus: cx.focus_handle(),
            columns_panel_focus: cx.focus_handle(),
            text_mode_focus: std::array::from_fn(|_| cx.focus_handle()),
            text_mode_menu_focus: cx.focus_handle(),
            git_actions_open: false,
            layout_trace: None,
            worker: Worker::new(),
            task: None,
            generation: 0,
            preview_activation: None,
            preview_read: None,
            path: None,
            limit: 500,
            repository_tabs: repository_tabs::State::from_session(tab_session),
            // A Tab stop, as the lists below are: GPUI ignores the `tab_stop`
            // of a div that tracks a handle of its own, so a list whose
            // handle is made without it is passed over by Tab and Shift+Tab.
            nav_focus: cx.focus_handle().tab_stop(true),
            mark_way_back: cx.focus_handle(),
            seed_folders: true,
            selected_file: None,
            files: vec![],
            content: None,
            patch_editor: None,
            patch_decoration: None,
            patch_view: None,
            partial_subscription: None,
            split_view: None,
            split_partial_subscription: None,
            markdown_view: None,
            conflict_view: None,
            conflict_subscription: None,
            conflict_drafts: HashMap::new(),
            before_editor: None,
            after_editor: None,
            formatted_editor: None,
            tabular_scroll: ScrollHandle::new(),
            images: [None, None],
            text_mode: TextMode::Unified,
            review: text_review::State::default(),
            signature_executor: SerialExecutor::new("gitturtle-signatures"),
            signature_task: None,
            signature_generation: 0,
            signature_cancel: gitturtle_core::HistoryCancellation::default(),
            commit_signature: None,
            zoom: 0.,
            image_comparison: image_compare::State::default(),
            image_scroll: ScrollHandle::new(),
            image_drag: None,
            search: search.clone(),
            nav_search: nav_search.clone(),
            subscriptions: vec![],
            _display_preferences_task: None,
            applied_contrast: appearance::more_contrast(cx),
            // The window's root, which draws no ring, is no Tab stop.
            app_focus: cx.focus_handle(),
            // History's commit list, and the file list Compare's changed
            // files, Working Changes' files and File history's revisions
            // share: each a Tab stop (`nav_focus`).
            focus: cx.focus_handle().tab_stop(true),
            file_focus: cx.focus_handle().tab_stop(true),
            // No Tab stop: Quick source's information holds no selection,
            // and its controls are their own stops. It once tracked
            // `file_focus`, which drew no ring there.
            source_focus: cx.focus_handle(),
            file_menu: None,
            file_menu_row: None,
            working_row_ids: Default::default(),
            commit_menu: None,
            nav_menu: None,
            pull_requests_focus: cx.focus_handle(),
            focus_ring: focus_ring::FocusRing::default(),
            lfs_failure_line: lfs_download::FailureLine::new("lfs-preview-failure", cx),
            lfs_downloads: Default::default(),
            dialog_hints: shortcuts::DialogHints::default(),
            github_refusal: github_view::OpenRefusal::default(),
            pane: Pane::History,
            loading: None,
            error: None,
            status: "Open a repository to explore its history".into(),
            status_parts: views::StatusParts::default(),
            status_outcome: None,
            sidebar: true,
            history_sidebar: true,
            navigation_refusals: 0,
            history_width: 900.,
            history_metrics: Default::default(),
            mode: WorkspaceMode::History,
            restore_commit: None,
            preferred_file: None,
            interaction_started: None,
            inspector_message: commit_message::State::default(),
        };
        text::set_tab_width(this.settings.tab_width);
        desktop_text::set_custom_code_font(&this.settings.code_font, cx);
        this.worker
            .set_dark_mermaid(gpui_kit::component::Theme::global(cx).mode.is_dark());
        this.worker
            .set_diff_algorithm(core_diff_algorithm(this.settings.diff_algorithm));
        this.rebuild_project_rows();
        this.load_profiles(window, cx);
        this.install_draft_quit_observer(cx);
        this.install_tab_quit_observer(window, cx);
        register_app_window(window, &cx.entity(), cx);
        let weak_close = cx.entity().downgrade();
        window.on_window_should_close(cx, move |_window, cx| {
            weak_close
                .read_with(cx, |app, _| app.operation_busy.is_none())
                .unwrap_or(true)
        });
        this.subscriptions
            .push(cx.observe_window_bounds(window, |this, window, cx| {
                this.schedule_window_geometry_save(window, cx);
            }));
        #[cfg(target_os = "linux")]
        this.subscriptions
            .push(cx.observe_button_layout_changed(window, |_, window, cx| {
                window.refresh();
                cx.notify();
            }));
        this.draft_saver.install_quit_observer(cx);
        this.subscriptions.push(cx.subscribe_in(
            &file_filter,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.change_file_filter(window, cx);
                }
            },
        ));
        this.subscriptions.push(cx.subscribe_in(
            &working_filter,
            window,
            |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.filter_working_paths(window, cx);
                }
            },
        ));
        this.subscriptions
            .push(cx.observe_window_appearance(window, |this, window, cx| {
                #[cfg(target_os = "linux")]
                let accent_changed = appearance::sync_macos_system_accent(cx);
                #[cfg(not(target_os = "linux"))]
                let accent_changed = false;
                if this.settings.follow_system || (accent_changed && this.settings.system_accent) {
                    this.apply_appearance(window, cx);
                }
            }));
        this.subscriptions.push(
            cx.subscribe_in(&search, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.history_query_changed(window, cx);
                    cx.notify();
                }
            }),
        );
        this.subscriptions.push(
            cx.subscribe_in(&nav_search, window, |this, _, event, _, cx| {
                if matches!(event, InputEvent::Change) && !this.repository_tabs.switching {
                    this.rebuild_navigation(cx);
                    this.nav_scroll.scroll_to_item(0, ScrollStrategy::Top);
                    cx.notify();
                }
            }),
        );
        this.subscriptions
            .push(cx.subscribe_in(&hub, window, |this, _, event, window, cx| {
                this.project_event(event, window, cx);
            }));
        this.subscriptions.push(cx.subscribe_in(
            &this.commit_message.clone(),
            window,
            |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.persist_commit_draft(window, cx);
                }
                cx.notify();
            },
        ));
        this.subscriptions.push(cx.subscribe_in(
            &this.commit_title.clone(),
            window,
            |this, _, event, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.persist_commit_draft(window, cx);
                }
                cx.notify();
            },
        ));
        for input in [&this.branch_name, &this.remote_name, &this.remote_branch] {
            this.subscriptions
                .push(cx.subscribe_in(input, window, |_, _, event, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        cx.notify();
                    }
                }));
        }
        for panels in [
            &this.workspace.content_panels,
            &this.workspace.history_panels,
            &this.project_panels,
        ] {
            this.subscriptions
                .push(cx.observe(panels, |_, _, cx| cx.notify()));
        }
        this.subscribe_settings_inputs(window, cx);
        // Linux: the desktop's Omarchy theme, read at launch and followed while
        // it is selected, reaches this window through its one owner.
        #[cfg(target_os = "linux")]
        {
            this.subscriptions.push(
                cx.observe_global_in::<appearance::omarchy::Omarchy>(window, |this, window, cx| {
                    this.omarchy_changed(window, cx)
                }),
            );
            // What launch already read, applied once the window is assembled.
            cx.defer_in(window, |this, window, cx| this.omarchy_changed(window, cx));
            // The desktop's answer, which its settings-portal observer has
            // already resolved with the person's choices (`desktop_text`,
            // `native_accessibility::sync_preferences`), applies this window's
            // theme again when More contrast changed and pauses its playback
            // while motion is reduced, as the macOS display-change
            // notification does.
            this.subscriptions.push(
                cx.observe_global_in::<native_accessibility::DesktopDisplay>(
                    window,
                    |this, window, cx| {
                        let arrived = native_accessibility::desktop_arrived(cx);
                        this.show_display_preferences(
                            arrived.filter(|_| trace_enabled()),
                            window,
                            cx,
                        );
                        cx.notify();
                    },
                ),
            );
        }
        this._display_preferences_task =
            native_accessibility::observe_display_preferences(window, cx);
        this.subscriptions
            .push(cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    native_accessibility::sync_preferences(cx);
                    desktop_text::refresh(cx);
                    #[cfg(target_os = "linux")]
                    {
                        appearance::omarchy::refresh(cx);
                        if appearance::sync_macos_system_accent(cx) && this.settings.system_accent {
                            this.apply_appearance(window, cx);
                        }
                    }
                    this.show_display_preferences(None, window, cx);
                }
                if window.is_window_active() && this.repository.is_some() {
                    this.ensure_local_watcher(true, window, cx);
                    this.queue_automatic_refresh(
                        local_refresh::LocalChange {
                            rescan: true,
                            ..Default::default()
                        },
                        window,
                        cx,
                    );
                }
            }));
        window.focus(
            if initial.is_some() {
                &this.focus
            } else {
                &this.app_focus
            },
            cx,
        );
        if let Some(path) = initial {
            // Saved tabs consult the window's dialog/sheet root while opening.
            // The caller installs Root only after this constructor returns.
            cx.defer_in(window, move |this, window, cx| {
                this.open(path, None, window, cx);
            });
        }
        this
    }

    fn request(
        &mut self,
        job: Job,
        label: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pause_history_search_for_read();
        self.cancel_automatic_read();
        self.generation += 1;
        let generation = self.generation;
        // A history page read this one replaces never lands its scope.
        self.history_paging.end_read();
        self.loading = Some(label);
        self.error = None;
        self.preview_read = PreviewRead::of(&job, generation);
        let reviewing = matches!(&job, Job::ReviewText { .. });
        // A working row's read, which may be the one a partial write's
        // landing waits for (`end_partial_landing`).
        let previewing = matches!(&job, Job::WorkingPreview { .. });
        let opening = matches!(&job, Job::Open { .. }).then(|| {
            self.operation_outcomes
                .begin_open(&self.operation_error, &self.operation_notice)
        });
        let response = self.worker.submit(job);
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let reply = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if generation != this.generation {
                    return;
                }
                this.loading = None;
                this.task = None;
                // A read that ends with no reply to use, failed or dropped,
                // ends a cold tab's restore waiting for it, as a read that
                // replaces it does (`end_replaced_restore`): the tab, left,
                // stays warm with what it shows. A restore that would have
                // gone on to Compare stays in History then, where History's
                // search asked for meanwhile opens (`run_pending_search`);
                // held for that Compare, it was lost. A history page's scope
                // ends with it, paging left as it was.
                if !matches!(&reply, Ok(Ok(_))) {
                    this.settle_quick_source_focus();
                    this.history_paging.end_read();
                    if this.repository_tabs.restoring.take().is_some() {
                        this.run_pending_search(window, cx);
                    }
                }
                // Dropped unanswered by the worker, the read is over all the
                // same: left loading, it held quiet reads off, a write's
                // reload with them, and every menu that waits for that
                // reload stayed refused. An Open so dropped fails as an
                // interrupted one: ended alone, it left the window on the
                // repository page with nothing read and nothing to say why,
                // and the hub busy behind it, its actions refused.
                let result = match reply {
                    Ok(result) => result,
                    Err(_) if opening.is_some() => Err(anyhow::anyhow!(
                        "Repository read was interrupted. Open the repository again to retry."
                    )),
                    Err(_) => {
                        this.release_text_review(cx);
                        // A partial write's landing so dropped says why in
                        // the view's place, as a failed one does: the view
                        // once went with nothing said.
                        if previewing && this.end_partial_landing(window, cx) {
                            this.error = Some(workspace::LANDING_INTERRUPTED.to_owned());
                        }
                        this.try_automatic_refresh(window, cx);
                        cx.notify();
                        return;
                    }
                };
                match result {
                    Ok(output) => {
                        if let (Some(opening), Output::Snapshot(snapshot)) = (opening, &output) {
                            this.operation_outcomes.opened(
                                snapshot.repository.path(),
                                opening,
                                &mut this.workspace.operation_error,
                                &mut this.workspace.operation_notice,
                            );
                        }
                        this.receive(output, window, cx);
                    }
                    Err(error) => {
                        this.release_text_review(cx);
                        if previewing {
                            this.end_partial_landing(window, cx);
                        }
                        this.error = Some(format!("{error:#}"));
                        if reviewing {
                            this.text_review_failed();
                        }
                        // Only the repository's own read speaks for it: a
                        // failed Open marks its tab and is the opening error
                        // the Projects page shows. Any other read's failure,
                        // a preview's or a review's, stays in its pane; set
                        // on the hub as well, a review past its limit met
                        // the person who closed the tab as Projects' alert.
                        let opening_failed = opening.is_some();
                        if opening_failed {
                            if this.tab_opening_failed(gitturtle_core::could_not_check(&error)) {
                                this.close_menus_for_the_mark(window, cx);
                            }
                            this.return_to_the_way_back(window, cx);
                        }
                        this.status = "Read could not complete".into();
                        this.hub.update(cx, |hub, cx| {
                            hub.set_busy(false, cx);
                            if opening_failed {
                                hub.set_error(this.error.clone(), cx);
                            }
                        });
                        if this.repository.is_none() {
                            this.show_projects_for_failed_open(window, cx);
                        }
                    }
                }
                this.try_automatic_refresh(window, cx);
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// The preview read in flight, if the window's read under way is one:
    /// asked for by `request` at the current generation and not yet
    /// answered, whatever label it shows.
    fn preview_in_flight(&self) -> Option<&PreviewRead> {
        self.preview_read
            .as_ref()
            .filter(|read| read.generation == self.generation && self.loading.is_some())
    }

    fn open(
        &mut self,
        path: PathBuf,
        scope: Option<(String, worker::Scope)>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // History's search held for a snapshot read earlier is for that
        // read alone (`run_pending_search`).
        self.repository_tabs.drop_pending_search();
        if self.tab_open_requested(&path, &scope, window, cx) {
            return;
        }
        // Before the return to History below takes focus to the list.
        self.note_open_focus(window, cx);
        // A repository opened again in place, as History's Refresh opens
        // it, drops what it was preparing, and waits for its read as a
        // switch that drops it does, or holds the wait for a preparation a
        // switch dropped, whichever tab asked for it, since that read still
        // runs on the executor every tab shares
        // (`wait_for_cancelled_preparation`): the snapshot's working read
        // waits for the wait's end rather than queue behind that read.
        // One opened in a new tab or a tab switched to has none shown here:
        // the tab left dropped what it was preparing (`retain_active_tab`),
        // and the window waits for that read as a warm tab's switch does.
        // Cancelled here too, a cold tab's switch, unlike a warm one's, let
        // the next tab queue its reads behind the read.
        if self.repository.is_some() {
            let busy = self.operation_busy;
            self.cancel_branch_action();
            self.cancel_recovery_read();
            self.cancel_tag_action();
            self.cancel_interactive_rebase_action();
            self.cancel_ignore_action();
            self.cancel_discard_action();
            self.wait_for_cancelled_preparation(busy, window, cx);
        }
        // The working read Changes asked for while a preparation cancelled
        // above ran is dropped: the snapshot opened below reads the working
        // state too. As History's Refresh cancelled Discard…'s review, the
        // read once stayed noted, and a later preparation's end read unasked.
        self.working_read_deferred = None;
        self.close_inspections(window, cx);
        self.close_blame(window, cx);
        self.blame = blame::State::default();
        self.discard_history_search();
        self.forget_page_return();
        self.restore_commit = if self.path.as_ref() == Some(&path) && self.scope == scope {
            self.selected_commit.map(|i| self.commits[i].oid.clone())
        } else {
            None
        };
        if self.path.as_ref() != Some(&path) {
            self.forget_repository_state(window, cx);
        }
        // A marked tab read again from its way back keeps focus there for
        // the whole read, never passing through the list it draws empty.
        let keep_the_way_back = self.open_keeps_the_way_back(&path);
        self.return_to_history(!keep_the_way_back, window, cx);
        if self.path.as_ref() != Some(&path) {
            self.history_updates.committed = None;
        }
        self.forget_history_rows();
        self.path = Some(path.clone());
        // A wait for a preparation another tab dropped says where it runs.
        self.hold_dropped_preparation();
        self.scope = scope;
        // A tab opened before finds its own repository again or none; only a
        // new tab's explicit open, or one of a marked tab's folder, may land
        // on the work tree enclosing `path`.
        let afresh = self.repository_tabs.recapture_asked(&path);
        let (root, git_dir) = if afresh {
            None
        } else {
            self.repository_tabs
                .reopen_root(&path, self.scope.as_ref().map(|s| &s.1))
        }
        .unzip();
        self.request(
            Job::Open {
                path,
                scope: self.scope.as_ref().map(|s| s.1.clone()),
                limit: self.limit,
                root,
                git_dir: git_dir.flatten(),
            },
            "Reading local history…",
            window,
            cx,
        );
        if afresh {
            self.repository_tabs.recapture_reading(self.generation);
        }
    }

    /// Forgets what the window read of its repository, as an Open of another
    /// path does before its read, and as a fresh capture's accepted snapshot
    /// does before its status read starts (`tab_snapshot_accepted`): the
    /// working status with its rows, selection and staged counts, the
    /// remotes, the integration state, the Git identity and Targets' remote
    /// fields, the navigation's branches and worktrees. So nothing from
    /// another Git directory is shown or acted on until that repository's
    /// own read lands, and Fetch, Pull, Push, Commit and Stage refuse as
    /// they do with nothing read yet.
    fn forget_repository_state(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clear_commit_signature();
        self.pending_push_after_commit = None;
        self.inspector_message
            .replace(commit_message::State::default(), cx);
        self.file_filter
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.automatic.reset();
        self.retained_history_files = None;
        self.repository = None;
        self.work_generation += 1;
        self.work_status = None;
        self.working_identity = None;
        self.working_read_failure = None;
        self.working_paths.reset();
        self.integration_state = None;
        self.bisect_state = None;
        self.profile = None;
        self.remotes.clear();
        self.working_rows.clear();
        self.working_selected = None;
        self.working_selection.clear();
        self.working_filter
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.remote_name
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.remote_branch
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.branches.clear();
        self.tags.clear();
        self.tags_truncated = false;
        self.stashes.clear();
        self.submodules.clear();
        self.selected_compare_commit = None;
        self.history_range = None;
        self.worktrees.clear();
        self.nav_rows.clear();
        self.nav_ids.clear();
        self.expanded_folders.clear();
        self.seed_folders = true;
        self.preferred_file = None;
        self.nav_scroll.scroll_to_item(0, ScrollStrategy::Top);
    }

    /// Forgets History's rows as an Open does before its read: the rows
    /// with their graph and refs, the selected commit with its changed
    /// files and comparison, the row retained for that selection
    /// (`automatic.retained_commit`), and the tips a cue compares a later
    /// read with.
    fn forget_history_rows(&mut self) {
        self.history_updates.reset_history();
        self.automatic.retained_commit = None;
        self.refs = Default::default();
        self.clear_preview();
        self.files.clear();
        self.file_paths.reset();
        self.selected_file = None;
        self.selected_commit = None;
        self.history_range = None;
        self.commits.clear();
        self.visible.clear();
        self.graph.clear();
        self.graph_notice = None;
    }

    /// Forgets, for a fresh capture that Show latest or a quiet read lands
    /// (`GitTurtle::shows_another_repository`), what an Open of another
    /// path forgets before its read: the inspections and History's search
    /// over the replaced repository, what the window read of it
    /// (`forget_repository_state`), its rows, the selected commit and the
    /// row retained for it (`forget_history_rows`), the commit a write
    /// created there and a selection a reopen would restore. The landing
    /// then installs the found repository's history and opens its current
    /// branch's folders (`seed_navigation_folders`). Installed over them,
    /// the selected commit of the replaced repository stayed selected,
    /// retained as a row at the list's end, and its row menu offered to
    /// revert it in the found one.
    fn forget_captured_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_inspections(window, cx);
        self.discard_history_search();
        self.forget_repository_state(window, cx);
        self.restore_commit = None;
        self.history_updates.committed = None;
        self.forget_history_rows();
    }

    /// Selects History's newest visible row as an Open's snapshot does as
    /// it lands, where a fresh capture by Show latest or a quiet read
    /// (`forget_captured_history`) left nothing selected: shown, with its
    /// changed files read; behind Changes, as the row History opens on.
    /// Left unselected, History showed the found repository's rows beside
    /// an empty Files pane.
    fn select_newest_as_an_open_does(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(newest) = self.visible.first().copied() else {
            return;
        };
        if self.selected_commit.is_some() {
            return;
        }
        match self.mode {
            WorkspaceMode::History => self.select_commit(newest, window, cx),
            WorkspaceMode::Working => self.selected_commit = Some(newest),
            _ => {}
        }
    }

    /// Opens the navigation's folders that hold the current branch, once
    /// its folder state was forgotten (`forget_repository_state`), as an
    /// Open's snapshot opens them as it lands.
    fn seed_navigation_folders(&mut self) {
        if self.seed_folders {
            self.expanded_folders = navigation::current_ancestors(&self.branches);
            self.seed_folders = false;
        }
    }

    fn clear_preview(&mut self) {
        self.preview_showing = system_preview::Showing::next();
        self.repository_tabs.document_restore = None;
        pdf_view::pause(self.content.as_deref());
        model_view::pause(self.content.as_deref());
        markdown_view::pause(self.content.as_deref());
        self.review = text_review::State::default();
        self.image_drag = None;
        self.image_comparison = image_compare::State::default();
        self.content = None;
        self.patch_editor = None;
        self.patch_decoration = None;
        self.patch_view = None;
        self.partial_subscription = None;
        self.split_view = None;
        self.split_partial_subscription = None;
        self.markdown_view = None;
        self.conflict_view = None;
        self.conflict_subscription = None;
        self.before_editor = None;
        self.after_editor = None;
        self.formatted_editor = None;
        self.images = [None, None];
    }

    fn receive(&mut self, output: Output, window: &mut Window, cx: &mut Context<Self>) {
        match output {
            Output::HistoryReleased => {}
            Output::HistoryPage(result) => self.receive_history_page(result, window, cx),
            Output::ReviewText(content, elapsed) => {
                self.status = format!(
                    "Text review prepared · {:.1} ms",
                    elapsed.as_secs_f64() * 1000.
                );
                self.receive_text_review(content, window, cx);
            }
            Output::SplitPrepared(content) => {
                if !matches!(self.mode, WorkspaceMode::Compare | WorkspaceMode::Working) {
                    return;
                }
                self.review.upgrade_original(&content);
                self.content = Some(content);
                if self.page == AppPage::Repository {
                    self.prepare_editor(false, window, cx);
                }
            }
            Output::RevisionComparison(comparison) => {
                if !matches!(self.mode, WorkspaceMode::History | WorkspaceMode::Compare)
                    || self.revision_inspection.is_active()
                    || self.file_history.is_active()
                {
                    return;
                }
                let matches_range = self.history_range.as_ref().is_some_and(|range| {
                    range.before_oid == comparison.before.oid
                        && range.after_oid == comparison.after.oid
                });
                if !matches_range {
                    return;
                }
                self.status = format!(
                    "{} · {}..{}",
                    changed_files(comparison.files.len()),
                    short_oid(&comparison.before.oid),
                    short_oid(&comparison.after.oid),
                );
                self.files = comparison.files;
                self.refresh_file_filter(window, cx);
                if !self.files.is_empty() {
                    let index = self
                        .preferred_file
                        .as_ref()
                        .and_then(|path| self.files.iter().position(|f| f.path() == path))
                        .unwrap_or(0);
                    self.file_scroll
                        .scroll_to_item(index, ScrollStrategy::Center);
                    self.selected_file = Some(index);
                    self.preferred_file = Some(self.files[index].path().to_owned());
                    if self.mode == WorkspaceMode::Compare {
                        self.load_file(index, window, cx);
                    }
                }
                if self.mode == WorkspaceMode::History {
                    self.trace_frame("commit_files_frame_ms", window, cx);
                }
            }
            Output::RevisionTargets(_) | Output::TrackedPaths(_) => {} // Modal-owned read results.
            Output::Blame(_)
            | Output::LineHistory(_)
            | Output::SearchHistory(_)
            | Output::FileHistory(_) => {} // Applied by their own bounded subscriptions.
            Output::QuietRefresh(_) => {} // Applied by the quiet-read subscription.
            Output::WorkingPreview(file, content, elapsed) => {
                if self.mode != WorkspaceMode::Working {
                    return;
                }
                self.files = vec![file];
                self.refresh_file_filter(window, cx);
                self.selected_file = Some(0);
                self.receive(Output::Preview(content, elapsed), window, cx);
            }
            Output::TrackedPreview {
                mode,
                content,
                elapsed,
            } => {
                self.land_quick_source(mode);
                self.receive(Output::Preview(content, elapsed), window, cx);
            }
            Output::Snapshot(snapshot) => {
                let snapshot = *snapshot;
                if self.tab_snapshot_accepted(&snapshot.repository, window, cx) {
                    return;
                }
                self.accept_snapshot_scope(&snapshot);
                self.history_updates.captured(&snapshot);
                self.history_paging = history_paging::State::from_snapshot(&snapshot);
                self.status = format!(
                    "Local snapshot · {:.0} ms · {} · {}",
                    snapshot.elapsed.as_secs_f64() * 1000.,
                    counted(snapshot.branches.len(), "branch", "branches"),
                    counted(snapshot.worktrees.len(), "worktree", "worktrees")
                );
                self.refs = snapshot.refs;
                self.branches = snapshot.branches;
                self.tags = snapshot.tags;
                self.tags_truncated = snapshot.tags_truncated;
                self.stashes = snapshot.stashes;
                self.submodules = snapshot.submodules;
                self.selected_compare_commit = None;
                self.history_range = None;
                self.seed_navigation_folders();
                self.worktrees = snapshot.worktrees;
                self.commits = snapshot.commits;
                self.graph = snapshot.graph;
                self.graph_notice = snapshot.graph_notice;
                self.graph_lanes = self.graph.iter().map(|r| r.width).max().unwrap_or(1);
                let resolved = snapshot.repository.path().to_owned();
                if self.branch_input_scope.opened(&resolved) {
                    self.nav_search
                        .update(cx, |input, cx| input.set_value("", window, cx));
                    self.branch_name
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                self.restore_commit_draft(resolved, window, cx);
                self.repository_tabs
                    .resolve_pending_search(self.path.as_deref(), snapshot.repository.path());
                self.path = Some(snapshot.repository.path().to_owned());
                self.repository = Some(snapshot.repository);
                self.ensure_local_watcher(false, window, cx);
                self.hub.update(cx, |hub, cx| {
                    hub.set_busy(false, cx);
                    hub.set_error(None, cx);
                    hub.set_can_go_back(true, cx);
                });
                self.remember_repository(window, cx);
                self.refresh_worktree(window, cx);
                self.rebuild_navigation(cx);
                self.filter_history(cx);
                self.history_scroll.scroll_to_item(0, ScrollStrategy::Top);
                let selected = self
                    .restore_commit
                    .take()
                    .and_then(|oid| {
                        self.visible
                            .iter()
                            .copied()
                            .find(|&i| self.commits[i].oid == oid)
                    })
                    .or_else(|| self.visible.first().copied());
                if self.repository_tabs.restoring.is_some() {
                    self.finish_tab_snapshot(window, cx);
                    if let Some(oid) = self
                        .selected_commit
                        .and_then(|i| self.commits.get(i))
                        .map(|c| c.oid.clone())
                    {
                        self.refresh_commit_signature(oid, window, cx);
                    }
                    // History's search asked for meanwhile opens now where
                    // the restore stays in History, and as it lands where it
                    // goes on to Compare (`land_restore_focus`).
                    if !self.repository_tabs.restore_lands_in_compare() {
                        self.run_pending_search(window, cx);
                    }
                    return;
                }
                if self.mode == WorkspaceMode::Working {
                    self.selected_commit = selected;
                } else if let Some(index) = selected {
                    self.select_commit(index, window, cx);
                    if let Some(position) = self.visible.iter().position(|&i| i == index) {
                        self.history_scroll
                            .scroll_to_item(position, ScrollStrategy::Center);
                    }
                }
                if !self.search.read(cx).value().is_empty()
                    || self.history_search.filter.filters_without_query()
                {
                    self.history_query_changed(window, cx);
                }
                self.run_pending_search(window, cx);
            }
            Output::Changes(files, elapsed) => {
                self.status = format!(
                    "{} · file list {:.1} ms",
                    changed_files(files.len()),
                    elapsed.as_secs_f64() * 1000.
                );
                self.files = files;
                self.refresh_file_filter(window, cx);
                if !self.files.is_empty() {
                    let index = self
                        .preferred_file
                        .as_ref()
                        .and_then(|path| self.files.iter().position(|f| f.path() == path))
                        .unwrap_or(0);
                    self.file_scroll
                        .scroll_to_item(index, ScrollStrategy::Center);
                    self.selected_file = Some(index);
                    self.preferred_file = Some(self.files[index].path().to_owned());
                    if self.mode == WorkspaceMode::Compare {
                        self.load_file(index, window, cx);
                    }
                }
                if self.mode == WorkspaceMode::History {
                    self.trace_frame("commit_files_frame_ms", window, cx);
                }
                self.restore_tab_file(window, cx);
            }
            Output::Preview(content, elapsed) => {
                // A reply for a comparison that is no longer shown is
                // dropped, with the document bookmark that waited for it,
                // should its generation still match: Back cancels the
                // comparison's read, restored with its tab or not, but a
                // restored one's reply once landed after Back, wrote "… ·
                // content read" over History's status line and kept a
                // comparison nothing showed. Another page shown over Compare
                // keeps it, for the return.
                if !matches!(self.mode, WorkspaceMode::Compare | WorkspaceMode::Working) {
                    self.repository_tabs.document_restore = None;
                    return;
                }
                // A working preview's `files` is the one previewed file.
                let summary = if self.mode == WorkspaceMode::Working {
                    self.working_summary()
                } else {
                    changed_files(self.files.len())
                };
                self.status = format!(
                    "{summary} · content read {:.1} ms",
                    elapsed.as_secs_f64() * 1000.
                );
                match content.as_ref() {
                    Content::Text {
                        diagrams,
                        markdown,
                        table,
                        structured,
                        ..
                    } => {
                        if let (Some(view), Some(markdown)) = (&self.markdown_view, markdown) {
                            view.update(cx, |view, cx| view.replace(markdown.clone(), cx));
                        }
                        if (self.text_mode == TextMode::Diagrams && diagrams.is_none())
                            || (self.text_mode == TextMode::Markdown && markdown.is_none())
                            || (self.text_mode == TextMode::Table && table.is_none())
                            || (self.text_mode == TextMode::Formatted && structured.is_none())
                        {
                            self.text_mode = if self.is_quick_source() {
                                TextMode::After
                            } else {
                                TextMode::Unified
                            };
                        }
                    }
                    Content::Images { old, new } => {
                        self.images = [old.render.clone(), new.render.clone()];
                    }
                    Content::Notice(_) | Content::Conflict(_) | Content::Rich(_) => {}
                }
                // The read after a partial write lands in the Diff view the
                // write was made in, which stays built.
                self.land_partial_write(&content, window, cx);
                self.content = Some(content);
                // Compare or Working, as checked above; on the repository
                // page, an editor for it is built now.
                if self.page == AppPage::Repository {
                    // Only the read the person's choice of the file started
                    // activates it. A write's status read selecting the row
                    // again took focus into a conflict's draft, closing a
                    // row's keyboard menu that the selection had kept open.
                    // And only while focus stays on the list, where the
                    // choice left it: moved on before the read landed, into
                    // the filter field or the row's menu, it lost focus to
                    // the draft.
                    let activated = self.preview_activation.take() == Some(self.generation)
                        && self.file_focus.is_focused(window);
                    self.prepare_editor(activated, window, cx);
                    self.focus_quick_source_text(window, cx);
                    self.restore_tab_documents(cx);
                    self.trace_frame(
                        if self.mode == WorkspaceMode::Working {
                            "working_preview_frame_ms"
                        } else {
                            "file_preview_frame_ms"
                        },
                        window,
                        cx,
                    );
                }
            }
        }
    }

    fn ensure_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.prepare_editor(true, window, cx);
    }

    /// Shows the comparison in `mode`, chosen by the person from its mode
    /// buttons, building its editor unless built; focus in Quick source's
    /// text pane moves to what the mode shows, and anywhere else stays
    /// ([`Self::keep_quick_source_pane_focus`]).
    fn choose_text_mode(&mut self, mode: TextMode, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.quick_source_text_pane_is_focused(window, cx);
        self.choose_text_mode_held(mode, held, window, cx);
    }

    /// [`Self::choose_text_mode`] where `held` says whether focus was in
    /// Quick source's text pane as the person reached for the mode: the
    /// collapsed modes' menu holds focus while its choice acts, so it passes
    /// where focus was as its press opened it ([`Self::take_mode_menu_note`]).
    /// A choice of the mode already shown moves nothing: Rendered chosen
    /// again from the rendered view's own stop moved focus to the pane's
    /// group, its name spoken again.
    fn choose_text_mode_held(
        &mut self,
        mode: TextMode,
        held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let shown = self.text_mode == mode;
        if !shown && mode != TextMode::Split && self.loading == Some(SPLIT_PREPARING_LABEL) {
            self.invalidate_read();
        }
        self.text_mode = mode;
        self.ensure_editor(window, cx);
        if !shown {
            self.keep_quick_source_pane_focus(held, window, cx);
        }
        cx.notify();
    }

    /// Builds the shown preview's editor, unless built. A conflict's result
    /// draft takes focus as its view opens only where `activated`, the
    /// preview answering the person's choice of its file
    /// ([`Self::ensure_conflict_view`]).
    fn prepare_editor(&mut self, activated: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.blame.is_visible() {
            return;
        }
        let Some(content) = &self.content else {
            return;
        };
        if let Content::Conflict(presentation) = content.as_ref() {
            self.ensure_conflict_view(Arc::clone(presentation), activated, window, cx);
            return;
        }
        let Content::Text {
            patch,
            old,
            new,
            structured,
            presentation,
            split,
            split_partial,
            partial,
            ..
        } = content.as_ref()
        else {
            return;
        };
        let language = self
            .selected_file
            .and_then(|i| self.files.get(i))
            .map(|file| language_for_path(file.path()))
            .unwrap_or("text");
        if self.text_mode == TextMode::Markdown {
            if self.markdown_view.is_none()
                && let Content::Text {
                    markdown: Some(markdown),
                    ..
                } = content.as_ref()
            {
                let markdown = markdown.clone();
                let quick = self.is_quick_source();
                let ring = self.focus_ring.clone();
                self.markdown_view = Some(
                    cx.new(|cx| markdown_view::View::new(markdown, quick, cx).with_ring(ring)),
                );
            }
            return;
        }
        if matches!(self.text_mode, TextMode::Diagrams | TextMode::Table) {
            return;
        }
        if self.text_mode == TextMode::Formatted {
            if self.formatted_editor.is_none()
                && let Some(structured) = structured
                && let Ok(formatted) = structured.display_text()
            {
                let (editor, _) = text::editor_with_decorations(
                    formatted,
                    structured.format.language(),
                    None,
                    window,
                    cx,
                );
                if self.settings.diff_word_wrap {
                    editor.update(cx, |state, cx| state.set_soft_wrap(true, window, cx));
                }
                self.formatted_editor = Some(editor);
            }
            return;
        }
        if self.text_mode == TextMode::Split {
            if self.split_view.is_none() {
                if let Some(split) = split {
                    let view = split_diff::new_with_partial(
                        Arc::clone(split),
                        split_partial.clone(),
                        language,
                        self.focus_ring.clone(),
                        window,
                        cx,
                    );
                    self.bind_split_partial(&view, window, cx);
                    self.split_view = Some(view);
                } else {
                    let content = Arc::clone(content);
                    self.request_split_presentation(content, window, cx);
                }
            }
            return;
        }
        let (slot, value, language, diff) = match self.text_mode {
            TextMode::Split
            | TextMode::Diagrams
            | TextMode::Markdown
            | TextMode::Table
            | TextMode::Formatted => unreachable!(),
            TextMode::Unified => (&mut self.patch_editor, patch, "diff", true),
            TextMode::Before => (&mut self.before_editor, old, language, false),
            TextMode::After => (&mut self.after_editor, new, language, false),
        };
        if slot.is_none() {
            let (editor, decoration) = text::editor_with_decorations(
                value,
                language,
                diff.then_some(presentation.as_ref()),
                window,
                cx,
            );
            if !diff && self.settings.diff_word_wrap {
                editor.update(cx, |state, cx| state.set_soft_wrap(true, window, cx));
            }
            *slot = Some(editor);
            if diff {
                self.patch_decoration = decoration;
            }
        }
        if diff
            && self.patch_view.is_none()
            && let Some(editor) = &self.patch_editor
        {
            let view = if let Some(partial) = partial {
                diff_view::new_partial(
                    editor.clone(),
                    presentation,
                    Arc::clone(partial),
                    window,
                    cx,
                )
            } else {
                diff_view::new(editor.clone(), presentation, window, cx)
            };
            if self.settings.diff_word_wrap {
                view.update(cx, |view, cx| view.set_soft_wrap(true, window, cx));
            }
            self.bind_text_partial(&view, window, cx);
            self.patch_view = Some(view);
        }
    }

    fn filter_history(&mut self, cx: &App) {
        self.filter_history_retaining_scroll(cx);
        self.history_scroll.scroll_to_item(0, ScrollStrategy::Top);
    }
    fn filter_history_retaining_scroll(&mut self, _cx: &App) {
        if self.history_search_active() {
            self.visible = (0..self.commits.len()).collect();
            return;
        }
        self.visible = self
            .commits
            .iter()
            .enumerate()
            .filter(|(index, _)| self.automatic.retained_commit != Some(*index))
            .map(|(i, _)| i)
            .collect();
    }
    fn rebuild_navigation(&mut self, cx: &App) {
        // What the cursor row showed, from the rows as they were built: the
        // branches they index may already be the new ones.
        let followed = self
            .nav_cursor
            .and_then(|index| self.nav_ids.get(index).cloned());
        let query = self.nav_search.read(cx).value().trim().to_lowercase();
        self.nav_rows = vec![NavRow::All];
        if self.nav_mode != NavMode::Worktrees {
            let remote = self.nav_mode == NavMode::Remote;
            let count = self
                .branches
                .iter()
                .filter(|b| {
                    b.remote == remote
                        && (query.is_empty() || b.name.to_lowercase().contains(&query))
                })
                .count();
            self.nav_rows.push(NavRow::Section(
                if remote {
                    "REMOTE BRANCHES"
                } else {
                    "LOCAL BRANCHES"
                },
                count,
            ));
            self.workspace.nav_rows.extend(
                navigation::branch_rows(
                    &self.workspace.branches,
                    remote,
                    &query,
                    &self.workspace.expanded_folders,
                )
                .into_iter()
                .map(|row| match row {
                    navigation::Row::Folder {
                        key,
                        label,
                        depth,
                        count,
                        expanded,
                    } => NavRow::Folder {
                        key,
                        label,
                        depth,
                        count,
                        expanded,
                    },
                    navigation::Row::Branch { index, depth } => NavRow::Branch(index, depth),
                }),
            );
            if !remote {
                if !self.tags.is_empty() {
                    let matching_tags: Vec<usize> = self
                        .tags
                        .iter()
                        .enumerate()
                        .filter(|(_, tag)| {
                            query.is_empty() || tag.name.to_lowercase().contains(&query)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    if query.is_empty() || !matching_tags.is_empty() {
                        let expanded =
                            !query.is_empty() || self.expanded_folders.contains("section:tags");
                        let truncated = query.is_empty() && self.tags_truncated;
                        self.nav_rows.push(NavRow::SectionToggle {
                            key: "section:tags",
                            label: "TAGS",
                            count: matching_tags.len(),
                            truncated,
                            expanded,
                        });
                        if expanded {
                            self.nav_rows
                                .extend(matching_tags.into_iter().map(NavRow::Tag));
                        }
                    }
                }
                if !self.stashes.is_empty() {
                    let matching_stashes: Vec<usize> = self
                        .stashes
                        .iter()
                        .enumerate()
                        .filter(|(_, stash)| {
                            query.is_empty()
                                || stash.name.to_lowercase().contains(&query)
                                || stash.selector.to_lowercase().contains(&query)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    if query.is_empty() || !matching_stashes.is_empty() {
                        let expanded =
                            !query.is_empty() || self.expanded_folders.contains("section:stashes");
                        self.nav_rows.push(NavRow::SectionToggle {
                            key: "section:stashes",
                            label: "STASHES",
                            count: matching_stashes.len(),
                            truncated: false,
                            expanded,
                        });
                        if expanded {
                            self.nav_rows
                                .extend(matching_stashes.into_iter().map(NavRow::Stash));
                        }
                    }
                }
                if !self.submodules.is_empty() {
                    let matching_submodules: Vec<usize> = self
                        .submodules
                        .iter()
                        .enumerate()
                        .filter(|(_, submodule)| {
                            query.is_empty()
                                || submodule.name.to_lowercase().contains(&query)
                                || submodule
                                    .path
                                    .to_string_lossy()
                                    .to_lowercase()
                                    .contains(&query)
                        })
                        .map(|(i, _)| i)
                        .collect();
                    if query.is_empty() || !matching_submodules.is_empty() {
                        let expanded = !query.is_empty()
                            || self.expanded_folders.contains("section:submodules");
                        self.nav_rows.push(NavRow::SectionToggle {
                            key: "section:submodules",
                            label: "SUBMODULES",
                            count: matching_submodules.len(),
                            truncated: false,
                            expanded,
                        });
                        if expanded {
                            self.nav_rows
                                .extend(matching_submodules.into_iter().map(NavRow::Submodule));
                        }
                    }
                }
            }
        } else {
            let matching: Vec<_> = self
                .worktrees
                .iter()
                .enumerate()
                .filter(|(_, w)| {
                    w.path.to_string_lossy().to_lowercase().contains(&query)
                        || self.project_name(&w.path).to_lowercase().contains(&query)
                        || w.branch
                            .as_ref()
                            .is_some_and(|b| b.to_lowercase().contains(&query))
                })
                .map(|(i, _)| NavRow::Worktree(i))
                .collect();
            self.nav_rows
                .push(NavRow::Section("WORKTREES", matching.len()));
            self.nav_rows.extend(matching);
        }
        self.nav_ids = self
            .nav_rows
            .iter()
            .map(|row| self.nav_row_id(row))
            .collect();
        // The cursor stays on what its row showed, wherever rows that came or
        // went before it moved that row; kept at its place, it passed to
        // whichever branch moved in, as one created above it did.
        let followed = followed.and_then(|id| self.nav_ids.iter().position(|row| *row == id));
        // Where its row left the tree, as a branch deleted under its menu,
        // the cursor goes to the row that took its place, or the one before
        // where it was the last, past a section's heading: it once went to
        // the top.
        self.nav_cursor = followed
            .or_else(|| {
                let at = self.nav_cursor?.min(self.nav_rows.len().checked_sub(1)?);
                (0..=at)
                    .rev()
                    .find(|index| !matches!(self.nav_rows[*index], NavRow::Section(..)))
            })
            .or(Some(0));
        // A keyboard's menu, opened on the cursor row, is drawn beside that
        // row where it now stands.
        if let (Some(row), Some(menu)) = (followed, self.nav_menu.as_mut()) {
            menu.follow_row(row);
        }
    }

    /// A navigator row's element ID, from what it shows: its branch's name
    /// and whether it is remote, its worktree's path or its folder's key. The
    /// state GPUI keeps for the row, its open right-click menu and tooltip
    /// among it, stays with that branch, worktree or folder as rows come or
    /// go around it, and goes with the row when it leaves the tree; keyed by
    /// its place, a menu open on a branch passed to the branch that moved
    /// into that place. Made as the rows are built (`nav_ids`), so a frame
    /// clones each rather than formatting it.
    fn nav_row_id(&self, row: &NavRow) -> ElementId {
        match row {
            NavRow::Section(label, _) => ElementId::Name((*label).into()),
            NavRow::SectionToggle { key, .. } => {
                ElementId::Name(format!("nav-toggle:{key}").into())
            }
            NavRow::All => ElementId::Name("nav-all".into()),
            NavRow::Folder { key, .. } => ElementId::Name(format!("nav-folder:{key}").into()),
            NavRow::Branch(branch, _) => {
                let branch = &self.branches[*branch];
                let side = if branch.remote { "remote" } else { "local" };
                ElementId::Name(format!("nav-{side}:{}", branch.name).into())
            }
            NavRow::Tag(tag) => ElementId::Name(format!("nav-tag:{}", self.tags[*tag].name).into()),
            NavRow::Stash(stash) => {
                ElementId::Name(format!("nav-stash:{}", self.stashes[*stash].oid).into())
            }
            NavRow::Submodule(submodule) => ElementId::Name(
                format!(
                    "nav-submodule:{}",
                    self.submodules[*submodule].path.to_string_lossy()
                )
                .into(),
            ),
            NavRow::Worktree(tree) => {
                ElementId::Path(Arc::from(self.worktrees[*tree].path.as_path()))
            }
        }
    }

    /// The element ID of the navigator's `index`th row (`nav_ids`).
    fn nav_row_key(&self, index: usize) -> ElementId {
        self.nav_ids
            .get(index)
            .cloned()
            .unwrap_or_else(|| ElementId::named_usize("nav", index))
    }

    fn trace_frame(&mut self, metric: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(start) = self.interaction_started.take() else {
            return;
        };
        if !trace_enabled() {
            return;
        }
        let generation = self.generation;
        let mode = self.mode;
        let view = cx.entity().downgrade();
        window.on_next_frame(move |_, cx| {
            let _ = view.update(cx, |this, _| {
                if this.generation == generation && this.mode == mode {
                    eprintln!(
                        "gitturtle.{metric}={:.3}",
                        start.elapsed().as_secs_f64() * 1000.
                    );
                }
            });
        });
    }

    /// Print `gitturtle.<metric>` from a handler-captured `start` at the
    /// window's next frame callback. Unlike `trace_frame`, the traced work
    /// changes neither content generation nor mode, so no staleness guard or
    /// shared `interaction_started` slot applies; each call prints once.
    fn trace_next_frame(metric: &'static str, start: Instant, window: &mut Window) {
        window.on_next_frame(move |_, _| {
            eprintln!(
                "gitturtle.{metric}={:.3}",
                start.elapsed().as_secs_f64() * 1000.
            );
        });
    }

    /// An explicit History destination exits every retained inspection. Back
    /// remains a one-level return so comparisons keep their navigation context.
    fn show_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.repository.is_none() {
            self.forget_page_return();
            self.show_projects(window, cx);
            return;
        }
        self.close_inspections(window, cx);
        self.forget_page_return();
        self.back_to_history(window, cx);
        self.repaint_page(window, cx);
    }

    fn back_to_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.return_to_history(true, window, cx);
    }

    /// [`Self::back_to_history`], giving the commit list focus only where
    /// `focus_list`: an Open of a marked tab begun from its way back keeps
    /// focus there ([`Self::open_keeps_the_way_back`]).
    fn return_to_history(&mut self, focus_list: bool, window: &mut Window, cx: &mut Context<Self>) {
        pdf_view::pause(self.content.as_deref());
        model_view::pause(self.content.as_deref());
        markdown_view::pause(self.content.as_deref());
        // A preview still being read is abandoned whatever its label, the
        // comparison's own, one restored with its tab, a tracked or working
        // file's, or a text review's preparation of the comparison shown:
        // cancelling the read now also stops what it prepares, such as the
        // PDF helper rendering a first page or an image's decode, at its
        // next check. A restored comparison's read once ran on after Back,
        // its helper to the 10 s deadline, only for `receive` to drop the
        // reply, and a text review's preparation ran on as long as Back
        // checked only the comparison's labels. The comparison it was for
        // is not kept, nor the bookmark that waited for its reply: a review
        // abandoned half prepared left its partial actions suspended for
        // the return.
        if self.preview_in_flight().is_some() {
            self.invalidate_read();
            self.clear_preview();
        }
        if self.close_blame(window, cx) {
            return;
        }
        if self.close_file_history(window, cx) {
            return;
        }
        if self.close_revision_inspection(window, cx) {
            return;
        }
        let was_working = self.mode == WorkspaceMode::Working;
        if self.mode != WorkspaceMode::History {
            self.mode = WorkspaceMode::History;
            self.sidebar = self.history_sidebar;
        }
        if was_working {
            self.invalidate_read();
            self.clear_preview();
            let (files, selected) = self.retained_history_files.take().unwrap_or_default();
            self.files = files;
            self.refresh_file_filter(window, cx);
            self.selected_file = selected;
            self.status = changed_files(self.files.len());
            // A plan History asked for that Changes dropped as it opened
            // opens here as its preparation ends: it once stayed dropped.
            // What Changes was preparing, such as Discard…'s review, is
            // dropped: its confirmation once opened over History.
            self.end_preparations(page_navigation::PageSwitch::ToHistory, window, cx);
        }
        if was_working
            && self.files.is_empty()
            && let Some(range) = self.history_range.clone()
        {
            self.request_history_range_changes(&range, window, cx);
        } else if was_working
            && self.files.is_empty()
            && let (Some(repo), Some(commit)) = (
                &self.repository,
                self.selected_commit.and_then(|i| self.commits.get(i)),
            )
        {
            self.request(
                Job::Changes {
                    repo: repo.clone(),
                    oid: commit.oid.clone(),
                    parent: self.parent,
                },
                "Reading changed files…",
                window,
                cx,
            );
        }
        self.page = AppPage::Repository;
        self.interaction_started = None;
        self.pane = Pane::History;
        if focus_list {
            window.focus(&self.focus, cx);
        }
        self.try_automatic_refresh(window, cx);
        cx.notify();
    }
    /// Hides the window's tooltip, shown or still waiting out its delay, in the first frame
    /// drawn on a page other than the last frame's, whatever changed the page. A tooltip
    /// describes the control under the pointer in this frame, and the kit's overlay forgets one
    /// only as its trigger's hover ends, which a trigger the page no longer draws never ends:
    /// under a pointer resting on a header control, a shortcut that opened Settings left that
    /// control's tooltip drawn over Settings. Run as this view is built, before the overlay,
    /// which the window builds after it, so the new page's first frame draws none; a hover
    /// begun on the new page then shows its tooltip after its own delay.
    fn hide_tooltip_on_page_change(&mut self, window: &Window, cx: &mut App) {
        if self
            .drawn_page
            .replace(self.page)
            .is_some_and(|drawn| drawn != self.page)
        {
            gpui_kit::component::hide_tooltip(window, cx);
        }
    }
    fn select_commit(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_blame(window, cx);
        self.close_inspections(window, cx);
        if self.mode == WorkspaceMode::Working {
            self.mode = WorkspaceMode::History;
            self.working_selected = None;
        }
        if index >= self.commits.len() {
            return;
        }
        self.history_range = None;
        self.selected_compare_commit = None;
        self.interaction_started = Some(Instant::now());
        self.preferred_file = self
            .selected_file
            .and_then(|i| self.files.get(i))
            .map(|f| f.path().to_owned())
            .or_else(|| self.preferred_file.take());
        self.inspector_message.select(&self.commits[index].oid, cx);
        self.selected_commit = Some(index);
        self.reveal_graph_lane(index);
        self.parent = 0;
        self.files.clear();
        self.file_paths.reset();
        self.selected_file = None;
        self.clear_preview();
        if let Some(repo) = &self.repository {
            let oid = self.commits[index].oid.clone();
            self.request(
                Job::Changes {
                    repo: repo.clone(),
                    oid: oid.clone(),
                    parent: 0,
                },
                "Reading changed files…",
                window,
                cx,
            );
            self.refresh_commit_signature(oid, window, cx);
        } else {
            self.clear_commit_signature();
        }
    }

    /// Selects or extends a two-endpoint History commit range from the current
    /// anchor commit to `target_index`, loading passive endpoint diff metadata
    /// via `Job::CompareRevisions` without eagerly opening Compare.
    pub(crate) fn select_history_range(
        &mut self,
        target_index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_blame(window, cx);
        self.close_inspections(window, cx);
        if self.mode == WorkspaceMode::Working {
            self.mode = WorkspaceMode::History;
            self.working_selected = None;
        }
        let Some(target_commit) = self.commits.get(target_index).cloned() else {
            return;
        };
        let anchor_oid = self
            .history_range
            .as_ref()
            .map(|range| range.anchor_oid.clone())
            .or_else(|| {
                self.selected_commit
                    .and_then(|index| self.commits.get(index))
                    .map(|commit| commit.oid.clone())
            });
        let Some(anchor_oid) = anchor_oid else {
            self.select_commit(target_index, window, cx);
            return;
        };
        if anchor_oid == target_commit.oid {
            self.selected_compare_commit = None;
            if self.history_range.is_some() {
                self.select_commit(target_index, window, cx);
            } else {
                cx.notify();
            }
            return;
        }
        let Some(anchor_index) = self
            .commits
            .iter()
            .position(|commit| commit.oid == anchor_oid)
        else {
            self.select_commit(target_index, window, cx);
            return;
        };
        let anchor_commit = &self.commits[anchor_index];
        let anchor_pos = self.visible.iter().position(|&i| i == anchor_index);
        let target_pos = self.visible.iter().position(|&i| i == target_index);
        // History lists newer commits first (smaller visible index) and older
        // commits lower (larger index). Default to older..newer.
        let (before_commit, after_commit, commit_count) = match (anchor_pos, target_pos) {
            (Some(a_pos), Some(t_pos)) => {
                let count = a_pos.abs_diff(t_pos) + 1;
                if a_pos > t_pos {
                    (anchor_commit, &target_commit, count)
                } else {
                    (&target_commit, anchor_commit, count)
                }
            }
            _ => {
                // When an endpoint was evicted/retained outside `visible`,
                // fall back to commit timestamps rather than raw `commits`
                // index (retained commits are appended at the end of `commits`).
                if anchor_commit.timestamp <= target_commit.timestamp {
                    (anchor_commit, &target_commit, 2)
                } else {
                    (&target_commit, anchor_commit, 2)
                }
            }
        };
        let range = HistoryRange {
            anchor_oid,
            target_oid: target_commit.oid.clone(),
            before_oid: before_commit.oid.clone(),
            after_oid: after_commit.oid.clone(),
            before_subject: commit_message::summary(&gitturtle_core::strip_bidi_controls(
                &before_commit.subject,
            )),
            after_subject: commit_message::summary(&gitturtle_core::strip_bidi_controls(
                &after_commit.subject,
            )),
            commit_count,
            swapped: false,
        };
        self.selected_compare_commit = None;
        self.selected_commit = Some(target_index);
        self.reveal_graph_lane(target_index);
        self.clear_commit_signature();
        self.apply_history_range(range, window, cx);
    }

    fn apply_history_range(
        &mut self,
        range: HistoryRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.interaction_started = Some(Instant::now());
        self.preferred_file = self
            .selected_file
            .and_then(|i| self.files.get(i))
            .map(|f| f.path().to_owned())
            .or_else(|| self.preferred_file.take());
        self.history_range = Some(range.clone());
        self.files.clear();
        self.file_paths.reset();
        self.selected_file = None;
        self.clear_preview();
        self.request_history_range_changes(&range, window, cx);
    }

    pub(crate) fn request_history_range_changes(
        &mut self,
        range: &HistoryRange,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(repo) = &self.repository {
            self.request(
                Job::CompareRevisions {
                    repo: repo.clone(),
                    before: range.before_oid.clone(),
                    after: range.after_oid.clone(),
                    mode: gitturtle_core::ComparisonMode::Endpoints,
                },
                "Comparing commits…",
                window,
                cx,
            );
        }
    }

    pub(crate) fn swap_history_range(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(mut range) = self.history_range.clone() else {
            return;
        };
        std::mem::swap(&mut range.before_oid, &mut range.after_oid);
        std::mem::swap(&mut range.before_subject, &mut range.after_subject);
        range.swapped = !range.swapped;
        self.apply_history_range(range, window, cx);
    }

    pub(crate) fn clear_history_range(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.history_range.take() else {
            return;
        };
        let target = self
            .selected_commit
            .filter(|&index| index < self.commits.len())
            .or_else(|| {
                self.commits
                    .iter()
                    .position(|commit| commit.oid == range.target_oid)
            })
            .or_else(|| {
                self.commits
                    .iter()
                    .position(|commit| commit.oid == range.anchor_oid)
            })
            .or_else(|| self.visible.first().copied());
        if let Some(index) = target {
            self.select_commit(index, window, cx);
        } else {
            self.files.clear();
            self.file_paths.reset();
            self.selected_file = None;
            self.clear_preview();
            cx.notify();
        }
        if self.mode == WorkspaceMode::History {
            self.pane = Pane::History;
            window.focus(&self.focus, cx);
        } else if self.mode == WorkspaceMode::Compare {
            self.focus_compare_files(window, cx);
        }
    }

    pub(crate) fn changed_file_revision(&self, file: &FileChange) -> Option<String> {
        if let Some(range) = &self.history_range {
            return Some(if file.new_oid.is_some() {
                range.after_oid.clone()
            } else {
                range.before_oid.clone()
            });
        }
        self.selected_commit
            .and_then(|index| self.commits.get(index))
            .map(|commit| commit.oid.clone())
    }

    pub(crate) fn can_extend_history_range(&self, window: &mut Window, cx: &mut App) -> bool {
        self.page == AppPage::Repository
            && self.mode == WorkspaceMode::History
            && !window.has_active_dialog(cx)
            && !window.has_active_sheet(cx)
            && !window.has_focused_input(cx)
            && !self.blame.is_visible()
            && !self.file_history.is_active()
            && !self.revision_inspection.is_active()
            && self.focus.is_focused(window)
            && !self.visible.is_empty()
    }

    pub(crate) fn extend_history_range(
        &mut self,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.visible.is_empty() {
            return;
        }
        let Some(current) = self
            .selected_commit
            .and_then(|selected| self.visible.iter().position(|&i| i == selected))
        else {
            self.select_commit(self.visible[0], window, cx);
            self.history_scroll.scroll_to_item(0, ScrollStrategy::Top);
            return;
        };
        let next = if down {
            (current + 1).min(self.visible.len() - 1)
        } else {
            current.saturating_sub(1)
        };
        if next == current {
            return;
        }
        self.select_history_range(self.visible[next], window, cx);
        self.history_scroll
            .scroll_to_item(next, ScrollStrategy::Center);
    }

    pub(crate) fn clear_commit_signature(&mut self) {
        self.signature_generation = self.signature_generation.wrapping_add(1);
        self.signature_cancel.cancel();
        self.signature_cancel = gitturtle_core::HistoryCancellation::default();
        self.signature_task = None;
        self.commit_signature = None;
    }

    pub(crate) fn refresh_commit_signature(
        &mut self,
        oid: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(repo) = self.repository.clone() else {
            self.clear_commit_signature();
            return;
        };
        if self
            .commit_signature
            .as_ref()
            .is_some_and(|(cached, _)| cached == &oid)
        {
            return;
        }
        self.signature_generation = self.signature_generation.wrapping_add(1);
        let generation = self.signature_generation;
        self.signature_cancel.cancel();
        let cancel = gitturtle_core::HistoryCancellation::default();
        self.signature_cancel = cancel.clone();
        self.commit_signature = None;
        let query_oid = oid.clone();
        let response = self
            .signature_executor
            .submit_read(move || repo.commit_signature(&query_oid, &cancel));
        self.signature_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, _, cx| {
                if this.signature_generation != generation {
                    return;
                }
                let still_selected = this
                    .selected_commit
                    .and_then(|i| this.commits.get(i))
                    .is_some_and(|commit| commit.oid == oid);
                if !still_selected {
                    return;
                }
                if let Ok(Ok(Some(signature))) = result {
                    this.commit_signature = Some((oid, signature));
                    cx.notify();
                }
            });
        }));
    }

    pub(crate) fn set_diff_word_wrap(
        &mut self,
        wrap: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.diff_word_wrap == wrap {
            return;
        }
        self.settings.diff_word_wrap = wrap;
        if let Some(view) = &self.patch_view {
            view.update(cx, |view, cx| view.set_soft_wrap(wrap, window, cx));
        }
        for editor in [
            &self.before_editor,
            &self.after_editor,
            &self.formatted_editor,
        ]
        .into_iter()
        .flatten()
        {
            editor.update(cx, |state, cx| state.set_soft_wrap(wrap, window, cx));
        }
        self.save_preferences(window, cx);
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(crate) fn set_code_font_pref(
        &mut self,
        family: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trimmed = family.trim().to_owned();
        if self.settings.code_font == trimmed {
            return;
        }
        self.settings.code_font = trimmed;
        desktop_text::set_custom_code_font(&self.settings.code_font, cx);
        self.save_preferences(window, cx);
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(crate) fn save_custom_command(
        &mut self,
        command: preferences::CustomCommand,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<()> {
        command.validate()?;
        if let Some(slot) = self
            .settings
            .custom_commands
            .iter_mut()
            .find(|existing| existing.id == command.id)
        {
            *slot = command;
        } else {
            anyhow::ensure!(
                self.settings.custom_commands.len() < preferences::MAX_CUSTOM_COMMANDS,
                "At most {} custom commands are supported.",
                preferences::MAX_CUSTOM_COMMANDS
            );
            self.settings.custom_commands.push(command);
        }
        self.save_preferences(window, cx);
        self.notify_settings_page(cx);
        cx.notify();
        Ok(())
    }

    pub(crate) fn remove_custom_command(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.settings.custom_commands.len();
        self.settings.custom_commands.retain(|cmd| cmd.id != id);
        if self.settings.custom_commands.len() != before {
            self.save_preferences(window, cx);
            self.notify_settings_page(cx);
            cx.notify();
        }
    }

    pub(crate) fn matching_custom_commands(
        &self,
        scope: preferences::CustomCommandScope,
    ) -> Vec<preferences::CustomCommand> {
        let repo_path = self.path.as_deref();
        self.settings
            .custom_commands
            .iter()
            .filter(|cmd| {
                cmd.scopes.contains(&scope)
                    && cmd
                        .repository_path
                        .as_deref()
                        .is_none_or(|only| repo_path == Some(only))
            })
            .cloned()
            .collect()
    }

    pub(crate) fn open_run_custom_command_dialog(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || self.shown_tab_unavailable() {
            return;
        }
        let Some(repo_path) = self.path.clone() else {
            return;
        };
        let branch = self
            .work_status
            .as_ref()
            .and_then(|s| s.branch.clone())
            .or_else(|| {
                self.branches
                    .iter()
                    .find(|b| b.current)
                    .map(|b| b.name.clone())
            });
        let commit = self
            .selected_commit
            .and_then(|i| self.commits.get(i))
            .map(|c| c.oid.clone());
        let file = if self.mode == WorkspaceMode::Working {
            self.working_selected
                .and_then(|(ix, _)| self.work_status.as_ref()?.entries.get(ix))
                .map(|e| e.path.to_string_lossy().into_owned())
        } else {
            self.selected_file
                .and_then(|ix| self.files.get(ix))
                .map(|f| f.path().to_string_lossy().into_owned())
        };
        let commands: Vec<_> = self
            .settings
            .custom_commands
            .iter()
            .filter(|cmd| {
                cmd.repository_path
                    .as_deref()
                    .is_none_or(|only| only == repo_path.as_path())
            })
            .cloned()
            .collect();
        let owner = cx.entity().downgrade();
        let commands = Arc::new(commands);
        window.open_dialog(cx, move |dialog, window, cx| {
            let p = palette(cx);
            let owner = owner.clone();
            let commands = Arc::clone(&commands);
            let branch = branch.clone();
            let commit = commit.clone();
            let file = file.clone();
            let body = if commands.is_empty() {
                native_accessibility::text(
                    "run-custom-commands-empty",
                    "No custom commands configured. Add one in Settings → Custom commands.",
                )
                .text_size(crate::appearance::ui_text(12.))
                .text_color(rgb(p.muted))
                .into_any_element()
            } else {
                native_accessibility::clips_children(
                    div()
                        .id("run-custom-commands-list")
                        .max_h(px(320.))
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(commands.iter().enumerate().map(|(ix, cmd)| {
                            let cmd_run = cmd.clone();
                            let owner = owner.clone();
                            let branch = branch.clone();
                            let commit = commit.clone();
                            let file = file.clone();
                            let summary = if cmd.args.is_empty() {
                                cmd.program.clone()
                            } else {
                                format!("{} {}", cmd.program, cmd.args.join(" "))
                            };
                            let label = format!("{} — {summary}", cmd.name);
                            let accessible = format!("Run custom command {}: {summary}", cmd.name);
                            button(("custom-command-pick", ix), label, "", false)
                                .w_full()
                                .accessibility_label(accessible)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    let cmd = cmd_run.clone();
                                    let branch = branch.clone();
                                    let commit = commit.clone();
                                    let file = file.clone();
                                    let _ = owner.update(cx, |this, cx| {
                                        this.run_custom_command(
                                            cmd, branch, commit, file, window, cx,
                                        );
                                    });
                                })
                        })),
                )
                .into_any_element()
            };
            dialog
                .title("Run custom command")
                .width(appearance::dialog_width(px(520.), window))
                .max_h(appearance::dialog_max_height(window))
                .child(body)
                .footer(crate::tags::dialog_dismiss_footer("Close"))
        });
    }

    pub(crate) fn run_custom_command(
        &mut self,
        command: preferences::CustomCommand,
        branch: Option<String>,
        commit: Option<String>,
        file: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || self.shown_tab_unavailable() {
            return;
        }
        let Some(repo_root) = self.path.clone() else {
            return;
        };
        if let Err(err) = command.validate() {
            self.operation_error = Some(views::OperationFailure::of(&err));
            cx.notify();
            return;
        }
        let repo_str = repo_root.to_string_lossy().into_owned();
        let mut expanded = Vec::with_capacity(command.args.len());
        for arg in &command.args {
            match preferences::CustomCommand::expand_arg(
                arg,
                &repo_str,
                branch.as_deref(),
                commit.as_deref(),
                file.as_deref(),
            ) {
                Ok(value) => expanded.push(value),
                Err(err) => {
                    self.operation_error = Some(views::OperationFailure::of(&err));
                    cx.notify();
                    return;
                }
            }
        }
        let program = command.program.trim().to_owned();
        let name = command.name.trim().to_owned();
        if command.confirm {
            let clean_arg = |value: &str| -> String {
                let stripped = gitturtle_core::strip_bidi_controls(value);
                let safe: String = stripped
                    .chars()
                    .map(|ch| if ch.is_control() { ' ' } else { ch })
                    .collect();
                if safe.contains(char::is_whitespace) || safe.is_empty() {
                    format!("{safe:?}")
                } else {
                    safe
                }
            };
            let preview = if expanded.is_empty() {
                clean_arg(&program)
            } else {
                let joined = expanded
                    .iter()
                    .map(|a| clean_arg(a))
                    .collect::<Vec<_>>()
                    .join(" ");
                format!("{} {joined}", clean_arg(&program))
            };
            let owner = cx.entity().downgrade();
            let path = repo_root;
            window.open_alert_dialog(cx, move |dialog, window, _| {
                let owner = owner.clone();
                let path = path.clone();
                let program = program.clone();
                let expanded = expanded.clone();
                let name = name.clone();
                let explanation = format!(
                    "Run “{name}” directly without a shell in {}:\n\n{preview}",
                    path.display()
                );
                dialog
                    .kind(DialogKind::Alert)
                    .title(format!("Run “{name}”"))
                    .width(appearance::dialog_width(px(520.), window))
                    .max_h(appearance::dialog_max_height(window))
                    .child(
                        native_accessibility::static_text(
                            div().id("custom-command-preview"),
                            explanation.clone(),
                        )
                        .max_h(px(260.))
                        .overflow_y_scroll()
                        .text_size(crate::appearance::ui_text(12.))
                        .child(explanation),
                    )
                    .footer(crate::tags::dialog_footer("Run command", Some("Cancel")))
                    .on_ok(move |_, window, cx| {
                        let _ = owner.update(cx, |this, cx| {
                            if this.path.as_ref() == Some(&path) {
                                this.execute_custom_command(
                                    path.clone(),
                                    name.clone(),
                                    program.clone(),
                                    expanded.clone(),
                                    window,
                                    cx,
                                );
                            }
                        });
                        true
                    })
            });
        } else {
            self.execute_custom_command(repo_root, name, program, expanded, window, cx);
        }
    }

    fn execute_custom_command(
        &mut self,
        repo_root: PathBuf,
        name: String,
        program: String,
        args: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() {
            return;
        }
        self.operation_busy = Some("Running custom command…");
        self.operation_repository = Some(repo_root.clone());
        self.operation_error = None;
        self.operation_notice = None;
        let control = self.begin_operation_control(window, cx);
        let run_root = repo_root.clone();
        let run_program = program;
        let response = self.operations.submit_read(move || {
            run_bounded_custom_command(
                &run_program,
                &args,
                &run_root,
                &control,
                std::time::Duration::from_secs(60),
                64 * 1024,
            )
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.operation_busy == Some("Running custom command…") {
                    this.operation_busy = None;
                }
                this.operation_repository = None;
                this.finish_operation_control(window, cx);
                if this.path.as_ref() != Some(&repo_root) {
                    cx.notify();
                    return;
                }
                match result {
                    Ok(Ok((true, _, detail))) => {
                        let first_line = detail
                            .lines()
                            .map(str::trim)
                            .find(|l| !l.is_empty())
                            .map(|l| l.chars().take(120).collect::<String>());
                        this.operation_notice = Some(match first_line {
                            Some(line) => format!("“{name}” finished · {line}"),
                            None => format!("“{name}” finished"),
                        });
                        this.refresh_worktree(window, cx);
                    }
                    Ok(Ok((false, code, detail))) => {
                        let code_label = code
                            .map(|c| format!("exit code {c}"))
                            .unwrap_or_else(|| "terminated by signal".into());
                        let message = if detail.is_empty() {
                            format!("Custom command “{name}” failed ({code_label}).")
                        } else {
                            format!("Custom command “{name}” failed ({code_label}):\n{detail}")
                        };
                        this.operation_error =
                            Some(views::OperationFailure::of(&anyhow::anyhow!(message)));
                    }
                    Ok(Err(err)) => {
                        this.operation_error = Some(views::OperationFailure::of(&err));
                    }
                    Err(_) => {
                        this.operation_error =
                            Some("Custom command was interrupted before completing.".into());
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn set_tab_width_pref(
        &mut self,
        width: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let width = preferences::normalize_tab_width(width);
        if self.settings.tab_width == width {
            return;
        }
        self.settings.tab_width = width;
        text::set_tab_width(width);
        for editor in [
            &self.patch_editor,
            &self.before_editor,
            &self.after_editor,
            &self.formatted_editor,
        ]
        .into_iter()
        .flatten()
        {
            text::apply_tab_width(editor, width, cx);
        }
        if let Some(split) = &self.split_view {
            split.update(cx, |view, cx| view.apply_tab_width(width, cx));
        }
        if let Some(conflict) = &self.conflict_view {
            conflict.update(cx, |view, cx| view.apply_tab_width(width, cx));
        }
        self.file_history.apply_tab_width(width, cx);
        self.revision_inspection.apply_tab_width(width, cx);
        self.save_preferences(window, cx);
        self.notify_settings_page(cx);
        cx.notify();
    }

    pub(crate) fn set_diff_algorithm_pref(
        &mut self,
        algorithm: preferences::DiffAlgorithmPref,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings.diff_algorithm == algorithm {
            return;
        }
        self.settings.diff_algorithm = algorithm;
        self.worker
            .set_diff_algorithm(core_diff_algorithm(algorithm));
        if self.mode == WorkspaceMode::Compare
            && let Some(index) = self.selected_file
        {
            self.load_file(index, window, cx);
        } else if self.mode == WorkspaceMode::Working
            && let Some((index, area)) = self.working_selected
        {
            self.select_working(index, area, window, cx);
        }
        self.save_preferences(window, cx);
        self.notify_settings_page(cx);
        cx.notify();
    }
    fn select_file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.show_file(index, true, window, cx);
    }
    /// Shows changed file `index` in Compare as choosing it does, focusing
    /// the changed-file list where `focus`. Where not, as for a tab's
    /// restore (`restore_tab_file`), which then lands focus by its own rule
    /// (`land_restore_focus`), the window names that list's pane and leaves
    /// focus where it is.
    fn show_file(
        &mut self,
        index: usize,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_blame(window, cx);
        if index >= self.files.len() {
            return;
        }
        // The file whose preview is still being read, chosen again, keeps
        // that read, timed from the choice that started it: the same file of
        // the same revision pair reads nothing new. Chosen again, it was read
        // again from the start, a slow image's decode with it.
        let reading = self.selected_file == Some(index) && self.reads_preview_of(index);
        if !reading {
            self.interaction_started = Some(Instant::now());
        }
        if self.mode == WorkspaceMode::History {
            self.history_sidebar = self.sidebar;
            self.sidebar = false;
            self.mode = WorkspaceMode::Compare;
        }
        if focus {
            self.focus_compare_files(window, cx);
        } else {
            self.pane = Pane::Files;
        }
        if reading {
            cx.notify();
        } else if self.selected_file == Some(index)
            && self
                .content
                .as_deref()
                .is_some_and(|content| !content.has_changeable_lfs())
        {
            self.ensure_editor(window, cx);
            self.trace_frame("file_preview_frame_ms", window, cx);
            cx.notify();
        } else {
            self.load_file(index, window, cx);
        }
    }
    /// Puts focus where entering Compare puts it: on the changed-file list,
    /// whose selected file the comparison shows and from which Escape goes
    /// back to History. Choosing a file focuses it, and so does a cold tab's
    /// restore that lands in Compare (`GitTurtle::land_restore_focus`).
    fn focus_compare_files(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pane = Pane::Files;
        window.focus(&self.file_focus, cx);
    }
    fn load_file(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.files.len() {
            return;
        }
        self.selected_file = Some(index);
        self.preferred_file = Some(self.files[index].path().to_owned());
        self.clear_preview();
        self.zoom = 0.;
        self.image_scroll.set_offset(point(px(0.), px(0.)));
        if let Some(repo) = &self.repository {
            let origins = self.preview_origins();
            self.request(
                Job::Preview {
                    origins,
                    repo: repo.clone(),
                    file: self.files[index].clone(),
                    prepare_split: self.text_mode == TextMode::Split,
                },
                PREVIEW_LABEL,
                window,
                cx,
            );
        }
    }

    fn request_split_presentation(
        &mut self,
        content: Arc<Content>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Never interrupt another active foreground read (such as ReviewText
        // or a post-write WorkingPreview); when that read lands, `prepare_editor`
        // will request Split against the fresh content.
        if self.loading.is_some() {
            return;
        }
        let cache_key = (self.mode == WorkspaceMode::Compare)
            .then(|| {
                let repo = self.repository.as_ref()?;
                let file = self.selected_file.and_then(|i| self.files.get(i))?;
                Some(worker::PreviewKey::with_origins(
                    repo.path(),
                    file,
                    self.preview_origins(),
                ))
            })
            .flatten();
        self.request(
            Job::PrepareSplit { content, cache_key },
            SPLIT_PREPARING_LABEL,
            window,
            cx,
        );
    }
    /// The revision pair a changed file's comparison is read against, for
    /// the documents it shows: File history's, an inspection's, or an active
    /// History commit range's, else the selected commit and its compared parent.
    fn preview_origins(&self) -> markdown_view::Origins {
        self.file_history_preview_origins()
            .or_else(|| self.inspection_preview_origins())
            .or_else(|| {
                self.history_range.as_ref().map(|range| {
                    markdown_view::Origins::revisions(
                        Some(range.before_oid.clone()),
                        Some(range.after_oid.clone()),
                    )
                })
            })
            .unwrap_or_else(|| {
                let commit = self
                    .selected_commit
                    .and_then(|index| self.commits.get(index));
                markdown_view::Origins::revisions(
                    commit
                        .and_then(|commit| commit.parents.get(self.parent))
                        .cloned(),
                    commit.map(|commit| commit.oid.clone()),
                )
            })
    }
    /// Whether the preview read in flight reads changed file `index` as
    /// `load_file` would read it now: the same file of the same repository
    /// against the same revision pair ([`PreviewTarget`]).
    fn reads_preview_of(&self, index: usize) -> bool {
        let (Some(target), Some(repo), Some(file)) = (
            self.preview_in_flight()
                .and_then(|read| read.target.as_ref()),
            &self.repository,
            self.files.get(index),
        ) else {
            return false;
        };
        target.repository == repo.path()
            && target.file == *file
            && target.origins == self.preview_origins()
    }
    fn change_parent(&mut self, parent: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.close_inspections(window, cx);
        let (Some(index), Some(repo)) = (self.selected_commit, &self.repository) else {
            return;
        };
        let job = Job::Changes {
            repo: repo.clone(),
            oid: self.commits[index].oid.clone(),
            parent,
        };
        self.interaction_started = Some(Instant::now());
        self.parent = parent;
        self.files.clear();
        self.file_paths.reset();
        self.selected_file = None;
        self.clear_preview();
        self.request(job, "Reading comparison…", window, cx);
    }
    fn refresh(&mut self, _: &Refresh, window: &mut Window, cx: &mut Context<Self>) {
        if !self.file_history.is_active() && self.refresh_revision_inspection(window, cx) {
            return;
        }
        self.close_inspections(window, cx);
        if self.mode == WorkspaceMode::Working {
            self.refresh_worktree(window, cx);
        } else if let Some(path) = self.path.clone() {
            self.open(path, self.scope.clone(), window, cx);
        }
    }
    fn choose_repository(
        &mut self,
        _: &OpenRepository,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.refuse_picker_at_tab_limit(cx) {
            return;
        }
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open Git repository".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let response = folder_picker::selected_path(response).await;
            let _ = this.update_in(cx, |this, window, cx| match response {
                Ok(Some(path)) => {
                    this.open_repository_tab(path, window, cx);
                }
                Ok(None) => {}
                Err(error) => window.open_alert_dialog(cx, move |dialog, window, cx| {
                    dialog
                        .kind(DialogKind::Alert)
                        .max_h(appearance::dialog_max_height(window))
                        .title("Could not open repository picker")
                        .child(
                            native_accessibility::static_text(
                                div().id("repository-picker-error"),
                                error.clone(),
                            )
                            .child(folder_picker::styled_message(&error, palette(cx).muted)),
                        )
                }),
            });
        })
        .detach();
    }
    fn move_selection(
        &mut self,
        direction: i32,
        edge: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != AppPage::Repository {
            return;
        }
        if self.move_blame_line(direction, edge, window, cx) {
            return;
        }
        if self.move_file_history_revision(direction, edge, window, cx) {
            return;
        }
        if self.mode == WorkspaceMode::Working {
            self.move_working_selection(direction, edge, window, cx);
            return;
        }
        // Keyboard focus can arrive through Tab without a mouse-down handler.
        self.pane = if self.file_focus.is_focused(window) {
            Pane::Files
        } else {
            Pane::History
        };
        if self.pane == Pane::Files {
            let visible = self.filtered_file_indices(cx);
            if visible.is_empty() {
                return;
            }
            let current = self
                .selected_file
                .and_then(|index| visible.iter().position(|item| *item == index))
                .unwrap_or(0);
            let position = if edge {
                if direction < 0 { 0 } else { visible.len() - 1 }
            } else {
                (current as i32 + direction).clamp(0, visible.len() as i32 - 1) as usize
            };
            self.select_file(visible[position], window, cx);
            self.file_scroll
                .scroll_to_item(position, ScrollStrategy::Center);
        } else {
            if self.visible.is_empty() {
                return;
            }
            let position = self
                .selected_commit
                .and_then(|selected| self.visible.iter().position(|&i| i == selected))
                .unwrap_or(0);
            let position = if edge {
                if direction < 0 {
                    0
                } else {
                    self.visible.len() - 1
                }
            } else {
                (position as i32 + direction).clamp(0, self.visible.len() as i32 - 1) as usize
            };
            self.select_commit(self.visible[position], window, cx);
            self.history_scroll
                .scroll_to_item(position, ScrollStrategy::Center);
        }
    }
    fn search(&mut self, _: &Search, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != AppPage::Repository
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        // While the tab's snapshot is read, History has nothing to show:
        // the search opens as the tab lands (`defer_search`).
        if self.defer_search(window, cx) {
            return;
        }
        self.show_history(window, cx);
        // With no repository at all, History shows Projects, whose own
        // control takes focus: History's search field is drawn on no page
        // then, and focus on it reached no key until a click.
        if self.repository.is_some() {
            window.focus(&self.search.read(cx).focus_handle(cx), cx);
        }
    }
    /// Whether Compare is open, which the window's key context names
    /// (`shortcuts::COMPARE`), so the platform's Find shortcut finds in the
    /// comparison from anywhere in the window.
    fn comparing(&self) -> bool {
        self.page == AppPage::Repository && self.mode == WorkspaceMode::Compare
    }
    /// Opens Find on the text Compare shows, with its field focused, from
    /// wherever focus is in the window, as the shortcut does from the text
    /// itself: from the Changed files list it left Compare for History's
    /// search, and from a toolbar control or the inspector it did nothing
    /// (QA-90, decided by the coordinator). Where Compare shows no text, an
    /// image, PDF pages, a rendered document or diagram, a notice, Blame or
    /// an error, it does nothing and keeps the key: a Find key never leaves
    /// Compare for History's search, which would lose the comparison, and
    /// Back is the way out (decided by the coordinator).
    fn find_in_comparison(
        &mut self,
        _: &FindInComparison,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.comparing() || window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            cx.propagate();
            return;
        }
        let Some(text) = self.comparison_find_focus(cx) else {
            return;
        };
        // The text's own Find opens on it, as the key does from the text
        // (`editor_find::Editor`), and takes focus into its field.
        window.focus(&text, cx);
        window.dispatch_action(Box::new(gpui_kit::component::input::Search), cx);
    }
    /// The focus of the text Find opens on in Compare, the text drawn this
    /// frame (`shown_text`): the patch, Before or After, and in Split the
    /// side whose find bar is open, else After, or Before where After has no
    /// text, as a deleted file's. None where no text is drawn, as with Blame
    /// open or an error shown, where an editor kept from before is hidden:
    /// focused, it took the keyboard where nothing showed it.
    fn comparison_find_focus(&self, cx: &App) -> Option<FocusHandle> {
        let editor = match self.shown_text()? {
            views::ShownText::Editor(editor) => editor.clone(),
            views::ShownText::Split(view) => {
                let [before, after] = view.read(cx).editors().clone();
                let open =
                    |editor: &Entity<EditorState>| editor_find::panel_height(editor, cx) > px(0.);
                let no_after = matches!(
                    self.content.as_deref(),
                    Some(Content::Text { new, .. }) if new.is_empty()
                );
                if open(&before) || (no_after && !open(&after)) {
                    before
                } else {
                    after
                }
            }
        };
        Some(gpui_kit::Focusable::focus_handle(editor.read(cx), cx))
    }
    fn clear_search(&mut self, _: &ClearSearch, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let on_history = self.mode == WorkspaceMode::History
            && !self.blame.is_visible()
            && !self.file_history.is_active()
            && !self.revision_inspection.is_active();
        if self.column_menu {
            self.column_menu = false;
            cx.notify();
            if self.page == AppPage::Repository && on_history {
                // Focus goes back to the button that opened the panel,
                // wherever it was: a control inside the panel goes with it,
                // and focus left there reached nothing. A text field keeps
                // focus, its own Escape being the field's.
                if !window.has_focused_input(cx) {
                    self.columns_focus.focus(window, cx);
                }
                return;
            }
            // Where History is not drawn the panel and its button are not
            // either: it closes unseen, and this Escape does what it does
            // here.
        }
        if self.page != AppPage::Repository {
            self.return_from_page(window, cx);
            return;
        }
        if !on_history {
            self.back_to_history(window, cx);
            self.repaint_page(window, cx);
            return;
        }
        if self.history_range.is_some() {
            self.clear_history_range(window, cx);
            return;
        }
        self.clear_history_search(window, cx);
    }
}

fn app_icon(dimension: f32) -> Img {
    app_icon_img(app_icon_source())
        .size(px(dimension))
        .object_fit(ObjectFit::Contain)
        .flex_shrink_0()
}

/// The app icon's image: the embedded asset, by its static path, which GPUI
/// takes as it is. Given the path as a `&str`, GPUI parsed it as a URL and
/// Executes a user-configured custom command directly (never via a shell) with
/// scrubbed Git targeting environment variables, bounded per-stream stdout/stderr
/// readers, an explicit wall-clock deadline, and `OperationControl` cancellation.
fn run_bounded_custom_command(
    program: &str,
    args: &[String],
    cwd: &std::path::Path,
    control: &gitturtle_core::OperationControl,
    timeout: std::time::Duration,
    max_stream_bytes: usize,
) -> anyhow::Result<(bool, Option<i32>, String)> {
    use std::io::Read;
    if control.is_cancelled() {
        anyhow::bail!("Custom command cancelled before starting.");
    }
    let mut cmd = std::process::Command::new(program);
    gitturtle_core::apply_platform_path(&mut cmd);
    cmd.args(args)
        .current_dir(cwd)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_COMMON_DIR",
        "GIT_SUPER_PREFIX",
        "GIT_PREFIX",
    ] {
        cmd.env_remove(var);
    }
    let mut child = cmd
        .spawn()
        .map_err(|err| anyhow::anyhow!("Failed to launch custom command “{program}”: {err}"))?;
    let drain = |mut reader: Box<dyn Read + Send>, cap: usize| {
        std::thread::spawn(move || {
            let mut out = Vec::new();
            let mut buf = [0u8; 8192];
            while let Ok(n) = reader.read(&mut buf) {
                if n == 0 {
                    break;
                }
                let keep = n.min(cap.saturating_sub(out.len()));
                if keep > 0 {
                    out.extend_from_slice(&buf[..keep]);
                }
            }
            out
        })
    };
    let stdout_thread = child
        .stdout
        .take()
        .map(|pipe| drain(Box::new(pipe), max_stream_bytes));
    let stderr_thread = child
        .stderr
        .take()
        .map(|pipe| drain(Box::new(pipe), max_stream_bytes));
    let deadline = std::time::Instant::now() + timeout;
    let status = loop {
        if control.is_cancelled() {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(t) = stdout_thread {
                let _ = t.join();
            }
            if let Some(t) = stderr_thread {
                let _ = t.join();
            }
            anyhow::bail!("Custom command cancelled.");
        }
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if std::time::Instant::now() >= deadline {
            let _ = child.kill();
            let _ = child.wait();
            if let Some(t) = stdout_thread {
                let _ = t.join();
            }
            if let Some(t) = stderr_thread {
                let _ = t.join();
            }
            anyhow::bail!(
                "Custom command “{program}” exceeded its {} second time limit and was stopped.",
                timeout.as_secs()
            );
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let stdout_bytes = stdout_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();
    let stderr_bytes = stderr_thread
        .and_then(|t| t.join().ok())
        .unwrap_or_default();
    let sanitize = |raw: &[u8]| -> String {
        let lossy = String::from_utf8_lossy(raw);
        let stripped = gitturtle_core::strip_bidi_controls(&lossy);
        stripped
            .trim()
            .chars()
            .filter(|ch| !ch.is_control() || matches!(*ch, '\n' | '\t'))
            .take(4096)
            .collect()
    };
    let stderr_text = sanitize(&stderr_bytes);
    let detail = if !stderr_text.is_empty() {
        stderr_text
    } else {
        sanitize(&stdout_bytes)
    };
    Ok((status.success(), status.code(), detail))
}

/// copied it into a new string on every frame that drew the icon.
fn app_icon_source() -> ImageSource {
    ImageSource::Resource(gpui::Resource::Embedded(SharedString::new_static(
        APP_ICON_PATH,
    )))
}

/// The app icon's image from `source`, noted for a test with what making
/// it an image source allocated ([`APP_ICON_DRAWN`]).
fn app_icon_img(source: impl Into<ImageSource>) -> Img {
    #[cfg(test)]
    let before = test_support::allocations();
    let source = source.into();
    #[cfg(test)]
    {
        let made = test_support::allocations() - before;
        APP_ICON_DRAWN.with_borrow_mut(|drawn| *drawn = Some((source.clone(), made)));
    }
    img(source)
}

#[cfg(test)]
thread_local! {
    /// The image source the app icon was last drawn from, and the
    /// allocations making it took ([`app_icon_img`]), for a test.
    static APP_ICON_DRAWN: std::cell::RefCell<Option<(ImageSource, u64)>> =
        const { std::cell::RefCell::new(None) };
}

/// What the shared helpers draw for an icon's `symbol`, formatted once per
/// symbol ([`symbol_text`]).
#[derive(Clone)]
struct SymbolText {
    /// The icon's asset, `icons/<symbol>.svg`.
    path: SharedString,
    /// An icon-only control's name until its caller names it
    /// ([`button_frame`]): `<symbol> file path`.
    name: SharedString,
}

thread_local! {
    /// [`SymbolText`] for each symbol drawn, by symbol: the app's own icon
    /// names, a fixed set.
    static SYMBOL_TEXT: std::cell::RefCell<HashMap<Box<str>, SymbolText>> =
        std::cell::RefCell::new(HashMap::new());
}

#[cfg(test)]
thread_local! {
    /// How many times a symbol's text was formatted ([`symbol_text`]), for a
    /// test.
    static SYMBOL_TEXT_FORMATTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many times a symbol's text was asked for, for a test.
    static SYMBOL_TEXT_LOOKUPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What `read` takes from the text the shared helpers draw for `symbol`
/// ([`button`], [`button_frame`], [`control_icon`], [`icon`]), formatted the
/// first time the symbol is drawn and kept, so a frame at rest formats none
/// of it. Each Button formatted its icon's path, and an icon-only one its
/// placeholder name, on every frame.
fn symbol_text<R>(symbol: &str, read: impl FnOnce(&SymbolText) -> R) -> R {
    #[cfg(test)]
    SYMBOL_TEXT_LOOKUPS.set(SYMBOL_TEXT_LOOKUPS.get() + 1);
    SYMBOL_TEXT.with_borrow_mut(|kept| {
        if let Some(text) = kept.get(symbol) {
            return read(text);
        }
        #[cfg(test)]
        SYMBOL_TEXT_FORMATTED.set(SYMBOL_TEXT_FORMATTED.get() + 1);
        let text = SymbolText {
            path: format!("icons/{symbol}.svg").into(),
            name: format!("{symbol} file path").into(),
        };
        read(kept.entry(symbol.into()).or_insert(text))
    })
}

/// The icon asset `symbol` names, `icons/<symbol>.svg` ([`symbol_text`]).
fn icon_path(symbol: &str) -> SharedString {
    symbol_text(symbol, |text| text.path.clone())
}

/// Empties [`SYMBOL_TEXT`], for a test that counts what it formats: a GPUI
/// test's seeds share the thread and its cache.
#[cfg(test)]
fn forget_symbol_text() {
    SYMBOL_TEXT.with_borrow_mut(HashMap::clear);
}

fn icon(name: &str, dimension: f32, color: u32) -> Svg {
    svg()
        .path(icon_path(name))
        .size(px(dimension))
        .text_color(rgb(color))
        .flex_shrink_0()
}
fn button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    symbol: &str,
    active: bool,
) -> Button {
    let (id, label) = (id.into(), label.into());
    let path = (!symbol.is_empty()).then(|| icon_path(symbol));
    if let Some(path) = &path {
        // Only tests read the icon back.
        views::note_control_icon(&id, path);
    }
    let mut button = button_frame(id, &label, symbol, active);
    if !label.is_empty() {
        button = button.label(label);
    }
    if let Some(path) = path {
        button = button.icon(control_icon_at(path));
    }
    button
}

/// The space beside a labelled compact Button's label, at the default
/// interface size: text beside or below such a Button that takes it lines up
/// with the Button's label.
const LABEL_INSET: f32 = 10.;

/// How far a ghost Button, a labelled control of the [`button`] helper,
/// transparent at rest, standing at a dialog's or a Settings card's text edge
/// stands its frame before that edge: its label inset, on the device pixel
/// layout places that padding on, so its content, its leading icon, else its
/// label, lands on the edge, its hover fill and focus ring spreading into the
/// padding before it (DESIGN.md, "One left edge").
pub(crate) fn ghost_pull(window: &Window) -> Pixels {
    window.pixel_snap(appearance::ui_size(LABEL_INSET))
}

/// The line height of an [`edge_button`]'s label, of its text size: looser
/// than a one-line Button's 1, so a wrapped label's lines keep their
/// ascenders and descenders apart, and tighter than the dialog's text, so
/// its lines read as one label.
const EDGE_LABEL_LINE: f32 = 1.25;

/// The space above and below an [`edge_button`]'s label at the default
/// interface size: on one line the 28 px frame [`button`] gives a Button
/// holds it, and each further line grows the frame by its line.
const EDGE_LABEL_PADDING: f32 = 6.;

/// A ghost Button with a label and no icon standing at a dialog's text edge,
/// drawn as the shared [`button`] helper draws it, whose label wraps rather
/// than run past the room its line gives it (DESIGN.md, "One left edge"):
/// it never runs past the dialog's text column. Its caller stands it in a
/// row pulled before the edge by [`ghost_pull`] ([`edge_row`]), so
/// its label starts on the edge; where its label is wider than that row,
/// it shrinks to the row, its frame ending on the column's right side, and
/// its label wraps onto more lines, each starting where the first does, at
/// word boundaries, or inside a word, such as a branch name, wider than the
/// row; its frame grows by each line. On one line it is 28 px tall at the
/// default size, with its label where `button` draws one. Its accessible
/// name is its label. The profile form's Use current repository signing
/// settings, about 389 px at 18 pt, ended in an ellipsis in a 461 px window,
/// stretched across the form, and ran 26 px past the column standing as
/// wide as its label.
pub(crate) fn edge_button(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    let label = label.into();
    crate::button_frame(id, &label, "", false)
        .h_auto()
        .min_h(appearance::ui_size(28.))
        .py(appearance::ui_size(EDGE_LABEL_PADDING))
        // The kit's Button keeps its width in a row; this one gives way to
        // the row's.
        .flex_shrink(1.)
        .accessibility_label(label.clone())
        .child(
            // It fills the frame, so a wrapped label's lines start at its
            // inset rather than centred in it.
            div()
                .flex_grow(1.)
                .min_w_0()
                .whitespace_normal()
                .line_height(relative(EDGE_LABEL_LINE))
                .child(label),
        )
}

/// A row of ghost Buttons at a dialog's text edge, wrapping onto lines of
/// their own where they do not fit beside each other: pulled before the
/// edge by their label inset ([`ghost_pull`]), so each line's first
/// Button stands its label, or its leading icon, on the edge and its frame
/// and hover fill in the padding before it, and as wide as the text column
/// past that, so none runs past the column ([`edge_button`]). A row holding
/// a Button with a fill or an outline at rest, as a chosen toggle, is not
/// one: such a row keeps its frames at the edge.
pub(crate) fn edge_row(window: &Window) -> Div {
    div()
        .flex()
        .flex_wrap()
        .gap_2()
        .ml(-crate::ghost_pull(window))
}

/// The kit's own padding at a dialog's sides, which [`dialog_ghost_room`]
/// keeps where a ghost Button takes less.
const DIALOG_SIDE_PADDING: Pixels = px(16.);

/// The room a dialog's sides keep for such a Button: its pull and the room
/// its focus ring takes outside its frame, at least the kit's own 16 px,
/// rounded up to the device pixel. The kit pads a dialog's sides by the
/// larger of this and its 16 px (`set_dialog_side_room`), which is this
/// unchanged, so the ring stays whole inside the dialog: 16 px at 13 pt,
/// where the two take 13, and 17 px at 18 pt, where they take 14 and 3. On
/// the device pixel, layout draws the padding at exactly this width, so what
/// reads it back through the kit's `dialog_side_padding`, the GitHub panel's
/// Files fit and Keyboard Shortcuts' `help_width`, measures what is drawn;
/// rounded up, the sides keep at least that room where it falls between two
/// device pixels: 26 of them, 17.33 px, at scale 1.5 and 18 pt, where the
/// sum, 25.5, lay between the two layout can draw, and 20, 16.67 px, at 1.2
/// and 13 pt, where the kit's 16 px is 19.2. With only the pull and ring
/// rounded, the kit's 16 px, larger at 13 pt, lay between two device pixels
/// at scales 1.2, 4/3, 1.6, 5/3 and 1.8.
pub(crate) fn dialog_ghost_room(window: &Window, cx: &App) -> Pixels {
    let scale = window.scale_factor();
    let room = (ghost_pull(window) + appearance::button_ring_room(cx)).max(DIALOG_SIDE_PADDING);
    // Less a rounding error's worth, so a room already on a device pixel stays
    // on it.
    px((f32::from(room) * scale - 0.01).ceil() / scale)
}

/// A compact Button's label size at the default interface size, which
/// [`button_frame`] sets.
const LABEL_TEXT: f32 = 12.;

/// The space beside an icon-only compact Button's 16 px icon, at the default
/// interface size: its 28 px square less the icon, halved.
const ICON_INSET: f32 = 6.;

/// The compact frame [`button`] and `copy_feedback::copy_button` share,
/// without content: 28 px high, with 10 px of padding beside a label and a
/// 6 px icon/label gap, or, when `label` is empty, a 28 px square named after
/// its `symbol` until the caller names it. A control that draws its own
/// content, as Stashes' Review restore… draws its label and "Preparing…" in
/// one cell, takes the frame alone, so it matches the controls beside it.
fn button_frame(id: impl Into<ElementId>, label: &str, symbol: &str, active: bool) -> Button {
    // Transparent at rest like the kit's ghost, with the palette's hover and
    // pressed fills: the ghost's own hover darkens a hovered row. Selected, it
    // keeps the `selected` surface.
    let mut button = Button::new(id)
        .small()
        .with_variant(appearance::control_button_variant(active))
        .h(appearance::ui_size(28.))
        .min_w(appearance::ui_size(28.))
        .px(appearance::ui_size(if label.is_empty() {
            ICON_INSET
        } else {
            LABEL_INSET
        }))
        .gap(appearance::ui_size(6.))
        .rounded(appearance::ui_size(7.))
        .selected(active)
        .text_size(crate::appearance::ui_text(LABEL_TEXT));
    if active {
        // The kit omits variant hover styles for selected controls. Tint their
        // selected surface for gentle pointer feedback that leaves the focus
        // ring alone.
        button = button.hover(appearance::control_selected_hover);
    }
    if label.is_empty() {
        button = button
            .w(appearance::ui_size(28.))
            .accessibility_label(symbol_text(symbol, |text| text.name.clone()));
    }
    button
}

/// The width [`button`] gives a labelled control with an icon, and
/// `copy_feedback::copy_button` one whose label is the longer of its two
/// contents, as layout places it on this display's device pixels
/// ([`placed_button_width`]): `label` at 12 pt, laid out once per font and
/// size in `cache`, after the icon. A layout that would rather show such a
/// control as its icon than cut it compares this with the room it has.
/// Summed unrounded, its 10 px insets, 16 px icon and 6 px gap at the
/// interface size and the label in whole pixels, it missed the drawn
/// control by up to two device pixels, so at 18 pt an open control was
/// drawn labelled in a room two device pixels narrower than itself at scale
/// 1.2, and as its icon in a room that held it labelled at 1.25.
fn labelled_button_width(
    label: &str,
    cache: &'static std::thread::LocalKey<views::TextWidth>,
    window: &Window,
) -> Pixels {
    placed_button_width(label_text_width(label, cache, window), true, window)
}

/// `label` at a compact Button's 12 pt in whole pixels, laid out once per
/// font and size in `cache` ([`views::line_widths`]).
fn label_text_width(
    label: &str,
    cache: &'static std::thread::LocalKey<views::TextWidth>,
    window: &Window,
) -> Pixels {
    views::cached_text_width(cache, label, window, || {
        views::line_widths(&[(label, appearance::ui_text(LABEL_TEXT))], window)
    })
}

/// The width layout gives [`button`] reading a label `text` wide in whole
/// pixels ([`views::line_widths`]), after its icon where `icon`, on this
/// display's device pixels: its insets, the 16 px icon and its 6 px gap
/// each on a whole device pixel, halves toward zero (`Window::pixel_snap`),
/// as GPUI rounds a length before layout, and the label rounded up to a
/// device pixel as its text is measured
/// ([`views::laid_out_text_width`]), at least its 28 px square. Drawn this
/// wide, the label is never cut, and a row of such controls measured from
/// these widths is as wide as layout places it. Summed unrounded, a width
/// fell up to two device pixels short of its label at scale 1.2, so the PDF
/// page view's "Independent pages" was drawn "Independent pag…", the 3D
/// model's Reset and Edges, drawn that wide, were cut a device pixel short
/// of their labels at 13 pt and two short at 18 pt, and a row measured from
/// such sums fit a line that layout wrapped. Rounded up to a device pixel
/// after, as the find bar sized Close, Previous and Next, such a sum still
/// fell a device pixel short at scales 1.1 to 1.75.
fn placed_button_width(text: Pixels, icon: bool, window: &Window) -> Pixels {
    let snap = |length: Pixels| window.pixel_snap(length);
    let icon = if icon {
        snap(appearance::ui_size(16.)) + snap(appearance::ui_size(6.))
    } else {
        Pixels::ZERO
    };
    image_compare::on_device_pixel(
        (snap(appearance::ui_size(LABEL_INSET)) * 2.
            + icon
            + views::laid_out_text_width(text, window))
        .max(snap(appearance::ui_size(28.))),
        window,
    )
}

/// The width [`button`] gives a control that reads one of `labels` without
/// an icon, at the widest of them, as layout places it on this display's
/// device pixels ([`placed_button_width`]): the widest label at 12 pt, laid
/// out once per font and size in `cache`. A control whose label changes
/// with its state, as a toggle's or a page number's does, so takes one form
/// whatever it reads.
fn text_button_width(
    labels: &[&str],
    cache: &'static std::thread::LocalKey<views::TextWidth>,
    window: &Window,
) -> Pixels {
    placed_button_width(
        views::cached_text_width(cache, &labels.join("\n"), window, || {
            widest_label_now(labels, window)
        }),
        false,
        window,
    )
}

/// A menu's trigger reading a label `text` wide in whole pixels
/// ([`views::line_widths`]), as layout places it on this display's device
/// pixels: the label's control ([`placed_button_width`]), then the shared
/// `button` helper's 6 px gap and the kit's 0.875 rem caret, each on its
/// device pixel, halves toward zero (`Window::pixel_snap`).
fn placed_menu_width(text: Pixels, window: &Window) -> Pixels {
    image_compare::on_device_pixel(
        placed_button_width(text, false, window)
            + window.pixel_snap(appearance::ui_size(6.))
            + window.pixel_snap(window.rem_size() * 0.875),
        window,
    )
}

#[cfg(test)]
thread_local! {
    /// The labels [`widest_label_now`] last laid out, for a test to
    /// read what a width was measured from.
    static LAID_OUT_LABELS: std::cell::RefCell<Vec<String>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// The labels [`widest_label_now`] last laid out.
#[cfg(test)]
fn laid_out_labels() -> Vec<String> {
    LAID_OUT_LABELS.with_borrow(Clone::clone)
}

/// The widest of `labels` at a compact Button's 12 pt in whole pixels
/// ([`views::line_widths`]), laid out now, for a caller that keeps it
/// itself and places it as it draws ([`placed_button_width`]), as a side
/// header's toggle and the 3D model's menus do
/// (`system_preview::HeaderControl`), and the find bar's Close, Previous and
/// Next (`editor_find::Widths::measure`): a placed width depends on the
/// display's scale, which the font and sizes it is kept by do not.
fn widest_label_now(labels: &[&str], window: &Window) -> Pixels {
    #[cfg(test)]
    LAID_OUT_LABELS.with_borrow_mut(|laid_out| {
        *laid_out = labels.iter().map(|label| label.to_string()).collect();
    });
    labels
        .iter()
        .map(|label| views::line_widths(&[(label, appearance::ui_text(LABEL_TEXT))], window))
        .fold(px(0.), Pixels::max)
}

/// A control's 16 px icon, `icons/<symbol>.svg`, tinted with its text.
fn control_icon(symbol: &str) -> Icon {
    control_icon_at(icon_path(symbol))
}

/// [`control_icon`] for the asset at `path`.
fn control_icon_at(path: SharedString) -> Icon {
    Icon::default().path(path).size(appearance::ui_size(16.))
}
/// A pane's title and explanation, as loading and failures keep them, read
/// as one static text.
fn empty(title: &str, detail: &str) -> AnyElement {
    let read = format!("{title}. {detail}");
    let pane = div()
        .id(SharedString::from(format!("empty-state:{title}")))
        .debug_selector(|| "empty-state".into())
        .size_full()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .p_6()
        .gap_2()
        .child(
            div()
                .text_size(crate::appearance::ui_text(14.))
                .child(title.to_owned()),
        )
        .child(
            div()
                .max_w(px(600.))
                .text_center()
                .text_size(crate::appearance::ui_text(12.))
                .opacity(0.75)
                .child(detail.to_owned()),
        );
    native_accessibility::static_text(pane, read).into_any_element()
}

fn checkerboard(colors: appearance::Palette) -> AnyElement {
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let tile = 12.;
            let rows = (f32::from(bounds.size.height) / tile).ceil() as i32;
            let cols = (f32::from(bounds.size.width) / tile).ceil() as i32;
            for row in 0..rows {
                for col in 0..cols {
                    let color = if (row + col) % 2 == 0 {
                        colors.canvas
                    } else {
                        colors.subtle
                    };
                    window.paint_quad(fill(
                        Bounds::new(
                            bounds.origin + point(px(col as f32 * tile), px(row as f32 * tile)),
                            size(px(tile), px(tile)),
                        ),
                        rgb(color),
                    ));
                }
            }
        },
    )
    .size_full()
    .into_any_element()
}
fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}
fn short_date(timestamp: i64) -> String {
    jiff::Timestamp::from_second(timestamp)
        .ok()
        .map(|d| {
            d.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%b %d")
                .to_string()
        })
        .unwrap_or_default()
}
fn full_date(timestamp: i64) -> String {
    jiff::Timestamp::from_second(timestamp)
        .ok()
        .map(|d| {
            d.to_zoned_datetime(jiff::tz::TimeZone::system())
                .strftime("%b %-d, %Y at %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}
pub(crate) fn core_diff_algorithm(
    pref: preferences::DiffAlgorithmPref,
) -> gitturtle_core::DiffAlgorithm {
    match pref {
        preferences::DiffAlgorithmPref::Patience => gitturtle_core::DiffAlgorithm::Patience,
        preferences::DiffAlgorithmPref::Myers => gitturtle_core::DiffAlgorithm::Myers,
        preferences::DiffAlgorithmPref::Histogram => gitturtle_core::DiffAlgorithm::Histogram,
    }
}

pub(crate) fn language_for_path(path: &std::path::Path) -> &'static str {
    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
        match name.to_ascii_lowercase().as_str() {
            "makefile" | "gnumakefile" | "bsdmakefile" => return "make",
            "gemfile" | "rakefile" | "podfile" | "fastfile" | "vagrantfile" => return "ruby",
            _ => {}
        }
    }
    path.extension()
        .and_then(|s| s.to_str())
        .map(language_for)
        .unwrap_or("text")
}

fn language_for(extension: &str) -> &'static str {
    match extension.to_ascii_lowercase().as_str() {
        "rs" => "rust",
        "ts" | "mts" | "cts" => "typescript",
        "tsx" => "tsx",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "json" | "jsonc" => "json",
        "css" | "scss" => "css",
        "md" | "markdown" | "mdx" => "markdown",
        "yaml" | "yml" => "yaml",
        "toml" => "toml",
        "html" | "htm" => "html",
        "py" | "pyw" | "pyi" => "python",
        "go" => "go",
        "sh" | "bash" | "zsh" => "bash",
        "c" => "c",
        "h" | "cc" | "cpp" | "cxx" | "hh" | "hpp" | "hxx" | "ipp" | "tpp" => "cpp",
        "java" => "java",
        "rb" | "gemspec" | "rake" => "ruby",
        "php" | "phtml" => "php",
        "kt" | "kts" => "kotlin",
        "scala" | "sc" | "sbt" => "scala",
        "sql" => "sql",
        "lua" => "lua",
        "zig" | "zon" => "zig",
        "ex" | "exs" => "elixir",
        "mk" | "mak" => "make",
        "svelte" => "svelte",
        "astro" => "astro",
        "diff" | "patch" => "diff",
        _ => "text",
    }
}
fn format_bytes(bytes: usize) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1} MiB", bytes as f64 / (1024. * 1024.))
    } else if bytes >= 1024 {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    } else {
        format!("{bytes} B")
    }
}
/// The status bar's count of a commit's or comparison's changed files.
fn changed_files(count: usize) -> String {
    counted(count, "changed file", "changed files")
}
/// One " · "-separated phrase of a line of phrases ([`phrase_runs`]).
#[derive(Clone, Debug, PartialEq)]
struct Phrase {
    /// The phrase's words in the runs a line never breaks inside ([`PhraseLine`]): each key
    /// name is one run, "Page Up" with its space included; a "/" between two keys ends the
    /// run before it; and the separator ("·") ends the phrase's last run, so no line starts
    /// with either. GPUI's line wrapper breaks before `+`, `/`, `↑` and `·` wherever they
    /// stand, so inside one wrapping text "Shift+↑" could end a line at "Shift" and the
    /// separator could start one alone.
    runs: Vec<SharedString>,
}
/// The " · "-separated phrases of `text`, for a line laid out by phrase: it breaks between
/// two phrases, and inside one only where that phrase alone is wider than the line, so no
/// word of a phrase is left alone on a line, and there only between its runs. An empty
/// phrase, as in " · b", "a ·  · b" or "a · ", draws nothing, and a separator ends only a
/// phrase another is drawn after, so no "·" stands alone, starts a line or ends the text.
fn phrase_runs(text: &str) -> Vec<Phrase> {
    let parts: Vec<&str> = text
        .split(" · ")
        .filter(|part| !part.trim_matches(' ').is_empty())
        .collect();
    let last = parts.len().saturating_sub(1);
    parts
        .into_iter()
        .enumerate()
        .map(|(index, part)| Phrase {
            runs: unbreakable_runs(part, index < last),
        })
        .collect()
}
/// The key names the toolkit spells with a space ("Page Up", "Page Down"), whose space a
/// phrase never breaks at ([`Phrase::runs`]).
static SPACED_KEY_NAMES: std::sync::LazyLock<[String; 2]> =
    std::sync::LazyLock::new(|| ["pageup", "pagedown"].map(shortcuts::key_label));
/// `phrase`'s words in the runs a line never breaks inside ([`Phrase::runs`]), the separator
/// ending the last of them where `separated`.
fn unbreakable_runs(phrase: &str, separated: bool) -> Vec<SharedString> {
    let held: Vec<std::ops::Range<usize>> = SPACED_KEY_NAMES
        .iter()
        .flat_map(|name| phrase.match_indices(name.as_str()))
        .map(|(at, name)| at..at + name.len())
        .collect();
    let breaks = phrase
        .match_indices(' ')
        .map(|(at, _)| at)
        .filter(|at| !held.iter().any(|name| name.contains(at)))
        .chain([phrase.len()]);
    let mut runs: Vec<String> = Vec::new();
    let mut start = 0;
    for end in breaks {
        let word = &phrase[start..end];
        start = end + 1;
        match runs.last_mut() {
            _ if word.is_empty() => {}
            Some(run) if word == "/" => run.push_str(" /"),
            _ => runs.push(word.to_owned()),
        }
    }
    if separated && let Some(run) = runs.last_mut() {
        run.push_str(" ·");
    }
    runs.into_iter().map(Into::into).collect()
}
/// A line of " · "-separated phrases laid out by phrase ([`phrase_runs`]), each run
/// ([`Phrase::runs`]) drawn as `{id}-{index}-{run}` and the runs spaced by a space's width in
/// the text's style, so on one line they read as the text does. The line flows as text does,
/// a line breaking only between two runs and its gap never ending one (a separator's
/// trailing space, laid out as text, ran past the line's end and wrapped the "·" before it
/// onto a line of its own): a phrase that does not fit the rest of its line starts the next
/// line whole, and a phrase wider than the whole line starts where the line has room and
/// breaks between its runs, the next phrase following on its last line ([`Flow`]). Laid out
/// as one wrapping block per phrase, the phrase after a wrapped one started a line of its
/// own, which took Keyboard Shortcuts' help at 18 pt in a 461 × 490 window to five lines, one
/// past its dialog's clip.
struct PhraseLine {
    id: &'static str,
    text: SharedString,
}
impl PhraseLine {
    fn new(id: &'static str, text: impl Into<SharedString>) -> Self {
        Self {
            id,
            text: text.into(),
        }
    }
}
/// A [`PhraseLine`]'s phrases with the width of its gap and of each of its runs, measured in
/// the text style it is drawn in. The line keeps them in the frames that draw it, and gives
/// them up with the first that does not ([`PreparedPhrases::prepare`]).
struct PreparedPhrases {
    /// The text the phrases are of.
    text: SharedString,
    /// The font and size the widths were measured in.
    font: Font,
    size: Pixels,
    phrases: Vec<Phrase>,
    gap: Pixels,
    /// Each phrase's runs' widths, in the order of [`Phrase::runs`].
    widths: Vec<Vec<Pixels>>,
    /// The width the layout last measured the line at, with `None` for no limit, until the
    /// line's prepaint flows at it. GPUI snaps a box on both edges, so the box's own width
    /// can be nearly a device pixel from the width measured, and a line whose extent lay in
    /// between would draw another number of lines than it was given room for.
    measured: std::cell::Cell<Option<Option<Pixels>>>,
}
/// How many lines a [`PhraseLine`] of `text` takes `room` wide, at `size` in the window's
/// text style.
fn phrase_line_count(text: &str, size: Pixels, room: Pixels, window: &Window) -> usize {
    let mut style = window.text_style();
    style.font_size = size.into();
    let text = SharedString::from(text.to_owned());
    PreparedPhrases::prepare(None, &text, &style, window)
        .flow(Some(room), |_, _| {})
        .lines
}
/// How many lines of a given width a [`PhraseLine`]'s runs take ([`PreparedPhrases::flow`]).
struct Flow {
    lines: usize,
    /// The widest line's width.
    width: Pixels,
}
impl PreparedPhrases {
    /// `kept`, what the line kept from the frame before, where it holds `text` measured in
    /// `style`; otherwise `text` measured in `style`, from the phrases `kept` holds where only
    /// the style changed. Built and measured in every frame, the line built its phrases and
    /// shaped each of its runs again whenever its panel or dialog drew.
    fn prepare(
        kept: Option<std::rc::Rc<Self>>,
        text: &SharedString,
        style: &TextStyle,
        window: &Window,
    ) -> std::rc::Rc<Self> {
        let font = style.font();
        let size = style.font_size.to_pixels(window.rem_size());
        let phrases = match kept {
            Some(kept) if kept.text == *text && kept.font == font && kept.size == size => {
                return kept;
            }
            Some(kept) if kept.text == *text => kept.phrases.clone(),
            _ => {
                #[cfg(test)]
                phrase_tests::PREPARED.with(|count| count.set(count.get() + 1));
                phrase_runs(text)
            }
        };
        #[cfg(test)]
        phrase_tests::MEASURED.with(|count| count.set(count.get() + 1));
        let text_system = window.text_system();
        // Each run as wide as its text, which a text element would round up to a whole
        // pixel, and in 1/64 px, so a line sums its runs and gaps exactly in any order and
        // one laid out at its own width keeps them on one line.
        let width = |text: &str| {
            let width = text_system
                .layout_line(text, size, &[style.to_run(text.len())], None)
                .width;
            px((f32::from(width) * 64.).ceil() / 64.)
        };
        std::rc::Rc::new(Self {
            gap: width(" "),
            widths: phrases
                .iter()
                .map(|phrase| phrase.runs.iter().map(|run| width(run)).collect())
                .collect(),
            text: text.clone(),
            font,
            size,
            phrases,
            measured: Default::default(),
        })
    }

    /// The runs laid out in lines `width` wide, or on one line where `width` is `None`: each
    /// phrase on the line it starts on where the rest of that line holds it, else on the next
    /// line where a whole line does, and otherwise from where the line has room, its runs
    /// breaking where they must. `place` is told each run's line and its left edge on that
    /// line, phrase by phrase and run by run, so a frame's layout of a line keeps no list of
    /// them. Half a pixel of slack absorbs a layout rounding the line's width below the sum
    /// of its runs.
    fn flow(&self, width: Option<Pixels>, mut place: impl FnMut(usize, Pixels)) -> Flow {
        let fits = |extent: Pixels| width.is_none_or(|width| extent <= width + px(0.5));
        let mut flow = Flow {
            lines: 0,
            width: px(0.),
        };
        // The right edge of the line's last run, where the line holds any.
        let mut end: Option<Pixels> = None;
        for widths in &self.widths {
            let whole = widths.iter().copied().sum::<Pixels>()
                + self.gap * widths.len().saturating_sub(1) as f32;
            if let Some(at) = end
                && !fits(at + self.gap + whole)
                && fits(whole)
            {
                end = None;
            }
            for &run in widths {
                let mut left = end.map_or(px(0.), |at| at + self.gap);
                if end.is_some() && !fits(left + run) {
                    end = None;
                    left = px(0.);
                }
                if end.is_none() {
                    flow.lines += 1;
                }
                place(flow.lines - 1, left);
                end = Some(left + run);
                flow.width = flow.width.max(left + run);
            }
        }
        flow
    }
}
impl IntoElement for PhraseLine {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}
/// What a [`PhraseLine`] lays out with: its prepared phrases, its line height, and its runs'
/// elements, laid out in its prepaint at the places its [`Flow`] gives them.
struct PhraseLineLayout {
    prepared: std::rc::Rc<PreparedPhrases>,
    line_height: Pixels,
    runs: Vec<AnyElement>,
}
impl Element for PhraseLine {
    type RequestLayoutState = PhraseLineLayout;
    /// In tests, a box over each phrase's runs, named `{id}-{index}`.
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.into())
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        global_id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        // In the style of the text this line is drawn in, which its parent sets.
        let style = window.text_style();
        // A line as tall as a text element draws one, snapped to the device's pixels, where
        // `line_height_in_pixels` rounds it to a whole pixel: 19 px, not 19.5, at 13 pt.
        let line_height = window.pixel_snap(
            style
                .line_height
                .to_pixels(style.font_size, window.rem_size()),
        );
        let prepared = window.with_element_state(
            global_id.expect("a phrase line has an id"),
            |kept, window| {
                let prepared = PreparedPhrases::prepare(kept, &self.text, &style, window);
                (prepared.clone(), prepared)
            },
        );
        let id = self.id;
        let mut runs = Vec::new();
        for (index, (phrase, widths)) in prepared.phrases.iter().zip(&prepared.widths).enumerate() {
            for (place, (run, &width)) in phrase.runs.iter().zip(widths).enumerate() {
                runs.push(
                    div()
                        .debug_selector(move || format!("{id}-{index}-{place}"))
                        .w(width)
                        .whitespace_nowrap()
                        .child(run.clone())
                        .into_any_element(),
                );
            }
        }
        let flowed = prepared.clone();
        let layout =
            window.request_measured_layout(Style::default(), move |known, available, _, _| {
                let width = known.width.or(match available.width {
                    AvailableSpace::Definite(width) => Some(width),
                    AvailableSpace::MinContent => Some(px(0.)),
                    AvailableSpace::MaxContent => None,
                });
                flowed.measured.set(Some(width));
                let flow = flowed.flow(width, |_, _| {});
                size(
                    known.width.unwrap_or(flow.width),
                    line_height * flow.lines as f32,
                )
            });
        (
            layout,
            PhraseLineLayout {
                prepared,
                line_height,
                runs,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let unbounded = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let at = |(line, left): (usize, Pixels)| {
            bounds.origin + point(left, layout.line_height * line as f32)
        };
        // At the width it was measured at, so it draws the lines it was given room for; the
        // box's own width where that measurement was not of this box.
        let device_pixel = px(1. / window.scale_factor());
        let width = layout
            .prepared
            .measured
            .take()
            .filter(|width| {
                width.is_none_or(|width| (width - bounds.size.width).abs() <= device_pixel)
            })
            .unwrap_or(Some(bounds.size.width));
        #[cfg(test)]
        let mut places = Vec::new();
        let mut runs = layout.runs.iter_mut();
        layout.prepared.flow(width, |line, left| {
            #[cfg(test)]
            places.push((line, left));
            if let Some(run) = runs.next() {
                run.prepaint_as_root(at((line, left)), unbounded, window, cx);
            }
        });
        #[cfg_attr(not(test), expect(unused_mut))]
        let mut phrases = Vec::new();
        #[cfg(test)]
        {
            let id = self.id;
            let mut places = places.into_iter();
            for (index, widths) in layout.prepared.widths.iter().enumerate() {
                let runs: Vec<_> = places.by_ref().take(widths.len()).zip(widths).collect();
                let (Some(&((first, _), _)), Some(&((last, _), _))) = (runs.first(), runs.last())
                else {
                    continue;
                };
                let left = runs
                    .iter()
                    .map(|&((_, left), _)| left)
                    .fold(bounds.size.width, Pixels::min);
                let right = runs
                    .iter()
                    .map(|&((_, left), width)| left + *width)
                    .fold(px(0.), Pixels::max);
                let mut phrase = div()
                    .debug_selector(move || format!("{id}-{index}"))
                    .w(right - left)
                    .h(layout.line_height * (last - first + 1) as f32)
                    .into_any_element();
                phrase.prepaint_as_root(at((first, left)), unbounded, window, cx);
                phrases.push(phrase);
            }
        }
        phrases
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        phrases: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for element in layout.runs.iter_mut().chain(phrases) {
            element.paint(window, cx);
        }
    }
}
/// `count` with the noun that agrees with it: `one` for exactly one, `many`
/// otherwise, as in "1 match", "0 matches" and "2 matches". Every count shown
/// or announced with its noun is built here, so none reads "1 shortcuts" or
/// "1 matches", as Keyboard Shortcuts and Quick Open once did; a noun phrase
/// can carry its verb ("path differs", "paths differ").
fn counted<T>(count: T, one: &str, many: &str) -> String
where
    T: std::fmt::Display + PartialEq + From<u8>,
{
    format!("{count} {}", if count == T::from(1) { one } else { many })
}
fn mono() -> &'static str {
    if cfg!(target_os = "macos") {
        "Menlo"
    } else {
        "DejaVu Sans Mono"
    }
}
fn primary_label() -> &'static str {
    if cfg!(target_os = "macos") {
        "⌘"
    } else {
        "Ctrl+"
    }
}

/// Sanitizes untrusted repository or branch strings into a bounded single-line
/// display string for window titles, menus, and Quick Look titles.
pub(crate) fn sanitize_single_line_display(raw: &str, max_chars: usize) -> String {
    let cleaned: String = gitturtle_core::strip_bidi_controls(raw)
        .chars()
        .filter(|ch| !ch.is_control() && !matches!(*ch, '\u{2028}' | '\u{2029}'))
        .collect();
    cleaned.trim().chars().take(max_chars).collect()
}

impl GitTurtle {
    /// Updates the native window title (`<repo> — <branch>`, `GitTurtle — Projects`,
    /// or `GitTurtle — Settings`) and proxy-icon document path (`NSWindow.representedFilename`
    /// on macOS) only when either actually changes.
    pub(crate) fn sync_window_chrome_metadata(&mut self, window: &mut Window) {
        let (title, doc_path) = match self.page {
            AppPage::Projects => ("GitTurtle — Projects".to_owned(), None),
            AppPage::Settings => ("GitTurtle — Settings".to_owned(), None),
            AppPage::Repository => {
                if let Some(path) = self.path.clone() {
                    let name = sanitize_single_line_display(&self.project_name(&path), 160);
                    let name = if name.is_empty() {
                        "GitTurtle".to_owned()
                    } else {
                        name
                    };
                    let branch = self
                        .work_status
                        .as_ref()
                        .and_then(|status| status.branch.as_deref())
                        .or_else(|| {
                            self.branches
                                .iter()
                                .find(|b| b.current)
                                .map(|b| b.name.as_str())
                        })
                        .map(|b| sanitize_single_line_display(b, 160))
                        .filter(|b| !b.is_empty());
                    let title = match branch {
                        Some(branch) => format!("{name} — {branch}"),
                        None => name,
                    };
                    (title, Some(path))
                } else {
                    ("GitTurtle".to_owned(), None)
                }
            }
        };
        if self.window_title.as_deref() != Some(title.as_str()) {
            window.set_window_title(&title);
            self.window_title = Some(title);
        }
        if self.window_document_path.as_ref() != Some(&doc_path) {
            window.set_document_path(doc_path.as_deref());
            self.window_document_path = Some(doc_path);
        }
    }

    fn schedule_window_geometry_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        {
            let _ = (window, cx);
        }
        #[cfg(not(test))]
        {
            let wb = window.window_bounds();
            let (bounds, maximized, fullscreen) = match wb {
                WindowBounds::Windowed(b) => (b, false, false),
                WindowBounds::Maximized(b) => (b, true, false),
                WindowBounds::Fullscreen(b) => (b, false, true),
            };
            let display_uuid = window
                .display(cx)
                .and_then(|display| display.uuid().ok())
                .map(|uuid| uuid.to_string());
            let geometry = preferences::WindowGeometry {
                x: f32::from(bounds.origin.x),
                y: f32::from(bounds.origin.y),
                width: f32::from(bounds.size.width),
                height: f32::from(bounds.size.height),
                maximized,
                fullscreen,
                display_uuid,
            };
            let Some(geometry) = geometry.sanitized() else {
                return;
            };
            self.pending_window_geometry = Some(geometry.clone());
            let writer = self.preferences_writer.clone();
            let timer = cx
                .background_executor()
                .timer(std::time::Duration::from_millis(400));
            self._window_geometry_save = Some(cx.spawn(async move |this, cx| {
                timer.await;
                let _ = this.update(cx, |this, _| {
                    if this.pending_window_geometry.as_ref() == Some(&geometry) {
                        this.pending_window_geometry = None;
                    }
                });
                let _ = writer
                    .submit(move || Preferences::save_window_geometry(&geometry))
                    .await;
            }));
        }
    }

    fn flush_window_geometry_non_destructive(&mut self) -> bool {
        #[cfg(test)]
        {
            false
        }
        #[cfg(not(test))]
        {
            self._window_geometry_save = None;
            let Some(geometry) = self.pending_window_geometry.take() else {
                return false;
            };
            let retry_geometry = geometry.clone();
            let mut response = self
                .preferences_writer
                .submit(move || Preferences::save_window_geometry(&geometry));
            let refused_busy = matches!(
                response.try_recv(),
                Ok(Some(Err(ref err))) if err.is::<operations::Busy>()
            );
            drop(response);
            if refused_busy {
                self.pending_window_geometry = Some(retry_geometry);
            }
            true
        }
    }

    /// Passively opens local folder paths dropped onto the window or handed
    /// through macOS Finder / Dock / `gitturtle://open` URLs. Files resolve to
    /// their containing folder; non-existent paths are ignored; no Git writes
    /// are ever triggered.
    pub(crate) fn open_external_paths(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() {
            return;
        }
        for dir in resolve_external_open_dirs(paths) {
            self.open_repository_tab(dir, window, cx);
        }
    }

    pub(crate) fn open_recent_repository_index(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() {
            return;
        }
        let Some(path) = self.hub.read(cx).recent().get(index).cloned() else {
            return;
        };
        self.open_repository_tab(path, window, cx);
    }

    pub(crate) fn clear_recent_repositories(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.operation_busy.is_some() || any_window_operation_busy(cx) {
            return;
        }
        let response = self
            .preferences_writer
            .submit(Preferences::clear_recent_repositories);
        cx.spawn_in(window, async move |_, cx| {
            if let Ok(Ok(updated)) = response.await {
                let _ = cx.update(|_, cx| {
                    broadcast_recent_repositories(updated.recent_repositories, cx);
                });
            }
        })
        .detach();
    }
}

/// Validates and deduplicates external local paths (drops, Finder Open With,
/// `gitturtle://open`) into at most `MAX_TABS` existing absolute directories.
pub(crate) fn resolve_external_open_dirs(paths: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    for raw in paths {
        if dirs.len() >= repository_tabs::MAX_TABS {
            break;
        }
        if !raw.is_absolute() {
            continue;
        }
        let candidate = if raw.is_dir() {
            Some(raw.clone())
        } else if raw.is_file() {
            raw.parent().map(std::path::Path::to_path_buf)
        } else {
            None
        };
        if let Some(dir) = candidate.filter(|d| d.is_absolute() && d.is_dir())
            && !dirs.contains(&dir)
        {
            dirs.push(dir);
        }
    }
    dirs
}

/// Process-wide serialized preference writer so multi-window edits to
/// `preferences.json` and `repository_tabs.json` never race.
struct SharedPreferencesWriter {
    executor: SerialExecutor,
    #[cfg(test)]
    settings_dir_ptr: usize,
}
impl Global for SharedPreferencesWriter {}

pub(crate) fn shared_preferences_writer(cx: &mut App) -> SerialExecutor {
    #[cfg(test)]
    let current_ptr = std::sync::Arc::as_ptr(&preferences::test_settings_directory()) as usize;
    if let Some(existing) = cx.try_global::<SharedPreferencesWriter>() {
        #[cfg(test)]
        if existing.settings_dir_ptr == current_ptr {
            return existing.executor.clone();
        }
        #[cfg(not(test))]
        return existing.executor.clone();
    }
    let writer = SerialExecutor::new("gitturtle-preferences");
    cx.set_global(SharedPreferencesWriter {
        executor: writer.clone(),
        #[cfg(test)]
        settings_dir_ptr: current_ptr,
    });
    writer
}

#[derive(Default)]
struct CachedRecentRepositories {
    paths: Vec<PathBuf>,
    labels: Vec<String>,
}
impl Global for CachedRecentRepositories {}

pub(crate) fn update_cached_recent_repositories(
    paths: Vec<PathBuf>,
    labels: Vec<String>,
    cx: &mut App,
) {
    cx.set_global(CachedRecentRepositories { paths, labels });
}

fn broadcast_recent_repositories(recent: Vec<PathBuf>, cx: &mut App) {
    if recent.is_empty() {
        update_cached_recent_repositories(Vec::new(), Vec::new(), cx);
    }
    let handles: Vec<WeakEntity<GitTurtle>> = cx
        .try_global::<OpenAppWindows>()
        .map(|state| state.0.iter().map(|(_, weak)| weak.clone()).collect())
        .unwrap_or_default();
    for weak in handles {
        let _ = weak.update(cx, |this, cx| {
            this.hub
                .update(cx, |hub, cx| hub.set_recent(recent.clone(), cx));
            cx.notify();
        });
    }
    if cx.windows().is_empty() {
        install_zero_window_menus(cx);
    }
}

fn percent_decode_utf8(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hi = (bytes[i + 1] as char).to_digit(16)?;
            let lo = (bytes[i + 2] as char).to_digit(16)?;
            let byte = ((hi << 4) | lo) as u8;
            if byte == 0 {
                return None;
            }
            out.push(byte);
            i += 3;
        } else {
            if bytes[i] == 0 {
                return None;
            }
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

fn is_clean_absolute_external_path(path: &std::path::Path) -> bool {
    path.is_absolute()
        && path
            .components()
            .all(|component| !matches!(component, std::path::Component::ParentDir))
}

/// Parses an external `file://` URL (Finder "Open With" / Dock folder drop) or
/// `gitturtle://open?path=...` deep link into an absolute local path. Rejects
/// non-local hosts, NUL bytes, relative paths, parent-directory traversal
/// (`..`), unknown query parameters, and any non-open actions so external URLs
/// can only passively open a local directory.
pub(crate) fn parse_external_open_url(raw: &str) -> Option<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 8192 {
        return None;
    }
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let path_part = if let Some(after_localhost) = rest.strip_prefix("localhost/") {
            format!("/{after_localhost}")
        } else if rest.starts_with('/') {
            rest.to_owned()
        } else {
            // Reject remote host file:// URLs.
            return None;
        };
        let without_query = path_part.split(['?', '#']).next().unwrap_or("");
        let decoded = percent_decode_utf8(without_query)?;
        let path = PathBuf::from(decoded);
        return is_clean_absolute_external_path(&path).then_some(path);
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("gitturtle://") {
        let rest = &trimmed["gitturtle://".len()..];
        let (authority_and_path, query) = rest.split_once('?')?;
        let action = authority_and_path.trim_matches('/').to_ascii_lowercase();
        if action != "open" {
            return None;
        }
        let query = query.split('#').next().unwrap_or("");
        let mut found: Option<PathBuf> = None;
        for pair in query.split('&') {
            if pair.is_empty() {
                continue;
            }
            let (key, value) = pair.split_once('=')?;
            if key != "path" || found.is_some() {
                return None;
            }
            let decoded = percent_decode_utf8(value)?;
            let path = PathBuf::from(decoded);
            if !is_clean_absolute_external_path(&path) {
                return None;
            }
            found = Some(path);
        }
        return found;
    }
    None
}

fn resolve_window_options(
    geometry: Option<&preferences::WindowGeometry>,
    cascade_index: usize,
    cx: &App,
) -> WindowOptions {
    let default_size = size(px(1480.), px(980.));
    let (window_bounds, display_id) =
        if let Some(saved) = geometry.and_then(preferences::WindowGeometry::sanitized) {
            let matched_display = saved.display_uuid.as_deref().and_then(|wanted| {
                cx.displays()
                    .into_iter()
                    .find(|d| d.uuid().ok().is_some_and(|u| u.to_string() == wanted))
            });
            let target_display = matched_display.or_else(|| cx.primary_display());
            let visible = target_display
                .as_ref()
                .map(|d| d.visible_bounds())
                .unwrap_or_else(|| Bounds::new(point(px(0.), px(0.)), size(px(1920.), px(1080.))));
            let max_w = f32::from(visible.size.width).max(460.);
            let max_h = f32::from(visible.size.height).max(480.);
            let width = saved.width.clamp(460., max_w);
            let height = saved.height.clamp(480., max_h);
            let min_x = f32::from(visible.origin.x);
            let min_y = f32::from(visible.origin.y);
            let max_x = (min_x + f32::from(visible.size.width) - width).max(min_x);
            let max_y = (min_y + f32::from(visible.size.height) - height).max(min_y);
            let offset = (cascade_index as f32) * 26.;
            let x = (saved.x + offset).clamp(min_x, max_x);
            let y = (saved.y + offset).clamp(min_y, max_y);
            let rect = Bounds::new(point(px(x), px(y)), size(px(width), px(height)));
            let wb = if saved.fullscreen && cascade_index == 0 {
                WindowBounds::Fullscreen(rect)
            } else if saved.maximized && cascade_index == 0 {
                WindowBounds::Maximized(rect)
            } else {
                WindowBounds::Windowed(rect)
            };
            (wb, target_display.map(|d| d.id()))
        } else {
            let mut rect = Bounds::centered(None, default_size, cx);
            if cascade_index > 0 {
                let offset = px((cascade_index as f32) * 26.);
                rect.origin.x += offset;
                rect.origin.y += offset;
            }
            (WindowBounds::Windowed(rect), None)
        };

    #[cfg(target_os = "macos")]
    let titlebar = Some(TitlebarOptions {
        title: Some("GitTurtle".into()),
        appears_transparent: true,
        traffic_light_position: Some(point(px(12.), px(12.))),
    });
    #[cfg(not(target_os = "macos"))]
    let titlebar = Some(TitlebarOptions {
        title: Some("GitTurtle".into()),
        ..Default::default()
    });

    WindowOptions {
        window_bounds: Some(window_bounds),
        titlebar,
        app_owns_titlebar_drag: cfg!(target_os = "macos"),
        display_id,
        window_min_size: Some(size(px(460.), px(480.))),
        tabbing_identifier: cfg!(target_os = "macos").then(|| "com.gitturtle.GitTurtle".into()),
        app_id: Some("com.gitturtle.GitTurtle".into()),
        ..Default::default()
    }
}

type PostOpenHook = Box<dyn FnOnce(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>)>;

struct WindowLaunch {
    initial: Option<PathBuf>,
    preferences: Preferences,
    tab_session: repository_tabs::Session,
    activity: activity::State,
    recovery_drafts: recovery_drafts::State,
    cascade_index: usize,
    post_open: Option<PostOpenHook>,
}

fn open_app_window(launch: WindowLaunch, cx: &mut App) -> anyhow::Result<WindowHandle<Root>> {
    let options = resolve_window_options(
        launch.preferences.window_geometry.as_ref(),
        launch.cascade_index,
        cx,
    );
    let WindowLaunch {
        initial,
        preferences,
        tab_session,
        activity,
        recovery_drafts,
        post_open,
        ..
    } = launch;
    let mut created: Option<Entity<GitTurtle>> = None;
    let handle = cx.open_window(options, |window, cx| {
        let view = cx.new(|cx| {
            GitTurtle::new(
                initial,
                preferences,
                tab_session,
                activity,
                recovery_drafts,
                window,
                cx,
            )
        });
        created = Some(view.clone());
        cx.new(|cx| Root::new(view, window, cx))
    })?;
    // Run any post-open hook AFTER `Root::new` has been installed as the
    // window root, using `AnyWindowHandle::update` so `Root` is not mutably
    // borrowed while dialogs (`About`, `Settings`, sheets, etc.) update `Root`.
    if let (Some(view), Some(after)) = (created, post_open) {
        let _ = gpui::AnyWindowHandle::from(handle).update(cx, |_, window, cx| {
            view.update(cx, |this, cx| after(this, window, cx));
        });
    }
    Ok(handle)
}

fn open_fresh_app_window(
    initial: Option<PathBuf>,
    restore_session: bool,
    post_open: Option<PostOpenHook>,
    cx: &mut App,
) {
    let preferences = Preferences::load_at_launch();
    let tab_session = if restore_session {
        repository_tabs::Session::load()
    } else {
        repository_tabs::Session::default()
    };
    let activity = activity::State::load();
    let recovery_drafts = recovery_drafts::State::load();
    let cascade_index = cx.windows().len();
    let _ = open_app_window(
        WindowLaunch {
            initial,
            preferences,
            tab_session,
            activity,
            recovery_drafts,
            cascade_index,
            post_open,
        },
        cx,
    );
    cx.activate(true);
}

fn install_zero_window_menus(cx: &mut App) {
    let labels = cx
        .try_global::<CachedRecentRepositories>()
        .map(|cached| cached.labels.clone())
        .unwrap_or_default();
    let any_busy = any_window_operation_busy(cx);
    platform_polish::update_dock_menu(&labels, any_busy, cx);
    let updater_snap = updater::AppUpdater::snapshot(cx);
    let mut menu_state = MenuState::default();
    menu_state.can_check_for_updates = !updater_snap.draining_for_restart;
    menu_state.update_ready_on_quit = updater_snap.ready_on_quit.is_some();
    platform_polish::menus(menu_state, StashesItem::Refused, &labels, cx);
}

fn dispatch_or_open_window(
    post_open: impl FnOnce(&mut GitTurtle, &mut Window, &mut Context<GitTurtle>) + 'static,
    cx: &mut App,
) {
    if let Some((handle, entity)) = frontmost_app_window(cx) {
        let _ = handle.update(cx, |_, window, cx| {
            window.activate_window();
            if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                native_accessibility::dismiss_menus_for_overlay(window, cx);
                entity.update(cx, |this, cx| post_open(this, window, cx));
            }
        });
        cx.activate(true);
    } else {
        open_fresh_app_window(None, false, Some(Box::new(post_open)), cx);
    }
}

fn frontmost_app_window(cx: &App) -> Option<(gpui::AnyWindowHandle, Entity<GitTurtle>)> {
    let open = cx.windows();
    let active = cx.active_window();
    let state = cx.try_global::<OpenAppWindows>()?;
    if let Some(active) = active
        && let Some((handle, weak)) = state.0.iter().find(|(h, _)| *h == active)
        && let Some(entity) = weak.upgrade()
    {
        return Some((*handle, entity));
    }
    state.0.iter().rev().find_map(|(handle, weak)| {
        open.contains(handle)
            .then(|| weak.upgrade().map(|entity| (*handle, entity)))
            .flatten()
    })
}

fn bring_all_windows_to_front(cx: &mut App) {
    cx.activate(true);
    for handle in cx.windows() {
        let _ = handle.update(cx, |_, window, _| {
            window.activate_window();
        });
    }
}

pub fn run() {
    // Exactly `--gitturtle-pdf-helper <version> <parent pid>` runs the
    // confined PDF helper and never returns; anything else starts the app.
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    pdf_helper::run_if_requested();
    if let Some(code) = gitturtle_core::run_askpass_if_requested() {
        std::process::exit(code);
    }
    if build_info::handle_cli() {
        return;
    }
    #[cfg(target_os = "linux")]
    if gpui_kit::guess_compositor() == "Headless" {
        eprintln!(
            "GitTurtle needs a Wayland or X11 desktop session. Launch it from your desktop's application menu or a terminal inside that session. No display was selected: WAYLAND_DISPLAY or DISPLAY must identify the session, and headless mode must be unset."
        );
        std::process::exit(1);
    }
    #[cfg(target_os = "linux")]
    if single_instance::try_hand_off_cli_launch() == single_instance::HandOff::HandedOff {
        return;
    }
    let preferences = Preferences::load_at_launch();
    let initial_updater_state = gitturtle_prefs::updater_state::load();
    let system_code_font = preferences.settings.system_code_font;
    let activity = activity::State::load();
    let recovery_drafts = recovery_drafts::State::load();
    let tab_session = repository_tabs::Session::load();
    let initial = std::env::args_os().nth(1).map(PathBuf::from).or_else(|| {
        preferences
            .settings
            .reopen_last
            .then(|| {
                tab_session
                    .tabs
                    .get(tab_session.active)
                    .map(|tab| tab.path.path())
                    .or_else(|| preferences.last_repository())
            })
            .flatten()
    });
    let (url_tx, mut url_rx) = futures::channel::mpsc::unbounded::<Vec<String>>();
    let application = gpui_kit::application()
        .with_assets(Assets)
        .with_quit_mode(app_quit_mode());
    application.on_reopen(|cx| {
        if cx.windows().is_empty() {
            open_fresh_app_window(None, true, None, cx);
        } else {
            bring_all_windows_to_front(cx);
        }
    });
    application.on_open_urls(move |urls| {
        let _ = url_tx.unbounded_send(urls);
    });
    application.run(move |cx| {
        desktop_text::register_bundled_fonts(cx);
        gpui_kit::init(cx);
        #[cfg(target_os = "linux")]
        gpui_kit::base::input::set_text_content_type_hook(|_, content_type| {
            let sensitive = matches!(
                content_type,
                Some("password" | "new-password" | "one-time-code")
            );
            gpui_linux::set_wayland_ime_password(sensitive);
        });
        // The person's Reduce motion, Increase contrast, and desktop accent,
        // before the first resolution, so the first frame already has them.
        native_accessibility::set_display_choices(&preferences.settings, cx);
        native_accessibility::sync_preferences(cx);
        appearance::sync_macos_system_accent(cx);
        let desktop_text = desktop_text::start(system_code_font, cx);
        #[cfg(target_os = "linux")]
        let omarchy = appearance::omarchy::start(
            preferences.settings.theme == appearance::custom::ThemeSelection::Omarchy,
            cx,
        );
        native_accessibility::bind_keys(cx);
        native_accessibility::set_overlay_room(cx);
        image_lifetime::init(cx);
        interactive_rebase::init(cx);
        theme_editor::init(cx);
        system_preview::init(cx);
        updater::AppUpdater::init(initial_updater_state, cx);
        preferences
            .settings
            .effective_theme(cx, &preferences.custom_themes)
            .apply(None, cx);
        let applied_contrast = appearance::more_contrast(cx);
        let applied_appearance = cx.window_appearance();
        shortcuts::bind_keys(cx);
        cx.on_action(|_: &Quit, cx| quit_if_idle(cx));
        cx.on_action(|_: &HideApplication, cx| cx.hide());
        cx.on_action(|_: &HideOtherApplications, cx| cx.hide_other_apps());
        cx.on_action(|_: &ShowAllApplications, cx| cx.unhide_other_apps());
        cx.on_action(|_: &NewWindow, cx| {
            open_fresh_app_window(None, false, None, cx);
        });
        cx.on_action(|_: &BringAllToFront, cx| bring_all_windows_to_front(cx));
        // Zero-window macOS menu fallbacks: when a window is focused, its root
        // handles these first; when 0 windows are open on macOS, they open a
        // window and fulfill the command cleanly.
        cx.on_action(|_: &NewTab, cx| {
            dispatch_or_open_window(
                |this, window, cx| this.choose_repository(&OpenRepository, window, cx),
                cx,
            );
        });
        cx.on_action(|_: &OpenRepository, cx| {
            dispatch_or_open_window(
                |this, window, cx| this.choose_repository(&OpenRepository, window, cx),
                cx,
            );
        });
        cx.on_action(|_: &ShowSettings, cx| {
            dispatch_or_open_window(|this, window, cx| this.show_settings(window, cx), cx);
        });
        cx.on_action(|_: &ShowProjects, cx| {
            dispatch_or_open_window(|this, window, cx| this.show_projects(window, cx), cx);
        });
        cx.on_action(|_: &ShowAbout, cx| {
            dispatch_or_open_window(|this, window, cx| this.about(window, cx), cx);
        });
        cx.on_action(|_: &CheckForUpdates, cx| {
            let snap = updater::AppUpdater::snapshot(cx);
            if snap.uses_sparkle && snap.store_corrupt.is_none() && cx.windows().is_empty() {
                updater::AppUpdater::check_for_updates_manual(cx);
            } else {
                dispatch_or_open_window(|this, window, cx| this.check_for_updates(window, cx), cx);
            }
        });
        cx.on_action(|_: &ShortcutHelp, cx| {
            dispatch_or_open_window(|this, window, cx| this.shortcut_help(window, cx), cx);
        });
        cx.on_action(|_: &ClearRecentRepositories, cx| {
            if any_window_operation_busy(cx) {
                return;
            }
            let writer = shared_preferences_writer(cx);
            let response = writer.submit(Preferences::clear_recent_repositories);
            cx.spawn(async move |cx| {
                if let Ok(Ok(updated)) = response.await {
                    cx.update(|cx| {
                        broadcast_recent_repositories(updated.recent_repositories, cx);
                    });
                }
            })
            .detach();
        });
        let register_recent = |index: usize, cx: &mut App| {
            let open_index = move |cx: &mut App| {
                let path = cx
                    .try_global::<CachedRecentRepositories>()
                    .and_then(|cached| cached.paths.get(index).cloned());
                if let Some(path) = path {
                    if let Some((handle, entity)) = frontmost_app_window(cx) {
                        let _ = handle.update(cx, |_, window, cx| {
                            window.activate_window();
                            if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                                native_accessibility::dismiss_menus_for_overlay(window, cx);
                                entity.update(cx, |this, cx| {
                                    if this.operation_busy.is_none() {
                                        this.open_repository_tab(path, window, cx);
                                    }
                                });
                            }
                        });
                        cx.activate(true);
                    } else {
                        open_fresh_app_window(Some(path), false, None, cx);
                    }
                }
            };
            match index {
                0 => {
                    cx.on_action(move |_: &OpenRecentRepository0, cx| open_index(cx));
                }
                1 => {
                    cx.on_action(move |_: &OpenRecentRepository1, cx| open_index(cx));
                }
                2 => {
                    cx.on_action(move |_: &OpenRecentRepository2, cx| open_index(cx));
                }
                3 => {
                    cx.on_action(move |_: &OpenRecentRepository3, cx| open_index(cx));
                }
                4 => {
                    cx.on_action(move |_: &OpenRecentRepository4, cx| open_index(cx));
                }
                5 => {
                    cx.on_action(move |_: &OpenRecentRepository5, cx| open_index(cx));
                }
                6 => {
                    cx.on_action(move |_: &OpenRecentRepository6, cx| open_index(cx));
                }
                7 => {
                    cx.on_action(move |_: &OpenRecentRepository7, cx| open_index(cx));
                }
                8 => {
                    cx.on_action(move |_: &OpenRecentRepository8, cx| open_index(cx));
                }
                9 => {
                    cx.on_action(move |_: &OpenRecentRepository9, cx| open_index(cx));
                }
                _ => {}
            }
        };
        for index in 0..10 {
            register_recent(index, cx);
        }
        let initial_recent_labels = platform_polish::recent_menu_labels(
            &preferences.recent_repositories,
            &preferences.project_names,
        );
        update_cached_recent_repositories(
            preferences.recent_repositories.clone(),
            initial_recent_labels.clone(),
            cx,
        );
        platform_polish::update_dock_menu(&initial_recent_labels, false, cx);
        let initial_updater = updater::AppUpdater::snapshot(cx);
        let mut initial_menu_state = MenuState::default();
        initial_menu_state.can_check_for_updates = !initial_updater.draining_for_restart;
        initial_menu_state.update_ready_on_quit = initial_updater.ready_on_quit.is_some();
        platform_polish::menus(
            initial_menu_state,
            StashesItem::Refused,
            &initial_recent_labels,
            cx,
        );
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                #[cfg(not(target_os = "macos"))]
                updater::AppUpdater::begin_graceful_quit(cx);
                #[cfg(target_os = "macos")]
                install_zero_window_menus(cx);
            }
        })
        .detach();
        cx.activate(true);
        #[cfg(target_os = "linux")]
        let ipc_channel = start_single_instance_listener(cx);
        cx.spawn(async move |cx| {
            #[cfg(target_os = "linux")]
            {
                // Run initial desktop text, Omarchy palette, and portal appearance
                // waits concurrently within a shared 250 ms budget so dark desktops
                // never flash Light on Frame 1 without stacking latency.
                let portal_wait = gpui_linux::wait_initial_portal_appearance(
                    std::time::Duration::from_millis(250),
                );
                let _ = futures::join!(
                    desktop_text::ready(desktop_text, cx),
                    appearance::omarchy::ready(omarchy, cx),
                    portal_wait,
                );
            }
            #[cfg(not(target_os = "linux"))]
            desktop_text::ready(desktop_text, cx).await;
            // Re-apply theme if More contrast, Linux desktop color-scheme, or
            // portal accent arrived during the bounded startup wait.
            let opened = cx.update(|cx| {
                let accent_changed = appearance::sync_macos_system_accent(cx);
                if appearance::more_contrast(cx) != applied_contrast
                    || cx.window_appearance() != applied_appearance
                    || (accent_changed && preferences.settings.system_accent)
                {
                    preferences
                        .settings
                        .effective_theme(cx, &preferences.custom_themes)
                        .apply(None, cx);
                }
                open_app_window(
                    WindowLaunch {
                        initial,
                        preferences,
                        tab_session,
                        activity,
                        recovery_drafts,
                        cascade_index: 0,
                        post_open: None,
                    },
                    cx,
                )
            });
            #[cfg(target_os = "linux")]
            if let Err(error) = opened {
                eprintln!(
                    "Could not open the GitTurtle window: {error:#}\nCheck that this process can access your Wayland or X11 session and that a working Vulkan or OpenGL driver (Mesa / vulkan-icd-loader) is installed. On virtual machines or older GPUs without Vulkan, try launching with WGPU_BACKEND=gl. See docs/linux.md for startup troubleshooting."
                );
                std::process::exit(1);
            }
            #[cfg(not(target_os = "linux"))]
            opened.expect("open GitTurtle window");
            cx.update(updater::AppUpdater::record_clean_startup_after_settle);

            #[cfg(target_os = "linux")]
            if let Some((guard, ipc_rx)) = ipc_channel {
                spawn_single_instance_consumer(guard, ipc_rx, cx);
            }

            // Drain any Finder "Open With", Dock drop, or `gitturtle://open`
            // URLs queued during cold launch or arriving while the app runs.
            use futures::StreamExt as _;
            while let Some(urls) = url_rx.next().await {
                let parsed: Vec<PathBuf> = urls
                    .iter()
                    .take(repository_tabs::MAX_TABS * 4)
                    .filter_map(|url| parse_external_open_url(url))
                    .collect();
                let dirs = resolve_external_open_dirs(&parsed);
                if dirs.is_empty() {
                    continue;
                }
                cx.update(|cx| {
                    if let Some((handle, entity)) = frontmost_app_window(cx) {
                        let _ = handle.update(cx, |_, window, cx| {
                            window.activate_window();
                            if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                                entity.update(cx, |this, cx| {
                                    this.open_external_paths(&dirs, window, cx);
                                });
                            }
                        });
                        cx.activate(true);
                    } else {
                        open_fresh_app_window(
                            None,
                            false,
                            Some(Box::new(
                                move |this: &mut GitTurtle,
                                      window: &mut Window,
                                      cx: &mut Context<GitTurtle>| {
                                    this.open_external_paths(&dirs, window, cx);
                                },
                            )),
                            cx,
                        );
                    }
                });
            }
        })
        .detach();
    });
}

#[derive(Default)]
struct OpenAppWindows(Vec<(gpui::AnyWindowHandle, WeakEntity<GitTurtle>)>);

impl gpui::Global for OpenAppWindows {}

pub(crate) fn register_app_window(window: &Window, entity: &Entity<GitTurtle>, cx: &mut App) {
    if !cx.has_global::<OpenAppWindows>() {
        cx.set_global(OpenAppWindows::default());
    }
    let handle = window.window_handle();
    let weak = entity.downgrade();
    let open = cx.windows();
    cx.update_global::<OpenAppWindows, _>(|state, _| {
        state
            .0
            .retain(|(existing, entry)| open.contains(existing) && entry.upgrade().is_some());
        if !state
            .0
            .iter()
            .any(|(existing, entry)| *existing == handle || entry.entity_id() == weak.entity_id())
        {
            state.0.push((handle, weak));
        }
    });
}

pub(crate) fn any_window_operation_busy(cx: &App) -> bool {
    any_window_operation_busy_excluding(None, cx)
}

pub(crate) fn any_window_operation_busy_excluding(
    except: Option<gpui::AnyWindowHandle>,
    cx: &App,
) -> bool {
    let open = cx.windows();
    cx.try_global::<OpenAppWindows>().is_some_and(|state| {
        state.0.iter().any(|(handle, entry)| {
            except != Some(*handle)
                && open.contains(handle)
                && entry
                    .upgrade()
                    .is_some_and(|app| app.read(cx).operation_busy.is_some())
        })
    })
}

#[cfg(target_os = "linux")]
type SingleInstanceGuardHolder =
    std::sync::Arc<std::sync::Mutex<Option<single_instance::ListenerGuard>>>;

#[cfg(target_os = "linux")]
static SINGLE_INSTANCE_LISTENER: std::sync::Mutex<Option<SingleInstanceGuardHolder>> =
    std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
static SINGLE_INSTANCE_REJECT_FLAG: std::sync::Mutex<
    Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
> = std::sync::Mutex::new(None);

#[cfg(target_os = "linux")]
static SINGLE_INSTANCE_WAS_ACTIVE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Tells the active Linux single-instance IPC listener to reject incoming CLI
/// handoffs with `NO\n` (so secondary launches proceed independently instead of
/// receiving `OK\n` and being silently dropped while this instance is draining
/// or swapping an update).
#[cfg(target_os = "linux")]
pub(crate) fn set_single_instance_rejecting(reject: bool) {
    if let Some(flag) = SINGLE_INSTANCE_REJECT_FLAG
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .as_ref()
    {
        flag.store(reject, std::sync::atomic::Ordering::Release);
    }
}

/// Shut down and unlink the Linux single-instance IPC socket before spawning a
/// relaunched binary after self-update so the new instance does not hand off to
/// this exiting process and quit silently.
///
/// If relaunch subsequently fails and rolls back, call
/// [`restore_single_instance_listener`] on the UI thread so the surviving
/// process resumes handling CLI handoffs.
pub(crate) fn shutdown_single_instance_listener() {
    #[cfg(target_os = "linux")]
    {
        let _ = SINGLE_INSTANCE_REJECT_FLAG
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        let holder = SINGLE_INSTANCE_LISTENER
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(holder) = holder
            && let Some(mut listener) = holder.lock().unwrap_or_else(|e| e.into_inner()).take()
        {
            listener.shutdown();
        }
    }
}

/// Starts and registers the Linux single-instance IPC socket listener and its
/// `on_app_quit` shutdown hook, returning `(guard, ipc_rx)` for the consumer task.
#[cfg(target_os = "linux")]
fn start_single_instance_listener(
    cx: &mut App,
) -> Option<(
    SingleInstanceGuardHolder,
    futures::channel::mpsc::Receiver<single_instance::Activation>,
)> {
    let (ipc_tx, ipc_rx) = futures::channel::mpsc::channel::<single_instance::Activation>(16);
    single_instance::listen(ipc_tx).map(|guard| {
        SINGLE_INSTANCE_WAS_ACTIVE.store(true, std::sync::atomic::Ordering::Release);
        let reject_flag = guard.reject_flag();
        let guard = std::sync::Arc::new(std::sync::Mutex::new(Some(guard)));
        *SINGLE_INSTANCE_REJECT_FLAG
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(reject_flag);
        *SINGLE_INSTANCE_LISTENER
            .lock()
            .unwrap_or_else(|e| e.into_inner()) = Some(std::sync::Arc::clone(&guard));
        let quit_guard = std::sync::Arc::clone(&guard);
        cx.on_app_quit(move |_| {
            if let Ok(mut slot) = quit_guard.lock()
                && let Some(mut listener) = slot.take()
            {
                listener.shutdown();
            }
            async {}
        })
        .detach();
        (guard, ipc_rx)
    })
}

/// Spawns the app-lifetime task consuming single-instance IPC activations.
#[cfg(target_os = "linux")]
fn spawn_single_instance_consumer(
    guard: SingleInstanceGuardHolder,
    mut ipc_rx: futures::channel::mpsc::Receiver<single_instance::Activation>,
    cx: &mut AsyncApp,
) {
    cx.spawn(async move |cx| {
        use futures::StreamExt as _;
        let _keep_alive = guard;
        while let Some(activation) = ipc_rx.next().await {
            let dirs = resolve_external_open_dirs(&activation.paths);
            let token = activation.activation_token;
            cx.update(|cx| {
                if updater::AppUpdater::is_shutting_down(cx) {
                    return;
                }
                if let Some(token) = token {
                    let _ = gpui_linux::activate_wayland_window_with_token(token);
                }
                if let Some((handle, entity)) = frontmost_app_window(cx) {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.activate_window();
                        if !dirs.is_empty()
                            && !window.has_active_dialog(cx)
                            && !window.has_active_sheet(cx)
                        {
                            entity.update(cx, |this, cx| {
                                this.open_external_paths(&dirs, window, cx);
                            });
                        }
                    });
                    cx.activate(true);
                } else {
                    let post_open: Option<PostOpenHook> = (!dirs.is_empty()).then(|| {
                        Box::new(
                            move |this: &mut GitTurtle,
                                  window: &mut Window,
                                  cx: &mut Context<GitTurtle>| {
                                this.open_external_paths(&dirs, window, cx);
                            },
                        ) as PostOpenHook
                    });
                    open_fresh_app_window(None, false, post_open, cx);
                }
            });
        }
    })
    .detach();
}

/// Re-binds the Linux single-instance IPC listener on the UI thread after a
/// failed update relaunch + rollback if a listener had been active prior to
/// [`shutdown_single_instance_listener`]. No-op if the listener is still active
/// (for example when `apply()` failed before shutdown) or was never enabled.
#[cfg(target_os = "linux")]
pub(crate) fn restore_single_instance_listener(cx: &mut App) {
    if !SINGLE_INSTANCE_WAS_ACTIVE.load(std::sync::atomic::Ordering::Acquire) {
        return;
    }
    let already_active = SINGLE_INSTANCE_LISTENER
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_some();
    if already_active {
        return;
    }

    if let Some((guard, ipc_rx)) = start_single_instance_listener(cx) {
        cx.spawn(async move |cx| {
            spawn_single_instance_consumer(guard, ipc_rx, cx);
        })
        .detach();
    }
}

/// Stop and reap all active confined helper processes (`pdf_helper`,
/// `image_helper`, `mesh_helper`) on Linux x86-64/AArch64.
pub(crate) fn stop_confined_helpers_within(timeout: std::time::Duration) -> bool {
    #[cfg(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ))]
    {
        pdf_helper::stop_all_helpers_within(timeout)
    }
    #[cfg(not(all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    )))]
    {
        let _ = timeout;
        true
    }
}

/// Non-destructively flushes every open window's debounced and retry-queued
/// persistence savers (tab sessions, commit drafts, recovery drafts, activity,
/// window geometry, settings, recent projects, and open/warm GitHub PR/review/
/// reply drafts) without setting destructive `closing`/`closed` flags.
///
/// Returns `true` if any saver still has buffered or in-flight work.
pub(crate) fn flush_all_drafts_non_destructive(cx: &mut App) -> bool {
    let open = cx.windows();
    let windows: Vec<Entity<GitTurtle>> = cx
        .try_global::<OpenAppWindows>()
        .map(|state| {
            state
                .0
                .iter()
                .filter(|(handle, _)| open.contains(handle))
                .filter_map(|(_, weak)| weak.upgrade())
                .collect()
        })
        .unwrap_or_default();
    let mut any_pending = false;
    for app in windows {
        app.update(cx, |this, cx| {
            this.flush_session_non_destructive(cx);
            let _ = this
                .draft_saver
                .flush_non_destructive(&this.preferences_writer);
            let _ = this
                .recovery_drafts
                .flush_non_destructive(&this.preferences_writer);
            this.flush_activity_non_destructive();
            let geometry_flushed = this.flush_window_geometry_non_destructive();
            this.flush_preferences_non_destructive();
            this.flush_recent_projects_non_destructive();
            if geometry_flushed
                || this.has_pending_session_save()
                || this.draft_saver.is_pending()
                || this.draft_saver.retry.is_some()
                || this.recovery_drafts.is_save_pending()
                || this.has_pending_activity_save()
                || this.has_pending_preferences_save()
                || this.has_pending_recent_project_save()
            {
                any_pending = true;
            }
        });
    }
    if github_view::flush_all_github_drafts_non_destructive(cx) {
        any_pending = true;
    }
    any_pending
}

/// Refresh every open window (and its cached Settings view) when process-wide
/// updater state changes. Deferred onto GPUI's effect queue so updater methods
/// invoked synchronously from inside a `GitTurtle` listener never re-entrantly
/// borrow the currently updated entity.
pub(crate) fn notify_all_app_windows(cx: &mut App) {
    cx.defer(|cx| {
        let open = cx.windows();
        let windows: Vec<Entity<GitTurtle>> = cx
            .try_global::<OpenAppWindows>()
            .map(|state| {
                state
                    .0
                    .iter()
                    .filter(|(handle, _)| open.contains(handle))
                    .filter_map(|(_, weak)| weak.upgrade())
                    .collect()
            })
            .unwrap_or_default();
        for app in windows {
            app.update(cx, |this, cx| {
                this.notify_settings_page(cx);
                cx.notify();
            });
        }
        #[cfg(target_os = "macos")]
        if open.is_empty() {
            install_zero_window_menus(cx);
        }
    });
}

/// Explicit quit mode keeps Linux last-window close under
/// [`updater::AppUpdater::begin_graceful_quit`] so active Git writes, pending
/// drafts, confined preview helpers, and opted-in install-on-quit swaps finish
/// before GPUI stops the event loop (under `QuitMode::Default`, GPUI calls
/// `cx.quit()` synchronously right after `on_window_closed` returns on Linux).
pub(crate) const fn app_quit_mode() -> gpui::QuitMode {
    gpui::QuitMode::Explicit
}

pub(crate) fn quit_if_idle(cx: &mut App) {
    if !any_window_operation_busy(cx) {
        updater::AppUpdater::begin_graceful_quit(cx);
    }
}

/// Opt-in `gitturtle.*_frame_ms` interaction traces; see
/// `docs/benchmarks/metrics.md` for each metric's boundary.
fn trace_enabled() -> bool {
    std::env::var_os("GITTURTLE_TRACE").is_some()
}

/// The font that text beside `probe` in `container` is shaped with
/// (`window.text_style().font()`, as the kit's text elements read it) while
/// the code family is "Desktop Mono".
#[cfg(test)]
fn shaped_code_font(
    cx: &mut TestAppContext,
    container: impl Fn(AnyElement, &App) -> AnyElement + 'static,
) -> Font {
    use std::{cell::RefCell, rc::Rc};

    struct Probe<F>(F, Rc<RefCell<Option<Font>>>);
    impl<F: Fn(AnyElement, &App) -> AnyElement + 'static> Render for Probe<F> {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let seen = self.1.clone();
            let probe = canvas(
                move |_, window, _| *seen.borrow_mut() = Some(window.text_style().font()),
                |_, _, _, _| {},
            )
            .w(px(1.))
            .h(px(1.));
            (self.0)(probe.into_any_element(), cx)
        }
    }
    cx.update(|cx| {
        gpui_kit::init(cx);
        gpui_kit::component::Theme::global_mut(cx).mono_font_family = "Desktop Mono".into();
    });
    let seen = Rc::new(RefCell::new(None));
    let probe = Probe(container, seen.clone());
    let (_, cx) = cx.add_window_view(move |_, _| probe);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    seen.borrow().clone().expect("the probe painted")
}

#[cfg(test)]
mod late_preview_tests {
    use super::*;
    use core::prelude::v1::test;

    /// The bookmark a session file keeps for `file` of `commit` shown in
    /// Compare, as that file holds it.
    fn compared(commit: &Commit, file: &FileChange) -> repository_tabs::Bookmark {
        let text = |path: &Option<PathBuf>| {
            path.as_deref()
                .and_then(std::path::Path::to_str)
                .map(str::to_owned)
        };
        serde_json::from_value(serde_json::json!({
            "selected_oid": commit.oid,
            "comparison": {
                "old_path": text(&file.old_path),
                "new_path": text(&file.new_path),
                "old_oid": file.old_oid,
                "new_oid": file.new_oid,
                "old_mode": file.old_mode,
                "new_mode": file.new_mode,
                "status": file.status.letter(),
            },
            "origins": [commit.parents.first(), commit.oid],
            "selected_file": text(&file.new_path),
            "compare": true,
        }))
        .expect("a saved comparison")
    }

    /// Back cancels the preview read of a comparison restored with its
    /// tab, as it does the comparison's own: the read leaves the reader's
    /// queue unrun, nothing is left loading, History keeps the status line
    /// Back left, no comparison is kept and the document bookmark that
    /// waited for the reply goes with it. The read once ran on after Back,
    /// a PDF side's helper to its 10 s deadline, and its reply, dropped
    /// since, once wrote "1 changed file · content read N ms" over
    /// History's status line and kept the comparison nothing showed. Not
    /// left, the same restore shows its comparison.
    #[gpui::test]
    async fn back_cancels_a_restored_comparisons_read(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let (bookmark, status) = app.read_with(cx, |app, _| {
            let commit = &app.commits[app.selected_commit.expect("a selected commit")];
            (compared(commit, &app.files[0]), app.status.clone())
        });
        // The reader takes nothing until released, so the restored read is
        // still queued when Back comes. Quiet reads are held for the whole
        // test: Back, which leaves nothing loading, rightly takes up a change
        // the fixture's watcher left pending, and a quiet read's submission
        // replaces whatever waits in the reader's queue and cancels what
        // runs, so it would drop the restored read whether Back cancelled it
        // or not, and land on History's status line. The reader is idle
        // first: it marks its last read done only after sending the reply
        // the fixture's window awaited, so held at once it could still count
        // that read as running.
        let held = app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.automatic.hold_quiet_reads(true);
                app.repository_tabs.restoring = Some(bookmark.clone());
                app.restore_tab_selection(window, cx);
                assert!(app.mode == WorkspaceMode::Compare);
                assert_eq!(app.loading, Some(RESTORED_PREVIEW_LABEL));
                let submitted = app.worker.submissions();
                app.back_to_history(window, cx);
                assert_eq!(app.loading, None, "Back cancels the restored read");
                assert!(app.task.is_none(), "nothing waits for its reply");
                assert_eq!(
                    app.worker.submissions(),
                    submitted,
                    "Back submits no preview read, the restored one or another"
                );
            })
        });
        // No preview read is queued or running: the restored read was
        // dropped unrun. Left queued, it fails this wait at once.
        app.read_with(cx, |app, _| {
            app.worker.wait_idle_within(std::time::Duration::ZERO);
        });
        drop(held);
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert!(app.mode == WorkspaceMode::History);
            assert_eq!(app.loading, None);
            assert_eq!(app.status, status, "History's status line is Back's");
            assert!(app.content.is_none(), "no comparison is kept");
            assert!(app.images.iter().all(Option::is_none));
            assert!(app.repository_tabs.document_restore.is_none());
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.repository_tabs.restoring = Some(bookmark);
                app.restore_tab_selection(window, cx);
            })
        });
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert!(app.mode == WorkspaceMode::Compare);
            assert!(app.content.is_some(), "the restored comparison shows");
            assert!(app.status.contains("content read"), "{}", app.status);
            assert!(app.repository_tabs.document_restore.is_none());
        });
    }

    /// Back abandons a preview read whatever label it shows: a text
    /// review's preparation of the comparison shown, and Quick Open's read
    /// of a tracked file. Each read leaves the reader's queue unrun as Back
    /// returns, nothing is left loading, and once the reader is released no
    /// late reply reopens Compare or keeps a comparison. Back once cancelled
    /// only the comparison's own labels, so a review's preparation ran on
    /// to its end after Back, and so would a decode started under any other.
    /// The text review's label tests that fix. The tracked file's passed
    /// without it, since Back closes the inspection Quick Open opened, whose
    /// close already cancels its read (`close_revision_inspection`): it
    /// guards that label against a regression. A read the reader has
    /// already taken stops as the worker's contract has it
    /// (`worker::tests::explicit_cancel_invalidates_active_and_pending_without_replacement`,
    /// `worker::tests::replacement_and_explicit_cancel_signal_an_active_core_history_token`).
    #[gpui::test]
    async fn back_cancels_a_preview_read_under_any_label(cx: &mut TestAppContext) {
        use gitturtle_core::{HistoryCancellation, PathScope};
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        // The fixture's history is imported: its file is checked out for a
        // tracked source of its own.
        let path = app.read_with(cx, |app, _| app.path.clone().expect("a repository"));
        crate::tags::tests::git(&path, &["reset", "--quiet", "--hard"]);
        for label in ["Preparing text review…", "Reading tracked file…"] {
            if label == "Preparing text review…" {
                cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
                crate::views::tests::settle(&app, cx).await;
                app.read_with(cx, |app, _| {
                    assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
                });
            }
            // Quiet reads are held: one submitted replaces what waits in
            // the reader's queue, whether Back cancelled it or not.
            let held = app.read_with(cx, |app, _| {
                app.worker.wait_idle();
                app.worker.hold()
            });
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.automatic.hold_quiet_reads(true);
                    if label == "Preparing text review…" {
                        let options = text_review::Options {
                            hide_whitespace: true,
                            ..Default::default()
                        };
                        app.set_text_review(options, window, cx);
                    } else {
                        let repo = app.repository.clone().expect("a repository");
                        let paths = repo
                            .search_tracked_paths(
                                &PathScope::Worktree,
                                "notes",
                                &HistoryCancellation::default(),
                            )
                            .expect("tracked paths");
                        let entry = paths.entries.first().expect("the file").clone();
                        app.show_tracked_file(paths.scope, entry, window, cx);
                    }
                    assert!(app.mode == WorkspaceMode::Compare, "{label}");
                    assert_eq!(app.loading, Some(label));
                    app.back_to_history(window, cx);
                    assert_eq!(app.loading, None, "{label}: Back cancels the read");
                    assert!(app.task.is_none(), "{label}: nothing waits for its reply");
                })
            });
            // Left queued, the read fails this wait at once.
            app.read_with(cx, |app, _| {
                app.worker.wait_idle_within(std::time::Duration::ZERO);
            });
            drop(held);
            crate::views::tests::settle(&app, cx).await;
            app.read_with(cx, |app, _| {
                assert!(
                    app.mode == WorkspaceMode::History,
                    "{label}: Compare stays closed"
                );
                assert_eq!(app.loading, None, "{label}");
                assert!(app.content.is_none(), "{label}: no comparison is kept");
            });
            cx.update(|_, cx| app.update(cx, |app, _| app.automatic.hold_quiet_reads(false)));
        }
    }

    /// Choosing the file whose preview is still being read keeps that read:
    /// the same file of the same revision pair reads nothing new, so a
    /// second click on its row, or Enter on it, adds no preview read and the
    /// read under way lands. A changed target is read in its place: another
    /// file chosen while one is read, and the first chosen back while the
    /// other is read, are two reads, and so is the same file chosen against
    /// another revision pair while it is read: the first read is cancelled
    /// and one against that pair starts. A choice made again once restarted
    /// the read, a slow image's decode from its start.
    #[gpui::test]
    async fn choosing_a_file_still_read_keeps_its_read(cx: &mut TestAppContext) {
        // The newest commit adds notes.txt again as the oldest added it, the
        // same blob: the same changed file in two revision pairs.
        let (_fixture, app, cx) = crate::views::tests::history_window_from(
            cx,
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 13\nfixture notes\nM 100644 inline notes.txt\ndata 6\nnotes\nM 100644 inline other.txt\ndata 6\nother\n\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000100 +0000\ndata 12\nremove notes\nD notes.txt\n\ncommit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000200 +0000\ndata 13\nrestore notes\nM 100644 inline notes.txt\ndata 6\nnotes\nM 100644 inline other.txt\ndata 8\nother 2\n\ndone\n",
        )
        .await;
        let index = |app: &GitTurtle, name: &str| {
            app.files
                .iter()
                .position(|file| file.path() == std::path::Path::new(name))
                .expect("the commit changes it")
        };
        // The oldest commit's changed files, as choosing it reads them, and
        // the newest selected again.
        let oldest = app.read_with(cx, |app, _| {
            app.commits
                .iter()
                .position(|commit| commit.subject == "fixture notes")
                .expect("the oldest commit")
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(oldest, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        let oldest_files = app.read_with(cx, |app, _| app.files.clone());
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_commit(0, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(app.commits[0].subject, "restore notes", "the newest commit");
            assert_eq!(app.selected_commit, Some(0));
        });
        let shown = |app: &GitTurtle| match app.content.as_deref() {
            Some(Content::Text { new, .. }) => Some(new.clone()),
            _ => None,
        };
        // Held, the reader leaves each read queued. Quiet reads are held
        // too: only the reads the choices ask for are counted.
        let hold = |cx: &mut VisualTestContext| {
            app.read_with(cx, |app, _| {
                app.worker.wait_idle();
                app.worker.hold()
            })
        };
        let held = hold(cx);
        let reads = cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.automatic.hold_quiet_reads(true);
                let notes = index(app, "notes.txt");
                let reads = app.worker.previews();
                app.select_file(notes, window, cx);
                assert!(app.mode == WorkspaceMode::Compare);
                assert_eq!(app.loading, Some(PREVIEW_LABEL));
                let generation = app.generation;
                app.select_file(notes, window, cx);
                assert_eq!(app.generation, generation, "the read under way goes on");
                assert_eq!(app.loading, Some(PREVIEW_LABEL));
                assert_eq!(
                    app.worker.previews(),
                    reads + 1,
                    "chosen again while it is read, it reads nothing new"
                );
                reads
            })
        });
        drop(held);
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(
                shown(app).as_deref(),
                Some("notes\n"),
                "the kept read lands"
            );
            assert_eq!(app.worker.previews(), reads + 1, "one read");
        });
        let held = hold(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let (notes, other) = (index(app, "notes.txt"), index(app, "other.txt"));
                app.select_file(other, window, cx);
                assert_eq!(app.loading, Some(PREVIEW_LABEL));
                app.select_file(notes, window, cx);
                assert_eq!(
                    app.worker.previews(),
                    reads + 3,
                    "each changed target is read: two reads"
                );
            })
        });
        drop(held);
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(
                shown(app).as_deref(),
                Some("notes\n"),
                "the file chosen last shows"
            );
            assert_eq!(app.selected_file, Some(index(app, "notes.txt")));
        });
        // While the newest commit's notes.txt is read, the window comes to
        // compare the oldest commit, whose changed files list the same
        // notes.txt, and that file is chosen: the read under way is for the
        // newest commit's pair, so it is cancelled and the oldest's starts.
        let held = hold(cx);
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                let notes = index(app, "notes.txt");
                let file = app.files[notes].clone();
                app.clear_preview();
                app.select_file(notes, window, cx);
                assert_eq!(app.worker.previews(), reads + 4, "the newest's read");
                let (generation, newest) = (app.generation, app.preview_origins());
                app.selected_commit = Some(oldest);
                app.files = oldest_files.clone();
                app.refresh_file_filter(window, cx);
                let notes = index(app, "notes.txt");
                assert!(app.files[notes] == file, "the same changed file");
                assert!(app.preview_origins() != newest, "another revision pair");
                app.select_file(notes, window, cx);
                assert_ne!(app.generation, generation, "the first read is cancelled");
                assert_eq!(app.loading, Some(PREVIEW_LABEL));
                assert_eq!(app.worker.previews(), reads + 5, "and another starts");
                assert!(
                    app.preview_in_flight()
                        .and_then(|read| read.target.as_ref())
                        .is_some_and(|target| target.origins == app.preview_origins()),
                    "against the oldest commit's pair"
                );
            })
        });
        drop(held);
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert_eq!(app.loading, None);
            assert_eq!(shown(app).as_deref(), Some("notes\n"), "its read lands");
            assert_eq!(app.worker.previews(), reads + 5);
        });
    }

    /// A comparison restored with its tab whose reply lands while Settings
    /// or Projects is shown restores its documents, its zoom among them, as
    /// the window returns to it and builds its editor, as one that lands on
    /// the repository page does then. One still being read as the window
    /// returns keeps its bookmark for its reply, and so does one whose read
    /// ended without a reply, which shows nothing to restore. The reply kept its
    /// comparison but never its documents' places: the bookmark stayed
    /// unused until some later preview took it.
    #[gpui::test]
    async fn a_restored_comparison_landing_under_another_page_restores_on_return(
        cx: &mut TestAppContext,
    ) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        let mut bookmark = app.read_with(cx, |app, _| {
            let commit = &app.commits[app.selected_commit.expect("a selected commit")];
            compared(commit, &app.files[0])
        });
        bookmark.zoom = 2.5;
        for page in [AppPage::Settings, AppPage::Projects] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    app.clear_preview();
                    app.zoom = 1.;
                    app.repository_tabs.restoring = Some(bookmark.clone());
                    app.restore_tab_selection(window, cx);
                    match page {
                        AppPage::Settings => app.show_settings(window, cx),
                        _ => app.show_projects(window, cx),
                    }
                    assert!(app.page == page);
                })
            });
            crate::views::tests::settle(&app, cx).await;
            app.read_with(cx, |app, _| {
                assert!(app.content.is_some(), "the reply landed under {page:?}");
            });
            cx.update(|window, cx| app.update(cx, |app, cx| app.return_from_page(window, cx)));
            crate::views::tests::settle(&app, cx).await;
            app.read_with(cx, |app, _| {
                assert!(app.page == AppPage::Repository && app.mode == WorkspaceMode::Compare);
                assert_eq!(
                    app.zoom, 2.5,
                    "the documents are restored on the return from {page:?}"
                );
                assert!(app.repository_tabs.document_restore.is_none());
            });
        }
        // Returned to before the reply, the bookmark waits for it.
        let held = app.read_with(cx, |app, _| app.worker.hold());
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.clear_preview();
                app.zoom = 1.;
                app.repository_tabs.restoring = Some(bookmark.clone());
                app.restore_tab_selection(window, cx);
                app.show_settings(window, cx);
                app.return_from_page(window, cx);
                assert_eq!(app.loading, Some(RESTORED_PREVIEW_LABEL));
                assert!(
                    app.repository_tabs.document_restore.is_some(),
                    "the bookmark waits for its reply"
                );
            })
        });
        drop(held);
        crate::views::tests::settle(&app, cx).await;
        app.read_with(cx, |app, _| {
            assert!(app.content.is_some());
            assert_eq!(app.zoom, 2.5, "the reply restores the documents");
            assert!(app.repository_tabs.document_restore.is_none());
        });
        // A restored read that ended without a reply, dropped as a newer
        // submission drops it, shows nothing to restore the places onto:
        // a return from Settings neither applies them to nothing nor drops
        // them.
        let held = app.read_with(cx, |app, _| {
            app.worker.wait_idle();
            app.worker.hold()
        });
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.clear_preview();
                app.zoom = 1.;
                app.repository_tabs.restoring = Some(bookmark.clone());
                app.restore_tab_selection(window, cx);
                assert_eq!(app.loading, Some(RESTORED_PREVIEW_LABEL));
                app.worker.cancel();
            })
        });
        drop(held);
        cx.executor().run_until_parked();
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                assert_eq!(app.loading, None, "the read ended");
                assert!(app.content.is_none(), "with no reply");
                app.show_settings(window, cx);
                app.return_from_page(window, cx);
                assert!(app.mode == WorkspaceMode::Compare);
                assert_eq!(app.zoom, 1., "nothing takes the places");
                assert!(
                    app.repository_tabs
                        .document_restore
                        .as_ref()
                        .is_some_and(|saved| saved.zoom == 2.5),
                    "the places are kept"
                );
            })
        });
    }

    /// Saved places restore only the comparison they were saved with:
    /// places waiting in the window while another comparison shows are
    /// dropped as the window returns to it from Settings or Projects, and
    /// its zoom stays as it was. Restored on any return with nothing
    /// loading, another tab's places reached the comparison shown.
    #[gpui::test]
    async fn saved_places_restore_only_their_own_comparison(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        crate::views::tests::settle(&app, cx).await;
        let mut other = app.read_with(cx, |app, _| {
            let commit = &app.commits[app.selected_commit.expect("a selected commit")];
            let mut file = app.files[0].clone();
            file.new_path = Some(PathBuf::from("elsewhere.txt"));
            compared(commit, &file)
        });
        other.zoom = 2.5;
        for page in [AppPage::Settings, AppPage::Projects] {
            cx.update(|window, cx| {
                app.update(cx, |app, cx| {
                    assert!(app.mode == WorkspaceMode::Compare && app.content.is_some());
                    app.zoom = 1.5;
                    app.repository_tabs.document_restore = Some(other.clone());
                    match page {
                        AppPage::Settings => app.show_settings(window, cx),
                        _ => app.show_projects(window, cx),
                    }
                    app.return_from_page(window, cx);
                    assert!(app.page == AppPage::Repository);
                    assert_eq!(
                        app.zoom, 1.5,
                        "another comparison's places stay unused on the return from {page:?}"
                    );
                    assert!(
                        app.repository_tabs.document_restore.is_none(),
                        "they belong to nothing shown"
                    );
                })
            });
        }
    }
}

#[cfg(test)]
mod repository_branch_input_tests {
    use super::{BranchInputScope, GitRepository};

    #[test]
    fn branch_inputs_reset_on_canonical_switch_but_survive_aliases_and_failed_opens() {
        let fixture = tempfile::tempdir().unwrap();
        let first = GitRepository::init(fixture.path().join("first"), "main").unwrap();
        let second = GitRepository::init(fixture.path().join("second"), "main").unwrap();
        let nested = first.path().join("nested");
        std::fs::create_dir(&nested).unwrap();
        let mut scope = BranchInputScope::default();

        assert!(!scope.opened(first.path()));
        // Refresh and a nested/aliased request resolve to the existing worktree.
        assert!(!scope.opened(GitRepository::open(first.path()).unwrap().path()));
        assert!(!scope.opened(GitRepository::open(&nested).unwrap().path()));
        #[cfg(unix)]
        {
            let alias = fixture.path().join("alias");
            std::os::unix::fs::symlink(first.path(), &alias).unwrap();
            assert!(!scope.opened(GitRepository::open(alias).unwrap().path()));
        }

        // Failed discovery has no accepted snapshot and must not change scope.
        let failed = GitRepository::open(fixture.path().join("missing"));
        assert!(
            failed
                .map(|repository| scope.opened(repository.path()))
                .is_err()
        );
        assert!(!scope.opened(first.path()));

        assert!(scope.opened(second.path()));
        assert!(!scope.opened(second.path()));
        assert!(scope.opened(first.path()));
    }
}
#[cfg(test)]
mod shared_button_tests {
    use super::*;
    use core::prelude::v1::test;

    struct Probe {
        icon: FocusHandle,
        label: FocusHandle,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .p_4()
                .flex()
                .gap_2()
                .child(
                    button("probe-icon", "", "copy", false)
                        .track_focus(&self.icon)
                        .debug_selector(|| "probe-icon".into()),
                )
                .child(
                    button("probe-label", "Fetch", "", true)
                        .track_focus(&self.label)
                        .debug_selector(|| "probe-label".into()),
                )
        }
    }

    /// The bordered quads the last frame painted wholly outside `element`, the
    /// ring a focused Button draws, as outer and inner bounds in logical pixels
    /// and border color. A border-only quad is painted once per side.
    fn rings_around(
        cx: &mut VisualTestContext,
        element: Bounds<Pixels>,
    ) -> Vec<(Bounds<Pixels>, Bounds<Pixels>, Hsla)> {
        cx.update(|window, _| {
            let scale = window.scale_factor();
            let logical = |value: ScaledPixels| px(value.as_f32() / scale);
            let mut rings = Vec::new();
            for quad in window.painted_quads() {
                let (bounds, widths) = (quad.bounds, quad.border_widths);
                let outer = Bounds::from_corners(
                    point(logical(bounds.left()), logical(bounds.top())),
                    point(logical(bounds.right()), logical(bounds.bottom())),
                );
                let inner = Bounds::from_corners(
                    point(
                        outer.left() + logical(widths.left),
                        outer.top() + logical(widths.top),
                    ),
                    point(
                        outer.right() - logical(widths.right),
                        outer.bottom() - logical(widths.bottom),
                    ),
                );
                let ring = (outer, inner, quad.border_color);
                if inner != outer
                    && outer.left() < element.left()
                    && outer.top() < element.top()
                    && outer.right() > element.right()
                    && outer.bottom() > element.bottom()
                    && !rings.contains(&ring)
                {
                    rings.push(ring);
                }
            }
            rings
        })
    }

    /// The shared helpers, each once: an icon-only Button named by its
    /// symbol's placeholder, `symbol`, a labelled Button with an icon, a
    /// control's bare icon, an inline icon and the app icon.
    struct Helpers {
        symbol: &'static str,
        /// How many times it was rendered.
        renders: usize,
    }

    impl Render for Helpers {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            self.renders += 1;
            div()
                .flex()
                .gap_2()
                .child(button("helpers-icon", "", self.symbol, false))
                .child(button("helpers-labelled", "Refresh", "refresh", false))
                .child(control_icon("copy"))
                .child(icon("copy", 16., 0))
                .child(app_icon(28.))
        }
    }

    /// The shared helpers format a symbol's icon path and placeholder name
    /// once, the first time the symbol is drawn ([`symbol_text`]), and the
    /// app icon's source allocates nothing ([`app_icon_source`]): frames at
    /// rest format none of them, though each takes every helper's text from
    /// its symbol's and draws the app icon from its static source, allocating
    /// nothing to make it, another symbol formats its own text once,
    /// and a symbol drawn before finds its text kept. The icon drawn is the
    /// symbol's own asset. Every frame formatted each Button's icon path and
    /// an icon-only Button's name, and parsed the app icon's path as a URL
    /// and copied it.
    #[gpui::test]
    fn the_shared_helpers_format_a_symbol_s_text_once(cx: &mut TestAppContext) {
        // Empty, as a GPUI test's seeds share the thread and its cache.
        forget_symbol_text();
        let first = SYMBOL_TEXT_FORMATTED.get();
        cx.update(gpui_kit::init);
        let (view, cx) = cx.add_window_view(|_, _| Helpers {
            symbol: "copy",
            renders: 0,
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        };
        let counts = || (SYMBOL_TEXT_FORMATTED.get(), SYMBOL_TEXT_LOOKUPS.get());
        let drawn_icon = || {
            views::CONTROL_ICONS.with(|icons| {
                icons
                    .borrow()
                    .get("helpers-icon")
                    .map(|path| path.to_string())
            })
        };
        let at_rest = |at: &str, cx: &mut VisualTestContext| {
            let (formatted, lookups) = counts();
            let renders = view.read_with(cx, |view, _| view.renders);
            for _ in 0..3 {
                APP_ICON_DRAWN.set(None);
                view.update(cx, |_, cx| cx.notify());
                draw(cx);
                // Drawn from its embedded asset, by the static path, which
                // made nothing.
                let drawn = APP_ICON_DRAWN.take();
                assert!(
                    matches!(
                        &drawn,
                        Some((ImageSource::Resource(gpui::Resource::Embedded(path)), 0))
                            if &**path == APP_ICON_PATH
                    ),
                    "{at}: the app icon is drawn from its embedded asset, allocating nothing"
                );
            }
            let (formatted_after, lookups_after) = counts();
            let renders = view.read_with(cx, |view, _| view.renders) - renders;
            assert!(renders >= 3, "{at}: each frame renders the helpers");
            // A render asks for each helper's text once: the icon-only
            // Button's path and name, the labelled Button's path, the bare
            // control icon's and the inline icon's.
            assert_eq!(
                lookups_after - lookups,
                renders * 5,
                "{at}: each render at rest draws every helper's text from its symbol's"
            );
            assert_eq!(
                formatted_after - formatted,
                0,
                "{at}: frames at rest format no symbol's text"
            );
        };
        draw(cx);
        assert_eq!(
            counts().0 - first,
            2,
            "the first frames format `copy`'s and `refresh`'s text once each"
        );
        assert_eq!(drawn_icon().as_deref(), Some("icons/copy.svg"));
        at_rest("copy", cx);

        let (formatted, _) = counts();
        view.update(cx, |view, cx| {
            view.symbol = "folder";
            cx.notify()
        });
        draw(cx);
        assert_eq!(
            counts().0 - formatted,
            1,
            "another symbol formats its text once"
        );
        assert_eq!(drawn_icon().as_deref(), Some("icons/folder.svg"));
        at_rest("folder", cx);

        let (formatted, _) = counts();
        view.update(cx, |view, cx| {
            view.symbol = "copy";
            cx.notify()
        });
        draw(cx);
        assert_eq!(
            counts().0,
            formatted,
            "a symbol drawn before finds its text kept"
        );
        assert_eq!(drawn_icon().as_deref(), Some("icons/copy.svg"));
        assert_eq!(
            symbol_text("folder", |text| (
                text.path.to_string(),
                text.name.to_string()
            )),
            ("icons/folder.svg".to_owned(), "folder file path".to_owned()),
            "a symbol's kept path and placeholder name"
        );

        let before = crate::test_support::allocations();
        let source = app_icon_source();
        assert_eq!(
            crate::test_support::allocations() - before,
            0,
            "the app icon's source allocates nothing"
        );
        assert!(
            matches!(
                &source,
                ImageSource::Resource(gpui::Resource::Embedded(path)) if &**path == APP_ICON_PATH
            ),
            "the app icon is the embedded asset"
        );
    }

    /// A focused helper, at rest or hovered and selected or not, keeps the box
    /// it had unfocused and draws the palette's ring, 2 px of full accent 1 px
    /// outside its edge: hovering a selected helper does not dim the ring.
    #[gpui::test]
    fn focusing_the_shared_button_keeps_its_box(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            appearance::ThemeChoice::Porcelain.apply(None, cx);
        });
        let (probe, cx) = cx.add_window_view(|_, cx| Probe {
            icon: cx.focus_handle(),
            label: cx.focus_handle(),
        });
        let draw = |cx: &mut VisualTestContext| {
            cx.update(|window, cx| {
                window.simulate_next_frame(cx);
                window.draw(cx).clear(cx);
            });
            cx.run_until_parked();
        };
        let ring = cx.read(|cx| gpui_kit::component::Theme::global(cx).colors.ring);
        let device = cx.update(|window, _| px(1. / window.scale_factor()));
        let near = |drawn: Bounds<Pixels>, expected: Bounds<Pixels>| {
            [
                (drawn.left(), expected.left()),
                (drawn.top(), expected.top()),
                (drawn.right(), expected.right()),
                (drawn.bottom(), expected.bottom()),
            ]
            .into_iter()
            .all(|(edge, expected)| (edge - expected).abs() <= device)
        };
        draw(cx);
        for selector in ["probe-icon", "probe-label"] {
            let resting = cx.debug_bounds(selector).expect("rendered helper");
            assert!(rings_around(cx, resting).is_empty(), "{selector} unfocused");
            let handle = cx.read(|cx| {
                let probe = probe.read(cx);
                if selector == "probe-icon" {
                    probe.icon.clone()
                } else {
                    probe.label.clone()
                }
            });
            cx.update(|window, cx| window.focus(&handle, cx));
            draw(cx);
            assert!(
                cx.update(|window, _| handle.is_focused(window)),
                "{selector}"
            );
            for state in ["focused", "focused and hovered"] {
                if state == "focused and hovered" {
                    cx.simulate_mouse_move(resting.center(), None, Modifiers::default());
                    draw(cx);
                }
                assert_eq!(
                    cx.debug_bounds(selector),
                    Some(resting),
                    "{selector} {state}"
                );
                let rings = rings_around(cx, resting);
                let [(outer, inner, color)] = rings.as_slice() else {
                    panic!("{selector} {state} draws one ring, drew {rings:?}");
                };
                assert!(
                    near(*outer, resting.dilate(px(3.))) && near(*inner, resting.dilate(px(1.))),
                    "{selector} {state}: ring from {inner:?} to {outer:?} around {resting:?}"
                );
                assert_eq!(*color, ring, "{selector} {state}");
            }
            cx.simulate_mouse_move(point(px(0.), px(0.)), None, Modifiers::default());
            draw(cx);
        }
    }
}

/// Every icon a source names literally must resolve through `Assets`: a name
/// neither the embedded set nor the kit bundle carries draws an empty slot.
#[cfg(test)]
mod icon_symbol_tests {
    use super::Assets;
    use gpui_kit::AssetSource;
    use std::path::{Path, PathBuf};

    #[derive(Debug, PartialEq)]
    enum Token {
        Ident(String),
        Str(String),
        Punct(char),
    }

    /// Rust tokens enough to find calls: identifiers, string literal contents
    /// and punctuation, with comments, char literals and lifetimes skipped.
    fn tokens(source: &str) -> Vec<Token> {
        let chars: Vec<char> = source.chars().collect();
        let mut tokens = Vec::new();
        let mut i = 0;
        let quoted = |chars: &[char], mut i: usize| -> (String, usize) {
            let mut text = String::new();
            while i < chars.len() && chars[i] != '"' {
                if chars[i] == '\\' {
                    i += 1;
                }
                if let Some(&c) = chars.get(i) {
                    text.push(c);
                }
                i += 1;
            }
            (text, i + 1)
        };
        while i < chars.len() {
            let c = chars[i];
            let next = chars.get(i + 1).copied();
            if c == '/' && next == Some('/') {
                while i < chars.len() && chars[i] != '\n' {
                    i += 1;
                }
            } else if c == '/' && next == Some('*') {
                let mut depth = 0;
                while i < chars.len() {
                    if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
                        depth += 1;
                        i += 2;
                    } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
                        depth -= 1;
                        i += 2;
                        if depth == 0 {
                            break;
                        }
                    } else {
                        i += 1;
                    }
                }
            } else if c == '"' {
                let (text, end) = quoted(&chars, i + 1);
                tokens.push(Token::Str(text));
                i = end;
            } else if c == '\'' {
                // A char literal ('x', '\n', '\''); otherwise a lifetime.
                if next == Some('\\') {
                    i += 3;
                    while i < chars.len() && chars[i] != '\'' {
                        i += 1;
                    }
                    i += 1;
                } else if chars.get(i + 2) == Some(&'\'') {
                    i += 3;
                } else {
                    i += 1;
                }
            } else if c.is_alphabetic() || c == '_' {
                let start = i;
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                let ident: String = chars[start..i].iter().collect();
                let raw =
                    matches!(ident.as_str(), "r" | "br") && matches!(chars.get(i), Some('"' | '#'));
                if raw {
                    let hashes = chars[i..].iter().take_while(|&&c| c == '#').count();
                    let open = i + hashes;
                    if chars.get(open) == Some(&'"') {
                        let close: String = std::iter::once('"')
                            .chain("#".repeat(hashes).chars())
                            .collect();
                        let rest: String = chars[open + 1..].iter().collect();
                        let length = rest.find(&close).unwrap_or(rest.len());
                        tokens.push(Token::Str(rest[..length].to_owned()));
                        i = open + 1 + rest[..length].chars().count() + close.chars().count();
                        continue;
                    }
                }
                tokens.push(Token::Ident(ident));
            } else if !c.is_whitespace() {
                tokens.push(Token::Punct(c));
                i += 1;
            } else {
                i += 1;
            }
        }
        tokens
    }

    /// The literal icon names in `source`: the symbol argument of each
    /// `button(id, label, symbol, active)` call, the argument of each
    /// `control_icon(symbol)` call (as `copy_feedback::copy_button` draws its
    /// copy and check icons), the icon of each side header control, the
    /// fifth argument of `HeaderControl::new` and `HeaderControl::toggle`
    /// (`system_preview::HeaderControl`), and each `icons/<name>.svg` path
    /// literal. Method calls (`.button(`) and definitions are not calls of
    /// the helper; an empty symbol draws no icon.
    fn literal_icon_symbols(source: &str) -> Vec<String> {
        let tokens = tokens(source);
        let mut symbols = Vec::new();
        for (index, token) in tokens.iter().enumerate() {
            if let Token::Str(text) = token
                && let Some(name) = text
                    .strip_prefix("icons/")
                    .and_then(|path| path.strip_suffix(".svg"))
                && !name.contains('{')
            {
                symbols.push(name.to_owned());
            }
            // The symbol's argument position in each helper.
            let header_control = || {
                index >= 3
                    && tokens[index - 3..index]
                        == [
                            Token::Ident("HeaderControl".to_owned()),
                            Token::Punct(':'),
                            Token::Punct(':'),
                        ]
            };
            let position = match token {
                Token::Ident(name) if name == "button" => 2,
                Token::Ident(name) if name == "control_icon" => 0,
                Token::Ident(name) if (name == "new" || name == "toggle") && header_control() => 4,
                _ => continue,
            };
            let call = tokens.get(index + 1) == Some(&Token::Punct('('))
                && !matches!(
                    index.checked_sub(1).map(|i| &tokens[i]),
                    Some(Token::Punct('.')) | Some(Token::Ident(_))
                );
            if !call {
                continue;
            }
            let mut arguments: Vec<Vec<&Token>> = vec![Vec::new()];
            let mut depth = 0usize;
            for token in &tokens[index + 1..] {
                match token {
                    Token::Punct('(' | '[' | '{') => {
                        depth += 1;
                        if depth == 1 {
                            continue;
                        }
                    }
                    Token::Punct(')' | ']' | '}') => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    Token::Punct(',') if depth == 1 => {
                        arguments.push(Vec::new());
                        continue;
                    }
                    _ => {}
                }
                arguments.last_mut().unwrap().push(token);
            }
            if let Some([Token::Str(symbol)]) = arguments.get(position).map(Vec::as_slice)
                && !symbol.is_empty()
            {
                symbols.push(symbol.clone());
            }
        }
        symbols
    }

    fn sources(directory: &Path, files: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                sources(&path, files);
            } else if path.extension().is_some_and(|extension| extension == "rs") {
                files.push(path);
            }
        }
    }

    #[test]
    fn scanner_reads_only_helper_calls_and_icon_paths() {
        let source = r#"
            fn button(id: &str, label: &str, symbol: &str, active: bool) {}
            // button("commented", "", "commented-out", false)
            let a = button("one", if x { "a, b" } else { "c" }, "first", false);
            let b = crate::button(("pair", 1), format!("{}", 'x'), "second", true)
                .on_click(|this: &'static str| this);
            let c = toolbar.button("method", "", "method-call", false);
            let d = button("empty", "Label", "", false);
            let e = button("computed", "", symbol, false);
            let f = Icon::default().path("icons/third.svg");
            let g = svg().path(format!("icons/{name}.svg"));
            let h = copy_feedback::copy_button(mark, "Copy", "a tooltip, not an icon", cx);
            fn control_icon(symbol: &str) -> Icon {}
            let i = div().child(control_icon("fourth")).child(control_icon(icon));
            let j = crate::system_preview::HeaderControl::new(
                ("clip", index), format!("clip-{index}"), "Default pose", name, "fifth", widest,
            );
            let k = HeaderControl::toggle(id, selector, ["Off", "On"], name, "sixth", on, window);
            let l = Self::new(id, selector, readings[0], name, icon, widest);
            let m = Theme::new(id, selector, reading, name, "not-a-header-control", widest);
        "#;
        assert_eq!(
            literal_icon_symbols(source),
            ["first", "second", "third", "fourth", "fifth", "sixth"]
        );
    }

    #[test]
    fn every_literal_icon_symbol_resolves_through_the_app_assets() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut files = Vec::new();
        sources(&root, &mut files);
        files.sort();
        let mut checked = 0;
        let mut missing = Vec::new();
        for file in &files {
            let source = std::fs::read_to_string(file).unwrap();
            for symbol in literal_icon_symbols(&source) {
                checked += 1;
                let path = format!("icons/{symbol}.svg");
                if !matches!(Assets.load(&path), Ok(Some(_))) {
                    let file = file.strip_prefix(&root).unwrap_or(file).display();
                    missing.push(format!("{file}: {path}"));
                }
            }
        }
        assert!(
            missing.is_empty(),
            "icons that draw an empty slot: {missing:#?}"
        );
        let reflog = std::fs::read_to_string(root.join("reflog.rs")).unwrap();
        assert!(
            literal_icon_symbols(&reflog)
                .iter()
                .any(|symbol| symbol == "refresh"),
            "the scanner must see Read log's helper call"
        );
        // A renamed asset of a side header control drew an empty 28 px
        // square with every test passing while the scanner missed them.
        for (file, symbol) in [
            ("pdf_view.rs", "page"),
            ("model_view.rs", "edges"),
            ("model_view/playback.rs", "clip"),
        ] {
            let source = std::fs::read_to_string(root.join(file)).unwrap();
            assert!(
                literal_icon_symbols(&source)
                    .iter()
                    .any(|seen| seen == symbol),
                "the scanner must see the side header control icon {symbol} in {file}"
            );
        }
        assert!(checked > 50, "only {checked} literal icon names were found");
    }
}

#[cfg(test)]
pub(crate) mod phrase_tests {
    use super::*;
    use core::prelude::v1::test;

    /// The phrases keep the text: each phrase's runs read as the phrase does, the separator
    /// ending its last and a "/" between keys the run before it, with a key name spelled with
    /// a space one run.
    #[test]
    fn phrases_keep_their_text_and_their_key_names_whole() {
        let page = format!(
            "{} / {} pages · Esc closes",
            shortcuts::key_label("pageup"),
            shortcuts::key_label("shift-pagedown")
        );
        for (text, runs) in [
            (
                "Click a changed line · Shift+click or Shift+↑ / Shift+↓ selects a range · Enter comments",
                vec![
                    vec!["Click", "a", "changed", "line ·"],
                    vec![
                        "Shift+click",
                        "or",
                        "Shift+↑ /",
                        "Shift+↓",
                        "selects",
                        "a",
                        "range ·",
                    ],
                    vec!["Enter", "comments"],
                ],
            ),
            (page.as_str(), vec![vec![]; 2]),
            ("one phrase", vec![vec!["one", "phrase"]]),
        ] {
            let phrases = phrase_runs(text);
            let whole: Vec<&str> = text.split(" · ").collect();
            assert_eq!(phrases.len(), whole.len(), "{text:?}");
            for (index, phrase) in phrases.iter().enumerate() {
                let separated = index + 1 < whole.len();
                let read = phrase.runs.join(" ");
                let expected = if separated {
                    format!("{} ·", whole[index])
                } else {
                    whole[index].to_owned()
                };
                assert_eq!(read, expected.trim(), "{text:?}: {:?}", phrase.runs);
                if !runs[index].is_empty() {
                    let drawn: Vec<&str> = phrase.runs.iter().map(|run| run.as_ref()).collect();
                    assert_eq!(drawn, runs[index], "{text:?}");
                }
            }
        }
        let phrases = phrase_runs(&page);
        let (up, down) = (
            shortcuts::key_label("pageup"),
            shortcuts::key_label("shift-pagedown"),
        );
        assert_eq!(
            phrases[0].runs,
            vec![
                SharedString::from(format!("{up} /")),
                down.into(),
                "pages ·".into()
            ],
            "{page:?}"
        );
    }

    /// An empty phrase draws nothing, and a separator ends only a phrase another is drawn
    /// after, so no "·" stands alone, starts a line or ends the text: " · b" and "a ·  · b"
    /// each gave the separator a run of its own (code review of FU30-D6).
    #[test]
    fn an_empty_phrase_leaves_no_separator_alone() {
        for (text, runs) in [
            (" · b", vec![vec!["b"]]),
            ("a ·  · b", vec![vec!["a ·"], vec!["b"]]),
            ("a · ", vec![vec!["a"]]),
            (" ·  · ", vec![]),
            ("", vec![]),
        ] {
            let phrases = phrase_runs(text);
            let drawn: Vec<Vec<&str>> = phrases
                .iter()
                .map(|phrase| phrase.runs.iter().map(|run| run.as_ref()).collect())
                .collect();
            assert_eq!(drawn, runs, "{text:?}");
        }
    }

    thread_local! {
        /// How many times a [`PhraseLine`] on this thread built its phrases.
        pub(crate) static PREPARED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// How many times a [`PhraseLine`] on this thread measured its runs.
        pub(crate) static MEASURED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    }

    /// A phrase line builds its phrases once per text and measures its runs once per text and
    /// text style, however many frames draw it, a narrower line included, and keeps them only
    /// while it is drawn: a frame without it drops them. It built and measured them in every
    /// frame its panel or dialog drew (code review of FU30-D6).
    #[gpui::test]
    fn a_phrase_line_prepares_its_phrases_once_per_text(cx: &mut TestAppContext) {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        // From zero before the window opens, which draws its first frame, and for each seed
        // that follows another on this thread.
        PREPARED.with(|count| count.set(0));
        MEASURED.with(|count| count.set(0));
        crate::views::tests::init_app(cx);
        let text: Rc<RefCell<Option<&'static str>>> =
            Rc::new(RefCell::new(Some("Click a changed line · Enter comments")));
        let shown = text.clone();
        let weight = Rc::new(Cell::new(FontWeight::NORMAL));
        let drawn_weight = weight.clone();
        let (probe, cx) = cx.add_window_view(move |_, _| Probe {
            width: px(461.),
            build: Box::new(move || {
                div()
                    .text_size(appearance::ui_text(12.))
                    .font_weight(drawn_weight.get())
                    .children(
                        shown
                            .borrow()
                            .map(|text| PhraseLine::new("probe-line", text)),
                    )
                    .into_any_element()
            }),
        });
        let counts = || (PREPARED.with(|n| n.get()), MEASURED.with(|n| n.get()));
        let draw = |cx: &mut VisualTestContext, frames: usize| {
            for _ in 0..frames {
                probe.update(cx, |_, cx| cx.notify());
                crate::width_walk::frame(cx);
            }
        };
        // The first run's drawn width against its text's at the interface's size.
        let first_run = |cx: &mut VisualTestContext| {
            let drawn = cx.debug_bounds("probe-line-0-0").expect("the first run");
            let text = cx.update(|window, _| {
                crate::views::shaped_width(
                    "Click",
                    appearance::ui_text(12.),
                    FontWeight::NORMAL,
                    window,
                )
            });
            (drawn.size.width - text).abs() < px(0.5)
        };
        draw(cx, 5);
        assert_eq!(counts(), (1, 1), "the window's first frame and five more");
        assert!(first_run(cx), "the runs are measured in the line's style");
        probe.update(cx, |probe, _| probe.width = px(120.));
        draw(cx, 3);
        assert_eq!(counts(), (1, 1), "a narrower line flows the same runs");
        cx.update(|window, cx| appearance::apply_text_sizes(18, 12, window, cx));
        draw(cx, 3);
        assert_eq!(
            counts(),
            (1, 2),
            "a new text size measures the same phrases"
        );
        assert!(first_run(cx), "the runs are measured again at the new size");
        weight.set(FontWeight::BOLD);
        draw(cx, 3);
        assert_eq!(counts(), (1, 3), "a new font measures the same phrases");
        *text.borrow_mut() = Some("Click a line · Enter comments");
        draw(cx, 3);
        assert_eq!(counts(), (2, 4), "a new text builds its phrases once");
        let read: Vec<String> = drawn_lines(cx, "probe-line", "Click a line · Enter comments")
            .into_iter()
            .map(|line| line.text)
            .collect();
        assert_eq!(read.join(" "), "Click a line · Enter comments");
        *text.borrow_mut() = None;
        draw(cx, 1);
        *text.borrow_mut() = Some("Click a line · Enter comments");
        draw(cx, 2);
        assert_eq!(counts(), (3, 5), "a frame without the line dropped them");
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
    }

    /// A line draws the lines it was measured to take, at 1× and 2×, in a `flex_1` box a
    /// fractional share of its row, first in the row and after a fractional sibling, for
    /// texts whose extents lie around the box's width. GPUI snaps a box on both edges, so its
    /// drawn width can be nearly a device pixel from the width measured: flowed at that, a
    /// line whose extent lay in between drew another line than was measured, over whatever
    /// stands below it.
    #[gpui::test]
    fn a_phrase_line_draws_the_lines_it_measured_at_a_fractional_width(cx: &mut TestAppContext) {
        use std::{
            cell::{Cell, RefCell},
            rc::Rc,
        };
        crate::views::tests::init_app(cx);
        let row = Rc::new(Cell::new((2, px(800.))));
        let text = Rc::new(RefCell::new(SharedString::default()));
        let (shown, line) = (row.clone(), text.clone());
        let (probe, cx) = cx.add_window_view(move |_, _| Probe {
            width: px(4000.),
            build: Box::new(move || {
                let (children, width) = shown.get();
                let cell = |selector: &'static str, id: &'static str| {
                    div()
                        .flex_1()
                        .min_w_0()
                        .debug_selector(move || selector.into())
                        .child(PhraseLine::new(id, line.borrow().clone()))
                };
                div()
                    .w(width)
                    .flex()
                    .child(cell("phrase-first", "probe-first"))
                    .child(cell("phrase-second", "probe-second"))
                    .children((children == 3).then(|| div().flex_1()))
                    .into_any_element()
            }),
        });
        let mut failures = Vec::new();
        let mut laid_out = 0;
        for narrow in 0..12 {
            let shown: SharedString = format!(
                "Click a changed line · Enter comments{}",
                "i".repeat(narrow)
            )
            .into();
            *text.borrow_mut() = shown.clone();
            let extent = cx.update(|window, _| {
                let prepared = PreparedPhrases::prepare(None, &shown, &window.text_style(), window);
                f32::from(prepared.flow(None, |_, _| {}).width)
            });
            for scale in [1., 2.] {
                cx.update(|window, _| window.set_scale_factor(scale));
                for children in [2, 3] {
                    let share = children as f32 * scale;
                    let widths = ((extent - 2.) * share).floor() as i32
                        ..=((extent + 1.) * share).ceil() as i32;
                    for device in widths {
                        row.set((children, px(device as f32 / scale)));
                        probe.update(cx, |_, cx| cx.notify());
                        crate::width_walk::frame(cx);
                        laid_out += 1;
                        for (selector, prefix) in [
                            ("phrase-first", "probe-first"),
                            ("phrase-second", "probe-second"),
                        ] {
                            let measured = cx.debug_bounds(selector).expect("the box").size.height;
                            let lines = drawn_lines(cx, prefix, &shown);
                            let (first, last) = (&lines[0], &lines[lines.len() - 1]);
                            let drawn = last.top + last.height - first.top;
                            if (measured - drawn).abs() > px(0.25) {
                                failures.push(format!(
                                    "{scale}x, {selector}, {device} of {children} shares, \
                                     {extent} wide: measured {measured:?}, drew {drawn:?}"
                                ));
                            }
                        }
                    }
                }
            }
        }
        assert!(laid_out > 400, "the sweep laid out only {laid_out}");
        assert!(
            failures.is_empty(),
            "{} of {laid_out} rows draw other lines than they measured:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    /// A box of the window's width at most, `width` wide, drawing what `build` builds.
    pub(crate) struct Probe {
        pub(crate) width: Pixels,
        build: Box<dyn Fn() -> AnyElement>,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .debug_selector(|| "phrase-probe".into())
                .w(self.width)
                .child(
                    // As tall as what it draws, where the window's root fills the window.
                    div()
                        .debug_selector(|| "phrase-probe-lines".into())
                        .child((self.build)()),
                )
        }
    }

    /// One line in a [`drawn_lines`] reading: where it lies and its words.
    #[derive(Debug)]
    pub(crate) struct Line {
        pub(crate) top: Pixels,
        pub(crate) left: Pixels,
        pub(crate) right: Pixels,
        pub(crate) height: Pixels,
        pub(crate) text: String,
    }

    /// The lines the phrases of `text` drew in the last frame ([`PhraseLine`]), `prefix`
    /// naming each phrase (`{prefix}-{index}`) and its runs (`{prefix}-{index}-{run}`), top
    /// to bottom, each as its words read, by where each run lies.
    pub(crate) fn drawn_lines(cx: &mut VisualTestContext, prefix: &str, text: &str) -> Vec<Line> {
        let mut pieces: Vec<Line> = Vec::new();
        for (index, phrase) in phrase_runs(text).into_iter().enumerate() {
            cx.debug_bounds(format!("{prefix}-{index}").leak())
                .unwrap_or_else(|| panic!("{prefix}-{index} is drawn"));
            for (place, run) in phrase.runs.iter().enumerate() {
                let bounds = cx
                    .debug_bounds(format!("{prefix}-{index}-{place}").leak())
                    .unwrap_or_else(|| panic!("{prefix}-{index}-{place} is drawn"));
                pieces.push(Line {
                    top: bounds.top(),
                    left: bounds.left(),
                    right: bounds.right(),
                    height: bounds.size.height,
                    text: run.to_string(),
                });
            }
        }
        pieces.sort_by(|a, b| a.top.cmp(&b.top).then(a.left.cmp(&b.left)));
        let mut lines: Vec<Line> = Vec::new();
        for piece in pieces {
            let words = piece.text.trim().to_owned();
            match lines.last_mut() {
                Some(line) if (line.top - piece.top).abs() < px(0.5) => {
                    line.right = line.right.max(piece.right);
                    line.text = format!("{} {words}", line.text);
                }
                _ => lines.push(Line {
                    text: words,
                    ..piece
                }),
            }
        }
        lines
    }

    /// Lays `text`'s phrases out, as `build` draws them with the label `label` and names them
    /// `prefix`, in a box swept from 461 px down to `least` at 13 and 18 pt, and asserts at
    /// each width that no line starts with the separator or a "/", none of `keys` is split
    /// across two lines, the lines read as the text does, each lies inside the box, the box
    /// is as tall as its lines, so measuring and drawing them agree, and the label's
    /// accessible text is the whole text. `least` takes the interface's text size.
    pub(crate) fn sweep(
        cx: &mut TestAppContext,
        (label, prefix): (&'static str, &'static str),
        text: &str,
        keys: &[String],
        least: impl Fn(&mut Window) -> Pixels,
        build: impl Fn() -> AnyElement + 'static,
    ) {
        crate::views::tests::init_app(cx);
        let (probe, cx) = cx.add_window_view(move |_, _| Probe {
            width: px(461.),
            build: Box::new(build),
        });
        cx.simulate_resize(size(px(500.), px(400.)));
        let mut failures = Vec::new();
        let mut swept = 0;
        for interface in [13, 18] {
            cx.update(|window, cx| appearance::apply_text_sizes(interface, 12, window, cx));
            crate::width_walk::frame(cx);
            let least = cx.update(|window, _| least(window)).ceil();
            let mut width = px(461.);
            while width >= least {
                probe.update(cx, |probe, cx| {
                    probe.width = width;
                    cx.notify();
                });
                crate::width_walk::frame(cx);
                swept += 1;
                let at = format!("{interface} pt, {width:?}");
                let label_text = crate::native_accessibility::written::get(label)
                    .and_then(|written| written.node.value().map(str::to_owned));
                if label_text.as_deref() != Some(text) {
                    failures.push(format!("{at}: the label reads {label_text:?}"));
                }
                let lines = drawn_lines(cx, prefix, text);
                let shown = cx.debug_bounds("phrase-probe").expect("the probe's box");
                let read: Vec<&str> = lines.iter().map(|line| line.text.as_str()).collect();
                if read.join(" ") != text {
                    failures.push(format!("{at}: the lines {read:?} do not read as {text:?}"));
                }
                if let (Some(first), Some(last)) = (lines.first(), lines.last()) {
                    let measured = cx
                        .debug_bounds("phrase-probe-lines")
                        .expect("the probe's lines")
                        .size
                        .height;
                    let drawn = last.top + last.height - first.top;
                    if (measured - drawn).abs() > px(0.25) {
                        failures.push(format!(
                            "{at}: the box is {measured:?} tall, its lines {drawn:?}: {read:?}"
                        ));
                    }
                }
                for line in &lines {
                    if line.text.starts_with(['·', '/']) {
                        failures.push(format!("{at}: a line starts with \"·\" or \"/\": {read:?}"));
                    }
                    if line.left < shown.left() - px(0.5) || line.right > shown.right() + px(0.5) {
                        failures.push(format!("{at}: {line:?} is cut by the box {shown:?}"));
                    }
                }
                for key in keys {
                    let whole: usize = read
                        .iter()
                        .map(|line| line.matches(key.as_str()).count())
                        .sum();
                    if whole != text.matches(key.as_str()).count() {
                        failures.push(format!("{at}: {key:?} is split across lines: {read:?}"));
                    }
                }
                width -= px(1.);
            }
        }
        cx.update(|window, cx| appearance::apply_text_sizes(13, 12, window, cx));
        assert!(swept > 200, "the sweep laid out only {swept} widths");
        assert!(
            failures.is_empty(),
            "{} of {swept} layouts fail:\n{}",
            failures.len(),
            failures.join("\n")
        );
    }

    /// The width of the widest of `runs` in the window's text style at `size`, the least a
    /// line of them takes.
    pub(crate) fn widest(runs: &[SharedString], size: Pixels, window: &Window) -> Pixels {
        runs.iter()
            .map(|run| crate::views::shaped_width(run, size, FontWeight::NORMAL, window))
            .fold(px(0.), Pixels::max)
    }

    #[gpui::test]
    async fn window_close_and_quit_respect_operation_busy(cx: &mut TestAppContext) {
        crate::views::tests::init_app(cx);
        let mut app = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| {
                GitTurtle::new(
                    None,
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            app = Some(view.clone());
            Root::new(view, window, cx)
        });
        let app = app.expect("GitTurtle entity initialized");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        let quit_menu_disabled = |cx: &mut VisualTestContext| {
            cx.update(|_, cx| cx.get_menus())
                .unwrap_or_default()
                .into_iter()
                .find(|menu| menu.name.as_ref() == "GitTurtle")
                .expect("the GitTurtle application menu")
                .items
                .into_iter()
                .find_map(|item| match item {
                    gpui::OwnedMenuItem::Action { name, disabled, .. }
                        if name == "Quit GitTurtle" =>
                    {
                        Some(disabled)
                    }
                    _ => None,
                })
                .expect("Quit GitTurtle menu item")
        };

        app.read_with(&cx, |app, _| {
            app.preferences_writer.drain();
            app.worker.wait_idle();
        });
        cx.executor().run_until_parked();
        assert!(cx.update(|_, cx| !any_window_operation_busy(cx)));
        assert!(
            !quit_menu_disabled(&mut cx),
            "Quit GitTurtle menu item should be enabled when idle"
        );
        assert!(
            cx.simulate_close(),
            "OS close should be allowed when no write operation is running"
        );

        app.update(&mut cx, |app, cx| {
            app.operation_busy = Some("Committing…");
            cx.notify();
        });
        app.read_with(&cx, |app, _| {
            app.preferences_writer.drain();
            app.worker.wait_idle();
        });
        cx.executor().run_until_parked();
        assert!(cx.update(|_, cx| any_window_operation_busy(cx)));
        assert!(
            quit_menu_disabled(&mut cx),
            "Quit GitTurtle menu item must be disabled while a Git write operation is active"
        );
        assert!(
            !cx.simulate_close(),
            "OS close must be refused while a Git write operation is active"
        );

        app.update(&mut cx, |app, cx| {
            app.operation_busy = None;
            cx.notify();
        });
        app.read_with(&cx, |app, _| {
            app.preferences_writer.drain();
            app.worker.wait_idle();
        });
        cx.executor().run_until_parked();
        assert!(cx.update(|_, cx| !any_window_operation_busy(cx)));
        assert!(
            !quit_menu_disabled(&mut cx),
            "Quit GitTurtle menu item must be re-enabled once operation_busy clears"
        );
        assert!(
            cx.simulate_close(),
            "OS close must succeed again once operation_busy clears"
        );
    }

    #[test]
    fn read_failure_details_and_tooltips_redact_secrets_and_strip_bidi() {
        let error = anyhow::anyhow!(
            "Git status failed: fatal: invalid 'status.showUntrackedFiles' value: \
             'https://user:s3cr3t@example.invalid/repo.git?token=rawtok \
             \u{202A}a\u{202E}txt.exe\u{2066}b\u{2069}'"
        );
        let failure = crate::views::OperationFailure::of_read("Status", &error)
            .followed_by("Check\u{202E} config.");
        let report: &str = &failure;
        let banner = failure.banner();
        for shown in [report, banner.as_ref()] {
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
        }
        let tip = crate::tags::error_tooltip("fatal: \u{202E}spoofed\u{2066}path\u{2069}");
        assert_eq!(tip.as_ref(), "fatal: spoofedpath");
    }

    #[gpui::test]
    async fn lazy_split_loads_on_demand_and_cancels_when_returning_to_history(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let run = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(path)
                .env("GIT_AUTHOR_NAME", "Tester")
                .env("GIT_AUTHOR_EMAIL", "tester@example.invalid")
                .env("GIT_COMMITTER_NAME", "Tester")
                .env("GIT_COMMITTER_EMAIL", "tester@example.invalid")
                .env(
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
                )
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "-q"]);
        std::fs::write(path.join("sample.txt"), "alpha\nbeta\ngamma\n").unwrap();
        run(&["add", "sample.txt"]);
        run(&["commit", "-q", "-m", "initial"]);
        std::fs::write(path.join("sample.txt"), "alpha\nbeta changed\ngamma\n").unwrap();
        run(&["add", "sample.txt"]);
        run(&["commit", "-q", "-m", "change"]);

        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        let mut app = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| {
                GitTurtle::new(
                    Some(path.to_path_buf()),
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            app = Some(view.clone());
            Root::new(view, window, cx)
        });
        let app = app.expect("GitTurtle entity initialized");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        // Settle initial open + commit file list.
        for _ in 0..4 {
            app.read_with(&cx, |app, _| app.worker.wait_idle());
            cx.run_until_parked();
        }
        // Enter Compare in default Unified mode: split must remain None.
        app.update_in(&mut cx, |app, window, cx| app.select_file(0, window, cx));
        app.read_with(&cx, |app, _| app.worker.wait_idle());
        cx.run_until_parked();
        assert!(app.read_with(&cx, |app, _| {
            app.mode == WorkspaceMode::Compare
                && app.text_mode == TextMode::Unified
                && matches!(
                    app.content.as_deref(),
                    Some(Content::Text { split: None, .. })
                )
                && app.split_view.is_none()
        }));

        // Hold worker, switch to Split, then press Back before PrepareSplit finishes.
        let held = app.read_with(&cx, |app, _| app.worker.hold());
        app.update_in(&mut cx, |app, window, cx| {
            app.choose_text_mode(TextMode::Split, window, cx);
        });
        assert!(app.read_with(&cx, |app, _| {
            app.loading == Some(SPLIT_PREPARING_LABEL) && app.split_view.is_none()
        }));
        app.update_in(&mut cx, |app, window, cx| app.back_to_history(window, cx));
        drop(held);
        app.read_with(&cx, |app, _| app.worker.wait_idle());
        cx.run_until_parked();
        assert!(app.read_with(&cx, |app, _| {
            app.mode == WorkspaceMode::History && app.content.is_none() && app.split_view.is_none()
        }));

        // Re-enter Compare in Unified mode, then switch to Split and let it complete.
        app.update_in(&mut cx, |app, window, cx| {
            app.text_mode = TextMode::Unified;
            app.select_file(0, window, cx);
        });
        app.read_with(&cx, |app, _| app.worker.wait_idle());
        cx.run_until_parked();
        app.update_in(&mut cx, |app, window, cx| {
            app.choose_text_mode(TextMode::Split, window, cx);
        });
        app.read_with(&cx, |app, _| app.worker.wait_idle());
        cx.run_until_parked();
        assert!(app.read_with(&cx, |app, _| {
            app.mode == WorkspaceMode::Compare
                && app.text_mode == TextMode::Split
                && matches!(
                    app.content.as_deref(),
                    Some(Content::Text { split: Some(_), .. })
                )
                && app.split_view.is_some()
        }));
    }

    #[gpui::test]
    async fn repo_startup_defers_settings_theme_cards_and_project_hub_inputs(
        cx: &mut TestAppContext,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path();
        let run = |args: &[&str]| {
            let status = std::process::Command::new("git")
                .args(args)
                .current_dir(path)
                .env("GIT_AUTHOR_NAME", "Tester")
                .env("GIT_AUTHOR_EMAIL", "tester@example.invalid")
                .env("GIT_COMMITTER_NAME", "Tester")
                .env("GIT_COMMITTER_EMAIL", "tester@example.invalid")
                .env(
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                    crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
                )
                .status()
                .unwrap();
            assert!(status.success(), "git {args:?} failed");
        };
        run(&["init", "-q"]);
        std::fs::write(path.join("readme.txt"), "hello\n").unwrap();
        run(&["add", "readme.txt"]);
        run(&["commit", "-q", "-m", "initial"]);

        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        let mut app = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| {
                GitTurtle::new(
                    Some(path.to_path_buf()),
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            app = Some(view.clone());
            Root::new(view, window, cx)
        });
        let app = app.expect("GitTurtle entity initialized");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        for _ in 0..4 {
            app.read_with(&cx, |app, _| app.worker.wait_idle());
            cx.run_until_parked();
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Launching directly into a repository must not allocate Settings UI,
        // theme picker card entities, or ProjectHub input entities.
        assert!(app.read_with(&cx, |app, cx| {
            app.page == AppPage::Repository
                && app.settings_ui.is_none()
                && !app.theme_cards_ready
                && app.theme_previews.is_empty()
                && app.theme_card_bodies.is_empty()
                && app.theme_card_focus.is_empty()
                && !app.hub.read(cx).inputs_allocated()
        }));

        // Opening Settings materializes Settings UI and theme picker cards cleanly.
        app.update_in(&mut cx, |app, window, cx| app.show_settings(window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(app.read_with(&cx, |app, cx| {
            app.page == AppPage::Settings
                && app.settings_ui.is_some()
                && app.theme_cards_ready
                && !app.theme_previews.is_empty()
                && !app.theme_card_bodies.is_empty()
                && !app.theme_card_focus.is_empty()
                && !app.hub.read(cx).inputs_allocated()
        }));

        // Opening Projects materializes ProjectHub search on render.
        app.update_in(&mut cx, |app, window, cx| app.show_projects(window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(app.read_with(&cx, |app, cx| {
            app.page == AppPage::Projects && app.hub.read(cx).inputs_allocated()
        }));
    }

    #[test]
    fn parse_external_open_url_validates_file_and_gitturtle_open_links() {
        assert_eq!(
            parse_external_open_url("file:///tmp/my%20repo"),
            Some(PathBuf::from("/tmp/my repo"))
        );
        assert_eq!(
            parse_external_open_url("file://localhost/tmp/repo?ignored=1"),
            Some(PathBuf::from("/tmp/repo"))
        );
        assert_eq!(
            parse_external_open_url("gitturtle://open?path=%2Ftmp%2Frepo"),
            Some(PathBuf::from("/tmp/repo"))
        );
        // Reject remote hosts, NUL bytes, relative paths, and non-open verbs.
        assert_eq!(parse_external_open_url("file://evil.example/share"), None);
        assert_eq!(parse_external_open_url("file:///tmp/bad%00path"), None);
        assert_eq!(
            parse_external_open_url("gitturtle://clone?url=https://example.invalid/repo.git"),
            None
        );
        assert_eq!(
            parse_external_open_url("gitturtle://open?path=relative/repo"),
            None
        );
        assert_eq!(parse_external_open_url("file:///tmp/../etc/passwd"), None);
        assert_eq!(
            parse_external_open_url("gitturtle://open?path=%2Ftmp%2F..%2Fetc"),
            None
        );
        assert_eq!(
            parse_external_open_url("gitturtle://open?path=%2Ftmp%2Frepo&extra=1"),
            None
        );
        assert_eq!(
            sanitize_single_line_display("repo\u{202E}txt\u{2028}line2\n\x07", 64),
            "repotxtline2"
        );
    }

    #[gpui::test]
    async fn window_title_document_path_external_drop_menus_and_system_accent(
        cx: &mut TestAppContext,
    ) {
        let dir1 = tempfile::tempdir().unwrap();
        let dir2 = tempfile::tempdir().unwrap();
        let init_repo = |path: &std::path::Path| {
            for args in [
                &["init", "-q", "-b", "main"][..],
                &["config", "user.name", "Tester"][..],
                &["config", "user.email", "tester@example.invalid"][..],
            ] {
                assert!(
                    std::process::Command::new("git")
                        .args(args)
                        .current_dir(path)
                        .env(
                            crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                            crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
                        )
                        .status()
                        .unwrap()
                        .success()
                );
            }
            std::fs::write(path.join("file.txt"), "hello\n").unwrap();
            for args in [
                &["add", "file.txt"][..],
                &["commit", "-q", "-m", "init"][..],
            ] {
                assert!(
                    std::process::Command::new("git")
                        .args(args)
                        .current_dir(path)
                        .env(
                            crate::test_support::git_fixture::FSYNC_NONE_ENV.0,
                            crate::test_support::git_fixture::FSYNC_NONE_ENV.1,
                        )
                        .status()
                        .unwrap()
                        .success()
                );
            }
        };
        init_repo(dir1.path());
        init_repo(dir2.path());

        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        let repo1 = dir1.path().canonicalize().unwrap();
        let repo2 = dir2.path().canonicalize().unwrap();
        let mut app = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| {
                GitTurtle::new(
                    Some(repo1.clone()),
                    Preferences::default(),
                    repository_tabs::Session::default(),
                    activity::State::default(),
                    recovery_drafts::State::default(),
                    window,
                    cx,
                )
            });
            app = Some(view.clone());
            Root::new(view, window, cx)
        });
        let app = app.expect("GitTurtle entity initialized");
        let mut cx = VisualTestContext::from_window(window.into(), cx);
        for _ in 0..5 {
            app.read_with(&cx, |app, _| app.worker.wait_idle());
            cx.run_until_parked();
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // Live window title & document path reflect repository and current branch.
        let title = cx.window_title().expect("window title set");
        assert!(
            title.contains("main"),
            "expected branch in window title, got {title:?}"
        );
        assert_eq!(cx.document_path().as_deref(), Some(repo1.as_path()));

        // Native menu bar includes File -> New Window / Open Recent / Close Tab,
        // Edit -> Find submenu, View -> Enter Full Screen, Window -> Bring All to Front.
        cx.update(|_, cx| {
            let menus = cx.get_menus().expect("menu bar installed");
            let file = menus.iter().find(|m| m.name.as_ref() == "File").unwrap();
            assert!(file.items.iter().any(|i| matches!(
                i,
                gpui::OwnedMenuItem::Action { name, .. } if name == "New Window"
            )));
            assert!(file.items.iter().any(|i| matches!(
                i,
                gpui::OwnedMenuItem::Action { name, .. } if name == "Close Tab"
            )));
            assert!(file.items.iter().any(|i| matches!(
                i,
                gpui::OwnedMenuItem::Submenu(sub) if sub.name.as_ref() == "Open Recent"
            )));
            let edit = menus.iter().find(|m| m.name.as_ref() == "Edit").unwrap();
            assert!(edit.items.iter().any(|i| matches!(
                i,
                gpui::OwnedMenuItem::Submenu(sub) if sub.name.as_ref() == "Find"
            )));
            let view_menu = menus.iter().find(|m| m.name.as_ref() == "View").unwrap();
            assert!(view_menu.items.iter().any(|i| matches!(
                i,
                gpui::OwnedMenuItem::Action { name, .. } if name == "Enter Full Screen"
            )));
            let win_menu = menus.iter().find(|m| m.name.as_ref() == "Window").unwrap();
            assert!(win_menu.items.iter().any(|i| matches!(
                i,
                gpui::OwnedMenuItem::Action { name, .. } if name == "Bring All to Front"
            )));
        });

        // External folder drop opens the second repository passively as a new tab.
        app.update_in(&mut cx, |app, window, cx| {
            app.open_external_paths(std::slice::from_ref(&repo2), window, cx);
        });
        for _ in 0..5 {
            app.read_with(&cx, |app, _| app.worker.wait_idle());
            cx.run_until_parked();
        }
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            app.read_with(&cx, |app, _| app.repository_tabs.tabs.len()),
            2
        );
        assert_eq!(cx.document_path().as_deref(), Some(repo2.as_path()));

        // Projects and Settings pages clear document_path and update title cleanly.
        app.update_in(&mut cx, |app, window, cx| app.show_projects(window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.window_title().as_deref(), Some("GitTurtle — Projects"));
        assert_eq!(cx.document_path(), None);

        app.update_in(&mut cx, |app, window, cx| app.show_settings(window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(cx.window_title().as_deref(), Some("GitTurtle — Settings"));
        assert_eq!(cx.document_path(), None);

        // System accent fitting updates the active palette cleanly without readability issues.
        let before_accent = cx.update(|_, cx| appearance::palette(cx).accent);
        cx.update(|_, cx| appearance::set_macos_system_accent_for_test(Some(0xff2d55), cx));
        app.update_in(&mut cx, |app, window, cx| {
            app.settings.system_accent = true;
            app.apply_appearance(window, cx);
        });
        let after_palette = cx.update(|_, cx| appearance::palette(cx));
        assert_ne!(after_palette.accent, before_accent);
        assert_eq!(after_palette.readability_issues(), Vec::new());
    }

    #[gpui::test]
    async fn open_app_window_post_open_runs_after_root_is_installed(cx: &mut TestAppContext) {
        cx.executor().allow_parking();
        crate::views::tests::init_app(cx);
        let handle = cx
            .update(|cx| {
                open_app_window(
                    WindowLaunch {
                        initial: None,
                        preferences: Preferences::default(),
                        tab_session: repository_tabs::Session::default(),
                        activity: activity::State::default(),
                        recovery_drafts: recovery_drafts::State::default(),
                        cascade_index: 0,
                        post_open: Some(Box::new(|this, window, cx| {
                            this.about(window, cx);
                        })),
                    },
                    cx,
                )
            })
            .expect("open_app_window with About post_open succeeds after Root::new");
        let has_dialog = cx.update(|cx| {
            gpui::AnyWindowHandle::from(handle)
                .update(cx, |_, window, cx| window.has_active_dialog(cx))
                .unwrap()
        });
        assert!(has_dialog, "About dialog opened cleanly after Root::new");
    }
}
