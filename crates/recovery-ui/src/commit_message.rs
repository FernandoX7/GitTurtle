//! Retained, bounded presentation of an already-loaded commit message.
//!
//! This is inspection state, moved with ReturnContext (including warm tabs),
//! not a second message store or a repository reader. Only a newly selected
//! immutable OID prepares text pieces; paints clone shared bounded pieces.

use gitturtle_core::{Commit, FileChange, FileHistoryEntry};
use gitturtle_ui::{
    LineKey,
    a11y::static_text,
    appearance::{self, palette},
    cached_width, copy_feedback,
    focus_reveal::{FocusReveal, Trigger},
    in_frame::{in_frame, probed},
    line_widths,
    scroll_cue::{EDGE_FADE, SHORTEST_SCROLL_TRACK, fade_reach},
};
use gpui_kit::{
    base::{Scrollbar, ScrollbarMode},
    prelude::FluentBuilder,
    *,
};
use std::cell::{Cell, OnceCell, RefCell};
use std::rc::Rc;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

pub const PIECE_BYTES: usize = 1024;
/// The most of the inspector's height History's and Compare's message panel
/// takes, and of File History's body its message panel takes
/// (`file_history::PanelLeast`).
pub const MESSAGE_SHARE: f32 = 0.45;
pub const PIECE_LINES: usize = 16;

/// Trait implemented by commit-message text selection state held by the host
/// application (`crates/app`'s `commit_message::Selection`).
pub trait SelectionParticipant: Clone + 'static {
    fn new_selection(
        pieces: Arc<Vec<Piece>>,
        message_len: usize,
        focus: FocusHandle,
        cx: &mut App,
    ) -> Self;
    fn detach(&self, cx: &mut App);
    fn copy(&self, cx: &mut App) -> bool;
    fn retained_bytes(&self) -> usize;
    fn piece_element(&self, piece: &Piece) -> AnyElement;
}

pub struct Piece {
    /// Byte offset of `text` in [`full_message`].
    pub start: usize,
    pub text: SharedString,
    pub title: bool,
    pub body_start: bool,
}

pub struct Presentation<S> {
    pub oid: String,
    pub pieces: Arc<Vec<Piece>>,
    pub scroll: ListState,
    /// What reveals a parent's control, in the metadata the list's last row
    /// holds, as the keyboard reaches it ([`State::parent_reveal`]).
    pub reveal: FocusReveal,
    /// The parents' controls as Tab meets them ([`ParentStops`]).
    pub parent_stops: Rc<ParentStops>,
    pub focus: FocusHandle,
    pub selection: S,
    pub scale: f32,
    /// The message and metadata's height as last measured
    /// (`GitTurtle::message_extent`), with the width, the bound, the font
    /// and the display scale it was measured for.
    pub extent: Option<Extent>,
}

/// How the parents' controls take part in Tab's order. The list draws only
/// the rows in its view and a control no frame draws is no Tab stop, so under
/// a long message Tab went from the message's text to the files, past every
/// parent, until the message was scrolled there. While the list draws the
/// metadata's row its controls are the stops; while it does not, a stand-in
/// in the message's viewport tracks each parent's focus handle in their
/// place ([`State::parent_stand_ins`]), and focus landing on one brings the
/// row into the frame that first draws that focus. Kept with the
/// presentation, as the reveal is: each commit's metadata scrolls for itself.
#[derive(Default)]
pub struct ParentStops {
    /// Whether a parent's control has prepainted in the frame being drawn:
    /// taken as the viewport builds the stand-ins, after the list has
    /// prepainted in the same frame, so a frame never draws both.
    drawn: Cell<bool>,
    /// The view's height, where the frame being rendered brought the
    /// metadata's row in for the control focus has just moved onto.
    revealing: Cell<Option<Pixels>>,
}

