//! Merge conflict presentation, three-way review view, and bounded draft validation.

use gitturtle_core::{
    ConflictBlockChoice, ConflictContent, ConflictPreview, ConflictResolution, FileChange,
    MAX_DIFF_BYTES, MAX_DIFF_LINES, OperationKind, TextConflictBlock, choose_conflict_block,
    text_conflict_blocks,
};
use gitturtle_ui::{
    a11y::LiveRegion as _,
    appearance::{CodeFont, button_ring_room, code_text, palette, ui_text},
    controls::{button, note_control_tooltip},
    focus_reveal::{FocusReveal, Trigger},
    operations::SerialExecutor,
    scroll_cue::ScrollCue,
};
use gpui_kit::{
    AnyElement, App, AppContext, Bounds, Context, Div, Element, ElementId, Entity, EventEmitter,
    Focusable, FontWeight, GlobalElementId, InspectorElementId, InteractiveElement, IntoElement,
    KeyDownEvent, Keystroke, LayoutId, ParentElement, Pixels, Render, Role, ScrollHandle, Size,
    Stateful, StatefulInteractiveElement, Styled, Subscription, Task, Window,
    component::{
        Disableable,
        input::{EditorState, InputEvent, Paste, Textarea, TextareaState},
    },
    div, point,
    prelude::FluentBuilder,
    px, relative, rgb,
};
use std::{cell::Cell, ops::Range, path::Path, rc::Rc, sync::Arc};

fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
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

fn language_for_path(path: &Path) -> &'static str {
    if let Some(name) = path.file_name().and_then(|s| s.to_str()) {
        match name.to_ascii_lowercase().as_str() {
            "makefile" | "gnumakefile" | "bsdmakefile" => return "make",
            "gemfile" | "rakefile" | "podfile" | "fastfile" | "vagrantfile" => return "ruby",
            _ => {}
        }
    }
    path.extension()
        .and_then(|s| s.to_str())
        .map(|extension| match extension.to_ascii_lowercase().as_str() {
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
        })
        .unwrap_or("text")
}

pub const MAX_RETAINED_DRAFT_BYTES: usize = 64 * 1024 * 1024;
/// The viewer's block steps, in `shortcuts.rs` notation: the tooltips name
/// these keys and `block_step` matches them.
pub(crate) const PREVIOUS_BLOCK: &str = "primary-alt-up";
pub(crate) const NEXT_BLOCK: &str = "primary-alt-down";

/// Whether `keystroke` steps to the previous block (`Some(true)`), the next
/// (`Some(false)`) or neither.
pub(crate) fn block_step(keystroke: &Keystroke) -> Option<bool> {
    let modifiers = &keystroke.modifiers;
    let secondary = if cfg!(target_os = "macos") {
        modifiers.platform
    } else {
        modifiers.control
    };
    if !(secondary && modifiers.alt && !modifiers.shift) {
        return None;
    }
    match keystroke.key.as_str() {
        "up" => Some(true),
        "down" => Some(false),
        _ => None,
    }
}

#[derive(Clone)]
pub struct ConflictIdentity {
    pub durable: String,
}

impl From<&ConflictPreview> for ConflictIdentity {
    fn from(snapshot: &ConflictPreview) -> Self {
        Self {
            durable: snapshot.draft_identity(),
        }
    }
}

pub struct Draft {
    pub identity: ConflictIdentity,
    pub text: String,
}

impl Draft {
    #[cfg(any(test, feature = "test-support"))]
    pub fn matches(&self, snapshot: &ConflictPreview) -> bool {
        self.identity.durable == snapshot.draft_identity()
    }
}

pub struct Presentation {
    pub snapshot: Arc<ConflictPreview>,
    pub(crate) sources: [Option<String>; 3],
    labels: [String; 3],
    pub result: Option<String>,
    pub identity: ConflictIdentity,
    pub(crate) blocks: Vec<TextConflictBlock>,
    block_issue: Option<String>,
}

impl Presentation {
    /// Called on the read worker, including UTF-8 validation and text limits.
    pub fn prepare(snapshot: ConflictPreview) -> Self {
        let source = |content: &ConflictContent| {
            if draft_issue(&content.bytes, MAX_DIFF_BYTES).is_some() {
                return None;
            }
            std::str::from_utf8(&content.bytes).ok().map(str::to_owned)
        };
        let sources = [&snapshot.base, &snapshot.current, &snapshot.incoming]
            .map(|side| side.as_ref().and_then(|side| source(&side.content)));
        let regular =
            |content: &ConflictContent| matches!(content.mode.as_str(), "100644" | "100755");
        let result = match &snapshot.working {
            Some(working) if regular(working) => source(working),
            None if [&snapshot.current, &snapshot.incoming]
                .into_iter()
                .flatten()
                .all(|side| regular(&side.content)) =>
            {
                Some(String::new())
            }
            _ => None,
        };
        let absent = match &snapshot.operation {
            Some(operation) => operation_side_labels(
                operation.kind,
                &operation.branch,
                &operation.target_label,
                operation.commit.as_deref(),
            ),
            None => [
                "Common ancestor".into(),
                snapshot.head.as_deref().map_or_else(
                    || "Working tree".into(),
                    |head| format!("Checked-out commit {}", short_oid(head)),
                ),
                "Incoming version".into(),
            ],
        };
        let mut labels: [String; 3] = [&snapshot.base, &snapshot.current, &snapshot.incoming]
            .into_iter()
            .zip(absent)
            .map(|(side, absent)| {
                side.as_ref().map_or_else(
                    || format!("{absent} · file absent"),
                    |side| side.label.clone(),
                )
            })
            .collect::<Vec<_>>()
            .try_into()
            .expect("three conflict labels");
        if snapshot.operation.is_none()
            && result.as_deref().is_some_and(|source| {
                source.lines().any(|line| {
                    line.starts_with(">>>>>>>")
                        && line.trim_start_matches('>').trim() == "Stashed changes"
                })
            })
        {
            labels[1] = "Updated upstream · current worktree".into();
            labels[2] = "Stashed changes · incoming".into();
        }
        let (blocks, block_issue) = result.as_deref().map_or_else(
            || (Vec::new(), None),
            |source| match text_conflict_blocks(source) {
                Ok(blocks) => (blocks, None),
                Err(error) => (Vec::new(), Some(error.to_string())),
            },
        );
        Self {
            identity: ConflictIdentity::from(&snapshot),
            snapshot: Arc::new(snapshot),
            sources,
            labels,
            result,
            blocks,
            block_issue,
        }
    }

