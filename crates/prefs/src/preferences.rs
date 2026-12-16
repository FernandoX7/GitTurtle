//! User preferences live outside inspected repositories. Loading is read-only;
//! Writes merge the latest stored recents/settings before atomic replacement.
//! A single application executor serializes these operations off the UI thread.

use crate::{
    columns::ColumnSettings,
    project_library::{ProjectGroup, ProjectLibrary, ProjectNode},
};
use anyhow::{Context, Result, ensure};
use gitturtle_theme::{
    CODE_TEXT_RANGE, DEFAULT_CODE_TEXT_SIZE, DEFAULT_INTERFACE_TEXT_SIZE, Density,
    INTERFACE_TEXT_RANGE, Palette, ThemeChoice,
    custom::{
        CustomTheme, ResolvedTheme, ThemeSelection, TokenKind, built_in_from_key, fallback_base,
        format_hex, parse_hex, validate_theme_name,
    },
};
use serde::{Deserialize, Serialize, de::IgnoredAny};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
};

const MAX_RECENT: usize = 10;
/// Custom project names outlive the ten recent entries, so they are bounded
/// separately. Reaching the limit refuses a new name instead of evicting one.
const MAX_PROJECT_NAMES: usize = 128;
pub use gitturtle_theme::MAX_PROJECT_NAME_BYTES;
const MAX_SETTINGS_BYTES: u64 = 8 * 1024 * 1024;
/// Custom themes are user-authored, so reaching the limit refuses a new theme
/// instead of evicting one, and a stored section above it refuses later writes.
pub use gitturtle_theme::MAX_CUSTOM_THEMES;
/// The store version this build writes. Every earlier version still loads.
const STORE_VERSION: u32 = 6;
static TEMP_SEQUENCE: AtomicU64 = AtomicU64::new(0);
/// The settings a missing store stands for. Launch fixes them once for the desktop
/// ([`Preferences::load_at_launch`]); until then, and in tests, a missing store has the
/// defaults.
static FIRST_LAUNCH: OnceLock<AppSettings> = OnceLock::new();

/// Supported diff display tab widths.
pub const ALLOWED_TAB_WIDTHS: [u8; 3] = [2, 4, 8];
pub const DEFAULT_TAB_WIDTH: u8 = 4;
/// Maximum stored explicit custom user commands.
pub const MAX_CUSTOM_COMMANDS: usize = 32;
pub const MAX_CUSTOM_COMMAND_ARGS: usize = 32;
pub const MAX_CUSTOM_COMMAND_ARG_BYTES: usize = 1024;
pub const MAX_CODE_FONT_BYTES: usize = 256;

/// Diff algorithm preference for patch generation and text review.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DiffAlgorithmPref {
    Myers,
    Histogram,
    /// Patience is the default and catch-all for unknown stored values.
    #[default]
    #[serde(other)]
    Patience,
}

impl DiffAlgorithmPref {
    pub const ALL: [Self; 3] = [Self::Patience, Self::Myers, Self::Histogram];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Patience => "Patience",
            Self::Myers => "Myers",
            Self::Histogram => "Histogram",
        }
    }
}

/// Where an explicit custom user command may be invoked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CustomCommandScope {
    Repository,
    Commit,
    Branch,
    File,
}

impl CustomCommandScope {
    pub const ALL: [Self; 4] = [Self::Repository, Self::Commit, Self::Branch, Self::File];

    pub const fn label(self) -> &'static str {
        match self {
            Self::Repository => "Repository",
            Self::Commit => "Commit",
            Self::Branch => "Branch",
            Self::File => "File",
        }
    }
}

/// An explicit user-defined command invoked directly as `(program, args)` —
/// never through a shell interpreter and never automatically on passive events.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CustomCommand {
    pub id: String,
    pub name: String,
    pub program: String,
    pub args: Vec<String>,
    pub scopes: Vec<CustomCommandScope>,
    /// When set, the command appears only in that canonical repository root.
    pub repository_path: Option<PathBuf>,
    pub confirm: bool,
}

impl Default for CustomCommand {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            program: String::new(),
            args: Vec::new(),
            scopes: vec![CustomCommandScope::Repository],
            repository_path: None,
            confirm: true,
        }
    }
}

impl CustomCommand {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.id.is_empty()
                && self.id.len() <= 64
                && self
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "Custom command id must use 1 to 64 ASCII letters, digits, '-' or '_'"
        );
        let name = self.name.trim();
        ensure!(
            !name.is_empty() && name.len() <= 64 && !name.chars().any(char::is_control),
            "Custom command name must be 1 to 64 visible bytes without control characters"
        );
        let program = self.program.trim();
        ensure!(
            !program.is_empty()
                && program.len() <= MAX_CUSTOM_COMMAND_ARG_BYTES
                && !program.chars().any(char::is_control),
            "Custom command program must be a non-empty executable name or absolute path of at most 1,024 bytes"
        );
        // Reject repository-relative executable paths (such as `./script.sh` or
        // `bin/tool`) so opening an untrusted repository cannot hijack a global
        // custom command via `current_dir`. Allow either an absolute path
        // without `..` components or a bare executable name resolved on PATH.
        if program.starts_with('/') {
            let valid_abs = std::path::Path::new(program)
                .components()
                .all(|c| !matches!(c, std::path::Component::ParentDir));
            ensure!(
                valid_abs && !program.contains('\\'),
                "Custom command absolute path cannot contain parent-directory traversal"
            );
        } else {
            ensure!(
                !program.contains(['/', '\\'])
                    && !program.starts_with('.')
                    && !program.starts_with('-'),
                "Custom command program must be an absolute path or bare executable name (no relative paths)"
            );
        }
        ensure!(
            self.args.len() <= MAX_CUSTOM_COMMAND_ARGS,
            "Custom command supports at most {MAX_CUSTOM_COMMAND_ARGS} arguments"
        );
        for arg in &self.args {
            ensure!(
                arg.len() <= MAX_CUSTOM_COMMAND_ARG_BYTES && !arg.contains(['\0', '\n', '\r']),
                "Custom command arguments must be at most 1,024 bytes without NUL or newline characters"
            );
        }
        ensure!(
            !self.scopes.is_empty(),
            "Custom command must apply to at least one scope"
        );
        if let Some(path) = &self.repository_path {
            let text = path.to_string_lossy();
            ensure!(
                !text.is_empty() && text.len() <= 4096 && !text.contains(['\0', '\n', '\r']),
                "Custom command repository path is invalid"
            );
        }
        Ok(())
    }

    /// Expand supported placeholders (`{repo}`, `{branch}`, `{commit}`, `{path}`
    /// and `$REPO`, `$BRANCH`, `$SHA`, `$FILE`) inside one fixed argv item in a
    /// single pass. Substitution happens strictly per argument — never through
    /// a shell — and refuses control characters, path traversal, or untrusted
    /// values that would inject leading CLI options.
    pub fn expand_arg(
        template: &str,
        repo: &str,
        branch: Option<&str>,
        commit: Option<&str>,
        path: Option<&str>,
    ) -> Result<String> {
        const MAX_EXPANDED_ARG_BYTES: usize = 4096;
        let check_clean = |label: &str, value: &str| -> Result<()> {
            ensure!(
                !value.chars().any(char::is_control),
                "Custom command {label} value contains control characters"
            );
            Ok(())
        };
        let mut out = String::with_capacity(template.len());
        let bytes = template.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let rest = &template[i..];
            let at_start = out.is_empty() && i == 0;
            let matched = if rest.starts_with("{repo}") {
                Some((6, "repository path", Some(repo), false))
            } else if rest.starts_with("{branch}") {
                Some((8, "branch", branch, true))
            } else if rest.starts_with("{commit}") {
                Some((8, "commit", commit, true))
            } else if rest.starts_with("{path}") {
                Some((6, "file path", path, true))
            } else if rest.starts_with("$REPO")
                && !matches!(
                    bytes.get(i + 5),
                    Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
                )
            {
                Some((5, "repository path", Some(repo), false))
            } else if rest.starts_with("$BRANCH")
                && !matches!(
                    bytes.get(i + 7),
                    Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
                )
            {
                Some((7, "branch", branch, true))
            } else if rest.starts_with("$SHA")
                && !matches!(
                    bytes.get(i + 4),
                    Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
                )
            {
                Some((4, "commit", commit, true))
            } else if rest.starts_with("$FILE")
                && !matches!(
                    bytes.get(i + 5),
                    Some(b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'_')
                )
            {
                Some((5, "file path", path, true))
            } else {
                None
            };

            if let Some((len, label, maybe_val, untrusted)) = matched {
                let value = match (label, maybe_val) {
                    (_, Some(v)) => v,
                    ("branch", None) => anyhow::bail!("This command requires an active branch"),
                    ("commit", None) => anyhow::bail!("This command requires a selected commit"),
                    ("file path", None) => anyhow::bail!("This command requires a selected file"),
                    (_, None) => anyhow::bail!("Missing value for {label}"),
                };
                check_clean(label, value)?;
                if label == "commit" {
                    ensure!(
                        matches!(value.len(), 40 | 64)
                            && value.bytes().all(|b| b.is_ascii_hexdigit()),
                        "Selected commit identifier is not a valid hex object ID"
                    );
                } else if label == "file path" {
                    let p = std::path::Path::new(value);
                    ensure!(
                        !value.is_empty()
                            && !p.is_absolute()
                            && p.components().all(|c| !matches!(
                                c,
                                std::path::Component::ParentDir
                                    | std::path::Component::RootDir
                                    | std::path::Component::Prefix(_)
                            )),
                        "Selected file path must be repository-relative"
                    );
                }
                if untrusted && at_start && value.starts_with('-') {
                    anyhow::bail!(
                        "Refusing to expand {label} starting with '-' at the beginning of an argument"
                    );
                }
                ensure!(
                    out.len().saturating_add(value.len()) <= MAX_EXPANDED_ARG_BYTES,
                    "Expanded custom command argument exceeds 4,096 bytes"
                );
                out.push_str(value);
                i += len;
            } else if let Some(ch) = rest.chars().next() {
                ensure!(
                    out.len().saturating_add(ch.len_utf8()) <= MAX_EXPANDED_ARG_BYTES,
                    "Expanded custom command argument exceeds 4,096 bytes"
                );
                out.push(ch);
                i += ch.len_utf8();
            } else {
                break;
            }
        }
        ensure!(
            !out.contains('\0'),
            "Expanded custom command argument contains a NUL byte"
        );
        Ok(out)
    }
}

pub fn normalize_tab_width(width: u8) -> u8 {
    match width {
        0..=2 => 2,
        3..=5 => 4,
        _ => 8,
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppSettings {
    /// A built-in selection keeps the version-5 bare string (`"nord"`); a custom
    /// theme is stored as `{"custom": id}`.
    pub theme: ThemeSelection,
    pub follow_system: bool,
    /// macOS: tint the active theme's accent controls with the macOS system
    /// accent color (`NSColor.controlAccentColor`), fitted to contrast rules.
    pub system_accent: bool,
    pub external_editor: String,
    pub external_terminal: String,
    pub columns: ColumnSettings,
    pub density: Density,
    pub graph_spacing: u8,
    pub navigation_width: f32,
    pub inspector_width: f32,
    pub interface_text_size: u8,
    pub code_text_size: u8,
    /// Linux: draw code in the desktop's fontconfig `monospace` family when
    /// it loads and is monospace; the bundled DejaVu Sans Mono otherwise.
    pub system_code_font: bool,
    /// Explicit user-selected monospace font family on macOS and Linux.
    /// Empty means use `system_code_font` (Linux) or the platform default.
    pub code_font: String,
    /// Soft-wrap long lines in Unified and single-side diff/source viewers.
    pub diff_word_wrap: bool,
    /// Visual tab stop width (2, 4, or 8 spaces) in code and diff editors.
    pub tab_width: u8,
    /// Diff algorithm used for patch generation and text comparison.
    pub diff_algorithm: DiffAlgorithmPref,
    /// Explicit user-defined commands (global or per-repository).
    pub custom_commands: Vec<CustomCommand>,
    /// Settings' Reduce motion: follow the desktop's (or macOS's) reduced
    /// motion, or turn it on or off whatever the desktop asks
    /// (`native_accessibility::sync_preferences`).
    pub reduce_motion: DisplayChoice,
    /// Settings' Increase contrast: follow the desktop's (or macOS's)
    /// request for more contrast, or turn More contrast on or off whatever
    /// the desktop asks.
    pub increase_contrast: DisplayChoice,
    pub reopen_last: bool,
    pub default_branch: String,
    /// Show the project list on the far left of the window.
    pub project_pane: bool,
    pub project_pane_width: f32,
    /// Linux: user dismissed the one-time informational note about a passwordless
    /// `Default_keyring.keyring` in the GitHub connection pane.
    pub linux_plaintext_keyring_note_dismissed: bool,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme: ThemeSelection::default(),
            follow_system: false,
            system_accent: false,
            external_editor: String::new(),
            external_terminal: String::new(),
            columns: ColumnSettings::default(),
            density: Density::default(),
            graph_spacing: 20,
            navigation_width: 220.,
            inspector_width: 320.,
            interface_text_size: DEFAULT_INTERFACE_TEXT_SIZE,
            code_text_size: DEFAULT_CODE_TEXT_SIZE,
            system_code_font: false,
            code_font: String::new(),
            diff_word_wrap: false,
            tab_width: DEFAULT_TAB_WIDTH,
            diff_algorithm: DiffAlgorithmPref::Patience,
            custom_commands: Vec::new(),
            reduce_motion: DisplayChoice::Follow,
            increase_contrast: DisplayChoice::Follow,
            reopen_last: true,
            default_branch: "main".into(),
            project_pane: false,
            project_pane_width: 240.,
            linux_plaintext_keyring_note_dismissed: false,
        }
    }
}

/// A display preference the person can leave to the desktop or decide
/// themselves. Stored as `"follow"`, `"on"` or `"off"`; a value this build
/// does not know loads as [`Self::Follow`]. The fields holding it were added
/// to version 6 without a version bump: a store without them loads as
/// Follow, and an older build reads a newer store and saves it without them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DisplayChoice {
    On,
    Off,
    /// Whatever the desktop (macOS's accessibility settings, or the Linux
    /// desktop's settings portal) asks. Last, as serde's catch-all must be.
    #[default]
    #[serde(other)]
    Follow,
}

impl DisplayChoice {
    /// The order Settings offers them in.
    pub const ALL: [Self; 3] = [Self::Follow, Self::On, Self::Off];

    /// Whether the preference is on with the desktop's answer, `desktop`:
    /// `None` while following a desktop that has not answered, when the
    /// caller leaves the preference as it is.
    pub fn resolve(self, desktop: Option<bool>) -> Option<bool> {
        match self {
            Self::Follow => desktop,
            Self::On => Some(true),
            Self::Off => Some(false),
        }
    }
}

impl AppSettings {
    /// The settings a first launch starts with on this desktop. On a Linux desktop running
    /// Omarchy they follow it ([`Self::omarchy_first_launch`]); elsewhere they are the
    /// defaults.
    pub fn for_first_launch() -> Self {
        #[cfg(target_os = "linux")]
        if gitturtle_theme::omarchy::desktop_runs_omarchy() {
            return Self::omarchy_first_launch();
        }
        Self::default()
    }

    /// The defaults with the Omarchy theme and the desktop's monospace font, so the first
    /// window already matches the desktop's colors and code font. Either can be changed in
    /// Settings like any other default.
    #[cfg(any(target_os = "linux", test, feature = "test-support"))]
    pub fn omarchy_first_launch() -> Self {
        Self {
            theme: ThemeSelection::Omarchy,
            system_code_font: true,
            ..Self::default()
        }
    }

    /// The rule for the stored selection as it is, given whether the desktop
    /// appearance is light (`system_is_light`).
    pub fn resolved_theme(
        &self,
        system_is_light: bool,
        custom_themes: &[CustomTheme],
    ) -> ResolvedTheme {
        self.resolve_selection(self.theme, system_is_light, custom_themes)
    }

    /// The theme to apply for `selection`. Without following the system this is
    /// the selection's palette; a custom id missing from `custom_themes` resolves
    /// to the default theme. Following the system, a light appearance selects
    /// Braden and a dark one keeps a dark selection (built-in or custom) and
    /// otherwise Midnight. The Omarchy theme follows the desktop instead,
    /// whatever `follow_system` says.
    pub fn resolve_selection(
        &self,
        selection: ThemeSelection,
        system_is_light: bool,
        custom_themes: &[CustomTheme],
    ) -> ResolvedTheme {
        let chosen = selection.resolve(custom_themes);
        if !self.follow_system || chosen.selection == ThemeSelection::Omarchy {
            return chosen;
        }
        if system_is_light {
            ResolvedTheme::built_in(ThemeChoice::Daylight)
        } else if chosen.is_light {
            ResolvedTheme::built_in(ThemeChoice::Midnight)
        } else {
            chosen
        }
    }