impl ParentStops {
    /// For a parent's control tracking `focus` as it prepaints at `bounds`,
    /// inside the list's row: where this frame brought the row in for it,
    /// asks the list to show it with its ring's `room`. The list lays its
    /// rows out again at once, so the frame that first draws the focus shows
    /// the control whole wherever in the row it lies, even on a wrapped line
    /// above the row's last or in a view shorter than the row. A control
    /// taller than the view asks for its leading edge alone, as much of it
    /// as the list's rows have, its `room` of padding below them: that puts
    /// it where the reveal's own rule does (`focus_reveal::tall`), so no
    /// later frame moves it. Asked to show the whole control, the list ended
    /// at its foot and the reveal swung it back to its top a frame later.
    pub fn prepainted(
        &self,
        focus: &FocusHandle,
        bounds: Bounds<Pixels>,
        room: Pixels,
        window: &mut Window,
    ) {
        self.drawn.set(true);
        if let Some(view) = self.revealing.get()
            && focus.is_focused(window)
        {
            let mut shown = bounds.dilate(room);
            if shown.size.height > view {
                shown.size.height = (view - room).max(Pixels::ZERO);
            }
            window.request_autoscroll(shown);
        }
    }
}

/// A measured height of a presented message and its metadata.
///
/// Layout measures it on the display's device pixels, each line of text
/// rounded up to one and each padding on its whole one, so it is kept by
/// the display's scale factor too: kept by the width, the bound, the font
/// and the details alone, a window moved to a display of another scale at
/// the same logical width drew its panel from the other display's height.
pub struct Extent {
    pub width: Pixels,
    pub bound: Pixels,
    pub key: LineKey,
    /// The display's scale factor, as bits.
    pub scale: u32,
    details: Details,
    pub height: Pixels,
}

/// The metadata a measured [`Extent`] holds after the message: the
/// commit's own, as History and Compare show it, or a File History
/// revision's, its file's change against its first parent. File History
/// presents the same commit as History does, so one commit's extent once
/// measured in History would otherwise stand for its revision's details.
#[derive(PartialEq)]
enum Details {
    Commit,
    Revision(FileChange, Option<String>),
}

impl Details {
    fn of(revision: Option<&FileHistoryEntry>) -> Self {
        revision.map_or(Self::Commit, |entry| {
            Self::Revision(entry.change.clone(), entry.parent_oid.clone())
        })
    }

    /// The bytes the revision's paths, object IDs and parent hold.
    fn retained_bytes(&self) -> usize {
        let Self::Revision(change, parent) = self else {
            return 0;
        };
        let path = |path: &Option<std::path::PathBuf>| {
            path.as_ref().map_or(0, |path| path.as_os_str().len())
        };
        let text = |text: &Option<String>| text.as_ref().map_or(0, String::capacity);
        path(&change.old_path)
            + path(&change.new_path)
            + text(&change.old_oid)
            + text(&change.new_oid)
            + change.old_mode.capacity()
            + change.new_mode.capacity()
            + text(parent)
    }

    /// Whether these are `revision`'s details, or the commit's own where
    /// there is none; comparing allocates nothing.
    fn describe(&self, revision: Option<&FileHistoryEntry>) -> bool {
        match (self, revision) {
            (Self::Commit, None) => true,
            (Self::Revision(change, parent), Some(entry)) => {
                *change == entry.change && *parent == entry.parent_oid
            }
            _ => false,
        }
    }
}

/// The presented message, the toolbar's last layout and the message's one
/// focus handle, which every presentation of this inspection tracks, so a
/// reply that rebuilds the presentation, as another commit selected does,
/// leaves focus and its ring on the text and Tab moves on from it.
pub struct State<S>(
    pub RefCell<Option<Presentation<S>>>,
    pub Cell<Option<Toolbar>>,
    pub OnceCell<FocusHandle>,
    /// The focus handles of the parents' controls, one for each parent
    /// drawn so far, at most the 128 the metadata lists. Shared with the
    /// frame's stand-ins, which clone them only where they are drawn.
    pub Rc<RefCell<Vec<FocusHandle>>>,
    /// The parent whose control held focus as the last frame was rendered,
    /// which tells focus moving onto one from focus resting on one. Kept
    /// here, not with the presentation, as the handles are: a commit that
    /// changes while a parent keeps focus is no move of focus.
    pub Cell<Option<usize>>,
);