    pub fn bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.identity.durable.capacity()
            + self.labels.iter().map(String::capacity).sum::<usize>()
            + self
                .sources
                .iter()
                .flatten()
                .map(String::capacity)
                .sum::<usize>()
            + self.result.as_ref().map_or(0, String::capacity)
            + self.blocks.capacity() * std::mem::size_of::<TextConflictBlock>()
            + self.block_issue.as_ref().map_or(0, String::capacity)
            + [
                &self.snapshot.base,
                &self.snapshot.current,
                &self.snapshot.incoming,
            ]
            .into_iter()
            .flatten()
            .map(|side| side.content.bytes.capacity())
            .sum::<usize>()
            + self
                .snapshot
                .working
                .as_ref()
                .map_or(0, |content| content.bytes.capacity())
    }

    pub fn file(&self) -> FileChange {
        FileChange {
            old_path: Some(self.snapshot.path.clone()),
            new_path: Some(self.snapshot.path.clone()),
            old_oid: self.snapshot.current.as_ref().map(|side| side.oid.clone()),
            new_oid: self.snapshot.incoming.as_ref().map(|side| side.oid.clone()),
            old_mode: self
                .snapshot
                .current
                .as_ref()
                .map_or("000000", |side| &side.content.mode)
                .to_owned(),
            new_mode: self
                .snapshot
                .incoming
                .as_ref()
                .map_or("000000", |side| &side.content.mode)
                .to_owned(),
            status: gitturtle_core::ChangeStatus::Modified,
        }
    }

    pub fn label(&self, side: usize) -> String {
        self.labels[side].clone()
    }
}

