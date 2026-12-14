//! Empty and edge states (DESIGN.md, "Empty and edge states").

use crate::{
    a11y::static_text,
    appearance::{self, palette},
    controls::{button, icon_path},
};
use gpui_kit::{
    component::{button::ButtonVariants, tooltip::Tooltip},
    prelude::FluentBuilder,
    *,
};
use std::collections::HashMap;

/// The line's text size at the default interface size.
const LINE_TEXT: f32 = 12.;
/// The room a pane's state keeps from the pane's edges, at the default
/// interface size.
const PANE_INSET: f32 = 12.;
/// The space between the line and its action, beside it or below it.
pub const GAP: f32 = 8.;
/// The widest a pane's line runs before it wraps, at the default interface
/// size.
const LINE_MAX: f32 = 480.;
/// A glyph drawn in a line's place, at the default interface size.
pub const GLYPH: f32 = 14.;
/// A block's title's text size at the default interface size.
pub const TITLE_TEXT: f32 = 14.;

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// What each state drew last, by its id, for a test to read back: its
    /// line, or `glyph:` and the icon drawn in its place.
    static SHOWN: std::cell::RefCell<HashMap<&'static str, SharedString>> =
        Default::default();
}

/// The line the state `id` drew last, or `glyph:` and the icon it drew in
/// the line's place.
#[cfg(any(test, feature = "test-support"))]
pub fn shown(id: &str) -> Option<SharedString> {
    SHOWN.with(|shown| shown.borrow().get(id).cloned())
}

struct Built {
    line: SharedString,
    /// The whole line and the explanation the tooltip joins, and the join.
    tooltip: Option<(SharedString, SharedString, SharedString)>,
}

thread_local! {
    static BUILT: std::cell::RefCell<HashMap<&'static str, Built>> =
        std::cell::RefCell::new(HashMap::new());
}

#[cfg(any(test, feature = "test-support"))]
static ALLOC_PROBE: std::sync::OnceLock<fn() -> u64> = std::sync::OnceLock::new();

/// Registers the allocation counter used by [`BUILT_TEXT`] in downstream
/// test suites without bringing a global allocator into `crates/ui`.
#[cfg(any(test, feature = "test-support"))]
pub fn register_alloc_probe(probe: fn() -> u64) {
    let _ = ALLOC_PROBE.set(probe);
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Test-only: the lines [`EmptyState::built`] has built text for, and
    /// the allocations it made doing so.
    pub static BUILT_TEXT: std::cell::Cell<(usize, u64)> = const { std::cell::Cell::new((0, 0)) };
}

fn short_oid(oid: &str) -> String {
    oid.chars().take(7).collect()
}

/// One empty or edge state: its line and, where there is one, its action.
pub struct EmptyState {
    id: &'static str,
    line: SharedString,
    name: Option<SharedString>,
    tooltip: Option<SharedString>,
    action: Option<AnyElement>,
    truncate: bool,
    glyph: Option<&'static str>,
    title: Option<SharedString>,
}

impl EmptyState {
    /// The state `id`, which names its element and, with `-line`, its line,
    /// saying `line`.
    pub fn new(id: &'static str, line: impl Into<SharedString>) -> Self {
        Self {
            id,
            line: line.into(),
            name: None,
            tooltip: None,
            action: None,
            truncate: false,
            glyph: None,
            title: None,
        }
    }

    /// A loading or failed state's title, where it has one.
    pub fn titled(mut self, title: Option<impl Into<SharedString>>) -> Self {
        self.title = title.map(Into::into);
        self
    }

    /// In a row with no room for even the shortest whole line, the `icons/`
    /// asset `glyph` in the line's place, muted as the line is.
    pub fn glyph(mut self, glyph: Option<&'static str>) -> Self {
        self.glyph = glyph;
        self
    }

    /// The whole line, where the drawn one says less.
    pub fn named(mut self, name: impl Into<SharedString>) -> Self {
        self.name = Some(name.into());
        self
    }

    fn name(&self) -> SharedString {
        self.name.clone().unwrap_or_else(|| self.line.clone())
    }