impl<S> Default for State<S> {
    fn default() -> Self {
        Self(
            RefCell::default(),
            Cell::default(),
            OnceCell::new(),
            Rc::default(),
            Cell::default(),
        )
    }
}

/// The focus handle of parent `index`'s control in `handles`, made the first
/// time it is asked for.
fn parent_handle(handles: &RefCell<Vec<FocusHandle>>, index: usize, cx: &mut App) -> FocusHandle {
    let mut parents = handles.borrow_mut();
    while parents.len() <= index {
        parents.push(cx.focus_handle());
    }
    parents[index].clone()
}

/// How the message toolbar lays out Copy message, Hash and, in History and
/// Compare, the selected commit's Actions in an inspector the window draws
/// `width` wide, and the height of the rows they take, which the message
/// panel reserves where the window pins the inspector, so the toolbar never
/// runs into the files below. Actions stands at the trailing edge of the copy
/// controls' last row, outside the scrolling message and metadata, so it
/// stays in view however far they scroll and they keep its row for their own
/// lines.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Toolbar {
    /// File History's toolbar, which has no Actions.
    pub plain: Form,
    /// File History's with Copy message and Hash keeping only their icons
    /// ([`Self::with_icon_copies`]).
    pub icons: Form,
    /// History's and Compare's, with the commit's Actions.
    pub actions: Form,
    /// Whether the window pins the inspector, so the panel reserves the rows.
    /// An inspector at least its tight minimum wide keeps Copy message and
    /// Hash labelled and reserves nothing, as before.
    pub reserve: bool,
    /// The width inside the inspector's left border and the `px_3` that the
    /// toolbar and the metadata below it share: the room a line or a
    /// control of the metadata has, such as a parent's control.
    pub room: Pixels,
    /// The width inside the inspector's left border: the message's viewport
    /// and the width its pieces and metadata are laid out at.
    pub viewport: Pixels,
    /// The most the message panel takes, its share of the inspector's
    /// height, past which its message and metadata are not measured
    /// (`GitTurtle::message_extent`).
    pub cap: Pixels,
}

/// One layout of the toolbar's controls (DESIGN.md, "One responsive order":
/// actions become icons before the content gives way). Where the labelled
/// Copy message does not fit the row, Copy message and Hash keep only their
/// icons and share one row. Actions keeps its label and caret where they fit
/// on the copy controls' last row, otherwise only its more-actions icon there;
/// where not even that fits beside the labelled copy controls, they keep only
/// their icons too, so the three share one row rather than Actions taking a
/// row of the message's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Form {
    /// Copy message and Hash keep only their icons.
    pub compact: bool,
    /// Actions keeps its label and caret.
    pub labelled_actions: bool,
    /// The rows' height, with the panel's bottom border.
    pub height: Pixels,
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// Whether each toolbar laid out kept Copy message and Hash to their
    /// icons (`State::take_laid_out_toolbars`).
    static LAID_OUT: RefCell<Vec<bool>> = const { RefCell::new(Vec::new()) };
}

thread_local! {
    static COPY_LABEL: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static HASH_LABEL: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static COPIED_LABEL: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static ACTIONS_LABEL: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
}