    pub fn normalize(&mut self) {
        self.columns.normalize();
        self.graph_spacing = self.graph_spacing.clamp(12, 32);
        self.navigation_width = if self.navigation_width.is_finite() {
            self.navigation_width.clamp(180., 360.)
        } else {
            220.
        };
        self.inspector_width = if self.inspector_width.is_finite() {
            self.inspector_width.clamp(280., 480.)
        } else {
            320.
        };
        self.project_pane_width = if self.project_pane_width.is_finite() {
            self.project_pane_width.clamp(180., 360.)
        } else {
            240.
        };
        self.interface_text_size = self
            .interface_text_size
            .clamp(*INTERFACE_TEXT_RANGE.start(), *INTERFACE_TEXT_RANGE.end());
        self.code_text_size = self
            .code_text_size
            .clamp(*CODE_TEXT_RANGE.start(), *CODE_TEXT_RANGE.end());
        self.tab_width = normalize_tab_width(self.tab_width);
        let trimmed_font = self.code_font.trim();
        if trimmed_font.len() != self.code_font.len() {
            self.code_font = trimmed_font.to_owned();
        }
        if self.code_font.len() > MAX_CODE_FONT_BYTES
            || self.code_font.chars().any(char::is_control)
        {
            self.code_font.clear();
        }
        self.custom_commands.truncate(MAX_CUSTOM_COMMANDS);
        self.custom_commands
            .retain(|command| command.validate().is_ok());
    }

    /// Validate an explicit settings edit before persistence. This is only the
    /// preference boundary; Git operations still validate their actual targets.
    pub fn validate(&self) -> Result<()> {
        ensure!(
            INTERFACE_TEXT_RANGE.contains(&self.interface_text_size)
                && CODE_TEXT_RANGE.contains(&self.code_text_size),
            "Choose interface text from 11 to 18 points and code text from 10 to 24 points"
        );
        ensure!(
            ALLOWED_TAB_WIDTHS.contains(&self.tab_width),
            "Tab width must be 2, 4, or 8 spaces"
        );
        ensure!(
            self.code_font.len() <= MAX_CODE_FONT_BYTES
                && !self.code_font.chars().any(char::is_control),
            "Code font family must be at most 256 bytes without control characters"
        );
        ensure!(
            self.custom_commands.len() <= MAX_CUSTOM_COMMANDS,
            "At most {MAX_CUSTOM_COMMANDS} custom commands can be saved"
        );
        let mut seen_ids = HashSet::with_capacity(self.custom_commands.len());
        for command in &self.custom_commands {
            command.validate()?;
            ensure!(
                seen_ids.insert(command.id.as_str()),
                "Duplicate custom command id '{}'",
                command.id
            );
        }
        ensure!(
            self.external_editor.len() <= 4096
                && !self.external_editor.contains(['\0', '\n', '\r']),
            "Editor must be an application name or executable path of at most 4,096 bytes"
        );
        ensure!(
            self.external_terminal.len() <= 4096
                && !self.external_terminal.contains(['\0', '\n', '\r']),
            "Terminal must be an application name or executable path of at most 4,096 bytes"
        );
        let branch = &self.default_branch;
        ensure!(
            !branch.is_empty() && branch.len() <= 255,
            "Default branch must contain between 1 and 255 bytes"
        );
        ensure!(
            !branch.starts_with('-')
                && branch != "@"
                && branch != "HEAD"
                && !branch.ends_with('.')
                && !branch.contains("..")
                && !branch.contains("@{")
                && !branch
                    .bytes()
                    .any(|byte| byte <= b' ' || byte == 0x7f || b"~^:?*[\\".contains(&byte))
                && branch.split('/').all(|part| !part.is_empty()
                    && !part.starts_with('.')
                    && !part.ends_with(".lock")),
            "Default branch must be a valid Git branch name, such as main or team/main"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct CommitDraft {
    pub title: String,
    pub description: String,
}

impl CommitDraft {
    /// Only the separator is supplied by the application. Whitespace, comment
    /// lines, Markdown, and trailing newlines belong to the user's message.
    pub fn message(&self) -> String {
        if self.description.is_empty() {
            self.title.clone()
        } else {
            format!("{}\n\n{}", self.title, self.description)
        }
    }

    pub fn is_empty(&self) -> bool {
        self.title.is_empty() && self.description.is_empty()
    }
}

/// Persisted main window geometry, display identity, and zoom/fullscreen state.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowGeometry {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub maximized: bool,
    pub fullscreen: bool,
    pub display_uuid: Option<String>,
}

impl Default for WindowGeometry {
    fn default() -> Self {
        Self {
            x: 0.,
            y: 0.,
            width: 1480.,
            height: 980.,
            maximized: false,
            fullscreen: false,
            display_uuid: None,
        }
    }
}

impl WindowGeometry {
    /// Clamps persisted dimensions and coordinates into safe finite ranges so
    /// corrupt or extreme values can never open an unusable or off-bounds window.
    pub fn sanitized(&self) -> Option<Self> {
        if !self.x.is_finite()
            || !self.y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
        {
            return None;
        }
        let width = self.width.clamp(460., 16_384.);
        let height = self.height.clamp(420., 16_384.);
        let x = self.x.clamp(-32_768., 32_768.);
        let y = self.y.clamp(-32_768., 32_768.);
        let display_uuid = self
            .display_uuid
            .as_ref()
            .map(|id| id.trim())
            .filter(|id| {
                !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_graphic())
            })
            .map(str::to_owned);
        Some(Self {
            x,
            y,
            width,
            height,
            maximized: self.maximized,
            fullscreen: self.fullscreen,
            display_uuid,
        })
    }
}

#[derive(Clone, Debug, Default)]
pub struct Preferences {
    pub recent_repositories: Vec<PathBuf>,
    pub settings: AppSettings,
    pub commit_drafts: HashMap<PathBuf, CommitDraft>,
    /// Display names chosen by the user, keyed by canonical worktree root.
    /// These rename a project in the client only; no folder is ever moved.
    pub project_names: HashMap<PathBuf, String>,
    /// Known projects and the user's groups for the project list pane.
    pub project_library: ProjectLibrary,
    /// User-authored themes, in saved order. Empty for stores before version 6.
    pub custom_themes: Vec<CustomTheme>,
    /// Last saved main window geometry and display identity, if recorded.
    pub window_geometry: Option<WindowGeometry>,
}

/// `Themes` is the saved section's type. Only a failed load reads the store
/// again with `IgnoredAny` there, to tell a refused `custom_themes` section
/// from a failure elsewhere in the file.
#[derive(Serialize, Deserialize)]
struct StoredPreferences<Themes = StoredCustomThemes> {
    version: u32,
    #[serde(default)]
    recent_repositories: Vec<StoredPath>,
    #[serde(default)]
    settings: AppSettings,
    #[serde(default)]
    commit_drafts: Vec<StoredDraft>,
    #[serde(default)]
    project_names: Vec<StoredProjectName>,
    #[serde(default)]
    project_library: Vec<StoredNode>,
    #[serde(default)]
    custom_themes: Themes,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    window_geometry: Option<WindowGeometry>,
}

/// The saved `custom_themes` section. Reading keeps at most one entry past
/// [`MAX_CUSTOM_THEMES`] and skips the rest without parsing them as themes, so
/// an oversized section costs no more memory than a full one and
/// `validate_custom_themes` refuses it with the bound, exactly as it refuses a
/// section one entry over it.
#[derive(Default, Serialize)]
#[serde(transparent)]
struct StoredCustomThemes(Vec<StoredCustomTheme>);

impl<'de> Deserialize<'de> for StoredCustomThemes {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = StoredCustomThemes;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("a list of custom themes")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Self::Value, A::Error> {
                let mut themes = Vec::new();
                while themes.len() <= MAX_CUSTOM_THEMES {
                    let Some(theme) = access.next_element()? else {
                        return Ok(StoredCustomThemes(themes));
                    };
                    themes.push(theme);
                }
                while access.next_element::<IgnoredAny>()?.is_some() {}
                Ok(StoredCustomThemes(themes))
            }
        }
        deserializer.deserialize_seq(Visitor)
    }
}

/// One saved custom theme. The 21 tokens are lowercase `#rrggbb` strings keyed
/// like the export document, so the section stays readable and hand-repairable.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredCustomTheme {
    id: u32,
    name: String,
    /// `None` when the store names a base this build does not know, such as a
    /// built-in added by a newer release that still writes version 6.
    #[serde(deserialize_with = "known_base")]
    base: Option<ThemeChoice>,
    tokens: StoredTokens,
}

/// `ThemeChoice` reads any unknown string as Midnight, which would make a light
/// theme's reset target dark. Keep the unknown case visible so loading can use
/// the same lightness fallback as import; a non-string base is still refused.
fn known_base<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<ThemeChoice>, D::Error> {
    Ok(built_in_from_key(&String::deserialize(deserializer)?))
}

impl StoredCustomTheme {
    fn from_theme(theme: &CustomTheme) -> Self {
        Self {
            id: theme.id,
            name: theme.name.clone(),
            base: Some(theme.base),
            tokens: StoredTokens(theme.palette),
        }
    }

    fn into_theme(self) -> CustomTheme {
        let palette = self.tokens.0;
        CustomTheme {
            id: self.id,
            name: self.name,
            base: self.base.unwrap_or_else(|| fallback_base(palette)),
            palette,
        }
    }
}

/// Every token exactly once, as `#rrggbb`. A repeated, unknown, missing or
/// malformed token fails the whole store rather than being dropped or defaulted.
struct StoredTokens(Palette);

impl Serialize for StoredTokens {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(Some(TokenKind::ALL.len()))?;
        for kind in TokenKind::ALL {
            map.serialize_entry(kind.key(), &format_hex(self.0.get(kind)))?;
        }
        map.end()
    }
}

impl<'de> Deserialize<'de> for StoredTokens {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> serde::de::Visitor<'de> for Visitor {
            type Value = StoredTokens;
            fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str("an object of #rrggbb theme tokens")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut access: A,
            ) -> Result<Self::Value, A::Error> {
                use serde::de::Error;
                let mut palette = ThemeChoice::default().palette();
                let mut seen = HashSet::new();
                while let Some((key, value)) = access.next_entry::<String, String>()? {
                    let kind = TokenKind::from_key(&key)
                        .ok_or_else(|| A::Error::custom(format!("unknown theme token {key:?}")))?;
                    if !seen.insert(kind) {
                        return Err(A::Error::custom(format!("repeated theme token {key:?}")));
                    }
                    let color = value
                        .starts_with('#')
                        .then(|| parse_hex(&value))
                        .flatten()
                        .ok_or_else(|| {
                            A::Error::custom(format!("theme token {key:?} is not #rrggbb"))
                        })?;
                    palette.set(kind, color);
                }
                if let Some(missing) = TokenKind::ALL.into_iter().find(|kind| !seen.contains(kind))
                {
                    return Err(A::Error::custom(format!(
                        "missing theme token {:?}",
                        missing.key()
                    )));
                }
                Ok(StoredTokens(palette))
            }
        }
        deserializer.deserialize_map(Visitor)
    }
}

/// The bounds a custom-theme section must meet both when it is saved and when it
/// is loaded: at most [`MAX_CUSTOM_THEMES`] entries, unique ids, and names that
/// pass `validate_theme_name` (one line, 1-128 bytes, not a built-in label,
/// unique ignoring case).
pub fn validate_custom_themes(themes: &[CustomTheme]) -> std::result::Result<(), String> {
    if themes.len() > MAX_CUSTOM_THEMES {
        return Err(format!(
            "Up to {MAX_CUSTOM_THEMES} custom themes can be saved. Delete one before adding another."
        ));
    }
    let mut ids = HashSet::new();
    for (index, theme) in themes.iter().enumerate() {
        if !ids.insert(theme.id) {
            return Err(format!("Two custom themes share the id {}.", theme.id));
        }
        validate_theme_name(&theme.name, &themes[..index], None)?;
    }
    Ok(())
}

/// The context of a load refused by the saved `custom_themes` section. Every
/// save rereads the store first, so each one reports it; the section can only
/// be repaired outside the app, so the message names the file and the section.
fn custom_themes_refusal(path: &Path) -> String {
    format!(
        "Invalid saved custom themes. Repair or remove the custom_themes section of {}",
        path.display()
    )
}

/// The saved project list. An externally tagged enum keeps each line of the
/// settings file readable while the byte-safe path form stays available.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum StoredNode {
    Group(StoredGroup),
    Project { path: StoredPath },
}

#[derive(Serialize, Deserialize)]
struct StoredGroup {
    id: u32,
    name: String,
    #[serde(default)]
    collapsed: bool,
    #[serde(default)]
    nodes: Vec<StoredNode>,
}

impl StoredNode {
    fn from_node(node: &ProjectNode) -> Self {
        match node {
            ProjectNode::Group(group) => Self::Group(StoredGroup {
                id: group.id,
                name: group.name.clone(),
                collapsed: group.collapsed,
                nodes: group.nodes.iter().map(Self::from_node).collect(),
            }),
            ProjectNode::Project(path) => Self::Project {
                path: StoredPath::from_path(path),
            },
        }
    }

    fn into_node(self) -> ProjectNode {
        match self {
            Self::Group(group) => ProjectNode::Group(ProjectGroup {
                id: group.id,
                name: group.name,
                collapsed: group.collapsed,
                nodes: group.nodes.into_iter().map(Self::into_node).collect(),
            }),
            Self::Project { path } => ProjectNode::Project(path.into_path()),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct StoredProjectName {
    path: StoredPath,
    name: String,
}

#[derive(Serialize, Deserialize)]
struct StoredDraft {
    worktree: StoredPath,
    draft: CommitDraft,
}

// JSON strings keep ordinary settings readable. Unix filenames can contain
// arbitrary bytes, so use a lossless representation for those paths only.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredPath {
    Text(String),
    #[cfg(unix)]
    Bytes {
        unix_bytes: Vec<u8>,
    },
}

impl StoredPath {
    fn from_path(path: &Path) -> Self {
        if let Some(text) = path.to_str() {
            return Self::Text(text.to_owned());
        }
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            Self::Bytes {
                unix_bytes: path.as_os_str().as_bytes().to_vec(),
            }
        }
        #[cfg(not(unix))]
        Self::Text(path.to_string_lossy().into_owned())
    }

    fn into_path(self) -> PathBuf {
        match self {
            Self::Text(text) => PathBuf::from(text),
            #[cfg(unix)]
            Self::Bytes { unix_bytes } => {
                use std::{ffi::OsString, os::unix::ffi::OsStringExt};
                PathBuf::from(OsString::from_vec(unix_bytes))
            }
        }
    }
}

impl Preferences {
    /// Launch's read of the store, before the application starts; `main` is its only caller.
    /// Missing, invalid, or unavailable preferences do not prevent startup. Loading does not
    /// create a settings directory or modify a settings file. A missing store is a first
    /// launch: it has `AppSettings::for_first_launch`, and every later write that still finds
    /// no store keeps those settings, so the first save records the desktop's defaults rather
    /// than the built-in ones.
    pub fn load_at_launch() -> Self {
        let Ok(path) = settings_path() else {
            return Self::default();
        };
        Self::load_at_launch_from(&path, &FIRST_LAUNCH, AppSettings::for_first_launch)
    }

    /// The store as tests left it, or the defaults; it never fixes the first-launch settings.
    #[cfg(any(test, feature = "test-support"))]
    pub fn load() -> Self {
        settings_path()
            .and_then(|path| Self::load_from(&path))
            .unwrap_or_default()
    }

    /// [`Self::load_at_launch`] from `path`, fixing `first_launch` with `desktop` when no
    /// store exists.
    fn load_at_launch_from(
        path: &Path,
        first_launch: &OnceLock<AppSettings>,
        desktop: impl FnOnce() -> AppSettings,
    ) -> Self {
        match Self::load_from(path) {
            Ok(preferences) => preferences,
            Err(error) if is_missing(&error) => Self::missing(first_launch.get_or_init(desktop)),
            Err(_) => Self::default(),
        }
    }

    /// A store that does not exist yet: nothing remembered, and `settings`.
    fn missing(settings: &AppSettings) -> Self {
        Self {
            settings: settings.clone(),
            ..Self::default()
        }
    }

    pub fn last_repository(&self) -> Option<PathBuf> {
        self.recent_repositories.first().cloned()
    }

    /// Remember an existing path. Canonicalization deduplicates symlink aliases.
    /// A persistence failure leaves the previous in-memory list intact.
    pub fn remember_repository(&mut self, path: &Path) -> Result<()> {
        self.remember_at(path, &settings_path()?)
    }

    /// Run on the same serialized executor as recent-repository updates. Read
    /// the latest recents now, not from a possibly stale UI preferences snapshot.
    pub fn save_settings(settings: &AppSettings) -> Result<Self> {
        Self::save_settings_at(settings, &settings_path()?)
    }

    /// Persist window bounds, maximized/fullscreen state, and display identity
    /// on the serialized preference executor without overwriting concurrent
    /// edits to other preference sections.
    pub fn save_window_geometry(geometry: &WindowGeometry) -> Result<Self> {
        Self::save_window_geometry_at(geometry, &settings_path()?)
    }

    fn save_window_geometry_at(geometry: &WindowGeometry, settings: &Path) -> Result<Self> {
        let mut next = Self::load_for_write(settings)?;
        next.window_geometry = geometry.sanitized();
        next.save_to(settings)?;
        Ok(next)
    }

    /// Clear the saved recent-repositories list (used by macOS File → Open Recent → Clear Menu).
    pub fn clear_recent_repositories() -> Result<Self> {
        Self::clear_recent_repositories_at(&settings_path()?)
    }

    fn clear_recent_repositories_at(settings: &Path) -> Result<Self> {
        let mut next = Self::load_for_write(settings)?;
        next.recent_repositories.clear();
        next.save_to(settings)?;
        Ok(next)
    }