pub(crate) fn operation_side_labels(
    kind: OperationKind,
    branch: &str,
    target: &str,
    commit: Option<&str>,
) -> [String; 3] {
    let commit = commit
        .map(short_oid)
        .unwrap_or_else(|| "pending commit".into());
    [
        "Common ancestor".into(),
        if kind == OperationKind::Rebase {
            format!("{target} · updated base")
        } else {
            format!("{branch} · current branch")
        },
        match kind {
            OperationKind::Rebase => format!("{branch} · replayed commit {commit}"),
            OperationKind::Revert => format!("Before reverted commit {commit}"),
            _ => format!("{target} · incoming changes"),
        },
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DraftIssue {
    Bytes,
    Lines,
    Nul,
    RetainedBudget,
    Clipboard,
}

impl DraftIssue {
    fn explanation(self) -> &'static str {
        match self {
            Self::Bytes => {
                "This edit exceeds the 2 MiB resolution limit. Your previous draft is unchanged; use an external editor for larger files."
            }
            Self::Lines => {
                "This edit exceeds the 100,000-line resolution limit. Your previous draft is unchanged; use an external editor for larger files."
            }
            Self::Nul => {
                "This edit contains binary NUL bytes. Your previous draft is unchanged; choose a complete version or use an external editor."
            }
            Self::RetainedBudget => {
                "Finish and stage another saved resolution before expanding this draft. Your previous draft is unchanged."
            }
            Self::Clipboard => "The clipboard has no text to paste. Your draft is unchanged.",
        }
    }
}

pub(crate) fn draft_issue(bytes: &[u8], limit: usize) -> Option<DraftIssue> {
    if bytes.len() > MAX_DIFF_BYTES {
        Some(DraftIssue::Bytes)
    } else if bytes.len() > limit {
        Some(DraftIssue::RetainedBudget)
    } else if bytes.contains(&0) {
        Some(DraftIssue::Nul)
    } else if bytes
        .iter()
        .filter(|byte| **byte == b'\n')
        .take(MAX_DIFF_LINES + 1)
        .count()
        > MAX_DIFF_LINES
    {
        Some(DraftIssue::Lines)
    } else {
        None
    }
}

pub(crate) fn paste_issue(
    current: &str,
    selection: Range<usize>,
    inserted: &str,
    limit: usize,
) -> Option<DraftIssue> {
    let resulting_bytes = current
        .len()
        .saturating_sub(selection.len())
        .saturating_add(inserted.len());
    if resulting_bytes > MAX_DIFF_BYTES {
        return Some(DraftIssue::Bytes);
    }
    if resulting_bytes > limit {
        return Some(DraftIssue::RetainedBudget);
    }
    let mut result = String::with_capacity(resulting_bytes);
    result.push_str(&current[..selection.start]);
    result.push_str(inserted);
    result.push_str(&current[selection.end..]);
    draft_issue(result.as_bytes(), limit)
}

pub enum ConflictEvent {
    Resolve(ConflictResolution),
    Draft(String),
    OpenEditor,
    RecoveryDrafts,
}

pub struct ConflictView {
    pub durable_status: String,
    pub durable_key: gitturtle_prefs::recovery_drafts::Key,
    pub durable_saved: Option<(bool, String)>,
    pub(crate) presentation: Arc<Presentation>,
    pub(crate) readers: [Option<Entity<EditorState>>; 3],
    pub resolution: Option<Entity<TextareaState>>,
    pub(crate) base: bool,
    initial_draft: Option<String>,
    resolution_subscription: Option<Subscription>,
    draft_limit: usize,
    pub(crate) accepted_draft: String,
    accepted_selection: Range<usize>,
    draft_error: Option<DraftIssue>,
    pub(crate) blocks: Vec<TextConflictBlock>,
    pub(crate) block_source: String,
    pub(crate) block_issue: Option<String>,
    pub(crate) block_selected: usize,
    pub(crate) block_mode: bool,
    pub(crate) block_pending: bool,
    block_generation: u64,
    pub(crate) block_task: Option<Task<()>>,
    pub(crate) block_executor: SerialExecutor,
    /// The review's body, which scrolls as one where the window is too
    /// short for it, and reveals the control the keyboard moves onto.
    pub body: FocusReveal,
    /// The frames left before the body reveals the result draft once more
    /// after the person's action focused it ([`Self::focus_resolution`]).
    redraw_reveal: u8,
    /// Whether the next frame reveals the result draft from where that
    /// frame lays it out, as the person's action that focused it asked
    /// ([`Self::focus_resolution`], [`reveal_laid_out`]).
    reveal_draft: bool,
    /// The review's column as last measured before layout
    /// ([`Self::render_review`]).
    measured: Option<Measured>,
    /// How many times the review's column has been measured before layout.
    #[cfg(test)]
    pub(crate) measures: usize,
    /// The height its last measure found.
    #[cfg(test)]
    pub(crate) measured_column: Pixels,
}

/// What sets the height of the review's column, in a frame laid out for a
/// room `size`: the room, the scale and text sizes it is drawn at, its
/// focus rings' room, and what each of its sections holds, the versions
/// shown, the result draft and its error, the saved draft's row, the
/// storage status and the block review. A block review under way is left
/// out: its status keeps the height of the one it replaces
/// ([`ConflictView::block_status`]), so its frames lay the column out as the
/// frames before it did.
#[derive(Clone, PartialEq)]
struct ColumnKey {
    size: Size<Pixels>,
    scale: f32,
    text: (Pixels, Pixels),
    room: Pixels,
    sides: (bool, bool, [bool; 3]),
    draft: (bool, Option<DraftIssue>),
    saved: Option<bool>,
    storage: String,
    blocks: (usize, usize, Option<usize>, Option<String>),
}

/// The review's column measured before layout, by what set its height
/// then, and whether it was taller than the review.
struct Measured {
    key: ColumnKey,
    taller: bool,
}

impl EventEmitter<ConflictEvent> for ConflictView {}

impl ConflictView {
    pub fn new(
        presentation: Arc<Presentation>,
        durable_key: gitturtle_prefs::recovery_drafts::Key,
        initial_draft: Option<String>,
        draft_limit: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            durable_status: "Edits are automatically saved outside the repository".into(),
            durable_key,
            durable_saved: None,
            blocks: presentation.blocks.clone(),
            block_source: presentation.result.clone().unwrap_or_default(),
            block_issue: presentation.block_issue.clone(),
            block_selected: 0,
            block_mode: !presentation.blocks.is_empty(),
            block_pending: false,
            block_generation: 0,
            block_task: None,
            block_executor: SerialExecutor::new("conflict-block-review"),
            body: FocusReveal::new(Trigger::Keyboard),
            redraw_reveal: 0,
            reveal_draft: false,
            measured: None,
            #[cfg(test)]
            measures: 0,
            #[cfg(test)]
            measured_column: Pixels::ZERO,
            presentation,
            readers: [None, None, None],
            resolution: None,
            base: false,
            initial_draft,
            resolution_subscription: None,
            draft_limit,
            accepted_draft: String::new(),
            accepted_selection: 0..0,
            draft_error: None,
        };
        this.prepare_readers(window, cx);
        // The result draft opens with the view but takes no focus: the view
        // is built wherever a conflicted preview lands, a quiet refresh's
        // among them, and a passive read never moves focus. Opened, it took
        // focus out of the file list, closing a row's keyboard menu open
        // there. Whoever builds the view for the person's choice of the file
        // focuses the draft ([`GitTurtle::ensure_conflict_view`]).
        if this.initial_draft.is_some() || this.block_mode {
            this.build_resolution_editor(window, cx);
            if this.initial_draft.is_some() {
                this.schedule_blocks(window, cx);
            }
        }
        this
    }

    /// Whether the resolution draft holds the window's focus.
    pub fn resolution_focused(&self, window: &Window, cx: &App) -> bool {
        self.resolution
            .as_ref()
            .is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
    }

    /// Opens the result draft, if it is not open, and focuses it: Edit
    /// result, a block step and Restore saved draft, each asked for.
    fn open_resolution_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.build_resolution_editor(window, cx);
        self.focus_resolution(window, cx);
    }

    /// Focuses the result draft, if it is open, and has the review's body
    /// show it whole in the next frame, as the person's action that moved
    /// focus there asked: Next or Previous, Edit result, Restore saved draft
    /// and opening the file by its row, by a click or a key alike. Revealed
    /// only for the keyboard, a click on Next in a 461 × 490 window left the
    /// draft focused below the body's fold, about 15 px of it in view.
    pub fn focus_resolution(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(editor) = &self.resolution {
            self.body.reveal_next_focus();
            self.reveal_draft = true;
            self.redraw_reveal = 2;
            window.focus(&editor.focus_handle(cx), cx);
        }
        cx.notify();
    }

    /// Opens the result draft, if it is not open, leaving focus where it is.
    fn build_resolution_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.resolution.is_none()
            && let Some(value) = &self.presentation.result
        {
            let value = self.initial_draft.as_ref().unwrap_or(value);
            if let Some(issue) = draft_issue(value.as_bytes(), self.draft_limit) {
                self.draft_error = Some(issue);
                cx.notify();
                return;
            }
            self.accepted_draft = value.clone();
            let editor = cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(LEAST_DRAFT_LINES as usize)
                    .default_value(value.clone())
            });
            self.resolution_subscription =
                Some(
                    cx.subscribe_in(&editor, window, |this, editor, event, window, cx| {
                        if !matches!(event, InputEvent::Change) {
                            return;
                        }
                        // Inspect the borrowed rope length before materializing a large
                        // IME/drop insertion. Ordinary paste is rejected before insertion.
                        let bytes = editor.read(cx).text().len();
                        let issue = if bytes > MAX_DIFF_BYTES {
                            Some(DraftIssue::Bytes)
                        } else if bytes > this.draft_limit {
                            Some(DraftIssue::RetainedBudget)
                        } else {
                            None
                        };
                        let value = issue.is_none().then(|| editor.read(cx).value());
                        let issue = issue.or_else(|| {
                            value
                                .as_ref()
                                .and_then(|value| draft_issue(value.as_bytes(), this.draft_limit))
                        });
                        if let Some(issue) = issue {
                            let selection = this.accepted_selection.clone();
                            let scroll = editor.read(cx).scroll_offset();
                            editor.update(cx, |editor, cx| {
                                editor.set_value(this.accepted_draft.clone(), window, cx);
                                editor.set_selected_range(selection, cx);
                                editor.set_scroll_offset(scroll, cx);
                            });
                            this.draft_error = Some(issue);
                        } else if let Some(value) = value {
                            this.accepted_draft = value.to_string();
                            this.accepted_selection = editor.read(cx).selected_range();
                            this.draft_error = None;
                            cx.emit(ConflictEvent::Draft(this.accepted_draft.clone()));
                            this.schedule_blocks(window, cx);
                        }
                        cx.notify();
                    }),
                );
            self.resolution = Some(editor);
        }
        cx.notify();
    }

    fn check_paste(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = &self.resolution else {
            return;
        };
        let Some(clipboard) = cx.read_from_clipboard() else {
            return;
        };
        let Some(inserted) = clipboard.text() else {
            self.draft_error = Some(DraftIssue::Clipboard);
            cx.stop_propagation();
            cx.notify();
            return;
        };
        let current = editor.read(cx).value();
        let selection = editor.read(cx).selected_range();
        self.draft_error = paste_issue(&current, selection, &inserted, self.draft_limit);
        if self.draft_error.is_some() {
            cx.stop_propagation();
        }
        cx.notify();
    }

    pub(crate) fn restore_saved_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((true, text)) = self.durable_saved.clone() else {
            return;
        };
        if let Some(issue) = draft_issue(text.as_bytes(), self.draft_limit) {
            self.draft_error = Some(issue);
            cx.notify();
            return;
        }
        self.open_resolution_editor(window, cx);
        let Some(editor) = &self.resolution else {
            return;
        };
        // set_value deliberately suppresses InputEvent::Change. Synchronize
        // the accepted save payload and run the same guarded block review as
        // a user edit instead of leaving the original conflict state active.
        editor.update(cx, |editor, cx| editor.set_value(text.clone(), window, cx));
        self.accepted_draft = text.clone();
        self.accepted_selection = editor.read(cx).selected_range();
        self.draft_error = None;
        self.durable_saved = None;
        cx.emit(ConflictEvent::Draft(text));
        self.schedule_blocks(window, cx);
    }

    pub(crate) fn prepare_readers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let language = language_for_path(&self.presentation.snapshot.path);
        for side in if self.base { vec![1, 0, 2] } else { vec![1, 2] } {
            if self.readers[side].is_none()
                && let Some(source) = self.reader_source(side)
            {
                self.readers[side] = Some(crate::text::editor(source, language, None, window, cx));
            }
        }
    }

    fn reader_source(&self, side: usize) -> Option<&str> {
        if self.block_mode {
            let block = self.blocks.get(self.block_selected)?;
            let range = match side {
                0 => block.base.clone()?,
                1 => block.current.clone(),
                _ => block.incoming.clone(),
            };
            self.block_source.get(range)
        } else {
            self.presentation.sources[side].as_deref()
        }
    }

    pub(crate) fn schedule_blocks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.block_generation = self.block_generation.wrapping_add(1);
        self.block_task = None;
        let generation = self.block_generation;
        let source = self.accepted_draft.clone();
        self.block_pending = true;
        let response = self.block_executor.submit_read(move || {
            let blocks = text_conflict_blocks(&source).map_err(|error| error.to_string());
            Ok((source, blocks))
        });
        self.block_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = response.await;
            let _ = this.update_in(cx, |this, window, cx| {
                if this.block_generation != generation { return; }
                this.block_pending = false;
                let shown = (this.blocks.is_empty(), this.block_issue.is_some());
                match result {
                    Ok(Ok((source, blocks))) => {
                        this.block_source = source;
                        match blocks { Ok(blocks) => { this.blocks = blocks; this.block_issue = None; }, Err(issue) => { this.blocks.clear(); this.block_issue = Some(issue); } }
                        this.block_selected = this.block_selected.min(this.blocks.len().saturating_sub(1));
                    }
                    _ => { this.blocks.clear(); this.block_issue = Some("Block review was interrupted. Edit the result to retry, or save the draft and refresh.".into()); }
                }
                // Blocks or an issue going or coming change the status's and
                // the issue's lines and swap the sides' text for their
                // messages, moving what lies below: the draft holding focus
                // is drawn whole where it stays in the frame the review lands
                // in.
                if (this.blocks.is_empty(), this.block_issue.is_some()) != shown
                    && this.resolution_focused(window, cx)
                {
                    this.body.reveal_next_focus();
                    this.reveal_draft = true;
                }
                if this.block_mode {
                    this.readers = [None, None, None];
                    this.prepare_readers(window, cx);
                }
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn select_block(&mut self, previous: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.block_pending || self.blocks.is_empty() {
            return;
        }
        self.block_selected = if previous {
            self.block_selected.saturating_sub(1)
        } else {
            (self.block_selected + 1).min(self.blocks.len() - 1)
        };
        self.block_mode = true;
        self.readers = [None, None, None];
        self.prepare_readers(window, cx);
        self.open_resolution_editor(window, cx);
        if let Some(block) = self.blocks.get(self.block_selected)
            && let Some(editor) = &self.resolution
        {
            let range = block.range.clone();
            editor.update(cx, |editor, cx| editor.set_selected_range(range, cx));
        }
        cx.notify();
    }

    fn accept_block(
        &mut self,
        choice: ConflictBlockChoice,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.block_pending || self.block_source != self.accepted_draft {
            return;
        }
        let Some(block) = self.blocks.get(self.block_selected) else {
            return;
        };
        let start = block.range.start;
        match choose_conflict_block(&self.block_source, block, choice) {
            Ok(value) => {
                if let Some(issue) = draft_issue(value.as_bytes(), self.draft_limit) {
                    self.draft_error = Some(issue);
                    cx.notify();
                    return;
                }
                self.accepted_draft = value.clone();
                self.accepted_selection = start..start;
                if let Some(editor) = &self.resolution {
                    editor.update(cx, |editor, cx| {
                        editor.set_value(value.clone(), window, cx);
                        editor.set_selected_range(start..start, cx);
                    });
                }
                cx.emit(ConflictEvent::Draft(value));
                self.schedule_blocks(window, cx);
            }
            Err(error) => {
                self.block_issue = Some(error.to_string());
                cx.notify();
            }
        }
    }

    pub fn rescale_code(&mut self, ratio: f32, cx: &mut Context<Self>) {
        for reader in self.readers.iter().flatten() {
            reader.update(cx, |reader, cx| {
                reader.rescale_scroll_offset(ratio, cx);
            });
        }
        if let Some(editor) = &self.resolution {
            editor.update(cx, |editor, cx| {
                editor.rescale_scroll_offset(ratio, cx);
            });
        }
    }

    pub fn apply_tab_width(&self, width: u8, cx: &mut App) {
        for reader in self.readers.iter().flatten() {
            crate::text::apply_tab_width(reader, width, cx);
        }
    }

    /// One version's side: its header, its text where it has a reader, and
    /// otherwise a message saying why. `drawn` is false where the column is
    /// only measured, which needs the header and the message but no editor.
    fn render_side(
        &self,
        side: usize,
        room: Pixels,
        drawn: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let versions = [
            &self.presentation.snapshot.base,
            &self.presentation.snapshot.current,
            &self.presentation.snapshot.incoming,
        ];
        // A choice of block hides the text while its review runs, and says
        // so on the header's own line, whose height never changes: said in
        // the pane, at 18 pt it took more than the versions' 100 px leave.
        let description = if self.block_mode && self.block_pending {
            "Updating conflict blocks…".to_string()
        } else if self.block_mode {
            self.blocks.get(self.block_selected).map_or_else(
                || "No unresolved blocks".into(),
                |block| {
                    format!(
                        "Block {} of {} · result line {}",
                        self.block_selected + 1,
                        self.blocks.len(),
                        block.first_line
                    )
                },
            )
        } else {
            versions[side]
                .as_ref()
                .map_or("This version has no file.".into(), |version| {
                    format!(
                        "{} · {} · {}",
                        short_oid(&version.oid),
                        format_bytes(version.content.bytes.len()),
                        version.content.mode
                    )
                })
        };
        div().flex_1().min_w_0().h_full().flex().flex_col().border_r_1().border_color(rgb(p.border))
            .child(div().px_3().py_2().flex().flex_col().gap_1().bg(rgb(p.panel))
                .child(div().truncate().text_size(ui_text(12.)).font_weight(FontWeight::MEDIUM).child(self.presentation.label(side)))
                .child(div().truncate().text_size(ui_text(10.)).text_color(rgb(p.muted)).child(description)))
            // Its height is the room the header and any message leave, so its
            // text never counts towards the versions' least height.
            .child(div().flex_grow(1.).h_0().when_some(self.readers[side].as_ref().filter(|_| drawn).map(|reader| reader.focus_handle(cx)), |pane, focus| pane.on_children_prepainted(self.body.control(focus, room))).children(self.readers[side].as_ref().filter(|_| drawn && (!self.block_mode || !self.block_pending)).map(|reader| crate::editor_find::Editor::new(reader).readonly(true).bordered(false).h(relative(1.)).text_size(code_text()).aria_label(format!("Conflict version: {}", self.presentation.label(side))))))
            .when(self.readers[side].is_none(), |el| el.child(div().debug_selector(move || format!("conflict-side-message-{side}")).p_4().text_size(ui_text(12.)).text_color(rgb(p.muted)).child(if self.block_mode && self.blocks.is_empty() { "No unresolved blocks remain. Review the result, then explicitly save or stage it." } else if self.block_mode && side == 0 { "This marker style does not include a base block. Choose Whole file to inspect the full common ancestor." } else if versions[side].is_none() { "File absent in this version" } else { "Binary or large content · choose a complete version or use an external editor." })))
            .into_any_element()
    }
}

impl Render for ConflictView {
    /// The review, laid out for the room it has in the frame it is drawn
    /// ([`gitturtle_ui::in_frame`]), so its result draft takes the whole lines that
    /// room shows it with its ring ([`draft_lines`]) in that same frame,
    /// never one frame late after a resize or as the file opens.
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(gitturtle_ui::in_frame::in_frame(
                move |bounds, window, cx| {
                    view.update(cx, |view, cx| view.render_review(bounds, window, cx))
                        .unwrap_or_else(|_| div().into_any_element())
                },
            ))
    }
}