impl Toolbar {
    /// The toolbar of an inspector `width` wide, measured from the interface
    /// font at the interface size.
    pub fn within(width: Pixels, tall: Pixels, pinned: bool, window: &Window) -> Self {
        let key = LineKey::current(window);
        let label = |cache, text| {
            cached_width(cache, &key, || {
                line_widths(&[(text, appearance::ui_text(12.))], window)
            })
        };
        let copy_label = label(&COPY_LABEL, "Copy message");
        let hash_label = label(&HASH_LABEL, "Hash");
        let icon = appearance::ui_size(16. + 6.);
        let copied = icon + label(&COPIED_LABEL, copy_feedback::COPIED);
        let rem = window.rem_size();
        let scale = window.scale_factor();
        let drawn = |width: Pixels| px((f32::from(width) * scale).ceil() / scale);
        let width = px((f32::from(width) * scale).round() / scale);
        let room = width - px(1.) - rem * 1.5;
        let gap = rem * 0.25;
        let padding = appearance::ui_size(2. * 10.);
        let square = appearance::ui_size(28.);
        let copy = drawn(padding + (icon + copy_label).max(copied));
        let hash = drawn(padding + (icon + hash_label).max(copied));
        let actions = drawn(
            (padding + label(&ACTIONS_LABEL, "Actions") + appearance::ui_size(6.) + rem * 0.875)
                .ceil(),
        );
        let rows = |controls: &[Pixels]| {
            let mut rows = 1.;
            let mut line = controls[0];
            for &control in &controls[1..] {
                if line + gap + control <= room {
                    line += gap + control;
                } else {
                    rows += 1.;
                    line = control;
                }
            }
            rows
        };
        let height = |rows: f32| square.ceil() * rows + gap * (rows - 1.) + rem * 0.5 + px(1.);
        let compact = copy > room;
        let (copy, hash) = if compact {
            (square, square)
        } else {
            (copy, hash)
        };
        let copy_rows = rows(&[copy, hash]);
        let plain = Form {
            compact,
            labelled_actions: false,
            height: height(copy_rows),
        };
        let icons = Form {
            compact: true,
            labelled_actions: false,
            height: height(rows(&[square, square])),
        };
        let actions = if rows(&[copy, hash, actions]) == copy_rows {
            Form {
                labelled_actions: true,
                ..plain
            }
        } else if rows(&[copy, hash, square]) == copy_rows {
            plain
        } else {
            Form {
                compact: true,
                labelled_actions: false,
                height: height(rows(&[square, square, square])),
            }
        };
        Self {
            plain,
            icons,
            actions,
            reserve: pinned,
            room,
            viewport: width - px(1.),
            cap: tall * MESSAGE_SHARE,
        }
    }

    /// The width inside the inspector's left border and the `px_3` that the
    /// toolbar and the metadata below it share, which File History's header
    /// and footer lay their rows out in (`GitTurtle::message_toolbar`).
    pub fn room(&self) -> Pixels {
        self.room
    }

    /// The least height File History's message panel keeps with this
    /// toolbar: its rows and the message's first line
    /// (`GitTurtle::render_commit_message`).
    pub fn revision_message_least(&self) -> Pixels {
        self.plain.height + first_line()
    }

    /// This toolbar with File History's Copy message and Hash keeping only
    /// their icons on one row, where labelled they take more rows.
    pub fn with_icon_copies(self) -> Option<Self> {
        (self.icons.height < self.plain.height).then_some(Self {
            plain: self.icons,
            ..self
        })
    }

    /// The form File History's toolbar takes, without Actions, or History's
    /// and Compare's, with it.
    pub fn form(&self, file_history: bool) -> Form {
        if file_history {
            self.plain
        } else {
            self.actions
        }
    }
}

impl<S: SelectionParticipant> State<S> {
    /// The toolbar of the inspector the window draws next; `None`, as where
    /// no window lays the inspector out, keeps every control labelled and
    /// reserves nothing.
    pub fn lay_out_toolbar(&self, toolbar: Option<Toolbar>) {
        #[cfg(any(test, feature = "test-support"))]
        LAID_OUT.with(|laid| {
            laid.borrow_mut()
                .extend(toolbar.map(|toolbar| toolbar.plain.compact))
        });
        self.1.set(toolbar);
    }