    /// The next action, usually [`action`].
    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.action = Some(action.into_any_element());
        self
    }

    /// A longer explanation on the line's tooltip, and the line's
    /// accessible description.
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// In a row of one line that gives up its width before anything wraps,
    /// the line ends in an ellipsis rather than wrapping.
    pub fn truncating(mut self, truncate: bool) -> Self {
        self.truncate = truncate;
        self
    }

    fn line(&self, cx: &App) -> Stateful<Div> {
        let id = self.id;
        let line = self.line.clone();
        #[cfg(any(test, feature = "test-support"))]
        SHOWN.with(|shown| {
            let drawn = self
                .glyph
                .map_or_else(|| line.clone(), |glyph| format!("glyph:{glyph}").into());
            shown.borrow_mut().insert(id, drawn)
        });
        let (line_id, tooltip, glyph_path) = self.built();
        let muted = palette(cx).muted;
        div()
            .id(line_id)
            .debug_selector(move || format!("{id}-line"))
            .when_some(self.tooltip.clone(), |line, explanation| {
                line.aria_description(explanation)
            })
            .text_size(appearance::ui_text(LINE_TEXT))
            .text_color(rgb(muted))
            .children(appearance::text_probe(move || format!("{id}-line")))
            .when_some(tooltip, |line, tooltip| {
                line.tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            })
            .map(|drawn| match glyph_path {
                Some(path) => drawn.flex_shrink_0().child(
                    svg()
                        .path(path)
                        .size(appearance::ui_size(GLYPH))
                        .text_color(rgb(muted)),
                ),
                None => drawn
                    .when(self.truncate, |line| line.min_w_0().truncate())
                    .child(line),
            })
    }

    fn built(&self) -> (SharedString, Option<SharedString>, Option<SharedString>) {
        #[cfg(any(test, feature = "test-support"))]
        let alloc_count = || ALLOC_PROBE.get().map_or(0, |probe| probe());
        #[cfg(any(test, feature = "test-support"))]
        let before = alloc_count();
        let id = self.id;
        let built = BUILT.with_borrow_mut(|built| {
            let kept = built.entry(id).or_insert_with(|| Built {
                line: format!("{id}-line").into(),
                tooltip: None,
            });
            let name = self.name.as_ref().unwrap_or(&self.line);
            let tooltip = self.tooltip.as_ref().map(|explanation| {
                if *name == self.line && self.glyph.is_none() {
                    return explanation.clone();
                }
                match &kept.tooltip {
                    Some((whole, said, joined)) if whole == name && said == explanation => {
                        joined.clone()
                    }
                    _ => {
                        let joined = SharedString::from(format!("{name} · {explanation}"));
                        kept.tooltip = Some((name.clone(), explanation.clone(), joined.clone()));
                        joined
                    }
                }
            });
            (kept.line.clone(), tooltip, self.glyph.map(icon_path))
        });
        #[cfg(any(test, feature = "test-support"))]
        BUILT_TEXT.with(|counted| {
            let (lines, allocations) = counted.get();
            counted.set((lines + 1, allocations + alloc_count() - before));
        });
        built
    }

    fn read(&self, line: Stateful<Div>) -> impl IntoElement + use<> {
        static_text(line, self.name())
    }

    fn title(&self, place: impl FnOnce(Stateful<Div>) -> Stateful<Div>) -> Option<AnyElement> {
        let id = self.id;
        self.title.clone().map(|title| {
            static_text(
                place(
                    div()
                        .id("title")
                        .debug_selector(move || format!("{id}-title"))
                        .text_size(appearance::ui_text(TITLE_TEXT))
                        .child(title.clone()),
                ),
                title,
            )
            .into_any_element()
        })
    }

    /// Centered in the pane it fills, its title above its line where it
    /// has one ([`Self::titled`]).
    pub fn pane(self, cx: &App) -> AnyElement {
        self.centred(cx).size_full().into_any_element()
    }

    /// [`Self::pane`]'s state for a host that sizes it.
    pub fn centred(self, cx: &App) -> Stateful<Div> {
        let id = self.id;
        let line = self.read(
            self.line(cx)
                .w_full()
                .max_w(appearance::ui_size(LINE_MAX))
                .text_center(),
        );
        let title = self.title(|title| {
            title
                .w_full()
                .max_w(appearance::ui_size(LINE_MAX))
                .text_center()
        });
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px(appearance::ui_size(PANE_INSET))
            .py(appearance::ui_size(GAP / 2.))
            .gap(appearance::ui_size(GAP))
            .child(match title {
                Some(title) => div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(title)
                    .child(line)
                    .into_any_element(),
                None => line.into_any_element(),
            })
            .children(self.action)
    }

    /// In a row of controls, as the Git action bar's counts are, the action
    /// after the line.
    pub fn inline(self, cx: &App) -> AnyElement {
        let id = self.id;
        let line = self.read(self.line(cx).min_w_0());
        div()
            .id(id)
            .debug_selector(move || id.into())
            .min_w_0()
            .flex()
            .items_center()
            .gap(appearance::ui_size(GAP))
            .child(line)
            .children(
                self.action
                    .map(|action| div().flex_shrink_0().child(action)),
            )
            .into_any_element()
    }

    /// At the leading edge of the list that holds it, its title where it has
    /// one ([`Self::titled`]), the line as wide as the list and wrapping
    /// inside it, and the action below it.
    pub fn block(self, cx: &App) -> AnyElement {
        let id = self.id;
        let line = self.read(self.line(cx).w_full());
        let title = self.title(|title| title.w_full());
        div()
            .id(id)
            .debug_selector(move || id.into())
            .w_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(appearance::ui_size(GAP))
            .child(match title {
                Some(title) => div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(title)
                    .child(line)
                    .into_any_element(),
                None => line.into_any_element(),
            })
            .children(self.action)
            .into_any_element()
    }
}