impl ConflictView {
    /// The review in `bounds`: its body, which scrolls as one where it is
    /// taller, with the result draft as many whole lines tall as the
    /// review shows whole with its ring ([`draft_lines`]).
    fn render_review(
        &mut self,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Where the window is too short for the review, its body scrolls as
        // one, and a control the keyboard moves onto, a Button, a version's
        // text or the result draft, scrolls into view whole with its ring's
        // room in the frame that first draws the focus. Each control reports
        // where it lies to the body.
        let room = button_ring_room(cx);
        let lines = draft_lines(bounds.size.height, room, window);
        // A guard: the frame after the one that first draws the draft
        // focused, which shows it whole where it stays (`reveal_draft`),
        // reveals the draft holding focus again from where it lies there,
        // should that frame lay the body out otherwise.
        if self.redraw_reveal > 0 {
            self.redraw_reveal -= 1;
            if self.redraw_reveal > 0 {
                window.defer(cx, |window, _| window.refresh());
            } else if let Some(editor) = &self.resolution
                && editor.focus_handle(cx).is_focused(window)
            {
                self.body.reveal_next_focus();
            }
        }
        self.body.reveal(window, cx);
        // Its scrollbar, while it overflows, runs in a gutter at the body's
        // right, clear of the controls and their rings; along a track too
        // short for a thumb, the body's edges fade instead (`ScrollCue`).
        let cue = ScrollCue::revealing(&self.body, Pixels::ZERO);
        // The cue keeps the gutter where the body overflowed when last laid
        // out. Where it did not, as in the frame that opens the file or
        // first draws the draft Edit result opens, the review's column is
        // laid out first at the review's width, with the versions at their
        // least height, the larger of 100 px and the sides' header and
        // message, and keeps the gutter in this frame where it is taller than
        // the review: laid out without it, the frame that first drew the
        // draft focused drew the controls above it wrapped into the wider
        // column, and the next, keeping the gutter, moved the draft 70 px
        // down past the body's foot, in a 461 × 490 half tile.
        let reserve = !cue.kept() && self.taller_than(bounds.size, room, lines, window, cx);
        let laid = Rc::new(Cell::new(None));
        // The body is the column itself, so where everything fits the
        // versions take the room the rest leaves, as they did before it
        // scrolled, and where it does not they keep their least height and
        // the rest its own, and the column scrolls.
        let body = self
            .review_column(
                bounds.size.width,
                lines,
                room,
                Some((&cue, laid.clone())),
                cx,
            )
            .when(reserve, |body| body.pr(ScrollCue::gutter()))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(self.body.scroll());
        // Focus the person's action moved into the draft is revealed from
        // where this frame lays the draft out, before the body is
        // prepainted, so the frame that first draws it focused draws it
        // whole with its ring where it stays, whether or not an earlier
        // frame drew it: from where the last frame drew it, the draft the
        // file opened with, which no frame had drawn, was painted at the
        // body's top offset, below its foot, and revealed a frame later.
        let reveal = std::mem::take(&mut self.reveal_draft)
            && self
                .resolution
                .as_ref()
                .is_some_and(|editor| editor.focus_handle(cx).is_focused(window));
        let scroll = self.body.scroll().clone();
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(reveal, |review| {
                review.child(div().on_children_prepainted(move |_, window, _| {
                    if let Some(draft) = laid.get() {
                        reveal_laid_out(&scroll, window.layout_bounds(draft), room, bounds);
                    }
                }))
            })
            .child(cue.list(body, "conflict-review-scrollbar").size_full())
            .into_any_element()
    }