    /// Whether Copy message and Hash kept only their icons in each toolbar
    /// the window laid out since the last call, a frame each, oldest first,
    /// for tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn take_laid_out_toolbars() -> Vec<bool> {
        LAID_OUT.with(|laid| std::mem::take(&mut *laid.borrow_mut()))
    }

    /// Forgets the toolbars laid out so far, as a test's draw begins.
    #[cfg(any(test, feature = "test-support"))]
    pub fn forget_laid_out_toolbars() {
        LAID_OUT.with(|laid| laid.borrow_mut().clear());
    }

    /// The room a line or a control of the metadata has in the inspector the
    /// window draws next (`Toolbar::room`); `None` where no window lays the
    /// inspector out.
    pub fn details_room(&self) -> Option<Pixels> {
        self.1.get().map(|toolbar| toolbar.room)
    }

    /// The least height File History's message panel keeps in the inspector
    /// the window draws next: its toolbar and the message's first line.
    pub fn revision_message_least(&self) -> Option<Pixels> {
        self.1.get().map(|toolbar| toolbar.revision_message_least())
    }

    /// The height File History's message panel takes in the inspector the
    /// window draws next, in a body `body` tall, from this frame's inputs.
    pub fn revision_panel_height(&self, extent: Option<Pixels>, body: Pixels) -> Option<Pixels> {
        let toolbar = self.1.get()?;
        let share = body * MESSAGE_SHARE;
        let height = extent.map_or(share, |extent| (toolbar.plain.height + extent).min(share));
        Some(height.max(toolbar.revision_message_least()))
    }

    /// The height the presented message and metadata were last measured at
    /// for `width`, `bound` and `key` on a display of `scale`, with
    /// `revision`'s details or the commit's own.
    pub fn extent(
        &self,
        width: Pixels,
        bound: Pixels,
        key: &LineKey,
        scale: f32,
        revision: Option<&FileHistoryEntry>,
    ) -> Option<Pixels> {
        let state = self.0.borrow();
        let extent = state.as_ref()?.extent.as_ref()?;
        (extent.width == width
            && extent.bound == bound
            && extent.key == *key
            && extent.scale == scale.to_bits()
            && extent.details.describe(revision))
        .then_some(extent.height)
    }

    pub fn remember_extent(
        &self,
        width: Pixels,
        bound: Pixels,
        key: LineKey,
        scale: f32,
        revision: Option<&FileHistoryEntry>,
        height: Pixels,
    ) {
        if let Some(state) = self.0.borrow_mut().as_mut() {
            state.extent = Some(Extent {
                width,
                bound,
                key,
                scale: scale.to_bits(),
                details: Details::of(revision),
                height,
            });
        }
    }

    /// Drops a presentation of another OID, ending its text selection at once.
    pub fn select(&self, oid: &str, cx: &mut App) {
        let mut state = self.0.borrow_mut();
        if state.as_ref().is_some_and(|state| state.oid != oid)
            && let Some(previous) = state.take()
        {
            previous.selection.detach(cx);
        }
    }

    /// Moves the presentation out, as into a return context or warm tab.
    pub fn take(&mut self, cx: &mut App) -> Self {
        self.detach(cx);
        std::mem::take(self)
    }

    /// Replaces the presentation, ending the text selection of the one it had.
    pub fn replace(&mut self, next: Self, cx: &mut App) {
        self.detach(cx);
        *self = next;
    }

    fn detach(&self, cx: &mut App) {
        let selection = self
            .0
            .borrow()
            .as_ref()
            .map(|state| state.selection.clone());
        if let Some(selection) = selection {
            selection.detach(cx);
        }
    }

    /// The presented message's focus handle, which its text tracks.
    #[cfg(any(test, feature = "test-support"))]
    pub fn focus(&self) -> Option<FocusHandle> {
        self.0.borrow().as_ref().map(|state| state.focus.clone())
    }

    /// What scrolls a parent's control of the presented commit into the
    /// message's view, whole with its ring's room, as the keyboard reaches it.
    pub fn parent_reveal(&self) -> Option<FocusReveal> {
        self.0.borrow().as_ref().map(|state| state.reveal.clone())
    }

    /// The presented commit's parents' Tab stops ([`ParentStops`]).
    pub fn parent_stops(&self) -> Option<Rc<ParentStops>> {
        self.0
            .borrow()
            .as_ref()
            .map(|state| state.parent_stops.clone())
    }

    /// Stand-in focus stops for parents when the list does not draw metadata.
    pub fn parent_stand_ins(
        &self,
        parents: usize,
        metadata: usize,
        room: Pixels,
        window: &Window,
        cx: &App,
    ) -> Option<AnyElement> {
        if parents == 0 {
            return None;
        }
        let focused = self
            .3
            .borrow()
            .iter()
            .take(parents)
            .position(|handle| handle.is_focused(window));
        let moved = self.4.replace(focused) != focused && focused.is_some();
        let presentation = self.0.borrow();
        let state = presentation.as_ref()?;
        let view = (moved
            && window.last_input_was_keyboard()
            && state.reveal.focused_bounds(window, cx).is_none())
        .then(|| state.scroll.viewport_bounds().size.height);
        state.parent_stops.revealing.set(view);
        if view.is_some() {
            state.scroll.scroll_to(ListOffset {
                item_ix: metadata,
                offset_in_item: px(0.),
            });
        }
        let stops = state.parent_stops.clone();
        let handles = self.3.clone();
        Some(
            div()
                .absolute()
                .size_full()
                .flex()
                .flex_col()
                .child(in_frame(move |bounds, window, cx| {
                    if stops.drawn.take() {
                        return div().into_any_element();
                    }
                    if bounds.size.height <= room {
                        let focused = handles
                            .borrow()
                            .iter()
                            .take(parents)
                            .find(|handle| handle.is_focused(window))
                            .cloned();
                        return div()
                            .children(
                                focused.map(|handle| div().track_focus(&handle.tab_stop(false))),
                            )
                            .into_any_element();
                    }
                    let stand_ins: Vec<_> = (0..parents)
                        .map(|index| {
                            div().track_focus(&parent_handle(&handles, index, cx).tab_stop(true))
                        })
                        .collect();
                    div().children(stand_ins).into_any_element()
                }))
                .into_any_element(),
        )
    }

    /// The focus handle the control of parent `index` tracks.
    pub fn parent_focus(&self, index: usize, cx: &mut App) -> FocusHandle {
        parent_handle(&self.3, index, cx)
    }

    /// The presented message and metadata's height as last measured.
    #[cfg(any(test, feature = "test-support"))]
    pub fn measured(&self) -> Option<Pixels> {
        let state = self.0.borrow();
        state.as_ref()?.extent.as_ref().map(|extent| extent.height)
    }

    /// How far the presented message and metadata run past their viewport,
    /// as the list last measured them.
    #[cfg(any(test, feature = "test-support"))]
    pub fn overflow(&self) -> Option<Pixels> {
        self.0
            .borrow()
            .as_ref()
            .map(|state| state.scroll.max_offset_for_scrollbar().y)
    }

    pub fn retained_bytes(&self) -> usize {
        self.0.borrow().as_ref().map_or(0, |state| {
            state.oid.capacity()
                + state
                    .pieces
                    .iter()
                    .map(|piece| piece.text.len())
                    .sum::<usize>()
                + state.pieces.capacity() * (std::mem::size_of::<Piece>() + 256)
                + state.selection.retained_bytes()
                + state
                    .extent
                    .as_ref()
                    .map_or(0, |extent| extent.details.retained_bytes())
        })
    }

    /// Copies the presented message's selected text, byte for byte, and
    /// reports whether there was any.
    pub fn copy_selection(&self, cx: &mut App) -> bool {
        let selection = self
            .0
            .borrow()
            .as_ref()
            .map(|state| state.selection.clone());
        selection.is_some_and(|selection| selection.copy(cx))
    }

    pub fn presentation(
        &self,
        commit: &Commit,
        cx: &mut App,
    ) -> (Arc<Vec<Piece>>, ListState, FocusHandle, S) {
        let mut retained = self.0.borrow_mut();
        let scale = appearance::ui_scale();
        if retained
            .as_ref()
            .is_none_or(|state| state.oid != commit.oid)
            && let Some(previous) = retained.take()
        {
            previous.selection.detach(cx);
        }
        let state = retained.get_or_insert_with(|| {
            let mut pieces = Vec::new();
            append_pieces(&mut pieces, &commit.subject, true, 0);
            let body = if commit.subject.is_empty() {
                0
            } else {
                commit.subject.len() + 2
            };
            append_pieces(&mut pieces, &commit.body, false, body);
            // The last piece always keeps its text's end.
            let message_len = pieces
                .last()
                .map_or(0, |piece| piece.start + piece.text.len());
            let pieces = Arc::new(pieces);
            // The text is a Tab stop: GPUI ignores the `tab_stop` of the div
            // that tracks this handle, so the handle carries it.
            let focus = self
                .2
                .get_or_init(|| cx.focus_handle().tab_stop(true))
                .clone();
            let scroll = ListState::new(pieces.len() + 1, ListAlignment::Top, px(100.))
                .with_uniform_item_height(appearance::ui_size(24.));
            Presentation {
                oid: commit.oid.clone(),
                reveal: FocusReveal::for_list(scroll.clone(), Trigger::Keyboard),
                parent_stops: Rc::default(),
                selection: S::new_selection(pieces.clone(), message_len, focus.clone(), cx),
                scroll,
                pieces,
                focus,
                scale,
                extent: None,
            }
        });
        if state.scale != scale {
            state.scroll.remeasure();
            state.scale = scale;
        }
        (
            state.pieces.clone(),
            state.scroll.clone(),
            state.focus.clone(),
            state.selection.clone(),
        )
    }
}