/// The size [`EmptyState::block`] draws its line at, for a list that
/// measures the line's wrapped lines.
pub fn line_text() -> Pixels {
    appearance::ui_text(LINE_TEXT)
}

/// The height [`EmptyState::block`] takes with its line wrapped to `lines`
/// lines and, where `action`, its action below it.
pub fn block_height(lines: usize, action: bool, window: &Window) -> Pixels {
    let line = window
        .text_style()
        .line_height
        .to_pixels(line_text().into(), window.rem_size());
    line * lines.max(1) as f32
        + if action {
            appearance::ui_size(GAP) + appearance::ui_size(28.)
        } else {
            Pixels::ZERO
        }
}

/// The room [`EmptyState::block`] takes with `line` wrapped at the width it
/// is laid out at and, where `action`, its action below it, laid out as the
/// block lays out its line and action and drawn as nothing.
pub fn block_reserve(line: &'static str, action: bool) -> Div {
    div()
        .invisible()
        .w_full()
        .flex()
        .flex_col()
        .gap(appearance::ui_size(GAP))
        .child(div().w_full().text_size(line_text()).child(line))
        .when(action, |reserve| {
            reserve.child(div().h(appearance::ui_size(28.)).flex_shrink_0())
        })
}

/// An empty or edge state's action: the shared 28 px control with its icon
/// and label, resting on `subtle` so that on an empty surface it reads as a
/// control.
pub fn action(
    id: &'static str,
    label: &'static str,
    symbol: &str,
) -> gpui_kit::component::button::Button {
    button(id, label, symbol, false)
        .secondary()
        .debug_selector(move || id.into())
}

/// Working Changes' line with nothing to list: a clean working tree, or, on
/// a branch with no commits yet, no files yet.
pub fn working_clean_line(
    status: Option<&gitturtle_core::RepositoryStatus>,
    caption: bool,
) -> &'static str {
    match (status.is_some_and(|status| status.head.is_none()), caption) {
        (true, false) => "No files yet",
        (true, true) => "No files yet · Files you add appear here for the first commit",
        (false, false) => "Working tree clean",
        (false, true) => "Working tree clean · Edits you make appear here",
    }
}

/// The repository's edge, which the Git action bar's sync state shows in
/// place of the ahead and behind counts an upstream gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RepositoryEdge {
    /// HEAD names commit `oid` rather than a branch.
    Detached { oid: String },
    /// The repository has no remote to fetch from or push to.
    NoRemote,
    /// The current branch has no commits yet, so there is nothing to push.
    Unborn,
    /// The current branch has no upstream; Push sets one.
    NoUpstream,
}

/// How the full action bar draws the repository edge, from the richest form
/// to the barest, as "One responsive order" gives way.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EdgeForm {
    pub caption: bool,
    pub labelled: bool,
    pub glyph: bool,
}