    /// Whether the review's column, laid out `size.width` wide, is taller
    /// than `size.height`: measured again only where what sets its height
    /// has changed since it was last measured ([`ColumnKey`]), where a
    /// reveal of the draft from this frame's layout is pending, and before
    /// the body is first laid out, and otherwise as last measured. Measured
    /// in every frame where the review fits, it was laid out once more for
    /// each caret blink and keystroke in the draft at 1,480 × 800.
    fn taller_than(
        &mut self,
        size: Size<Pixels>,
        room: Pixels,
        lines: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = ColumnKey {
            size,
            scale: window.scale_factor(),
            text: (ui_text(12.), code_text()),
            room,
            sides: (
                self.base,
                self.block_mode,
                self.readers.each_ref().map(Option::is_some),
            ),
            draft: (self.resolution.is_some(), self.draft_error),
            saved: self.durable_saved.as_ref().map(|(valid, _)| *valid),
            storage: self.durable_status.clone(),
            blocks: (
                self.blocks.len(),
                self.block_selected,
                self.blocks
                    .get(self.block_selected)
                    .map(|block| block.first_line),
                self.block_issue.clone(),
            ),
        };
        if let Some(measured) = &self.measured
            && measured.key == key
            && !self.reveal_draft
        {
            return measured.taller;
        }
        #[cfg(test)]
        {
            self.measures += 1;
        }
        let column = self.review_column(size.width, lines, room, None, cx);
        let height = gitturtle_ui::in_frame::measured_height(column, size.width, window, cx);
        #[cfg(test)]
        {
            self.measured_column = height;
        }
        let taller = height > size.height + px(0.01);
        self.measured = Some(Measured { key, taller });
        taller
    }

    /// What the block status says of the blocks last reviewed. While a
    /// review runs its "Updating conflict blocks…" stands over these words
    /// unseen, in one cell, so the status keeps its height through the
    /// review: at 18 pt in a 461 px half tile its one line replaced the
    /// blocks' two, and the result draft below moved 27 px as the review
    /// began and again as it landed.
    pub(crate) fn block_status(&self) -> String {
        if self.block_issue.is_some() {
            "Block decisions unavailable · edit the result or use a whole-file resolution".into()
        } else if self.blocks.is_empty() {
            "No unresolved blocks in the result".into()
        } else {
            format!(
                "{} · selected {} · result line {}",
                gitturtle_ui::counted(self.blocks.len(), "unresolved block", "unresolved blocks"),
                self.block_selected + 1,
                self.blocks[self.block_selected].first_line
            )
        }
    }