pub fn append_pieces(pieces: &mut Vec<Piece>, mut text: &str, title: bool, base: usize) {
    let mut first = true;
    let mut start = base;
    while !text.is_empty() {
        let limit = text.floor_char_boundary(PIECE_BYTES.min(text.len()));
        let prefix = &text[..limit];
        let line_end = prefix
            .match_indices('\n')
            .take(PIECE_LINES)
            .last()
            .map(|(ix, _)| ix + 1);
        let end = if limit == text.len()
            && prefix.bytes().filter(|byte| *byte == b'\n').count() < PIECE_LINES
        {
            limit
        } else if let Some(end) = line_end {
            end
        } else {
            let preferred = prefix
                .char_indices()
                .rev()
                .find(|(_, ch)| ch.is_whitespace())
                .map(|(ix, ch)| ix + ch.len_utf8())
                .filter(|end| *end >= limit / 2)
                .unwrap_or(limit);
            prefix
                .grapheme_indices(true)
                .take_while(|(ix, _)| *ix <= preferred)
                .map(|(ix, _)| ix)
                .last()
                .filter(|end| *end > 0)
                .unwrap_or(limit)
        };
        let piece = &text[..end];
        // The following row supplies this line break; leaving it on both rows
        // would add an empty visual line at every virtualization boundary.
        let display = if end < text.len() {
            piece.strip_suffix('\n').unwrap_or(piece)
        } else {
            piece
        };
        pieces.push(Piece {
            start,
            text: display.to_owned().into(),
            title,
            body_start: !title && first,
        });
        first = false;
        start += end;
        text = &text[end..];
    }
}