impl EdgeForm {
    /// The forms the full bar tries, richest first; the last always fits as
    /// well as any.
    pub const ORDER: [Self; 3] = [
        Self {
            caption: true,
            labelled: true,
            glyph: false,
        },
        Self {
            caption: true,
            labelled: false,
            glyph: false,
        },
        Self {
            caption: false,
            labelled: false,
            glyph: false,
        },
    ];
}

/// The action an edge offers: its control's id, label and icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EdgeAction {
    pub id: &'static str,
    pub label: &'static str,
    pub symbol: &'static str,
}

/// Detached HEAD's action: Targets' branch field, from which Create makes a
/// branch at HEAD and switches to it.
pub const CREATE_BRANCH_HERE: EdgeAction = EdgeAction {
    id: "edge-create-branch",
    label: "Create branch…",
    symbol: "branch-add",
};

/// What the compact bar says of a detached HEAD.
pub const DETACHED: &str = "Detached";

/// No remote's action: the remote form the branch menu's Manage remotes
/// opens.
pub const ADD_REMOTE: EdgeAction = EdgeAction {
    id: "edge-add-remote",
    label: "Add remote…",
    symbol: "remote-add",
};

impl RepositoryEdge {
    /// The edge `status` shows with `remotes` configured, if any.
    pub fn of(
        status: &gitturtle_core::RepositoryStatus,
        remotes: &[gitturtle_core::Remote],
    ) -> Option<Self> {
        match (&status.branch, &status.head) {
            (None, Some(oid)) => Some(Self::Detached { oid: oid.clone() }),
            _ if status.upstream.is_some() => None,
            _ if remotes.is_empty() => Some(Self::NoRemote),
            (_, None) => Some(Self::Unborn),
            _ => Some(Self::NoUpstream),
        }
    }

    /// The edge's one line.
    pub fn line(&self) -> String {
        match self {
            Self::NoUpstream => "No upstream · Push sets one".into(),
            _ => self.short_line(),
        }
    }

    /// The line without its caption, where the bar's row has no room for
    /// it.
    pub fn short_line(&self) -> String {
        match self {
            Self::Detached { oid } => format!("Detached at {}", short_oid(oid)),
            Self::NoRemote => "No remote".into(),
            Self::Unborn => "No commits to push yet".into(),
            Self::NoUpstream => "No upstream".into(),
        }
    }

    /// The line in the compact bar.
    pub fn compact_line(&self) -> String {
        match self {
            Self::Detached { .. } => DETACHED.into(),
            _ => self.short_line(),
        }
    }

    /// The compact bar's branch picker label at this edge, if it is not the
    /// branch's name.
    pub fn compact_branch(&self, narrow: bool) -> Option<String> {
        match self {
            Self::Detached { .. } if narrow => Some(DETACHED.into()),
            Self::Detached { oid } => Some(short_oid(oid)),
            _ => None,
        }
    }

    /// The `icons/` asset the compact bar draws in the line's place where
    /// even [`Self::compact_line`] would be cut.
    pub fn glyph(&self) -> Option<&'static str> {
        match self {
            Self::Detached { .. } => None,
            Self::Unborn => Some("commit"),
            Self::NoRemote | Self::NoUpstream => Some("remote"),
        }
    }

    /// What the line's tooltip adds: what the edge is, then what to do
    /// there ([`Self::advice`]).
    pub fn explanation(&self) -> String {
        let edge = match self {
            Self::Detached { oid } => {
                format!("HEAD is at commit {} with no branch", short_oid(oid))
            }
            Self::NoRemote => "This repository has no remote".into(),
            Self::Unborn => "This branch has no commits yet".into(),
            Self::NoUpstream => "No upstream is configured".into(),
        };
        format!("{edge}. {}.", self.advice())
    }

    /// What to do at the edge, the explanation's second sentence without
    /// its period.
    pub fn advice(&self) -> &'static str {
        match self {
            Self::Detached { .. } => "Create a branch here to keep new commits on it",
            Self::NoRemote => "Add one to fetch, pull and push",
            Self::Unborn => "Commit in Changes first",
            Self::NoUpstream => {
                "Push publishes this branch to the target in Targets and sets it as the upstream"
            }
        }
    }

    /// The action beside the line.
    pub fn action(&self) -> Option<EdgeAction> {
        match self {
            Self::Detached { .. } => Some(CREATE_BRANCH_HERE),
            Self::NoRemote => Some(ADD_REMOTE),
            Self::Unborn | Self::NoUpstream => None,
        }
    }
}