    /// The review's column: its header, the block controls, the versions,
    /// and the footer with the saved draft, the whole-file actions, the
    /// result draft `lines` whole lines tall and the save actions, whose
    /// controls report where they lie to the body, a ring's `room` clear of
    /// its edges. Drawn, it is `cue`'s list, and the draft records the
    /// layout it is laid out under in `laid`; without them it is only
    /// measured, its versions their headers and messages with no editor and
    /// the draft its height alone.
    fn review_column(
        &mut self,
        width: Pixels,
        lines: f32,
        room: Pixels,
        drawn: Option<(&ScrollCue, Rc<Cell<Option<LayoutId>>>)>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let (observe, laid) = drawn.map_or((None, None), |(cue, laid)| {
            (Some(cue.observe(self.body.observe())), Some(laid))
        });
        let p = palette(cx);
        let current = self.presentation.label(1);
        let incoming = self.presentation.label(2);
        let blocked = self.block_pending || self.block_issue.is_some() || self.blocks.is_empty();
        let cannot_stage_draft =
            self.block_pending || self.block_issue.is_some() || !self.blocks.is_empty();
        let cannot_stage_working =
            !self.presentation.blocks.is_empty() || self.presentation.block_issue.is_some();
        let landed = self.block_status();
        let status = if self.block_pending {
            "Updating conflict blocks…".to_string()
        } else {
            landed.clone()
        };
        let [drafts, branches, base, block_mode, whole_mode, external] = [
            "saved-conflict-drafts",
            "conflict-branches",
            "conflict-base",
            "conflict-block-mode",
            "conflict-whole-mode",
            "external-conflict-editor",
        ]
        .map(|id| self.body.focus(id, cx));
        let [previous, next, accept_current, accept_incoming, accept_both] = [
            "previous-conflict-block",
            "next-conflict-block",
            "accept-current-block",
            "accept-incoming-block",
            "accept-both-block",
        ]
        .map(|id| self.body.focus(id, cx));
        let [
            copy_saved,
            restore_saved,
            use_current,
            use_incoming,
            edit_result,
        ] = [
            "copy-saved-conflict",
            "restore-saved-conflict",
            "resolve-current",
            "resolve-incoming",
            "manual-resolution",
        ]
        .map(|id| self.body.focus(id, cx));
        let [stage_working, save_draft, save_result] = [
            "mark-conflict-resolved",
            "save-conflict-draft",
            "save-conflict-resolution",
        ]
        .map(|id| self.body.focus(id, cx));
        let draft_focus = self
            .resolution
            .as_ref()
            .map(|editor| editor.focus_handle(cx));
        let drawn = laid.is_some();
        let sides = if self.base {
            if width >= px(720.) {
                // Wide 3-way layout: [Current | Base | Incoming] side-by-side.
                vec![
                    self.render_side(1, room, drawn, cx),
                    self.render_side(0, room, drawn, cx),
                    self.render_side(2, room, drawn, cx),
                ]
            } else {
                vec![self.render_side(0, room, drawn, cx)]
            }
        } else {
            vec![
                self.render_side(1, room, drawn, cx),
                self.render_side(2, room, drawn, cx),
            ]
        };
        div().when_some(observe, |column, observe| column.on_children_prepainted(observe)).id("conflict-review").debug_selector(|| "conflict-review".into()).flex().flex_col()
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if let Some(previous) = block_step(&event.keystroke) {
                    this.select_block(previous, window, cx); cx.stop_propagation();
                }
            }))
            .child(div().px_3().py_2().flex().flex_wrap().items_center().gap_2().border_b_1().border_color(rgb(p.border))
                .on_children_prepainted(self.body.controls(vec![Some(drafts.clone()), Some(branches.clone()), Some(base.clone()), Some(block_mode.clone()), Some(whole_mode.clone()), None, Some(external.clone())], room))
                .child(button("saved-conflict-drafts", "Saved drafts…", "", false).track_focus(&drafts).debug_selector(|| "saved-conflict-drafts".into()).on_click(cx.listener(|_, _, _, cx| cx.emit(ConflictEvent::RecoveryDrafts))))
                .child(button("conflict-branches", "Both sides", "", !self.base).track_focus(&branches).debug_selector(|| "conflict-branches".into()).toggled(!self.base).on_click(cx.listener(|this, _, window, cx| { this.base = false; this.prepare_readers(window, cx); cx.notify(); })))
                .child(button("conflict-base", "Base", "", self.base).track_focus(&base).debug_selector(|| "conflict-base".into()).toggled(self.base).on_click(cx.listener(|this, _, window, cx| { this.base = true; this.prepare_readers(window, cx); cx.notify(); })))
                .child(button("conflict-block-mode", "Selected block", "", self.block_mode).track_focus(&block_mode).debug_selector(|| "conflict-block-mode".into()).toggled(self.block_mode).disabled(self.blocks.is_empty()).on_click(cx.listener(|this, _, window, cx| { this.block_mode = true; this.readers = [None, None, None]; this.prepare_readers(window, cx); cx.notify(); })))
                .child(button("conflict-whole-mode", "Whole file", "", !self.block_mode).track_focus(&whole_mode).debug_selector(|| "conflict-whole-mode".into()).toggled(!self.block_mode).on_click(cx.listener(|this, _, window, cx| { this.block_mode = false; this.readers = [None, None, None]; this.prepare_readers(window, cx); cx.notify(); })))
                .child(div().flex_1())
                .child(button("external-conflict-editor", "Open in editor", "", false).track_focus(&external).debug_selector(|| "external-conflict-editor".into()).tooltip("Open the working file with its default application. Refresh after saving, then stage the resolved file.")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ConflictEvent::OpenEditor)))))
            .when(self.presentation.result.is_some(), |element| element.child(div().px_3().py_2().flex().flex_col().gap_2().border_b_1().border_color(rgb(p.border))
                .child(div().id("conflict-block-status").debug_selector(|| "conflict-block-status".into()).role(Role::Status).polite().aria_label(status.clone()).text_size(ui_text(12.)).grid().grid_cols(1)
                    .when(self.block_pending, |cell| cell.child(div().row_start(1).col_start(1).invisible().child(landed)))
                    .child(div().row_start(1).col_start(1).child(status)))
                .child(div().flex().flex_wrap().gap_2().items_center()
                    .on_children_prepainted(self.body.controls(vec![Some(previous.clone()), Some(next.clone()), Some(accept_current.clone()), Some(accept_incoming.clone()), Some(accept_both.clone())], room))
                    .child(button("previous-conflict-block", "Previous", "", false).track_focus(&previous).debug_selector(|| "previous-conflict-block".into()).accessibility_label("Previous conflict block").tooltip(format!("Previous conflict · {}", gitturtle_ui::shortcuts::key_label(PREVIOUS_BLOCK))).disabled(blocked || self.block_selected == 0).on_click(cx.listener(|this, _, window, cx| this.select_block(true, window, cx))))
                    .child(button("next-conflict-block", "Next", "", false).track_focus(&next).debug_selector(|| "next-conflict-block".into()).accessibility_label("Next conflict block").tooltip(format!("Next conflict · {}", gitturtle_ui::shortcuts::key_label(NEXT_BLOCK))).disabled(blocked || self.block_selected + 1 >= self.blocks.len()).on_click(cx.listener(|this, _, window, cx| this.select_block(false, window, cx))))
                    .child(button("accept-current-block", "Accept current", "", false).track_focus(&accept_current).debug_selector(|| "accept-current-block".into()).accessibility_label(format!("Accept current block from {current} into the result draft")).tooltip(format!("Use only this block from {current} in the result draft")).disabled(blocked).on_click(cx.listener(|this, _, window, cx| this.accept_block(ConflictBlockChoice::Current, window, cx))))
                    .child(button("accept-incoming-block", "Accept incoming", "", false).track_focus(&accept_incoming).debug_selector(|| "accept-incoming-block".into()).accessibility_label(format!("Accept incoming block from {incoming} into the result draft")).tooltip(format!("Use only this block from {incoming} in the result draft")).disabled(blocked).on_click(cx.listener(|this, _, window, cx| this.accept_block(ConflictBlockChoice::Incoming, window, cx))))
                    .child(button("accept-both-block", "Accept both", "", false).track_focus(&accept_both).debug_selector(|| "accept-both-block".into()).accessibility_label("Accept both versions of this block, current then incoming, into the result draft").tooltip("Keep current, then incoming, for this block; review ordering in the result draft").disabled(blocked).on_click(cx.listener(|this, _, window, cx| this.accept_block(ConflictBlockChoice::Both, window, cx)))))
                .children(self.block_issue.as_ref().map(|issue| div().id("conflict-block-issue").alert(issue.clone()).text_size(ui_text(11.)).text_color(rgb(p.warning)).child(issue.clone())))))
            // The versions keep their least height however short the window,
            // and the body scrolls instead: the larger of 100 px, held by the
            // empty strut, and the sides' header and message, which a row
            // with no minimum of its own is at least as tall as. A fixed
            // 100 px left a side's message wrapped below the versions in a
            // 461 px window, under the footer.
            .child(div().flex_1().flex().debug_selector(|| "conflict-versions".into()).child(div().h(px(100.))).children(sides))
            .child(div().px_3().py_2().flex().flex_col().gap_2().bg(rgb(p.subtle)).border_t_1().border_color(rgb(p.border))
                .child(div().id("conflict-draft-storage-status").role(Role::Status).aria_label(self.durable_status.clone()).polite().text_size(ui_text(11.)).text_color(rgb(p.muted)).child(self.durable_status.clone()))
                .when_some(self.durable_saved.clone(), |element, (valid, text)| {
                    let copy = text;
                    // Keyed by this file's draft.
                    let mark = gitturtle_ui::copy_feedback::Mark::new("copy-saved-conflict", &self.durable_key);
                    let copy_mark = mark.clone();
                    let state = if valid { "Saved draft matches this operation, index stages and working file." } else { "Saved draft belongs to changed source state. Recover its text without replacing this file." };
                    // Beside its actions where the line holds it, else on a
                    // line of its own, ending in an ellipsis where even that
                    // cannot hold it, its whole text its tooltip and, as a
                    // label's value, its name: at 18 pt in a 461 × 490 half
                    // tile it was cut at the review's side as "Saved draft
                    // matches this operat". Named by `aria_label` on a
                    // `div` with no role, it wrote no node at all.
                    let status = noted_text_tooltip(
                        gitturtle_ui::a11y::text("conflict-saved-draft-state", state),
                        "conflict-saved-draft-state",
                        state,
                    );
                    element.child(div().flex().flex_wrap().items_center().gap_2()
                        .on_children_prepainted(self.body.controls(vec![None, Some(copy_saved.clone()), Some(restore_saved.clone())], room))
                        .child(status.min_w_0().truncate().text_size(ui_text(11.)).text_color(rgb(if valid { p.muted } else { p.warning })))
                        .child(gitturtle_ui::copy_feedback::copy_button(mark, "Copy saved text", "", cx).track_focus(&copy_saved).debug_selector(|| "copy-saved-conflict".into()).on_click(move |_, window, cx| gitturtle_ui::copy_feedback::copy(window, cx, Some(copy_mark.clone()), "saved text", copy.clone())))
                        .child(button("restore-saved-conflict", "Restore saved draft", "", false).track_focus(&restore_saved).debug_selector(|| "restore-saved-conflict".to_string()).disabled(!valid).on_click(cx.listener(move |this, _, window, cx| {
                            this.restore_saved_draft(window, cx);
                        }))))
                })
                .child(div().flex().flex_wrap().items_center().gap_2()
                    .on_children_prepainted(self.body.controls(vec![None, Some(use_current.clone()), Some(use_incoming.clone()), None, Some(edit_result.clone())], room))
                    .child(div().text_size(ui_text(11.)).text_color(rgb(p.muted)).child("Whole-file actions:"))
                    .child(button("resolve-current", "Use current file…", "", false).track_focus(&use_current).debug_selector(|| "resolve-current".into()).accessibility_label(format!("Use current whole file from {current}, then review before replacing and staging")).tooltip(format!("Replace and stage the entire file with {current}"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ConflictEvent::Resolve(ConflictResolution::Current)))))
                    .child(button("resolve-incoming", "Use incoming file…", "", false).track_focus(&use_incoming).debug_selector(|| "resolve-incoming".into()).accessibility_label(format!("Use incoming whole file from {incoming}, then review before replacing and staging")).tooltip(format!("Replace and stage the entire file with {incoming}"))
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(ConflictEvent::Resolve(ConflictResolution::Incoming)))))
                    .child(div().flex_1())
                    .child(button("manual-resolution", "Edit result", "", self.resolution.is_some()).track_focus(&edit_result).debug_selector(|| "manual-resolution".into()).disabled(self.presentation.result.is_none())
                        .on_click(cx.listener(|this, _, window, cx| this.open_resolution_editor(window, cx)))))
                .children(self.resolution.as_ref().zip(draft_focus).map(|(editor, focus)| {
                    let draft = div().debug_selector(|| "conflict-result-draft".into()).on_children_prepainted(self.body.control(focus, room));
                    let draft = match &laid {
                        Some(laid) => LaidOut { child: draft.child(resolution_textarea(editor, lines, cx)).into_any_element(), laid: laid.clone() }.into_any_element(),
                        None => draft.h(draft_height(lines)).into_any_element(),
                    };
                    div().capture_action(cx.listener(Self::check_paste))
                        .child(div().text_size(ui_text(11.)).text_color(rgb(p.muted)).child("Result draft · block choices and manual edits stay here until you explicitly save"))
                        .child(draft)
                }))
                .children(self.draft_error.map(|issue| div().id("conflict-draft-error").alert(issue.explanation()).text_size(ui_text(11.)).text_color(rgb(p.warning)).child(issue.explanation())))
                .child(div().flex().flex_wrap().items_center().gap_2()
                    .on_children_prepainted(self.body.controls(vec![Some(stage_working.clone()), self.resolution.as_ref().map(|_| save_draft.clone()), self.resolution.as_ref().map(|_| save_result.clone())], room))
                    .child(button("mark-conflict-resolved", "Stage edited file…", "", false).track_focus(&stage_working).debug_selector(|| "mark-conflict-resolved".into()).disabled(cannot_stage_working).tooltip("Stage the saved working file. Refresh after external editing.").on_click(cx.listener(|_, _, _, cx| cx.emit(ConflictEvent::Resolve(ConflictResolution::MarkResolved)))))
                    .children(self.resolution.as_ref().map(|_| button("save-conflict-draft", "Save draft…", "", false).track_focus(&save_draft).debug_selector(|| "save-conflict-draft".into()).on_click(cx.listener(|this, _, _, cx| {
                        cx.emit(ConflictEvent::Resolve(ConflictResolution::Save { bytes: this.accepted_draft.as_bytes().to_vec() }));
                    }))))
                    .children(self.resolution.as_ref().map(|_| button("save-conflict-resolution", "Save and stage result…", "", false).track_focus(&save_result).debug_selector(|| "save-conflict-resolution".to_string()).disabled(cannot_stage_draft).on_click(cx.listener(|this, _, _, cx| {
                        cx.emit(ConflictEvent::Resolve(ConflictResolution::Manual { bytes: this.accepted_draft.as_bytes().to_vec() }));
                    }))))))
    }
}