pub fn full_message(commit: &Commit) -> String {
    if commit.body.is_empty() {
        commit.subject.clone()
    } else if commit.subject.is_empty() {
        commit.body.clone()
    } else {
        format!("{}\n\n{}", commit.subject, commit.body)
    }
}

/// Single-line navigation labels never shape or announce a megabyte title.
/// The inspector and explicit message copy remain complete.
pub fn summary(text: &str) -> String {
    let end = text.floor_char_boundary(512.min(text.len()));
    if end == text.len() {
        text.to_owned()
    } else {
        let end = text[..end]
            .grapheme_indices(true)
            .next_back()
            .map_or(0, |(index, _)| index);
        format!("{}…", &text[..end])
    }
}

/// The room a message piece keeps clear at its right for the viewport's scrollbar.
pub fn scrollbar_reserve() -> Pixels {
    Scrollbar::width() + appearance::ui_size(4.)
}

/// The message's first line as [`render_piece`] lays it out.
pub fn first_line() -> Pixels {
    let line = (appearance::ui_text(15.) * 1.35).max(appearance::ui_size(20.25));
    (appearance::ui_size(13. * 0.5) + line).ceil()
}

pub fn render_piece<S: SelectionParticipant>(
    piece: &Piece,
    index: usize,
    selection: &S,
    cx: &App,
) -> impl IntoElement {
    let colors = palette(cx);
    static_text(
        div()
            .id(("commit-message-piece", index))
            .debug_selector(move || format!("commit-message-piece-{index}")),
        piece.text.clone(),
    )
    .w_full()
    .min_w_0()
    .px_3()
    .pr(scrollbar_reserve())
    .when(index == 0, |row| row.pt_2())
    .when(piece.body_start && index > 0, |row| row.pt_3())
    .text_color(rgb(colors.text))
    .text_size(appearance::ui_text(if piece.title { 15. } else { 12. }))
    .line_height(relative(if piece.title { 1.35 } else { 1.5 }))
    .when(piece.title, |row| row.font_weight(FontWeight::MEDIUM))
    .min_h(appearance::ui_size(if piece.title { 20.25 } else { 18. }))
    .child(selection.piece_element(piece))
}