    /// Save or clear one project's display name. `None` restores the folder
    /// name. This runs on the serialized preference executor beside recents,
    /// and merges into the latest stored file rather than a UI snapshot.
    pub fn save_project_name(path: &Path, name: Option<&str>) -> Result<Self> {
        Self::save_project_name_at(path, name, &settings_path()?)
    }

    fn save_project_name_at(path: &Path, name: Option<&str>, settings: &Path) -> Result<Self> {
        ensure!(
            path.is_absolute(),
            "A project path must be absolute to carry a name"
        );
        let mut next = Self::load_for_write(settings)?;
        match name {
            Some(name) => {
                let name = name.trim();
                validate_project_name(name).map_err(anyhow::Error::msg)?;
                ensure!(
                    next.project_names.contains_key(path)
                        || next.project_names.len() < MAX_PROJECT_NAMES,
                    "Up to {MAX_PROJECT_NAMES} projects can carry a custom name. Restore a folder name before adding another."
                );
                next.project_names.insert(path.to_owned(), name.to_owned());
            }
            None => {
                next.project_names.remove(path);
            }
        }
        next.save_to(settings)?;
        Ok(next)
    }

    /// Replace the saved project list. The caller edits a loaded copy, and
    /// this writer validates the result before it reaches the settings file.
    pub fn save_project_library(library: &ProjectLibrary) -> Result<Self> {
        Self::save_project_library_at(library, &settings_path()?)
    }

    fn save_project_library_at(library: &ProjectLibrary, settings: &Path) -> Result<Self> {
        library.validate().map_err(anyhow::Error::msg)?;
        let mut next = Self::load_for_write(settings)?;
        next.project_library = library.clone();
        next.save_to(settings)?;
        Ok(next)
    }

    /// Replace the saved custom themes. Run this on the serialized preference
    /// executor: it rereads the disk store and replaces only this section, so
    /// settings, recents, drafts, names and the project list saved since the
    /// caller loaded its copy survive. A section outside the bounds is refused.
    // The theme editor submits this; until it lands, tests are the only callers.
    pub fn save_custom_themes(themes: &[CustomTheme]) -> Result<Self> {
        Self::save_custom_themes_at(themes, &settings_path()?)
    }

    fn save_custom_themes_at(themes: &[CustomTheme], settings: &Path) -> Result<Self> {
        let themes: Vec<CustomTheme> = themes
            .iter()
            .map(|theme| CustomTheme {
                name: theme.name.trim().to_owned(),
                ..theme.clone()
            })
            .collect();
        validate_custom_themes(&themes).map_err(anyhow::Error::msg)?;
        let mut next = Self::load_for_write(settings)?;
        next.custom_themes = themes;
        next.save_to(settings)?;
        Ok(next)
    }

    /// Keys must be canonical worktree roots resolved during repository
    /// discovery. Do not key drafts by a branch, common Git directory, or the
    /// initially requested folder: linked worktrees need independent drafts.
    pub fn save_commit_drafts(drafts: &HashMap<PathBuf, CommitDraft>) -> Result<()> {
        Self::save_commit_drafts_at(drafts, &settings_path()?)
    }

    fn save_commit_drafts_at(drafts: &HashMap<PathBuf, CommitDraft>, path: &Path) -> Result<()> {
        let mut next = Self::load_for_write(path)?;
        for (worktree, draft) in drafts {
            ensure!(worktree.is_absolute(), "Draft worktree must be absolute");
            if draft.is_empty() {
                next.commit_drafts.remove(worktree);
            } else {
                next.commit_drafts.insert(worktree.clone(), draft.clone());
            }
        }
        next.save_to(path)
    }

    fn load_from(path: &Path) -> Result<Self> {
        let bytes = read_store(path, MAX_SETTINGS_BYTES)?;
        let stored: StoredPreferences = match serde_json::from_slice(&bytes) {
            Ok(stored) => stored,
            // The rest of the store parses, so the custom themes refused it.
            Err(error)
                if serde_json::from_slice::<StoredPreferences<IgnoredAny>>(&bytes).is_ok() =>
            {
                return Err(error).with_context(|| custom_themes_refusal(path));
            }
            Err(error) => return Err(error.into()),
        };
        ensure!(
            (1..=STORE_VERSION).contains(&stored.version),
            "Unsupported settings version"
        );
        let mut seen = HashSet::new();
        let recent_repositories: Vec<PathBuf> = stored
            .recent_repositories
            .into_iter()
            .map(StoredPath::into_path)
            .filter(|path| path.is_absolute() && seen.insert(path.clone()))
            .take(MAX_RECENT)
            .collect();
        let mut settings = stored.settings;
        settings.normalize();
        if settings.validate().is_err() {
            settings.default_branch = AppSettings::default().default_branch;
        }
        // Unlike recents, names are user-authored data. Refuse a malformed or
        // oversized section instead of silently dropping entries when an
        // unrelated settings, recent-repository, or draft save rewrites it.
        ensure!(
            stored.project_names.len() <= MAX_PROJECT_NAMES,
            "Too many saved project names"
        );
        let mut project_names = HashMap::new();
        for stored in stored.project_names {
            let path = stored.path.into_path();
            ensure!(path.is_absolute(), "Saved project path must be absolute");
            let name = stored.name.trim();
            validate_project_name(name)
                .map_err(anyhow::Error::msg)
                .context("Invalid saved project name")?;
            ensure!(
                project_names.insert(path, name.to_owned()).is_none(),
                "Duplicate saved project name path"
            );
        }
        // Groups are user-authored too. Refuse a malformed section rather than
        // letting an unrelated write replace the project list with an empty one.
        let mut project_library = ProjectLibrary {
            nodes: stored
                .project_library
                .into_iter()
                .map(StoredNode::into_node)
                .collect(),
        };
        project_library
            .validate()
            .map_err(anyhow::Error::msg)
            .context("Invalid saved project list")?;
        // Custom themes are user-authored as well: a malformed token, repeated id
        // or name, or more than the bound fails the load so later saves refuse
        // instead of rewriting the file without them, each with the same
        // `custom_themes_refusal`. Stores before version 6 have no section and
        // load with none.
        let custom_themes: Vec<CustomTheme> = stored
            .custom_themes
            .0
            .into_iter()
            .map(|stored| {
                let mut theme = stored.into_theme();
                theme.name = theme.name.trim().to_owned();
                theme
            })
            .collect();
        validate_custom_themes(&custom_themes)
            .map_err(anyhow::Error::msg)
            .with_context(|| custom_themes_refusal(path))?;
        // A store written before the project list starts from the recents, so
        // the pane is useful at once. An emptied list stays empty afterwards.
        if stored.version < 5 {
            for path in &recent_repositories {
                project_library.remember(path);
            }
        }
        Ok(Self {
            recent_repositories,
            settings,
            project_library,
            commit_drafts: stored
                .commit_drafts
                .into_iter()
                .filter_map(|stored| {
                    let path = stored.worktree.into_path();
                    (path.is_absolute() && !stored.draft.is_empty()).then_some((path, stored.draft))
                })
                .collect(),
            project_names,
            custom_themes,
            window_geometry: stored
                .window_geometry
                .as_ref()
                .and_then(WindowGeometry::sanitized),
        })
    }

    fn load_for_write(path: &Path) -> Result<Self> {
        Self::load_for_write_with(path, FIRST_LAUNCH.get())
    }

    /// A missing store has the settings launch fixed for it, when it fixed any.
    fn load_for_write_with(path: &Path, first_launch: Option<&AppSettings>) -> Result<Self> {
        match Self::load_from(path) {
            Ok(preferences) => Ok(preferences),
            Err(error) if is_missing(&error) => {
                Ok(first_launch.map_or_else(Self::default, Self::missing))
            }
            Err(error) => Err(error).context("Read current preferences before saving"),
        }
    }

    fn save_settings_at(settings: &AppSettings, path: &Path) -> Result<Self> {
        settings.validate()?;
        let mut next = Self::load_for_write(path)?;
        next.settings = settings.clone();
        next.settings.normalize();
        next.save_to(path)?;
        Ok(next)
    }

    fn remember_at(&mut self, path: &Path, settings: &Path) -> Result<()> {
        let path = path
            .canonicalize()
            .context("Resolve recent repository path")?;
        let current = Self::load_for_write(settings)?;
        let mut recent_repositories = vec![path.clone()];
        let mut seen = HashSet::from([path.clone()]);
        recent_repositories.extend(
            current
                .recent_repositories
                .iter()
                .filter(|path| path.is_absolute() && seen.insert((*path).clone()))
                .take(MAX_RECENT - 1)
                .cloned(),
        );
        let mut project_library = current.project_library;
        // Opening a project is how the pane learns about it. The recent list
        // is bounded at ten; the pane keeps the rest of the user's projects.
        project_library.remember(&path);
        let next = Self {
            recent_repositories,
            settings: current.settings,
            commit_drafts: current.commit_drafts,
            project_names: current.project_names,
            project_library,
            custom_themes: current.custom_themes,
            window_geometry: current.window_geometry,
        };
        next.save_to(settings)?;
        *self = next;
        Ok(())
    }

    fn save_to(&self, path: &Path) -> Result<()> {
        let stored: StoredPreferences = StoredPreferences {
            version: STORE_VERSION,
            recent_repositories: self
                .recent_repositories
                .iter()
                .map(|path| StoredPath::from_path(path))
                .collect(),
            settings: self.settings.clone(),
            project_names: {
                let mut entries: Vec<_> = self.project_names.iter().collect();
                entries.sort_by_key(|(path, _)| *path);
                entries
                    .into_iter()
                    .map(|(path, name)| StoredProjectName {
                        path: StoredPath::from_path(path),
                        name: name.clone(),
                    })
                    .collect()
            },
            project_library: self
                .project_library
                .nodes
                .iter()
                .map(StoredNode::from_node)
                .collect(),
            custom_themes: StoredCustomThemes(
                self.custom_themes
                    .iter()
                    .map(StoredCustomTheme::from_theme)
                    .collect(),
            ),
            commit_drafts: {
                let mut entries: Vec<_> = self.commit_drafts.iter().collect();
                entries.sort_by_key(|(path, _)| *path);
                entries
                    .into_iter()
                    .filter(|(_, draft)| !draft.is_empty())
                    .map(|(path, draft)| StoredDraft {
                        worktree: StoredPath::from_path(path),
                        draft: draft.clone(),
                    })
                    .collect()
            },
            window_geometry: self
                .window_geometry
                .as_ref()
                .and_then(WindowGeometry::sanitized),
        };
        let mut bytes = serde_json::to_vec_pretty(&stored)?;
        bytes.push(b'\n');
        ensure!(
            bytes.len() as u64 <= MAX_SETTINGS_BYTES,
            "Settings are too large"
        );
        atomic_write(path, &bytes).context("Save preferences")
    }
}

/// The name a project shows when the user has not chosen one. Filenames can
/// hold arbitrary bytes, so fall back to the whole path rather than dropping it.
pub fn directory_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned()
}

/// A display name is presentation only: it needs to fit on one line and stay
/// distinguishable from an empty field. It is never used as a filesystem path.
pub fn validate_project_name(name: &str) -> std::result::Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name for this project, or restore its folder name.".into());
    }
    if name.len() > MAX_PROJECT_NAME_BYTES {
        return Err(format!(
            "Use a project name of at most {MAX_PROJECT_NAME_BYTES} bytes."
        ));
    }
    if name
        .chars()
        .any(|character| character.is_control() || matches!(character, '\u{2028}' | '\u{2029}'))
    {
        return Err("Use a project name on a single line, without control characters.".into());
    }
    Ok(())
}

fn absolute_environment_path(name: &str) -> Option<PathBuf> {
    std::env::var_os(name)
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
}

/// Where a save dialog starts before the user navigates: their home folder,
/// or the working directory when the environment names none. An exported
/// document is the user's file, so this is only the dialog's starting point.
pub fn home_directory() -> PathBuf {
    #[cfg(unix)]
    let home = absolute_environment_path("HOME");
    #[cfg(not(unix))]
    let home = absolute_environment_path("USERPROFILE");
    home.filter(|home| home.is_dir())
        .or_else(|| std::env::current_dir().ok())
        .unwrap_or_else(|| PathBuf::from("."))
}

/// The store does not exist yet, as opposed to one that cannot be read or used.
fn is_missing(error: &anyhow::Error) -> bool {
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(|error| error.kind() == std::io::ErrorKind::NotFound)
}

#[cfg(not(any(test, feature = "test-support")))]
pub fn settings_path() -> Result<PathBuf> {
    #[cfg(target_os = "macos")]
    let directory = absolute_environment_path("HOME")
        .map(|home| home.join("Library/Application Support/GitTurtle"));
    #[cfg(all(unix, not(target_os = "macos")))]
    let directory = absolute_environment_path("XDG_CONFIG_HOME")
        .or_else(|| absolute_environment_path("HOME").map(|home| home.join(".config")))
        .map(|config| config.join("gitturtle"));
    #[cfg(not(unix))]
    let directory = absolute_environment_path("APPDATA").map(|appdata| appdata.join("GitTurtle"));
    directory
        .map(|directory| directory.join("preferences.json"))
        .ok_or_else(|| anyhow::anyhow!("The user settings directory is unavailable"))
}

// Full-app tests run real background and quit-time preference writes. Each test
// thread owns an isolated directory, inherited by its serial executors, so
// concurrent fixtures cannot overwrite each other's read/merge/write stores.
#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TEST_SETTINGS_DIRECTORY: std::cell::RefCell<Option<std::sync::Arc<test_directories::TestDirectory>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn test_settings_directory() -> std::sync::Arc<test_directories::TestDirectory> {
    TEST_SETTINGS_DIRECTORY.with(|directory| {
        directory
            .borrow_mut()
            .get_or_insert_with(|| {
                std::sync::Arc::new(test_directories::TestDirectory::new("settings"))
            })
            .clone()
    })
}

/// Gives this thread a new, empty settings directory. A `#[gpui::test]` runs
/// every seed on one thread, so the next seed's window would otherwise read
/// the stores the last one saved, its recent projects among them. Executors
/// started before keep the directory they inherited until they finish.
#[cfg(any(test, feature = "test-support"))]
pub fn fresh_test_settings_directory() {
    TEST_SETTINGS_DIRECTORY.with(|directory| directory.borrow_mut().take());
}

#[cfg(any(test, feature = "test-support"))]
pub fn inherit_test_settings_directory(directory: std::sync::Arc<test_directories::TestDirectory>) {
    TEST_SETTINGS_DIRECTORY.with(|current| *current.borrow_mut() = Some(directory));
}

/// Temporary directories for app tests, every one inside a single root per
/// test process, which goes when the process exits.
///
/// A test's directory can outlive the test: its serial executors inherit it,
/// and a test app's executors can wait for work that never comes until the
/// process ends. A process exits without dropping what its other threads hold
/// (thread-local destructors run only on threads that finish), so a directory
/// that only its last owner's drop removes stayed behind, one or more for
/// every run. Each process therefore keeps one root,
/// `gitturtle-app-tests-<pid>-<suffix>` in the system's temporary directory,
/// and names each directory in it by a process-wide sequence, never by pid and
/// time alone. A directory still goes when its last holder drops it; the root
/// goes in an `atexit` hook, which runs on Linux and macOS whenever the process
/// exits through `exit`, as libtest does when it returns from `main` or calls
/// `process::exit` after a failure, whatever its other threads still hold.
///
/// A process killed by a signal or a runner's timeout runs no hook, so the
/// first directory of every later process removes the roots no live process
/// owns ([`remove_abandoned`]). Each root holds a lock file its process keeps
/// locked until it ends, and the kernel releases that lock however it ends: a
/// root whose lock can be taken is abandoned. Unlike the pid in the name, the
/// lock holds across reused pids and across pid namespaces that share the
/// temporary directory. A root is staged under its own prefix and renamed into
/// place only once locked, so a process killed in between leaves a staged
/// root: the sweep takes one once it last changed before the sweeping process
/// started, and only while it holds the root's lock, which it makes if the
/// root has none yet, renaming the root to a tombstone before it removes it.
/// A process that loses its staged root that way fails at its lock and stages
/// another.
#[cfg(any(test, feature = "test-support"))]
pub mod test_directories {
    #[cfg(target_os = "linux")]
    use std::time::Duration;
    use std::{
        fs, io,
        path::{Path, PathBuf},
        sync::{
            OnceLock,
            atomic::{AtomicU64, Ordering},
        },
        time::SystemTime,
    };

    const PREFIX: &str = "gitturtle-app-tests-";
    const STAGING: &str = ".gitturtle-app-tests-staging-";
    /// A staged root a sweep took, renamed out of its owner's reach.
    const REMOVING: &str = ".gitturtle-app-tests-removing-";
    const LOCK: &str = ".lock";

    struct Root {
        path: PathBuf,
        /// Locked for the life of the process, never dropped.
        _lock: fs::File,
    }