/// `element` with `tooltip` as its tooltip, noted under its element ID `id`
/// as the tooltip it is drawn with, as `views::noted_tooltip` notes a
/// Button's: the value noted is the one the element takes.
fn noted_text_tooltip<E: StatefulInteractiveElement>(
    element: E,
    id: &'static str,
    tooltip: &'static str,
) -> E {
    note_control_tooltip(&id.into(), tooltip);
    element.tooltip(move |window, cx| {
        gpui_kit::component::tooltip::Tooltip::new(tooltip).build(window, cx)
    })
}

/// The whole lines the manual result draft prefers at every code size, and
/// shows wherever the review has the room: as many as its fixed 160 px box
/// held whole at the default code size, where the field's 16 px pitch,
/// taken from the interface size, left a ninth line cut at its foot.
pub const DRAFT_LINES: f32 = 8.;

/// The fewest whole lines the result draft gives way to in a review too
/// short for [`DRAFT_LINES`]: a block's three lines, a marker, a line and
/// the next marker, still read together. Below that the review's body
/// scrolls instead and shows the draft by its top.
pub const LEAST_DRAFT_LINES: f32 = 3.;

/// The whole lines the result draft takes in a review `height` tall, whose
/// body reveals a focused control `ring` clear of its edges: its preferred
/// [`DRAFT_LINES`] where the body shows them whole with the ring, otherwise
/// the most that it does, never fewer than [`LEAST_DRAFT_LINES`]. Kept at
/// eight lines whatever the room, the draft was taller than the review's
/// body in a 461 × 490 half tile, whose header, Git actions, merge banner
/// and status bar leave the body about 145 px: 162 px at 13 pt with 12 pt
/// code and 234 px at 18 pt with 18 pt code, so wherever it took focus,
/// opening the file, Edit result or Shift+Tab, it showed from its top with
/// its foot and its focus ring cut.
pub(crate) fn draft_lines(height: Pixels, ring: Pixels, window: &Window) -> f32 {
    let (line, inset) = draft_metrics();
    let scale = window.scale_factor();
    // As layout places the draft's set height: on a whole device pixel,
    // counted here at the next one up so a fit is never a pixel over.
    let placed = |lines: f32| {
        let length = f32::from(line * lines + inset * 2.);
        px((length * scale).ceil() / scale)
    };
    let fits = |lines: f32| placed(lines) + ring * 2. <= height + px(0.01);
    let mut lines = DRAFT_LINES;
    while lines > LEAST_DRAFT_LINES && !fits(lines) {
        lines -= 1.;
    }
    lines
}