/// The message viewport's overflow cue, built as the frame paints.
pub fn message_cue(scroll: ListState, reveal: Option<FocusReveal>, cx: &App) -> impl IntoElement {
    let surface: Hsla = rgb(palette(cx).panel).into();
    div().absolute().size_full().flex().flex_col().child(
        in_frame(move |_, _, _| {
            if scroll.viewport_bounds().size.height < SHORTEST_SCROLL_TRACK {
                return message_fades(scroll, reveal, surface).into_any_element();
            }
            probed(
                div()
                    .debug_selector(|| "commit-message-scrollbar".into())
                    .size_full()
                    .child(
                        Scrollbar::vertical(&scroll)
                            .id("commit-message-scrollbar")
                            .mode(ScrollbarMode::Always),
                    ),
                "scrollbar",
            )
            .into_any_element()
        })
        .named("commit-message-scrollbar"),
    )
}

/// The fades over a message viewport too short for a thumb that moves.
pub fn message_fades(
    scroll: ListState,
    reveal: Option<FocusReveal>,
    surface: Hsla,
) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, cx| {
            let list = scroll.viewport_bounds();
            let full = appearance::ui_size(EDGE_FADE);
            if list.size.height < full {
                return;
            }
            let fade = full.min(list.size.height / 4.);
            let ring = reveal
                .as_ref()
                .and_then(|reveal| reveal.focused_bounds(window, cx))
                .map(|control| control.dilate(appearance::button_ring_room(cx)));
            let (top_fade, bottom_fade) = fade_reach(list, fade, ring);
            let slack = px(0.5);
            let scrolled = -scroll.scroll_px_offset_for_scrollbar().y;
            let band = |angle: f32| {
                linear_gradient(
                    angle,
                    linear_color_stop(surface.opacity(0.), 0.),
                    linear_color_stop(surface, 1.),
                )
            };
            if scrolled > slack && top_fade > Pixels::ZERO {
                let top = Bounds::new(list.origin, size(list.size.width, top_fade));
                window.paint_quad(fill(top, band(0.)));
            }
            if scrolled < scroll.max_offset_for_scrollbar().y - slack && bottom_fade > Pixels::ZERO
            {
                let bottom = Bounds::new(
                    point(list.left(), list.bottom() - bottom_fade),
                    size(list.size.width, bottom_fade),
                );
                window.paint_quad(fill(bottom, band(180.)));
            }
        },
    )
    .absolute()
    .size_full()
}