    static ROOT: OnceLock<Root> = OnceLock::new();
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);

    /// A directory for one test in this process's root, removed when it drops
    /// and, if something still holds it, with the root when the process exits.
    #[derive(Debug)]
    pub struct TestDirectory(PathBuf);

    impl TestDirectory {
        /// A new, empty directory named `<sequence>-<label>`.
        pub fn new(label: &str) -> Self {
            Self(until_exit(label))
        }

        pub fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            remove_tree(&self.0);
        }
    }

    /// A new, empty directory named `<sequence>-<label>` that stays until the
    /// root goes at exit, for files that work still running after a test
    /// writes: a save makes its folder again, so one aimed at a directory the
    /// test removed would otherwise bring it back outside the root.
    pub fn until_exit(label: &str) -> PathBuf {
        let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
        let path = root().join(format!("{sequence}-{label}"));
        fs::create_dir(&path).expect("create a test directory");
        path
    }

    fn root() -> &'static Path {
        &ROOT
            .get_or_init(|| {
                let temporary = std::env::temp_dir();
                remove_abandoned(&temporary);
                let root = create_root(&temporary);
                // SAFETY: `remove_root` takes nothing and cannot unwind; a panic in
                // an `extern "C"` function aborts instead.
                let registered = unsafe { libc::atexit(remove_root) };
                assert_eq!(registered, 0, "register the test root's removal at exit");
                root
            })
            .path
    }

    /// This process's root, locked. Another process's sweep can take a staged
    /// root before its lock is held ([`remove_abandoned`]); the attempt then
    /// fails at the lock or the rename, and the next one stages another.
    fn create_root(temporary: &Path) -> Root {
        let mut failure = None;
        for _ in 0..8 {
            match stage_root(temporary) {
                Ok(root) => return root,
                Err(error) => failure = Some(error),
            }
        }
        panic!("create the test root: {failure:?}");
    }

    fn stage_root(temporary: &Path) -> io::Result<Root> {
        let staged = tempfile::Builder::new()
            .prefix(STAGING)
            .tempdir_in(temporary)?;
        let lock = fs::File::create(staged.path().join(LOCK))?;
        lock.try_lock().map_err(io::Error::other)?;
        let suffix = staged
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix(STAGING))
            .ok_or_else(|| io::Error::other("a staged root name"))?
            .to_owned();
        let path = temporary.join(format!("{PREFIX}{}-{suffix}", std::process::id()));
        fs::rename(staged.path(), &path)?;
        let _ = staged.keep();
        Ok(Root { path, _lock: lock })
    }

    extern "C" fn remove_root() {
        if let Some(root) = ROOT.get() {
            // A worker still saving can recreate a folder while the tree goes.
            for _ in 0..3 {
                remove_tree(&root.path);
                if fs::symlink_metadata(&root.path).is_err() {
                    break;
                }
            }
        }
    }

    /// Removes the roots in `temporary` that no live process owns: those whose
    /// lock this process can take, and those without one, which a worker still
    /// saving made again while its exiting process removed its root. A staged
    /// root, which a process killed between staging and placing its root
    /// leaves with or without its lock, goes once it last changed before this
    /// process started (a newer one may be a live process's that has not
    /// taken its lock yet) and only while this sweep holds its lock, made if
    /// missing ([`staged_lock`]), renamed to a tombstone first; tombstones,
    /// which no process holds, go too. It skips links, other users' entries
    /// and names without a pid, which older builds used and which no rule
    /// tells dead from live.
    fn remove_abandoned(temporary: &Path) {
        let Ok(entries) = fs::read_dir(temporary) else {
            return;
        };
        let started = process_start();
        for entry in entries.flatten() {
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let staged = name.starts_with(STAGING);
            let removing = name.starts_with(REMOVING);
            if !staged && !removing && !named_by_pid(name) {
                continue;
            }
            // Not followed: a link's metadata is the link's.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if !metadata.is_dir() || !owned(&metadata) {
                continue;
            }
            if staged && !metadata.modified().is_ok_and(|modified| modified < started) {
                continue;
            }
            let path = entry.path();
            let remove = |path: &Path| {
                BEFORE_REMOVAL.with(|hook| {
                    if let Some(hook) = hook.borrow().as_ref() {
                        hook(path);
                    }
                });
                remove_tree(path);
            };
            if removing {
                // A sweep's tombstone: no process holds one.
                remove(&path);
                continue;
            }
            if staged {
                // Taken only under its lock, made if missing, and renamed to
                // a tombstone before anything in it goes. Its owner places it
                // only once it holds that lock, so it cannot while this sweep
                // holds it; once renamed, the owner's lock under the staged
                // name fails to open, so it stages another. Removing the
                // folder in place could unlink a lock the owner made after
                // the sweep's own lock went, and the owner would place a
                // root without one.
                if let Some(_lock) = staged_lock(&path) {
                    let sequence = SEQUENCE.fetch_add(1, Ordering::Relaxed);
                    let tombstone =
                        temporary.join(format!("{REMOVING}{}-{sequence}", std::process::id()));
                    if fs::rename(&path, &tombstone).is_ok() {
                        remove(&tombstone);
                    }
                }
                continue;
            }
            match fs::File::open(path.join(LOCK)) {
                Ok(lock) => {
                    if lock.try_lock().is_ok() {
                        remove(&path);
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => remove(&path),
                Err(_) => {}
            }
        }
    }

    /// What [`BEFORE_REMOVAL`] runs, given the folder about to go.
    type BeforeRemoval = Box<dyn Fn(&Path)>;

    thread_local! {
        /// Runs on the sweeping thread just before the sweep removes a
        /// folder, where a test stands in for the folder's owner.
        static BEFORE_REMOVAL: std::cell::RefCell<Option<BeforeRemoval>> =
            const { std::cell::RefCell::new(None) };
    }

    /// The lock of the staged root at `path`, made if it is missing and taken,
    /// or `None` while another process holds it.
    fn staged_lock(path: &Path) -> Option<fs::File> {
        let lock = fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(path.join(LOCK))
            .ok()?;
        lock.try_lock().ok()?;
        Some(lock)
    }

    /// Whether `name` is a placed root's, `gitturtle-app-tests-<pid>-<suffix>`.
    fn named_by_pid(name: &str) -> bool {
        name.strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once('-'))
            .is_some_and(|(pid, _)| {
                !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit())
            })
    }

    /// When this process started, or a time before that: Linux reads it from
    /// `/proc/self/stat`, which rounds down to a clock tick.
    #[cfg(target_os = "linux")]
    fn process_start() -> SystemTime {
        let now = SystemTime::now();
        let age = || -> Option<Duration> {
            let stat = fs::read_to_string("/proc/self/stat").ok()?;
            // Field 22, `starttime`, in clock ticks since boot; the fields after
            // the name's closing parenthesis start at 3.
            let ticks: u64 = stat[stat.rfind(')')? + 1..]
                .split_whitespace()
                .nth(19)?
                .parse()
                .ok()?;
            // SAFETY: `sysconf` has no preconditions.
            let per_second = u64::try_from(unsafe { libc::sysconf(libc::_SC_CLK_TCK) })
                .ok()
                .filter(|&per_second| per_second > 0)?;
            let mut boot = libc::timespec {
                tv_sec: 0,
                tv_nsec: 0,
            };
            // SAFETY: writes the clock `starttime` counts on into a local.
            if unsafe { libc::clock_gettime(libc::CLOCK_BOOTTIME, &mut boot) } != 0 {
                return None;
            }
            let since_boot = Duration::new(
                u64::try_from(boot.tv_sec).ok()?,
                u32::try_from(boot.tv_nsec).ok()?,
            );
            let at = Duration::from_secs(ticks / per_second)
                + Duration::from_nanos((ticks % per_second) * 1_000_000_000 / per_second);
            since_boot.checked_sub(at)
        };
        age().and_then(|age| now.checked_sub(age)).unwrap_or(now)
    }

    /// Elsewhere the sweep's own time stands in, later than the start: a live
    /// process whose staged root this sweep takes stages another
    /// ([`create_root`]).
    #[cfg(not(target_os = "linux"))]
    fn process_start() -> SystemTime {
        SystemTime::now()
    }

    #[cfg(unix)]
    fn owned(metadata: &fs::Metadata) -> bool {
        use std::os::unix::fs::MetadataExt;
        // SAFETY: `getuid` has no preconditions and cannot fail.
        metadata.uid() == unsafe { libc::getuid() }
    }

    #[cfg(not(unix))]
    fn owned(_: &fs::Metadata) -> bool {
        true
    }

    /// Removes `path`, making its folders writable first if a test left one
    /// read-only, as captured copies are.
    fn remove_tree(path: &Path) {
        if fs::remove_dir_all(path).is_ok() || fs::symlink_metadata(path).is_err() {
            return;
        }
        make_writable(path);
        let _ = fs::remove_dir_all(path);
    }

    /// Makes the folder at `path` and the folders under it writable for their
    /// owner. Each is changed from its parent's descriptor without following
    /// a link and listed from its own descriptor, so a link swapped in after
    /// a check is never changed through and cannot hide a folder's entries.
    /// Links stay as they are.
    fn make_writable(path: &Path) {
        #[cfg(unix)]
        {
            use std::os::unix::{ffi::OsStrExt, fs::OpenOptionsExt};
            let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
                return;
            };
            let Ok(name) = std::ffi::CString::new(name.as_bytes()) else {
                return;
            };
            if let Ok(parent) = fs::OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_DIRECTORY)
                .open(parent)
            {
                make_entry_writable(&parent, &name);
            }
        }
        #[cfg(not(unix))]
        let _ = path;
    }

    /// Makes the folder `name` in the open folder `parent`, and the folders
    /// under it, writable. It is changed before it is opened, so one without
    /// read or search permission opens too, by name and without following a
    /// link: an entry swapped for a link since the check is refused on Linux
    /// and changed itself, never its target, on macOS.
    #[cfg(unix)]
    fn make_entry_writable(parent: &fs::File, name: &std::ffi::CStr) {
        use std::os::fd::{AsRawFd, FromRawFd};
        let mut status = std::mem::MaybeUninit::<libc::stat>::uninit();
        // SAFETY: fills a local `stat` for a NUL-terminated name relative to
        // an open folder.
        let found = unsafe {
            libc::fstatat(
                parent.as_raw_fd(),
                name.as_ptr(),
                status.as_mut_ptr(),
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        // SAFETY: `fstatat` filled `status` when it returned 0.
        if found != 0 || unsafe { status.assume_init() }.st_mode & libc::S_IFMT != libc::S_IFDIR {
            return;
        }
        // SAFETY: a NUL-terminated name relative to an open folder.
        let _ = unsafe {
            libc::fchmodat(
                parent.as_raw_fd(),
                name.as_ptr(),
                0o700,
                libc::AT_SYMLINK_NOFOLLOW,
            )
        };
        // SAFETY: opens a NUL-terminated name relative to an open folder.
        let opened = unsafe {
            libc::openat(
                parent.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if opened >= 0 {
            // SAFETY: `openat` returned a new descriptor that nothing else owns.
            make_tree_writable(&unsafe { fs::File::from_raw_fd(opened) });
        }
    }

    /// Makes the folders in the open folder `directory` writable.
    #[cfg(unix)]
    fn make_tree_writable(directory: &fs::File) {
        for name in entry_names(directory) {
            make_entry_writable(directory, &name);
        }
    }

    /// The names in the open folder `directory`, read from its own
    /// descriptor rather than a path a link could take over.
    #[cfg(unix)]
    fn entry_names(directory: &fs::File) -> Vec<std::ffi::CString> {
        use std::os::fd::AsRawFd;
        let mut names = Vec::new();
        // SAFETY: duplicates an open descriptor for `fdopendir`, which owns
        // the copy once it succeeds; `closedir` closes it.
        let copy = unsafe { libc::fcntl(directory.as_raw_fd(), libc::F_DUPFD_CLOEXEC, 0) };
        if copy < 0 {
            return names;
        }
        // SAFETY: as above.
        let stream = unsafe { libc::fdopendir(copy) };
        if stream.is_null() {
            // SAFETY: `fdopendir` failed, so the copy is still this call's.
            unsafe { libc::close(copy) };
            return names;
        }
        loop {
            // SAFETY: reads the open stream; each entry stays valid until the
            // next read, and its name is copied before then.
            let entry = unsafe { libc::readdir(stream) };
            if entry.is_null() {
                break;
            }
            // SAFETY: `d_name` holds a NUL-terminated name.
            let name = unsafe { std::ffi::CStr::from_ptr((*entry).d_name.as_ptr()) };
            if name != c"." && name != c".." {
                names.push(name.to_owned());
            }
        }
        // SAFETY: closes the stream `fdopendir` opened, and the copy with it.
        unsafe { libc::closedir(stream) };
        names
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use core::prelude::v1::test;
        use std::{
            io::{BufRead, BufReader, Read},
            process::{Command, Stdio},
        };

        /// Names the part a child process of this test binary plays.
        const CHILD: &str = "GITTURTLE_TEST_DIRECTORIES_CHILD";
        const HOLD: &str = "hold";
        const WAIT: &str = "wait";

        /// This test binary running only [`child`], with `temporary` as its system
        /// temporary directory.
        fn child_process(temporary: &Path, part: &str) -> Command {
            let mut command = Command::new(std::env::current_exe().expect("this test binary"));
            command
                .args([
                    "--exact",
                    "preferences::test_directories::tests::child",
                    "--nocapture",
                    "--test-threads=1",
                ])
                .env("TMPDIR", temporary)
                .env(CHILD, part)
                .stdin(Stdio::null())
                .stdout(Stdio::piped());
            command
        }

        fn names(directory: &Path) -> Vec<String> {
            let mut names: Vec<_> = fs::read_dir(directory)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }

        /// Runs only in a child process of the tests below. Holding its settings
        /// directory in an executor that never finishes, as a test app's do, it
        /// writes a preference and returns; waiting, it reports its root and waits
        /// until its parent closes its input or kills it. What it reports lands on
        /// the line where libtest named the test, so the parent finds its marker
        /// anywhere in a line.
        #[test]
        fn child() {
            let Some(part) = std::env::var_os(CHILD) else {
                return;
            };
            let directory = crate::preferences::test_settings_directory();
            if part == HOLD {
                // Spawn a long-lived worker thread holding the Arc<TestDirectory>, matching SerialExecutor.
                let held_dir = directory.clone();
                let _ = std::thread::spawn(move || {
                    let _keep = held_dir;
                    loop {
                        std::thread::park();
                    }
                });
                crate::preferences::atomic_write(
                    &crate::preferences::settings_path().unwrap(),
                    b"{}",
                )
                .unwrap();
                println!("HELD {}", directory.path().display());
            } else {
                println!("WAITING {}", directory.path().parent().unwrap().display());
                let _ = std::io::stdin().read_to_end(&mut Vec::new());
            }
        }

        #[test]
        fn a_process_leaves_no_directory_behind_whatever_its_executors_still_hold() {
            let temporary = TestDirectory::new("temporary");
            let output = child_process(temporary.path(), HOLD).output().unwrap();
            let output = String::from_utf8(output.stdout).unwrap();
            assert!(output.contains("test result: ok. 1 passed"), "{output}");
            let held = output
                .lines()
                .find_map(|line| line.split_once("HELD ").map(|(_, held)| held))
                .expect("the child's settings directory");
            assert!(Path::new(held).starts_with(temporary.path()), "{held}");
            assert!(held.ends_with("-settings"), "{held}");
            assert_eq!(names(temporary.path()), Vec::<String>::new());
        }

        #[test]
        fn a_killed_process_root_goes_with_the_next_sweep_and_a_live_one_stays() {
            let temporary = TestDirectory::new("temporary");
            let mut waiting = child_process(temporary.path(), WAIT)
                .stdin(Stdio::piped())
                .spawn()
                .unwrap();
            let root = BufReader::new(waiting.stdout.take().unwrap())
                .lines()
                .map_while(Result::ok)
                .find_map(|line| {
                    line.split_once("WAITING ")
                        .map(|(_, root)| PathBuf::from(root))
                })
                .expect("the waiting child's root");
            let name = root.file_name().unwrap().to_str().unwrap().to_owned();
            let pid = waiting.id().to_string();
            assert!(name.starts_with(&format!("{PREFIX}{pid}-")), "{name}");
            // Left by a worker that saved while its process removed its root.
            let unlocked = format!("{PREFIX}1-unlocked");
            fs::create_dir(temporary.path().join(&unlocked)).unwrap();
            // An older build's, without a pid.
            let older = format!("{PREFIX}AbC123");
            fs::create_dir(temporary.path().join(&older)).unwrap();

            remove_abandoned(temporary.path());
            assert_eq!(names(temporary.path()), vec![name, older.clone()]);

            waiting.kill().unwrap();
            waiting.wait().unwrap();
            assert!(root.is_dir(), "a killed process runs no exit hook");
            remove_abandoned(temporary.path());
            assert_eq!(names(temporary.path()), vec![older]);
        }

        fn set_modified(path: &Path, time: SystemTime) {
            fs::File::open(path).unwrap().set_modified(time).unwrap();
        }

        #[test]
        fn the_sweep_takes_staged_roots_no_live_process_holds_once_older_than_this_process() {
            let temporary = TestDirectory::new("temporary");
            let staged = |name: &str| {
                let path = temporary.path().join(format!("{STAGING}{name}"));
                fs::create_dir(&path).unwrap();
                path
            };
            // Killed after staging, before its lock; and before its rename.
            let unlocked = staged("unlocked");
            let lock_free = staged("lock-free");
            fs::File::create(lock_free.join(LOCK)).unwrap();
            let held = staged("held");
            let lock = fs::File::create(held.join(LOCK)).unwrap();
            lock.try_lock().unwrap();
            // As a live process leaves one between staging and its lock.
            let newer = staged("newer");
            // A tombstone another sweep left: no process holds one.
            fs::create_dir(temporary.path().join(format!("{REMOVING}left"))).unwrap();
            let day = std::time::Duration::from_secs(86_400);
            for path in [&unlocked, &lock_free, &held] {
                set_modified(path, SystemTime::now() - day);
            }
            set_modified(&newer, SystemTime::now() + day);
            #[cfg(unix)]
            {
                let elsewhere = temporary.path().join("elsewhere");
                fs::create_dir(&elsewhere).unwrap();
                set_modified(&elsewhere, SystemTime::now() - day);
                std::os::unix::fs::symlink(
                    &elsewhere,
                    temporary.path().join(format!("{STAGING}link")),
                )
                .unwrap();
            }

            remove_abandoned(temporary.path());
            let mut expected = vec![format!("{STAGING}held"), format!("{STAGING}newer")];
            if cfg!(unix) {
                expected.extend([format!("{STAGING}link"), "elsewhere".to_owned()]);
            }
            expected.sort();
            assert_eq!(names(temporary.path()), expected);
            drop(lock);
        }

        /// The sweep takes a staged root only while it holds the root's
        /// lock and renames it to a tombstone before removing anything, so
        /// its owner, going on once the sweep holds the lock, cannot even
        /// make its lock under the staged name and never places the root.
        #[test]
        fn a_staged_root_goes_only_under_its_lock_so_a_live_owner_cannot_place_it() {
            let temporary = TestDirectory::new("temporary");
            // An owner between staging and its lock, its folder older than
            // this process.
            let staged = temporary.path().join(format!("{STAGING}live"));
            fs::create_dir(&staged).unwrap();
            set_modified(
                &staged,
                SystemTime::now() - std::time::Duration::from_secs(86_400),
            );
            let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
            let record = seen.clone();
            BEFORE_REMOVAL.with(|hook| {
                *hook.borrow_mut() = Some(Box::new(move |path: &Path| {
                    // As `stage_root` goes on: its lock, then the rename once
                    // it holds it.
                    let owner = fs::File::create(staged.join(LOCK))
                        .map(|lock| lock.try_lock().is_ok())
                        .map_err(|error| error.kind());
                    let name = path.file_name().unwrap().to_string_lossy().into_owned();
                    record
                        .borrow_mut()
                        .push((name.starts_with(REMOVING), owner));
                }));
            });
            remove_abandoned(temporary.path());
            BEFORE_REMOVAL.with(|hook| hook.borrow_mut().take());
            assert_eq!(
                *seen.borrow(),
                vec![(true, Err(io::ErrorKind::NotFound))],
                "one removal, a tombstone's, with the owner's lock refused"
            );
            assert_eq!(names(temporary.path()), Vec::<String>::new());
        }

        #[cfg(unix)]
        #[test]
        fn making_a_tree_writable_never_changes_a_link_swapped_in_for_it() {
            use std::os::unix::fs::{PermissionsExt, symlink};
            let temporary = TestDirectory::new("writable");
            let (tree, moved, elsewhere) = (
                temporary.path().join("tree"),
                temporary.path().join("moved"),
                temporary.path().join("elsewhere"),
            );
            for folder in [
                "tree/inner",
                "tree/only-here",
                "tree/unreadable",
                "elsewhere/inner",
            ] {
                fs::create_dir_all(temporary.path().join(folder)).unwrap();
            }
            let opened = fs::File::open(&tree).unwrap();
            // A link takes the tree's place once the walk has opened it.
            fs::rename(&tree, &moved).unwrap();
            symlink(&elsewhere, &tree).unwrap();
            let set = |path: PathBuf, mode| {
                fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap()
            };
            set(moved.join("inner"), 0o500);
            set(moved.join("only-here"), 0o500);
            set(moved.join("unreadable"), 0o000);
            set(elsewhere.join("inner"), 0o500);
            set(elsewhere.clone(), 0o500);
            let modes = |top: &Path, names: &[&str]| {
                names
                    .iter()
                    .map(|name| fs::metadata(top.join(name)).unwrap().permissions().mode() & 0o777)
                    .collect::<Vec<_>>()
            };

            make_tree_writable(&opened);
            assert_eq!(
                modes(&moved, &["inner", "only-here", "unreadable"]),
                [0o700; 3]
            );
            assert_eq!(modes(&elsewhere, &["", "inner"]), [0o500; 2]);
            make_writable(&tree);
            assert_eq!(modes(&elsewhere, &["", "inner"]), [0o500; 2]);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn settings_path() -> Result<PathBuf> {
    Ok(test_settings_directory().path().join("preferences.json"))
}

struct PendingFile(PathBuf);

impl Drop for PendingFile {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

/// Open app data once, reject links and special files, and bound the bytes from
/// that descriptor. A path metadata check alone cannot constrain a later open
/// or a file that grows while it is being read. Nonblocking open also prevents a
/// FIFO from stalling startup or the serialized persistence executor.
pub fn read_store(path: &Path, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut options = OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    #[cfg(not(unix))]
    if !fs::symlink_metadata(path)?.file_type().is_file() {
        return Err(std::io::Error::other(
            "Saved application data must be a regular file",
        ));
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err(std::io::Error::other(
            "Saved application data is not a regular file or exceeds its size limit",
        ));
    }
    read_store_contents(file, limit)
}

fn read_store_contents(reader: impl Read, limit: u64) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    reader
        .take(limit.saturating_add(1))
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(std::io::Error::other(
            "Saved application data exceeds its size limit",
        ));
    }
    Ok(bytes)
}

pub fn atomic_write(path: &Path, bytes: &[u8]) -> Result<()> {
    let directory = path
        .parent()
        .context("Settings path has no parent directory")?;
    ensure!(
        directory.is_absolute(),
        "Settings directory must be absolute"
    );
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(directory)?;
    write_through_temporary(directory, path, bytes, ".preferences", Some(0o600))
}

/// Write a document the user chose a location for, such as an exported theme,
/// through the same temporary-file-and-rename path as application data. Unlike
/// [`atomic_write`] this never creates the folder — the save dialog returns one
/// that exists — and leaves the platform's default permissions, because the
/// user may share what they exported. A refused destination fails before any
/// bytes are written, and a failure after that removes the temporary file, so
/// no partial or truncated document is left behind.
pub fn write_exported_document(path: &Path, bytes: &[u8]) -> Result<()> {
    let directory = path
        .parent()
        .filter(|directory| !directory.as_os_str().is_empty())
        .context("The chosen location has no parent folder")?;
    ensure!(
        directory.is_absolute(),
        "Choose a destination folder with an absolute path"
    );
    write_through_temporary(directory, path, bytes, ".gitturtle-export", None)
        .with_context(|| format!("Could not write to {}", directory.display()))
}

/// Write `bytes` into `directory` under a temporary name and rename it onto
/// `path`, so a reader sees either the previous file or the whole new one.
/// `mode` sets the temporary file's Unix permissions where the data is private.
fn write_through_temporary(
    directory: &Path,
    path: &Path,
    bytes: &[u8],
    prefix: &str,
    mode: Option<u32>,
) -> Result<()> {
    #[cfg(not(unix))]
    let _ = mode;
    // create_new prevents following an existing temporary-file symlink. The
    // final rename occurs on the same filesystem, so readers see a whole file.
    let (pending, mut file) = (0..32)
        .find_map(|_| {
            let sequence = TEMP_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let temporary =
                directory.join(format!("{prefix}.{}.{}.tmp", std::process::id(), sequence));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            if let Some(mode) = mode {
                use std::os::unix::fs::OpenOptionsExt;
                options.mode(mode);
            }
            match options.open(&temporary) {
                Ok(file) => Some(Ok((PendingFile(temporary), file))),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(error) => Some(Err(error)),
            }
        })
        .context("Could not reserve a temporary file beside the destination")??;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(&pending.0, path)?;
    // Best-effort directory sync adds crash durability where supported. The
    // replacement has already succeeded; an unsupported directory sync should
    // not report a failed save to the user.
    if let Ok(directory_file) = File::open(directory) {
        let _ = directory_file.sync_all();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn store_reads_bound_the_descriptor_even_after_observed_file_growth() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("store.json");
        fs::write(&path, b"{}").unwrap();
        let file = File::open(&path).unwrap();
        assert_eq!(file.metadata().unwrap().len(), 2);
        OpenOptions::new()
            .append(true)
            .open(&path)
            .unwrap()
            .write_all(&[b' '; 4096])
            .unwrap();
        assert!(read_store_contents(file, 32).is_err());
        assert!(read_store(&path, 32).is_err());
        fs::write(&path, [b'x'; 32]).unwrap();
        assert_eq!(read_store(&path, 32).unwrap(), [b'x'; 32]);
        assert!(read_store(fixture.path(), 32).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn store_reads_refuse_links_and_fifos_and_saves_preserve_them() {
        use std::{
            ffi::CString,
            os::unix::{ffi::OsStrExt, fs::symlink},
        };

        let fixture = tempfile::tempdir().unwrap();
        let target = fixture.path().join("original.json");
        let original = br#"{"version":3,"settings":{"theme":"daylight"}}"#;
        fs::write(&target, original).unwrap();
        let link = fixture.path().join("linked.json");
        symlink(&target, &link).unwrap();
        let dangling = fixture.path().join("dangling.json");
        symlink(fixture.path().join("absent.json"), &dangling).unwrap();
        let fifo = fixture.path().join("fifo.json");
        let fifo_name = CString::new(fifo.as_os_str().as_bytes()).unwrap();
        // SAFETY: the C string is valid for this call and the disposable path
        // does not exist. No process writes to this FIFO.
        assert_eq!(unsafe { libc::mkfifo(fifo_name.as_ptr(), 0o600) }, 0);
        let start = std::time::Instant::now();
        for path in [&link, &dangling, &fifo] {
            assert!(read_store(path, MAX_SETTINGS_BYTES).is_err());
            assert!(Preferences::save_settings_at(&AppSettings::default(), path).is_err());
        }
        assert!(start.elapsed() < std::time::Duration::from_secs(2));
        assert!(
            fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(
            fs::symlink_metadata(&dangling)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert_eq!(fs::read(target).unwrap(), original);
    }

    #[test]
    fn exported_documents_replace_whole_files_and_leave_nothing_behind_on_failure() {
        let fixture = tempfile::tempdir().unwrap();
        let path = fixture.path().join("sunset.gitturtle-theme.json");
        write_exported_document(&path, b"first\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"first\n");
        // A second export replaces the whole file rather than truncating it.
        write_exported_document(&path, b"second document\n").unwrap();
        assert_eq!(fs::read(&path).unwrap(), b"second document\n");
        assert_eq!(fs::read_dir(fixture.path()).unwrap().count(), 1);

        // A relative or parentless destination is refused before any write.
        assert!(write_exported_document(Path::new("sunset.json"), b"x").is_err());
        // A destination folder that does not exist is refused; the export
        // dialog returns an existing one, and nothing is created here.
        let missing = fixture.path().join("absent").join("theme.json");
        assert!(write_exported_document(&missing, b"x").is_err());
        assert!(!missing.parent().unwrap().exists());

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let locked = fixture.path().join("locked");
            fs::create_dir(&locked).unwrap();
            let destination = locked.join("theme.json");
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o500)).unwrap();
            let refused = write_exported_document(&destination, b"x").unwrap_err();
            fs::set_permissions(&locked, fs::Permissions::from_mode(0o700)).unwrap();
            assert!(
                format!("{refused:#}")
                    .contains(&format!("Could not write to {}", locked.display())),
                "an unwritable folder reports the refused write: {refused:#}"
            );
            // Temp-and-rename: no partial or temporary file is left behind.
            assert_eq!(fs::read_dir(&locked).unwrap().count(), 0);
        }
    }

    #[test]
    fn text_sizes_migrate_independently_and_reject_unsupported_values() {
        let old: AppSettings =
            serde_json::from_str(r#"{"theme":"nord","density":"compact"}"#).unwrap();
        assert_eq!((old.interface_text_size, old.code_text_size), (13, 12));
        let mut changed = old;
        changed.interface_text_size = 18;
        changed.code_text_size = 24;
        changed.validate().unwrap();
        let loaded: AppSettings =
            serde_json::from_str(&serde_json::to_string(&changed).unwrap()).unwrap();
        assert_eq!(loaded, changed);
        assert_eq!(loaded.theme, ThemeSelection::BuiltIn(ThemeChoice::Nord));
        assert_eq!(loaded.density, Density::Compact);
        changed.interface_text_size = 0;
        changed.code_text_size = 255;
        assert!(changed.validate().is_err());
        changed.normalize();
        assert_eq!(
            (changed.interface_text_size, changed.code_text_size),
            (11, 24)
        );
        changed.validate().unwrap();
    }

    /// The Omarchy theme round-trips in the version-6 store as the bare string
    /// "omarchy" beside every other setting. A build without it, whose selection
    /// is a built-in or a custom reference, reads the same settings object with
    /// that string as Midnight and every other setting intact.
    #[test]
    fn an_omarchy_selection_round_trips_and_older_builds_keep_the_other_settings() {
        let directory = TestDirectory::new();
        let path = directory.0.join("preferences.json");
        let saved = Preferences {
            settings: AppSettings {
                theme: ThemeSelection::Omarchy,
                density: Density::Compact,
                graph_spacing: 24,
                interface_text_size: 15,
                code_text_size: 14,
                external_editor: "code".into(),
                default_branch: "trunk".into(),
                project_pane: true,
                ..AppSettings::default()
            },
            ..Preferences::default()
        };
        saved.save_to(&path).unwrap();
        let stored: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["version"], STORE_VERSION);
        assert_eq!(stored["settings"]["theme"], "omarchy");
        assert_eq!(
            Preferences::load_from(&path).unwrap().settings,
            saved.settings
        );

        #[derive(Deserialize)]
        #[serde(untagged)]
        enum OlderSelection {
            Custom {
                #[expect(dead_code, reason = "only its shape matters")]
                custom: u32,
            },
            BuiltIn(ThemeChoice),
        }
        #[derive(Deserialize)]
        struct OlderSettings {
            theme: OlderSelection,
            #[serde(flatten)]
            rest: AppSettings,
        }
        let older: OlderSettings = serde_json::from_value(stored["settings"].clone()).unwrap();
        assert!(matches!(
            older.theme,
            OlderSelection::BuiltIn(ThemeChoice::Midnight)
        ));
        assert_eq!(
            older.rest,
            AppSettings {
                theme: ThemeSelection::default(),
                ..saved.settings
            }
        );
    }

    /// A version-6 store written before Reduce motion and Increase contrast
    /// loads both as Follow, its other settings as stored, and loading writes
    /// nothing: the fields are additive, so no version bump.
    #[test]
    fn a_version_six_store_without_the_display_choices_follows_the_desktop() {
        let directory = TestDirectory::new();
        let path = directory.0.join("preferences.json");
        let original = serde_json::to_vec_pretty(&serde_json::json!({
            "version": 6,
            "settings": {"theme": "nord", "density": "compact", "system_code_font": true},
            "custom_themes": []
        }))
        .unwrap();
        fs::write(&path, &original).unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(
            (
                loaded.settings.reduce_motion,
                loaded.settings.increase_contrast
            ),
            (DisplayChoice::Follow, DisplayChoice::Follow)
        );
        assert_eq!(
            loaded.settings,
            AppSettings {
                theme: ThemeSelection::BuiltIn(ThemeChoice::Nord),
                density: Density::Compact,
                system_code_font: true,
                ..AppSettings::default()
            }
        );
        assert_eq!(fs::read(&path).unwrap(), original, "loading never writes");
    }

    /// "on" and "off" are saved as those strings by a settings save, read back
    /// as they were saved, and carried through by the writers that reread the
    /// store and merge one section (drafts, recents), still at version 6.
    #[test]
    fn display_choices_round_trip_through_a_settings_save_and_every_merge() {
        let directory = TestDirectory::new();
        let path = directory.0.join("preferences.json");
        let project = directory.0.join("project");
        fs::create_dir(&project).unwrap();
        for (motion, contrast) in [
            (DisplayChoice::On, DisplayChoice::Off),
            (DisplayChoice::Off, DisplayChoice::On),
            (DisplayChoice::Follow, DisplayChoice::Follow),
        ] {
            let at = format!("{motion:?} motion, {contrast:?} contrast");
            let settings = AppSettings {
                reduce_motion: motion,
                increase_contrast: contrast,
                density: Density::Compact,
                ..AppSettings::default()
            };
            let saved = Preferences::save_settings_at(&settings, &path).unwrap();
            assert_eq!(saved.settings, settings, "{at}: the save's reply");
            let stored = |path: &Path| -> serde_json::Value {
                serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
            };
            let word = |choice: DisplayChoice| match choice {
                DisplayChoice::Follow => "follow",
                DisplayChoice::On => "on",
                DisplayChoice::Off => "off",
            };
            assert_eq!(stored(&path)["version"], STORE_VERSION, "{at}");
            assert_eq!(
                (
                    &stored(&path)["settings"]["reduce_motion"],
                    &stored(&path)["settings"]["increase_contrast"]
                ),
                (
                    &serde_json::json!(word(motion)),
                    &serde_json::json!(word(contrast))
                ),
                "{at}: stored as words"
            );
            assert_eq!(
                Preferences::load_from(&path).unwrap().settings,
                settings,
                "{at}: read back"
            );
            // Writers of other sections reread the store and keep the choices.
            let mut stale = Preferences::default();
            stale.remember_at(&project, &path).unwrap();
            assert_eq!(stale.settings, settings, "{at}: a recent-project save");
            Preferences::save_commit_drafts_at(
                &HashMap::from([(
                    project.canonicalize().unwrap(),
                    CommitDraft {
                        title: "Draft".into(),
                        description: String::new(),
                    },
                )]),
                &path,
            )
            .unwrap();
            assert_eq!(
                Preferences::load_from(&path).unwrap().settings,
                settings,
                "{at}: after a draft save"
            );
        }
    }

    /// A choice this build does not know, such as a later build's, loads as
    /// Follow beside the other settings, without failing the store or
    /// rewriting it, and the next save goes through.
    #[test]
    fn an_unknown_display_choice_follows_the_desktop_without_failing_the_store() {
        let directory = TestDirectory::new();
        let path = directory.0.join("preferences.json");
        let original = serde_json::to_vec_pretty(&serde_json::json!({
            "version": 6,
            "settings": {
                "theme": "nord",
                "reduce_motion": "sometimes",
                "increase_contrast": "on"
            },
            "custom_themes": []
        }))
        .unwrap();
        fs::write(&path, &original).unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(
            loaded.settings,
            AppSettings {
                theme: ThemeSelection::BuiltIn(ThemeChoice::Nord),
                reduce_motion: DisplayChoice::Follow,
                increase_contrast: DisplayChoice::On,
                ..AppSettings::default()
            }
        );
        assert_eq!(fs::read(&path).unwrap(), original, "loading never writes");
        Preferences::save_commit_drafts_at(&HashMap::new(), &path).unwrap();
        let stored: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["settings"]["reduce_motion"], "follow");
        assert_eq!(stored["settings"]["increase_contrast"], "on");
    }

    /// A missing store is a first launch: it takes the desktop's settings, and a write that
    /// still finds no store (opening the first repository, say) records those, not the
    /// built-in defaults. An existing store, even one on the default theme, keeps its own
    /// settings, and one that cannot be read starts with the defaults without fixing any.
    #[test]
    fn a_first_launch_takes_the_desktop_defaults_and_the_first_write_keeps_them() {
        let directory = TestDirectory::new();
        let path = directory.0.join("preferences.json");
        let omarchy = AppSettings::omarchy_first_launch();
        assert_eq!(omarchy.theme, ThemeSelection::Omarchy);
        assert!(omarchy.system_code_font);
        assert_eq!(
            AppSettings {
                theme: ThemeSelection::default(),
                system_code_font: false,
                ..omarchy.clone()
            },
            AppSettings::default()
        );

        let first_launch = OnceLock::new();
        let launched = Preferences::load_at_launch_from(&path, &first_launch, || omarchy.clone());
        assert_eq!(launched.settings, omarchy);
        assert!(launched.recent_repositories.is_empty());
        assert!(!path.exists(), "loading writes nothing");

        let mut first_write = Preferences::load_for_write_with(&path, first_launch.get()).unwrap();
        assert_eq!(first_write.settings, omarchy);
        first_write.recent_repositories = vec![directory.0.clone()];
        first_write.save_to(&path).unwrap();
        let stored: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(stored["settings"]["theme"], "omarchy");
        assert_eq!(stored["settings"]["system_code_font"], true);

        // Before launch fixes anything, and in every other test, a missing store is the
        // defaults.
        fs::remove_file(&path).unwrap();
        assert_eq!(
            Preferences::load_for_write_with(&path, None)
                .unwrap()
                .settings,
            AppSettings::default()
        );

        // An existing install keeps its stored theme, whatever the desktop runs.
        Preferences::default().save_to(&path).unwrap();
        let existing = OnceLock::new();
        let launched = Preferences::load_at_launch_from(&path, &existing, || unreachable!());
        assert_eq!(launched.settings, AppSettings::default());
        assert!(existing.get().is_none());

        fs::write(&path, b"{not json").unwrap();
        let unreadable = OnceLock::new();
        let launched = Preferences::load_at_launch_from(&path, &unreadable, || unreachable!());
        assert_eq!(launched.settings, AppSettings::default());
        assert!(unreadable.get().is_none());
    }

    /// Follow system never overrides the Omarchy theme on Linux; elsewhere the
    /// selection is the default theme, which follows the system as any other.
    #[test]
    fn follow_system_never_overrides_an_omarchy_selection() {
        let mut settings = AppSettings {
            theme: ThemeSelection::Omarchy,
            ..AppSettings::default()
        };
        for system_is_light in [true, false] {
            for follow in [false, true] {
                settings.follow_system = follow;
                let resolved = settings.resolved_theme(system_is_light, &[]);
                let expected = if cfg!(target_os = "linux") {
                    ThemeSelection::Omarchy
                } else if follow && system_is_light {
                    ThemeSelection::BuiltIn(ThemeChoice::Daylight)
                } else {
                    ThemeSelection::BuiltIn(ThemeChoice::Midnight)
                };
                assert_eq!(
                    resolved.selection, expected,
                    "light={system_is_light} follow={follow}"
                );
            }
        }
    }

    static TEST_DIRECTORY_SEQUENCE: AtomicU64 = AtomicU64::new(0);

    struct TestDirectory(PathBuf);

    impl TestDirectory {
        fn new() -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            // Concurrent tests can observe the same system-clock timestamp.
            // A process-local sequence keeps their exclusive roots distinct.
            let sequence = TEST_DIRECTORY_SEQUENCE.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "gitturtle-preferences-{}-{nonce}-{sequence}",
                std::process::id()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }

    impl Drop for TestDirectory {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn commit_message_preserves_user_formatting_and_only_adds_the_separator() {
        for (title, description, expected) in [
            ("Fix preview", "", "Fix preview"),
            ("  Keep title spacing  ", "", "  Keep title spacing  "),
            (
                "Fix preview",
                "Why this matters.\n\n- Preserve indentation\n  and spacing.  \n# Keep comments\n",
                "Fix preview\n\nWhy this matters.\n\n- Preserve indentation\n  and spacing.  \n# Keep comments\n",
            ),
            (
                "Subject",
                "\nLeading blank line\n",
                "Subject\n\n\nLeading blank line\n",
            ),
            ("Subject", "   ", "Subject\n\n   "),
        ] {
            assert_eq!(
                CommitDraft {
                    title: title.into(),
                    description: description.into(),
                }
                .message(),
                expected
            );
        }
    }

    #[test]
    fn drafts_survive_restart_settings_and_recents_with_separate_worktrees() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let main = fixture.0.join("main");
        let linked = fixture.0.join("linked");
        fs::create_dir(&main).unwrap();
        fs::create_dir(&linked).unwrap();
        let main = main.canonicalize().unwrap();
        let linked = linked.canonicalize().unwrap();
        // A version-two store is read without migration writes and gains a
        // drafts section only after an explicit save.
        let old = br#"{"version":2,"settings":{"theme":"daylight"}}"#;
        fs::write(&path, old).unwrap();
        assert!(
            Preferences::load_from(&path)
                .unwrap()
                .commit_drafts
                .is_empty()
        );
        assert_eq!(fs::read(&path).unwrap(), old);
        let first = CommitDraft {
            title: "Work on main".into(),
            description: "Details\n\n  * Keep whitespace.\n".into(),
        };
        let second = CommitDraft {
            title: "Independent linked work".into(),
            description: "Different branch, same common Git directory.".into(),
        };
        let drafts = HashMap::from([(main.clone(), first), (linked.clone(), second)]);
        Preferences::save_commit_drafts_at(&drafts, &path).unwrap();
        let edited = AppSettings {
            density: Density::Compact,
            interface_text_size: 16,
            code_text_size: 19,
            graph_spacing: 28,
            navigation_width: 275.,
            inspector_width: 410.,
            ..Default::default()
        };
        Preferences::save_settings_at(&edited, &path).unwrap();
        let mut stale = Preferences::default();
        stale.remember_at(&main, &path).unwrap();
        let restarted = Preferences::load_from(&path).unwrap();
        assert_eq!(restarted.commit_drafts, drafts);
        assert_eq!(restarted.settings, edited);
        assert_eq!(
            restarted.recent_repositories.as_slice(),
            std::slice::from_ref(&main)
        );

        Preferences::save_commit_drafts_at(
            &HashMap::from([(main.clone(), CommitDraft::default())]),
            &path,
        )
        .unwrap();
        let cleared = Preferences::load_from(&path).unwrap();
        assert!(!cleared.commit_drafts.contains_key(&main));
        assert_eq!(cleared.commit_drafts.get(&linked), drafts.get(&linked));
        assert_eq!(cleared.settings, edited);
        assert_eq!(fs::read_dir(&main).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&linked).unwrap().count(), 0);
    }

    #[test]
    fn project_names_survive_restart_and_restore_the_folder_name_when_cleared() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("turtle-client");
        let other = fixture.0.join("turtle-core");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&other).unwrap();
        let project = project.canonicalize().unwrap();
        let other = other.canonicalize().unwrap();

        // A version-three store predates project names and reads without one.
        let old = br#"{"version":3,"settings":{"theme":"daylight"}}"#;
        fs::write(&path, old).unwrap();
        assert!(
            Preferences::load_from(&path)
                .unwrap()
                .project_names
                .is_empty()
        );
        assert_eq!(fs::read(&path).unwrap(), old);

        let saved = Preferences::save_project_name_at(&project, Some("  Client · 客户端  "), &path)
            .unwrap();
        assert_eq!(
            saved.project_names.get(&project).map(String::as_str),
            Some("Client · 客户端")
        );
        Preferences::save_project_name_at(&other, Some("Core"), &path).unwrap();

        // Unrelated preference writes merge rather than dropping the names.
        Preferences::save_settings_at(
            &AppSettings {
                density: Density::Compact,
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        let mut stale = Preferences::default();
        stale.remember_at(&project, &path).unwrap();
        let drafts = HashMap::from([(
            project.clone(),
            CommitDraft {
                title: "Keep this draft while renaming".into(),
                description: "Uncommitted work".into(),
            },
        )]);
        Preferences::save_commit_drafts_at(&drafts, &path).unwrap();
        let restarted = Preferences::load_from(&path).unwrap();
        assert_eq!(
            restarted.project_names.get(&project).map(String::as_str),
            Some("Client · 客户端")
        );
        assert_eq!(
            restarted.project_names.get(&other).map(String::as_str),
            Some("Core")
        );
        assert_eq!(restarted.settings.density, Density::Compact);
        assert_eq!(restarted.commit_drafts, drafts);

        // Clearing one name leaves the folder and every other name intact.
        Preferences::save_project_name_at(&project, None, &path).unwrap();
        let cleared = Preferences::load_from(&path).unwrap();
        assert!(!cleared.project_names.contains_key(&project));
        assert_eq!(
            cleared.project_names.get(&other).map(String::as_str),
            Some("Core")
        );
        assert_eq!(cleared.commit_drafts, drafts);
        assert_eq!(directory_name(&project), "turtle-client");
        assert_eq!(fs::read_dir(&project).unwrap().count(), 0);
        assert_eq!(fs::read_dir(&other).unwrap().count(), 0);
    }

    #[test]
    fn the_project_list_survives_restart_and_unrelated_preference_writes() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("turtle-client");
        let other = fixture.0.join("turtle-core");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&other).unwrap();
        let project = project.canonicalize().unwrap();
        let other = other.canonicalize().unwrap();

        // A version-four store predates the project list and reads without one.
        let old = br#"{"version":4,"settings":{"theme":"daylight"}}"#;
        fs::write(&path, old).unwrap();
        assert!(
            Preferences::load_from(&path)
                .unwrap()
                .project_library
                .nodes
                .is_empty()
        );
        assert_eq!(fs::read(&path).unwrap(), old);

        // Opening a project is what teaches the list about it.
        let mut opened = Preferences::default();
        opened.remember_at(&project, &path).unwrap();
        opened.remember_at(&other, &path).unwrap();
        assert!(opened.project_library.contains_project(&project));
        assert!(opened.project_library.contains_project(&other));

        let mut library = opened.project_library.clone();
        let work = library.create_group(None, "Work").unwrap();
        let clients = library.create_group(Some(work), "Clients").unwrap();
        library.move_project(&project, Some(clients)).unwrap();
        library.set_collapsed(work, true);
        let saved = Preferences::save_project_library_at(&library, &path).unwrap();
        assert_eq!(saved.project_library, library);

        // An unrelated write merges the list rather than replacing it.
        Preferences::save_settings_at(
            &AppSettings {
                density: Density::Compact,
                project_pane: true,
                ..Default::default()
            },
            &path,
        )
        .unwrap();
        Preferences::save_project_name_at(&project, Some("Client"), &path).unwrap();
        let restarted = Preferences::load_from(&path).unwrap();
        assert_eq!(restarted.project_library, library);
        assert!(restarted.settings.project_pane);
        assert_eq!(
            restarted
                .project_library
                .group(work)
                .map(|group| group.collapsed),
            Some(true)
        );

        // Reopening a project already in a group leaves it where the user put it.
        let mut reopened = Preferences::default();
        reopened.remember_at(&project, &path).unwrap();
        assert_eq!(reopened.project_library, library);
    }

    #[test]
    fn an_older_store_seeds_the_project_list_from_its_recent_projects_once() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let first = fixture.0.join("first");
        let second = fixture.0.join("second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let first = first.canonicalize().unwrap();
        let second = second.canonicalize().unwrap();
        let older = serde_json::json!({
            "version": 4,
            "recent_repositories": [first.to_str().unwrap(), second.to_str().unwrap()],
        });
        fs::write(&path, serde_json::to_vec(&older).unwrap()).unwrap();

        let seeded = Preferences::load_from(&path).unwrap();
        assert_eq!(
            seeded.project_library.rows(),
            vec![
                crate::project_library::LibraryRow::Project {
                    path: first.clone(),
                    depth: 0,
                    parent: None,
                },
                crate::project_library::LibraryRow::Project {
                    path: second.clone(),
                    depth: 0,
                    parent: None,
                },
            ]
        );
        // Reading does not rewrite the file; the next ordinary write does.
        assert_eq!(
            fs::read(&path).unwrap(),
            serde_json::to_vec(&older).unwrap()
        );
        Preferences::save_settings_at(&AppSettings::default(), &path).unwrap();

        // A version-five store keeps an emptied list instead of seeding again.
        Preferences::save_project_library_at(&ProjectLibrary::default(), &path).unwrap();
        let reloaded = Preferences::load_from(&path).unwrap();
        assert!(reloaded.project_library.rows().is_empty());
        assert_eq!(reloaded.recent_repositories, vec![first, second]);
    }

    #[test]
    fn an_unusable_saved_project_list_is_refused_rather_than_dropped() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("turtle-client");
        fs::create_dir(&project).unwrap();
        let project = project.canonicalize().unwrap();
        let stored = serde_json::json!({
            "version": 5,
            "project_library": [
                {"group": {"id": 1, "name": "Work", "nodes": [
                    {"project": {"path": project.to_str().unwrap()}}
                ]}},
                {"group": {"id": 1, "name": "Also one", "nodes": []}}
            ]
        });
        fs::write(&path, serde_json::to_vec(&stored).unwrap()).unwrap();
        assert!(Preferences::load_from(&path).is_err());
        // Every writer reads before it writes, so none of them rewrites the file.
        assert!(Preferences::save_settings_at(&AppSettings::default(), &path).is_err());
        assert!(Preferences::save_project_name_at(&project, Some("Client"), &path).is_err());
        assert!(Preferences::save_project_library_at(&ProjectLibrary::default(), &path).is_err());
        assert!(Preferences::default().remember_at(&project, &path).is_err());
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&fs::read(&path).unwrap()).unwrap(),
            stored
        );
    }

    #[test]
    fn project_names_reject_unusable_text_and_bound_their_count() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("repository");
        for name in [
            "",
            "   ",
            "two\nlines",
            "two\u{2028}lines",
            "two\u{2029}paragraphs",
            "bell\u{7}",
            &"x".repeat(129),
            &"客".repeat(43),
        ] {
            assert!(validate_project_name(name).is_err(), "{name:?}");
            assert!(Preferences::save_project_name_at(&project, Some(name), &path).is_err());
        }
        for name in ["Client", "客户端", &"x".repeat(128), &"客".repeat(42)] {
            validate_project_name(name).unwrap();
        }
        assert!(
            Preferences::save_project_name_at(Path::new("relative/path"), Some("Name"), &path)
                .is_err()
        );
        assert!(!path.exists(), "a refused name must not create a store");

        for index in 0..MAX_PROJECT_NAMES {
            Preferences::save_project_name_at(
                &fixture.0.join(format!("repo-{index}")),
                Some(&format!("Project {index}")),
                &path,
            )
            .unwrap();
        }
        let saved = fs::read(&path).unwrap();
        assert!(Preferences::save_project_name_at(&project, Some("One too many"), &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
        // Renaming an already named project stays possible at the limit.
        Preferences::save_project_name_at(&fixture.0.join("repo-0"), Some("Renamed"), &path)
            .unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(loaded.project_names.len(), MAX_PROJECT_NAMES);
        assert_eq!(
            loaded
                .project_names
                .get(&fixture.0.join("repo-0"))
                .map(String::as_str),
            Some("Renamed")
        );
    }

    #[test]
    fn invalid_saved_project_names_are_preserved_by_every_preference_writer() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("repository");
        fs::create_dir(&project).unwrap();
        let draft = CommitDraft {
            title: "Preserve this draft".into(),
            description: "and the original names".into(),
        };
        let valid_entry = serde_json::json!({"path": project, "name": "Client"});
        let excessive: Vec<_> = (0..=MAX_PROJECT_NAMES)
            .map(|index| {
                serde_json::json!({
                    "path": fixture.0.join(format!("repository-{index}")),
                    "name": format!("Project {index}"),
                })
            })
            .collect();
        for entries in [
            vec![serde_json::json!({"path": project, "name": "two\u{2028}lines"})],
            vec![serde_json::json!({"path": "relative/path", "name": "Client"})],
            vec![valid_entry.clone(), valid_entry],
            excessive,
        ] {
            let original = serde_json::to_vec(&serde_json::json!({
                "version": 4,
                "project_names": entries,
                "commit_drafts": [{"worktree": project, "draft": draft}],
            }))
            .unwrap();
            fs::write(&path, &original).unwrap();
            assert!(Preferences::load_from(&path).is_err());
            assert!(Preferences::save_settings_at(&AppSettings::default(), &path).is_err());
            assert!(Preferences::default().remember_at(&project, &path).is_err());
            assert!(Preferences::save_commit_drafts_at(&HashMap::new(), &path).is_err());
            assert!(Preferences::save_project_name_at(&project, Some("Renamed"), &path).is_err());
            assert!(Preferences::save_project_name_at(&project, None, &path).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn invalid_draft_store_or_path_cannot_destroy_saved_text() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let draft = CommitDraft {
            title: "Retain after failure".into(),
            description: "Unsaved work".into(),
        };
        let valid = HashMap::from([(fixture.0.join("repository"), draft.clone())]);
        Preferences::save_commit_drafts_at(&valid, &path).unwrap();
        let saved = fs::read(&path).unwrap();
        let invalid = HashMap::from([(PathBuf::from("relative/worktree"), draft)]);
        assert!(Preferences::save_commit_drafts_at(&invalid, &path).is_err());
        assert_eq!(fs::read(&path).unwrap(), saved);
        for original in [br#"{"version":99}"#.as_slice(), b"broken"] {
            fs::write(&path, original).unwrap();
            assert!(Preferences::save_commit_drafts_at(&valid, &path).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
        }
    }

    #[test]
    fn remembers_ten_unique_paths_and_atomically_replaces_settings() {
        let fixture = TestDirectory::new();
        let settings = fixture.0.join("settings/preferences.json");
        let mut preferences = Preferences::default();
        for index in 0..12 {
            let repository = fixture.0.join(format!("repo-{index}"));
            fs::create_dir(&repository).unwrap();
            preferences.remember_at(&repository, &settings).unwrap();
            assert_eq!(fs::read_dir(&repository).unwrap().count(), 0);
        }
        let last = fixture.0.join("repo-5").canonicalize().unwrap();
        preferences.remember_at(&last, &settings).unwrap();
        let loaded = Preferences::load_from(&settings).unwrap();
        assert_eq!(loaded.last_repository(), Some(last));
        assert_eq!(loaded.recent_repositories.len(), MAX_RECENT);
        assert_eq!(loaded.recent_repositories, preferences.recent_repositories);
        assert_eq!(fs::read_dir(settings.parent().unwrap()).unwrap().count(), 1);
    }

    #[test]
    fn loading_invalid_settings_does_not_rewrite_them() {
        let fixture = TestDirectory::new();
        let settings = fixture.0.join("preferences.json");
        fs::write(&settings, b"incomplete json").unwrap();
        assert!(Preferences::load_from(&settings).is_err());
        assert_eq!(fs::read(&settings).unwrap(), b"incomplete json");
        let absent = fixture.0.join("absent/preferences.json");
        assert!(Preferences::load_from(&absent).is_err());
        assert!(!absent.parent().unwrap().exists());
    }

    #[test]
    fn version_one_recents_migrate_without_writes_and_keep_default_settings() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let repository = fixture.0.join("old-project");
        let original = serde_json::to_vec(&serde_json::json!({
            "version": 1, "recent_repositories": [repository, "relative/path", repository]
        }))
        .unwrap();
        fs::write(&path, &original).unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(loaded.recent_repositories, vec![repository]);
        assert_eq!(loaded.settings, AppSettings::default());
        assert_eq!(fs::read(&path).unwrap(), original);
        let saved = Preferences::save_settings_at(&loaded.settings, &path).unwrap();
        assert_eq!(saved.recent_repositories, loaded.recent_repositories);
        let encoded: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(encoded["version"], 6);
    }

    #[test]
    fn settings_save_keeps_new_recents_and_stale_recent_update_keeps_new_settings() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let first = fixture.0.join("first");
        let second = fixture.0.join("second");
        fs::create_dir(&first).unwrap();
        fs::create_dir(&second).unwrap();
        let mut stale = Preferences::default();
        let mut latest = Preferences::default();
        latest.remember_at(&first, &path).unwrap();
        let mut edited = AppSettings {
            theme: ThemeSelection::BuiltIn(ThemeChoice::Daylight),
            density: Density::Compact,
            reopen_last: false,
            default_branch: "team/main".into(),
            ..Default::default()
        };
        edited
            .columns
            .set_visible(crate::columns::ColumnId::Author, false);
        edited
            .columns
            .set_width(crate::columns::ColumnId::Graph, 250.);
        let saved = Preferences::save_settings_at(&edited, &path).unwrap();
        assert_eq!(saved.last_repository(), Some(first.canonicalize().unwrap()));
        stale.remember_at(&second, &path).unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(loaded.settings, edited);
        assert_eq!(
            loaded.recent_repositories,
            vec![
                second.canonicalize().unwrap(),
                first.canonicalize().unwrap()
            ]
        );
        assert_eq!(stale.settings, edited);
    }

    #[test]
    fn loaded_settings_repair_bounds_and_invalid_branch_without_changing_file() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let original = br#"{"version":2,"settings":{"theme":"unknown","density":"unknown","default_branch":"--upload-pack=evil","columns":{"subject":{"visible":false,"width":1},"graph":{"width":999999}}}}"#;
        fs::write(&path, original).unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(
            loaded.settings.theme,
            ThemeSelection::BuiltIn(ThemeChoice::Midnight)
        );
        assert_eq!(loaded.settings.density, Density::Comfortable);
        assert_eq!(loaded.settings.default_branch, "main");
        assert!(loaded.settings.columns.subject.visible);
        assert_eq!(loaded.settings.columns.subject.width, 180.);
        assert_eq!(loaded.settings.columns.graph.width, 480.);
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn invalid_branch_edits_and_unsupported_store_do_not_destroy_preferences() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        Preferences::save_settings_at(&AppSettings::default(), &path).unwrap();
        let original = fs::read(&path).unwrap();
        for branch in [
            "",
            "-main",
            "HEAD",
            "HEAD.lock",
            "a b",
            "a..b",
            "a@{b",
            ".hidden",
            "a/.hidden",
            "a/b.lock",
            "a/",
            "a//b",
            "a\\b",
            "a?b",
            "a\nb",
            "a.",
            "@",
        ] {
            let edited = AppSettings {
                default_branch: branch.into(),
                ..Default::default()
            };
            assert!(
                Preferences::save_settings_at(&edited, &path).is_err(),
                "{branch:?}"
            );
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        for branch in ["main", "team/main", "release-v1.2", "développement"] {
            AppSettings {
                default_branch: branch.into(),
                ..Default::default()
            }
            .validate()
            .unwrap();
        }
        for unsupported in [br#"{"version":99}"#.as_slice(), b"broken"] {
            fs::write(&path, unsupported).unwrap();
            assert!(Preferences::save_settings_at(&AppSettings::default(), &path).is_err());
            assert_eq!(fs::read(&path).unwrap(), unsupported);
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_utf8_paths_round_trip_without_loss() {
        use std::{ffi::OsString, os::unix::ffi::OsStringExt};
        let fixture = TestDirectory::new();
        let repository = fixture.0.join(OsString::from_vec(b"repo-\xff".to_vec()));
        // APFS rejects creating this filename, while Unix Git paths can still
        // contain arbitrary bytes. Verify persistence without filesystem I/O
        // against the synthetic repository path.
        let settings = fixture.0.join("settings/preferences.json");
        Preferences {
            recent_repositories: vec![repository.clone()],
            commit_drafts: HashMap::from([(
                repository.clone(),
                CommitDraft {
                    title: "Byte-safe worktree".into(),
                    description: String::new(),
                },
            )]),
            project_names: HashMap::from([(repository.clone(), "Byte-safe project".into())]),
            ..Default::default()
        }
        .save_to(&settings)
        .unwrap();
        let loaded = Preferences::load_from(&settings).unwrap();
        assert_eq!(loaded.recent_repositories, vec![repository.clone()]);
        assert_eq!(
            loaded.project_names.get(&repository).map(String::as_str),
            Some("Byte-safe project")
        );
        assert_eq!(
            loaded.commit_drafts.values().next().unwrap().title,
            "Byte-safe worktree"
        );
    }

    #[cfg(unix)]
    #[test]
    fn symlink_aliases_are_deduplicated() {
        let fixture = TestDirectory::new();
        let repository = fixture.0.join("repository");
        fs::create_dir(&repository).unwrap();
        let alias = fixture.0.join("alias");
        std::os::unix::fs::symlink(&repository, &alias).unwrap();
        let settings = fixture.0.join("settings/preferences.json");
        let mut preferences = Preferences::default();
        preferences.remember_at(&repository, &settings).unwrap();
        preferences.remember_at(&alias, &settings).unwrap();
        let loaded = Preferences::load_from(&settings).unwrap();
        assert_eq!(
            loaded.recent_repositories,
            vec![repository.canonicalize().unwrap()]
        );
    }

    fn custom_theme(id: u32, name: &str, base: ThemeChoice, accent: u32) -> CustomTheme {
        let mut theme = CustomTheme::from_base(id, name, base);
        theme.palette.set(TokenKind::Accent, accent);
        theme
    }

    /// A light custom theme and a dark one, with accents no built-in uses.
    fn two_custom_themes() -> Vec<CustomTheme> {
        vec![
            custom_theme(1, "Sunrise", ThemeChoice::Daylight, 0x8a2be2),
            custom_theme(2, "Harbor", ThemeChoice::Nord, 0x12ab34),
        ]
    }

    #[test]
    fn a_complete_version_five_store_loads_unchanged_without_custom_themes_or_a_write() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("turtle");
        let other = fixture.0.join("shell");
        fs::create_dir(&project).unwrap();
        fs::create_dir(&other).unwrap();
        let project = project.canonicalize().unwrap();
        let other = other.canonicalize().unwrap();
        let (project_text, other_text) = (project.to_str().unwrap(), other.to_str().unwrap());
        let original = serde_json::to_vec_pretty(&serde_json::json!({
            "version": 5,
            "recent_repositories": [project_text, other_text],
            "settings": {"theme": "nord", "density": "compact", "code_text_size": 15},
            "commit_drafts": [
                {"worktree": project_text, "draft": {"title": "Fix", "description": "Why\n"}}
            ],
            "project_names": [{"path": other_text, "name": "Shell tools"}],
            "project_library": [
                {"group": {"id": 3, "name": "Work", "collapsed": true, "nodes": [
                    {"project": {"path": project_text}}
                ]}},
                {"project": {"path": other_text}}
            ]
        }))
        .unwrap();
        fs::write(&path, &original).unwrap();

        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original, "loading never writes");
        assert_eq!(
            loaded.recent_repositories,
            vec![project.clone(), other.clone()]
        );
        assert_eq!(
            loaded.settings,
            AppSettings {
                theme: ThemeSelection::BuiltIn(ThemeChoice::Nord),
                density: Density::Compact,
                code_text_size: 15,
                ..AppSettings::default()
            }
        );
        assert_eq!(
            loaded.commit_drafts,
            HashMap::from([(
                project.clone(),
                CommitDraft {
                    title: "Fix".into(),
                    description: "Why\n".into(),
                }
            )])
        );
        assert_eq!(
            loaded.project_names,
            HashMap::from([(other.clone(), "Shell tools".to_owned())])
        );
        assert_eq!(
            loaded.project_library.nodes,
            vec![
                ProjectNode::Group(ProjectGroup {
                    id: 3,
                    name: "Work".into(),
                    collapsed: true,
                    nodes: vec![ProjectNode::Project(project.clone())],
                }),
                ProjectNode::Project(other.clone()),
            ]
        );
        assert!(loaded.custom_themes.is_empty());

        // The first explicit save migrates to version 6 and keeps every section.
        let saved = Preferences::save_settings_at(&loaded.settings, &path).unwrap();
        let encoded: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(encoded["version"], 6);
        assert_eq!(encoded["settings"]["theme"], "nord");
        assert_eq!(encoded["custom_themes"], serde_json::json!([]));
        let reloaded = Preferences::load_from(&path).unwrap();
        for preferences in [&saved, &reloaded] {
            assert_eq!(preferences.recent_repositories, loaded.recent_repositories);
            assert_eq!(preferences.settings, loaded.settings);
            assert_eq!(preferences.commit_drafts, loaded.commit_drafts);
            assert_eq!(preferences.project_names, loaded.project_names);
            assert_eq!(
                preferences.project_library.nodes,
                loaded.project_library.nodes
            );
            assert!(preferences.custom_themes.is_empty());
        }
    }

    #[test]
    fn custom_themes_and_a_custom_selection_round_trip_byte_for_byte_at_version_six() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let themes = two_custom_themes();
        Preferences::save_custom_themes_at(&themes, &path).unwrap();
        let settings = AppSettings {
            theme: ThemeSelection::Custom(2),
            ..AppSettings::default()
        };
        Preferences::save_settings_at(&settings, &path).unwrap();
        let written = fs::read(&path).unwrap();
        let text = std::str::from_utf8(&written).unwrap();
        assert!(text.contains("\"version\": 6,"), "{text}");
        assert!(
            text.contains("\"theme\": {\n      \"custom\": 2\n    },"),
            "{text}"
        );
        assert!(text.contains("\"accent\": \"#12ab34\""), "{text}");

        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(loaded.custom_themes, themes);
        assert_eq!(loaded.settings.theme, ThemeSelection::Custom(2));
        for appearance in [false, true] {
            let resolved = loaded
                .settings
                .resolved_theme(appearance, &loaded.custom_themes);
            assert_eq!(resolved, ResolvedTheme::custom(&themes[1]));
            assert_eq!(resolved.palette.get(TokenKind::Accent), 0x12ab34);
        }
        assert_eq!(fs::read(&path).unwrap(), written, "loading never writes");

        // Unrelated saves carry the section and the selection through unchanged.
        Preferences::save_settings_at(&loaded.settings, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), written);
        Preferences::save_commit_drafts_at(&HashMap::new(), &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), written);
        Preferences::save_custom_themes_at(&loaded.custom_themes, &path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), written);
    }

    #[test]
    fn unusable_custom_themes_refuse_every_later_write_and_keep_the_original_bytes() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let project = fixture.0.join("turtle");
        fs::create_dir(&project).unwrap();
        let project = project.canonicalize().unwrap();
        Preferences::save_custom_themes_at(&two_custom_themes(), &path).unwrap();
        let valid: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        let themes = |edit: &dyn Fn(&mut Vec<serde_json::Value>)| {
            let mut store = valid.clone();
            edit(store["custom_themes"].as_array_mut().unwrap());
            serde_json::to_vec_pretty(&store).unwrap()
        };
        let cases = [
            ("duplicate id", themes(&|themes| themes[1]["id"] = 1.into())),
            (
                "duplicate name ignoring case",
                themes(&|themes| themes[1]["name"] = "sUNRISE".into()),
            ),
            (
                "33 themes",
                themes(&|themes| {
                    let template = themes[0].clone();
                    themes.clear();
                    for id in 1..=33 {
                        let mut theme = template.clone();
                        theme["id"] = id.into();
                        theme["name"] = format!("Theme {id}").into();
                        themes.push(theme);
                    }
                }),
            ),
            (
                "invalid hex token",
                themes(&|themes| themes[0]["tokens"]["accent"] = "#12ab3g".into()),
            ),
            (
                "token without #",
                themes(&|themes| themes[0]["tokens"]["accent"] = "12ab34".into()),
            ),
            (
                "missing token",
                themes(&|themes| {
                    themes[0]["tokens"].as_object_mut().unwrap().remove("hunk");
                }),
            ),
            (
                "built-in name",
                themes(&|themes| themes[0]["name"] = "Nord".into()),
            ),
            (
                "multi-line name",
                themes(&|themes| themes[0]["name"] = "Sun\nrise".into()),
            ),
            (
                "non-string base",
                themes(&|themes| themes[0]["base"] = 7.into()),
            ),
            (
                "unknown theme field",
                themes(&|themes| themes[0]["favorite"] = true.into()),
            ),
        ];
        // The 33-theme store is otherwise valid: only the bound refuses it.
        let bounded: Vec<CustomTheme> = (1..=32)
            .map(|id| custom_theme(id, &format!("Theme {id}"), ThemeChoice::Nord, 0x123456))
            .collect();
        validate_custom_themes(&bounded).unwrap();
        // Every refusal names the file and the section to repair, and a save
        // adds only its own context in front of it.
        let refusal = format!(
            "Invalid saved custom themes. Repair or remove the custom_themes section of {}: ",
            path.display()
        );
        let refused = |case: &str| {
            let error = format!(
                "{:#}",
                Preferences::load_from(&path).map(drop).expect_err(case)
            );
            assert!(error.starts_with(&refusal), "{case}: {error}");
            let saves = [
                Preferences::save_settings_at(&AppSettings::default(), &path).map(drop),
                Preferences::save_custom_themes_at(&two_custom_themes(), &path).map(drop),
                Preferences::save_commit_drafts_at(&HashMap::new(), &path),
                Preferences::save_project_name_at(&project, Some("Turtle"), &path).map(drop),
                Preferences::save_project_library_at(&ProjectLibrary::default(), &path).map(drop),
                Preferences::default().remember_at(&project, &path),
            ];
            for save in saves {
                let error = format!("{:#}", save.expect_err(case));
                assert!(
                    error.starts_with(&format!(
                        "Read current preferences before saving: {refusal}"
                    )),
                    "{case}: {error}"
                );
            }
        };
        for (case, original) in cases {
            fs::write(&path, &original).unwrap();
            refused(case);
            assert_eq!(fs::read(&path).unwrap(), original, "{case}");
        }

        // A repeated token key cannot be expressed through a JSON value, so write it literally.
        fs::write(&path, serde_json::to_vec_pretty(&valid).unwrap()).unwrap();
        let text = String::from_utf8(fs::read(&path).unwrap()).unwrap();
        let original = text
            .replacen(
                "\"accent\": \"#8a2be2\",",
                "\"accent\": \"#8a2be2\",\n        \"accent\": \"#000000\",",
                1,
            )
            .into_bytes();
        assert_ne!(original, text.as_bytes());
        fs::write(&path, &original).unwrap();
        refused("repeated token");
        assert_eq!(fs::read(&path).unwrap(), original);

        // A failure elsewhere in the file keeps its own message.
        let mut elsewhere = valid.clone();
        elsewhere["project_names"] = 7.into();
        fs::write(&path, serde_json::to_vec_pretty(&elsewhere).unwrap()).unwrap();
        let error = format!("{:#}", Preferences::load_from(&path).map(drop).unwrap_err());
        assert!(!error.contains("custom_themes"), "{error}");
    }

    #[test]
    fn an_oversized_custom_themes_section_is_read_one_entry_past_the_bound_and_refused_by_it() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        Preferences::save_custom_themes_at(&two_custom_themes(), &path).unwrap();
        let valid: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        // One theme over the bound, then `extra` entries that are not themes at
        // all: nothing past the bound is read as a theme, so they cannot change
        // the refusal.
        let store = |extra: usize| {
            let mut store = valid.clone();
            let themes = store["custom_themes"].as_array_mut().unwrap();
            let template = themes[0].clone();
            themes.clear();
            for id in 1..=MAX_CUSTOM_THEMES as u32 + 1 {
                let mut theme = template.clone();
                theme["id"] = id.into();
                theme["name"] = format!("Theme {id}").into();
                themes.push(theme);
            }
            themes.extend((0..extra).map(|_| serde_json::Value::from(0)));
            serde_json::to_vec(&store).unwrap()
        };
        let refusal = |original: &[u8]| {
            fs::write(&path, original).unwrap();
            let error = format!("{:#}", Preferences::load_from(&path).map(drop).unwrap_err());
            assert!(Preferences::save_settings_at(&AppSettings::default(), &path).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
            error
        };
        let over_bound = refusal(&store(0));
        assert!(
            over_bound.ends_with(
                "Up to 32 custom themes can be saved. Delete one before adding another."
            ),
            "{over_bound}"
        );
        let oversized = store(100_000);
        assert_eq!(refusal(&oversized), over_bound);
        let stored: StoredPreferences = serde_json::from_slice(&oversized).unwrap();
        assert_eq!(stored.custom_themes.0.len(), MAX_CUSTOM_THEMES + 1);
    }

    #[test]
    fn saving_custom_themes_refuses_an_unbounded_or_ambiguous_section_without_writing() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        Preferences::save_custom_themes_at(&two_custom_themes(), &path).unwrap();
        let original = fs::read(&path).unwrap();
        let too_many: Vec<CustomTheme> = (1..=33)
            .map(|id| custom_theme(id, &format!("Theme {id}"), ThemeChoice::Nord, 0x123456))
            .collect();
        let mut same_id = two_custom_themes();
        same_id[1].id = 1;
        let mut same_name = two_custom_themes();
        same_name[1].name = " SUNRISE ".into();
        let mut built_in_name = two_custom_themes();
        built_in_name[0].name = "braden".into();
        for themes in [too_many, same_id, same_name, built_in_name] {
            assert!(Preferences::save_custom_themes_at(&themes, &path).is_err());
            assert_eq!(fs::read(&path).unwrap(), original);
        }
        // Names are stored trimmed, like project names.
        let mut padded = two_custom_themes();
        padded[0].name = "  Sunrise  ".into();
        let saved = Preferences::save_custom_themes_at(&padded, &path).unwrap();
        assert_eq!(saved.custom_themes, two_custom_themes());
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn an_unknown_saved_base_falls_back_by_lightness_without_a_write() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        let mut themes = two_custom_themes();
        themes[0].base = ThemeChoice::Porcelain;
        Preferences::save_custom_themes_at(&themes, &path).unwrap();
        let mut store: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        // A newer release that adds built-ins still writes version 6.
        store["custom_themes"][0]["base"] = "future_light".into();
        store["custom_themes"][1]["base"] = "future_dark".into();
        let original = serde_json::to_vec_pretty(&store).unwrap();
        fs::write(&path, &original).unwrap();

        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(fs::read(&path).unwrap(), original, "loading never writes");
        // The palettes and names are kept; only the reset target is substituted,
        // Braden for the light theme rather than `ThemeChoice`'s Midnight.
        themes[0].base = ThemeChoice::Daylight;
        themes[1].base = ThemeChoice::Midnight;
        assert_eq!(loaded.custom_themes, themes);
    }

    #[test]
    fn a_missing_custom_selection_resolves_to_the_default_theme_without_a_write() {
        let fixture = TestDirectory::new();
        let path = fixture.0.join("preferences.json");
        Preferences::save_custom_themes_at(&two_custom_themes(), &path).unwrap();
        let mut store: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        store["settings"]["theme"] = serde_json::json!({"custom": 99});
        let original = serde_json::to_vec_pretty(&store).unwrap();
        fs::write(&path, &original).unwrap();

        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(loaded.settings.theme, ThemeSelection::Custom(99));
        for appearance in [false, true] {
            assert_eq!(
                loaded
                    .settings
                    .resolved_theme(appearance, &loaded.custom_themes),
                ResolvedTheme::built_in(ThemeChoice::default())
            );
        }
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn saving_custom_themes_on_the_preference_executor_merges_the_latest_disk_store() {
        let path = settings_path().unwrap();
        let project = test_settings_directory().path().join("turtle");
        fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap();
        Preferences::save_settings_at(&AppSettings::default(), &path).unwrap();
        // The editor edits a copy loaded earlier; settings, recents and names
        // change on disk before its save reaches the executor.
        let snapshot = Preferences::load_from(&path).unwrap();
        let changed = AppSettings {
            density: Density::Compact,
            follow_system: true,
            ..snapshot.settings
        };
        Preferences::save_settings_at(&changed, &path).unwrap();
        Preferences::default().remember_at(&project, &path).unwrap();
        Preferences::save_project_name_at(&project, Some("Turtle"), &path).unwrap();

        let themes = two_custom_themes();
        let submitted = themes.clone();
        let dir = test_settings_directory();
        let saved = std::thread::spawn(move || {
            inherit_test_settings_directory(dir);
            Preferences::save_custom_themes(&submitted)
        })
        .join()
        .unwrap()
        .unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        for preferences in [&saved, &loaded] {
            assert_eq!(preferences.settings, changed);
            assert_eq!(preferences.recent_repositories, vec![project.clone()]);
            assert_eq!(
                preferences.project_names,
                HashMap::from([(project.clone(), "Turtle".to_owned())])
            );
            assert_eq!(preferences.custom_themes, themes);
        }

        // A later settings save carries the disk's custom section.
        let with_selection = AppSettings {
            theme: ThemeSelection::Custom(1),
            ..changed
        };
        let saved = Preferences::save_settings_at(&with_selection, &path).unwrap();
        assert_eq!(saved.custom_themes, themes);
        assert_eq!(Preferences::load_from(&path).unwrap().custom_themes, themes);
    }

    #[test]
    fn custom_selections_follow_the_system_by_their_own_lightness() {
        let themes = two_custom_themes();
        let (light, dark) = (&themes[0], &themes[1]);
        assert!(light.is_light() && !dark.is_light());
        let mut settings = AppSettings::default();
        for (appearance, follow, selected, expected) in [
            // Not following the system: the selection's palette under either appearance.
            (true, false, light, ResolvedTheme::custom(light)),
            (false, false, light, ResolvedTheme::custom(light)),
            (true, false, dark, ResolvedTheme::custom(dark)),
            (false, false, dark, ResolvedTheme::custom(dark)),
            // Following: light selects Braden; dark keeps a dark palette, else Midnight.
            (
                true,
                true,
                light,
                ResolvedTheme::built_in(ThemeChoice::Daylight),
            ),
            (
                true,
                true,
                dark,
                ResolvedTheme::built_in(ThemeChoice::Daylight),
            ),
            (
                false,
                true,
                light,
                ResolvedTheme::built_in(ThemeChoice::Midnight),
            ),
            (false, true, dark, ResolvedTheme::custom(dark)),
        ] {
            settings.theme = ThemeSelection::Custom(selected.id);
            settings.follow_system = follow;
            assert_eq!(
                settings.resolved_theme(appearance, &themes),
                expected,
                "{appearance:?} follow={follow} {}",
                selected.name
            );
        }
        // Built-ins keep the existing rule when custom themes are present.
        settings.follow_system = true;
        settings.theme = ThemeSelection::BuiltIn(ThemeChoice::Nord);
        assert_eq!(
            settings.resolved_theme(false, &themes),
            ResolvedTheme::built_in(ThemeChoice::Nord)
        );
        settings.theme = ThemeSelection::BuiltIn(ThemeChoice::Porcelain);
        assert_eq!(
            settings.resolved_theme(false, &themes),
            ResolvedTheme::built_in(ThemeChoice::Midnight)
        );
    }

    #[test]
    fn external_terminal_roundtrips_and_validates() {
        let legacy: AppSettings = serde_json::from_str(r#"{"external_editor":"code"}"#).unwrap();
        assert_eq!(legacy.external_editor, "code");
        assert!(legacy.external_terminal.is_empty());
        legacy.validate().unwrap();

        let mut custom = legacy;
        custom.external_terminal = "ghostty".into();
        custom.validate().unwrap();
        let encoded = serde_json::to_string(&custom).unwrap();
        let decoded: AppSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.external_terminal, "ghostty");

        let mut bad_control = custom.clone();
        bad_control.external_terminal = "ghostty\nrm".into();
        assert!(bad_control.validate().is_err());

        let mut bad_length = custom;
        bad_length.external_terminal = "a".repeat(4097);
        assert!(bad_length.validate().is_err());
    }

    #[test]
    fn diff_options_code_font_and_custom_commands_roundtrip_and_validate() {
        let legacy: AppSettings = serde_json::from_str(r#"{"graph_spacing":20}"#).unwrap();
        assert!(!legacy.diff_word_wrap);
        assert_eq!(legacy.tab_width, 4);
        assert_eq!(legacy.diff_algorithm, DiffAlgorithmPref::Patience);
        assert!(legacy.code_font.is_empty());
        assert!(legacy.custom_commands.is_empty());
        legacy.validate().unwrap();

        let mut settings = legacy;
        settings.diff_word_wrap = true;
        settings.tab_width = 8;
        settings.diff_algorithm = DiffAlgorithmPref::Histogram;
        settings.code_font = "JetBrains Mono".into();
        settings.custom_commands.push(CustomCommand {
            id: "open-ci".into(),
            name: "Run tests".into(),
            program: "cargo".into(),
            args: vec![
                "test".into(),
                "--manifest-path".into(),
                "{repo}/Cargo.toml".into(),
            ],
            scopes: vec![CustomCommandScope::Repository, CustomCommandScope::Commit],
            repository_path: None,
            confirm: true,
        });
        settings.validate().unwrap();

        let encoded = serde_json::to_string(&settings).unwrap();
        let decoded: AppSettings = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, settings);

        let oid = "0123456789abcdef0123456789abcdef01234567";
        assert_eq!(
            CustomCommand::expand_arg(
                "{repo}/$SHA/$BRANCH/$FILE",
                "/tmp/r",
                Some("main"),
                Some(oid),
                Some("src/lib.rs")
            )
            .unwrap(),
            format!("/tmp/r/{oid}/main/src/lib.rs")
        );
        assert!(CustomCommand::expand_arg("$SHA", "/tmp/r", None, None, None).is_err());
        // Single-pass expansion never re-expands placeholder text inside values
        // and respects $VAR identifier boundaries.
        assert_eq!(
            CustomCommand::expand_arg(
                "{repo}:$SHA_SHORT",
                "/tmp/$BRANCH/{commit}",
                None,
                None,
                None
            )
            .unwrap(),
            "/tmp/$BRANCH/{commit}:$SHA_SHORT"
        );
        // Untrusted leading '-' values at argument position 0 are rejected.
        assert!(
            CustomCommand::expand_arg("{branch}", "/tmp/r", Some("--upload-pack=evil"), None, None)
                .is_err()
        );
        assert!(
            CustomCommand::expand_arg("{path}", "/tmp/r", None, None, Some("../escape")).is_err()
        );
        assert!(
            CustomCommand::expand_arg("{commit}", "/tmp/r", None, Some("not-a-sha"), None).is_err()
        );

        let mut bad_tab = settings.clone();
        bad_tab.tab_width = 3;
        assert!(bad_tab.validate().is_err());
        bad_tab.normalize();
        assert_eq!(bad_tab.tab_width, 4);

        let mut bad_cmd = settings.clone();
        bad_cmd.custom_commands[0].program = "sh\ncurl".into();
        assert!(bad_cmd.validate().is_err());
        bad_cmd.custom_commands[0].program = "./local-script.sh".into();
        assert!(bad_cmd.validate().is_err());
        bad_cmd.custom_commands[0].program = "bin/tool".into();
        assert!(bad_cmd.validate().is_err());
        bad_cmd.custom_commands[0].program = "/usr/bin/../bin/tool".into();
        assert!(bad_cmd.validate().is_err());
        bad_cmd.custom_commands[0].program = "/usr/bin/env".into();
        assert!(bad_cmd.validate().is_ok());

        let mut dup = settings;
        let clone_cmd = dup.custom_commands[0].clone();
        dup.custom_commands.push(clone_cmd);
        assert!(dup.validate().is_err());
    }

    #[test]
    fn window_geometry_system_accent_and_clear_recents_round_trip() {
        let dir = TestDirectory::new();
        let path = dir.0.join("preferences.json");
        let repo = dir.0.join("repo");
        fs::create_dir(&repo).unwrap();

        let mut prefs = Preferences::default();
        prefs.remember_at(&repo, &path).unwrap();
        assert_eq!(prefs.recent_repositories.len(), 1);

        let settings = AppSettings {
            system_accent: true,
            ..AppSettings::default()
        };
        Preferences::save_settings_at(&settings, &path).unwrap();

        let geom = WindowGeometry {
            x: 120.,
            y: 80.,
            width: 1600.,
            height: 960.,
            maximized: false,
            fullscreen: true,
            display_uuid: Some("12345678-1234-1234-1234-123456789abc".into()),
        };
        Preferences::save_window_geometry_at(&geom, &path).unwrap();

        let loaded = Preferences::load_from(&path).unwrap();
        assert!(loaded.settings.system_accent);
        assert_eq!(loaded.window_geometry, Some(geom));
        assert_eq!(loaded.recent_repositories.len(), 1);

        // Non-finite geometry is dropped rather than poisoning the store.
        let nan_geom = WindowGeometry {
            x: f32::NAN,
            ..WindowGeometry::default()
        };
        assert_eq!(nan_geom.sanitized(), None);

        // Clearing recents preserves window geometry and settings.
        let cleared = Preferences::clear_recent_repositories_at(&path).unwrap();
        assert!(cleared.recent_repositories.is_empty());
        assert!(cleared.settings.system_accent);
        assert!(cleared.window_geometry.is_some());
    }

    #[test]
    fn unknown_additive_fields_in_current_version_load_cleanly_for_forward_compat() {
        let dir = TestDirectory::new();
        let path = dir.0.join("preferences.json");
        let future_v6 = r#"{
  "version": 6,
  "recent_repositories": [],
  "settings": { "theme": "nord", "future_additive_flag": true },
  "commit_drafts": [],
  "project_names": [],
  "project_library": [],
  "custom_themes": [],
  "future_additive_section": { "enabled": true, "items": ["a", "b"] }
}"#;
        fs::write(&path, future_v6).unwrap();
        let loaded = Preferences::load_from(&path).unwrap();
        assert_eq!(
            loaded.settings.theme,
            ThemeSelection::BuiltIn(ThemeChoice::Nord)
        );
    }
}