/// The result draft's height `lines` whole lines tall, inside the field's
/// padding and border ([`draft_metrics`]).
fn draft_height(lines: f32) -> Pixels {
    let (line, inset) = draft_metrics();
    line * lines + inset * 2.
}

/// Scrolls the review's body, through `scroll`, by the least that shows
/// the result draft, laid out at `draft` with the body at offset zero,
/// whole with its focus ring's `ring` inside the body's `viewport`, or by
/// its top where the draft with its ring is taller than the body, as
/// `focus_reveal::FocusReveal` reveals a control. Called as the frame
/// prepaints, before the body, so that frame lays the draft out revealed.
fn reveal_laid_out(
    scroll: &ScrollHandle,
    draft: Bounds<Pixels>,
    ring: Pixels,
    viewport: Bounds<Pixels>,
) {
    let offset = scroll.offset();
    let (top, bottom) = (draft.top() - ring, draft.bottom() + ring);
    let y = if bottom - top > viewport.size.height || top + offset.y < viewport.top() {
        viewport.top() - top
    } else if bottom + offset.y > viewport.bottom() {
        viewport.bottom() - bottom
    } else {
        return;
    };
    // The body holds its offset to its reach as it prepaints.
    scroll.set_offset(point(offset.x, y.min(Pixels::ZERO)));
}

/// An element that holds `child` and records the layout ID it is laid out
/// under in `laid`, so an element prepainted before it reads where this
/// frame's layout puts it ([`reveal_laid_out`]), as the GitHub panel's top
/// line is read (`github_view::LaidOut`).
struct LaidOut {
    child: AnyElement,
    laid: Rc<Cell<Option<LayoutId>>>,
}

impl IntoElement for LaidOut {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for LaidOut {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let id = self.child.request_layout(window, cx);
        self.laid.set(Some(id));
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        self.child.paint(window, cx);
    }
}

/// The result draft's line pitch, the code editor's
/// [`CODE_LINE_HEIGHT`] of the code size on a whole pixel, and the room
/// around its lines on each side: the multi-line field's padding above and
/// below them, the kit's medium `input_py` at every size, and its 1 px
/// border.
fn draft_metrics() -> (Pixels, Pixels) {
    let line = (code_text() * CODE_LINE_HEIGHT).round();
    let inset = gpui_kit::component::Size::default().input_py() + px(1.);
    (line, inset)
}

/// The code editor's line height, a multiple of the code text (the kit's
/// `EDITOR_LINE_HEIGHT`): the pitch the read-only versions above the draft
/// draw their lines at.
const CODE_LINE_HEIGHT: f32 = 1.5;

/// The manual result draft's editable text, drawn in the code font at the
/// code size's own line height, `lines` whole lines tall inside the
/// field's padding and border ([`draft_lines`]), so it grows with the code
/// size and its lines neither crowd nor overlap: a fixed 160 px box with the
/// interface size's pitch drew 18 pt code at a 16 px pitch. A longer draft
/// scrolls inside it.
pub(crate) fn resolution_textarea(
    editor: &Entity<TextareaState>,
    lines: f32,
    cx: &App,
) -> Textarea {
    let (line, _) = draft_metrics();
    Textarea::new(editor)
        .h(draft_height(lines))
        .text_size(code_text())
        .line_height(line)
        .code_font(cx)
        .aria_label("Manual conflict resolution result")
}

#[cfg(any(test, feature = "test-support"))]
impl ConflictView {
    pub fn body_handle(&self) -> &FocusReveal {
        &self.body
    }

    pub fn resolution_editor(&self) -> Option<&Entity<TextareaState>> {
        self.resolution.as_ref()
    }

    pub fn clear_resolution_for_test(&mut self) {
        self.resolution = None;
    }

    pub fn reader_editors(&self) -> &[Option<Entity<gpui_kit::component::input::EditorState>>; 3] {
        &self.readers
    }
}
