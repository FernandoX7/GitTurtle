use gitturtle_prefs::{AppSettings, DisplayChoice};
use gitturtle_ui::{
    a11y as native_accessibility,
    appearance::{self, ThemeChoice, custom::ThemeSelection, palette},
    controls::{icon, note_control_tooltip, refusing_input},
};
use gpui_kit::{
    component::{
        Selectable, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputState},
        switch::Switch,
    },
    prelude::FluentBuilder,
    *,
};
use std::path::{Path, PathBuf};

/// Fixed list rows are snapped by GPUI before layout. Preserve row positions
/// with the same old/new metrics, including each window's device scale.
#[derive(Clone, Copy)]
pub struct ListScales {
    pub history: f32,
    pub files: f32,
    pub navigation: f32,
    pub lineage: f32,
}

impl ListScales {
    pub fn new(old: f32, new: f32, density: appearance::Density, window: &Window) -> Option<Self> {
        if old == new {
            return None;
        }
        let ratio = |base| {
            f32::from(window.pixel_snap(px(base * new)))
                / f32::from(window.pixel_snap(px(base * old)))
        };
        Some(Self {
            history: ratio(density.history_row_height_at_scale(1.)),
            files: ratio(density.file_row_height_at_scale(1.)),
            navigation: ratio(30.),
            lineage: ratio(68.),
        })
    }
}

pub fn rescale_list_scroll(scroll: &UniformListScrollHandle, ratio: f32) {
    let mut state = scroll.0.borrow_mut();
    let offset = state.base_handle.offset();
    state
        .base_handle
        .set_offset(point(offset.x, offset.y * ratio));
    // Geometry now belongs to the old font. In particular, Working Changes
    // must not mistake this intentional viewport change for a density resize
    // and reveal an offscreen selected row over the user's manual position.
    state.last_item_size = None;
}

/// Whether the Your themes rows stand off a row boundary in the frame being
/// drawn, so that a row partly scrolled out of the viewport crosses the focus
/// ring's room at one end of it. The answer is taken from where the list will
/// stand ([`planned_rows_top`]), which the page reveal of a focused row reads
/// too (`reveal_in_page`). Within half a device pixel of a boundary counts as
/// on it, since no painted edge moves.
pub fn rows_off_boundary(
    scroll: &UniformListScrollHandle,
    row: Pixels,
    viewport: Pixels,
    rows: usize,
    window: &Window,
) -> bool {
    let top = planned_rows_top(scroll, row, viewport, rows);
    let row = f32::from(row);
    let phase = f32::from(top).rem_euclid(row);
    phase.min(row - phase) > 0.5 / window.scale_factor()
}

/// How far the Your themes list will be scrolled in the frame being drawn.
/// The list applies a pending `scroll_to_item` in its prepaint, after this
/// render, so the answer is where the list will stand and not where it stood:
/// `reveal_focused_row`'s Nearest scroll leaves the offset alone while the row
/// is whole in the viewport and otherwise lands the row's top or bottom on the
/// viewport's, a row boundary, as the list itself resolves it.
pub fn planned_rows_top(
    scroll: &UniformListScrollHandle,
    row: Pixels,
    viewport: Pixels,
    rows: usize,
) -> Pixels {
    use gpui_kit::ScrollStrategy::{Bottom, Center, Nearest, Top};
    let state = scroll.0.borrow();
    let mut top = -state.base_handle.offset().y;
    if let Some(reveal) = &state.deferred_scroll_to_item {
        let item_top = row * reveal.item_index as f32;
        let lead = row * reveal.offset as f32;
        let above = item_top < top + lead;
        let below = item_top + row > top + viewport;
        if reveal.scroll_strict || above || below {
            let strategy = match reveal.strategy {
                Nearest if above => Top,
                Nearest if below => Bottom,
                strategy => strategy,
            };
            let target = match strategy {
                Top => item_top - lead,
                Bottom => item_top + row - viewport,
                Center => item_top + row / 2. - (lead + (viewport - lead) / 2.),
                Nearest => top,
            };
            let reach = (row * rows as f32 - viewport).max(Pixels::ZERO);
            top = target.max(Pixels::ZERO).min(reach);
        }
    }
    top
}

/// A Page Up, Page Down, Home or End in Settings (`GitTurtle::scroll_settings_page`).
#[derive(Clone, Copy)]
pub enum PageStep {
    Up,
    Down,
    Top,
    Bottom,
}

/// Scroll the Settings page the least that brings the span from window y
/// `top` to `bottom`, measured at the page's current offset, inside the
/// page's viewport, as the Your themes list's own Nearest reveal does inside
/// the list: nothing while it fits, else its top onto the viewport's top or
/// its bottom onto the viewport's bottom, the top when it is taller than the
/// viewport. The viewport is the page's from the last frame it was
/// prepainted in, which a focus change does not move; GPUI clamps the offset
/// to the page's reach.
pub fn reveal_in_page(page: &ScrollHandle, top: Pixels, bottom: Pixels) {
    let viewport = page.bounds();
    if viewport.size.height <= Pixels::ZERO {
        return;
    }
    let delta = if top < viewport.top() || bottom - top > viewport.size.height {
        viewport.top() - top
    } else if bottom > viewport.bottom() {
        viewport.bottom() - bottom
    } else {
        return;
    };
    let offset = page.offset();
    page.set_offset(point(offset.x, offset.y + delta));
}

/// The Your themes rows' corner radius.
pub const ROW_RADIUS: Pixels = px(6.);

/// Whether the Your themes row on `hitbox` shows its hover fill in the frame
/// being painted, decided as GPUI decides an element's hover style: the
/// pointer is over the row, no drag is active, and the last input was not a
/// touch, which leaves the pointer where it was and so would otherwise keep
/// the row hovered. GPUI keeps the last input's modality to itself
/// (`Window::last_input_was_touch` is crate-private), so the row asks GPUI's
/// own style computation, `Interactivity::compute_style`, for a hover style
/// that shows a probe: the answer follows every modality rule GPUI applies to
/// hover styles, now and after an upgrade.
pub fn row_hovered(hitbox: &Hitbox, window: &mut Window, cx: &mut App) -> bool {
    let mut probe = div().invisible().hover(|style| style.visible());
    probe
        .interactivity()
        .compute_style(None, Some(hitbox), window, cx)
        .visibility
        == gpui_kit::Visibility::Visible
}

/// Where a Your themes row is drawn in the frame being prepainted, for the
/// fill the list paints beneath the rows: the row's bounds, its content mask,
/// a hitbox of the row's own bounds, which is hovered exactly when the row
/// is, and whether the row is the just-imported one.
pub struct RowFill {
    pub bounds: Bounds<Pixels>,
    pub mask: ContentMask<Pixels>,
    pub hitbox: Hitbox,
    pub imported: bool,
}

/// Baselines distinguish a saved value moving externally from an unfinished edit.
pub struct DraftState<S = ()> {
    pub branch: String,
    /// The repository Name and Email hold text for, and the identity they
    /// were last filled with there: `None` while they wait for one to be
    /// read (`GitTurtle::loaded_identity`), empty with their placeholders
    /// but for what the person typed for that repository
    /// (`GitTurtle::sync_identity_fields`).
    pub identity: Option<(PathBuf, Option<(String, String)>)>,
    /// The settings whose save last failed, in use and not on disk, until a
    /// save of the settings in use succeeds: Return in Default branch saves
    /// them again, as Retry save does (`GitTurtle::save_default_branch`),
    /// whatever the window's error line says by then. Read from that
    /// line's text, the failure was forgotten once another operation's
    /// error replaced it, and Return in the field saved nothing.
    pub failed_save: Option<AppSettings>,
    /// Coalesces rapid setting toggles onto one queued preference-writer job
    /// instead of overflowing the 8-slot writer queue with Busy errors.
    pub saver: S,
    /// Monotonic generation incremented each time a new settings-save batch is
    /// spawned, so stale `Ok` or `Err` replies never overwrite a newer batch.
    pub save_generation: u64,
    pub retry: Option<Task<()>>,
}

impl<S: Default> DraftState<S> {
    pub fn new(branch: String) -> Self {
        Self {
            branch,
            identity: None,
            failed_save: None,
            saver: S::default(),
            save_generation: 0,
            retry: None,
        }
    }
}

impl<S> DraftState<S> {
    pub fn branch_update(&mut self, saved: &str, edited: &str) -> Option<String> {
        if edited != self.branch && edited != saved {
            return None;
        }
        self.branch = saved.into();
        (edited != saved).then(|| saved.into())
    }

    pub fn identity_update(
        &mut self,
        path: &Path,
        effective: &(String, String),
        edited: &(String, String),
    ) -> Option<(String, String)> {
        if let Some((scope, Some(baseline))) = &self.identity
            && scope == path
            && edited != baseline
            && edited != effective
        {
            return None;
        }
        self.identity = Some((path.to_owned(), Some(effective.clone())));
        (edited != effective).then(|| effective.clone())
    }

    pub fn reset_identity(&mut self, path: Option<&Path>, effective: (String, String)) {
        self.identity = path.map(|path| (path.to_owned(), Some(effective)));
    }

    /// Whether `value`, the text of field `index` (Name, then Email), is
    /// one read from the repository rather than typed: the identity the
    /// window holds, `read`, or the one the fields were last filled with,
    /// `baseline`, which an unsaved edit of the other field keeps.
    pub fn was_read(
        baseline: &(String, String),
        read: Option<&(String, String)>,
        index: usize,
        value: &str,
    ) -> bool {
        let holds =
            |(name, email): &(String, String)| *value == *if index == 0 { name } else { email };
        read.is_some_and(holds) || holds(baseline)
    }
}

/// The bounds of the element whose debug selector is `selector`, drawing a
/// frame that builds every view when the cached Settings page hides it
/// (`window.draw` replays cached views instead of calling their render, which
/// skips `debug_selector` and keeps `debug_bounds` empty, except around
/// `div` paints), so a selector on the cached Settings page is missing after a
/// frame that reused the page; when the last frame lacks `selector`, draw one
/// that builds every view and look again. Read page selectors before counting
/// builds, never inside a measured window.
#[cfg(any(test, feature = "test-support"))]
pub fn shown(
    cx: &mut gpui_kit::VisualTestContext,
    selector: &'static str,
) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(selector).or_else(|| {
        page_shows(cx, selector);
        cx.debug_bounds(selector)
    })
}

/// Whether `selector` is on screen in a frame that builds every view, for
/// tests: a negative check on a page selector needs that frame, since after a
/// replayed frame every page selector is missing. Pending work runs first, so
/// no later frame that replays a picker card body replaces that frame.
#[cfg(any(test, feature = "test-support"))]
pub fn page_shows(cx: &mut gpui_kit::VisualTestContext, selector: &'static str) -> bool {
    cx.run_until_parked();
    cx.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear(cx);
    });
    let shown = cx.debug_bounds(selector).is_some();
    cx.run_until_parked();
    shown
}

/// Re-homes a toolkit input's view node behind the cached Settings page.
///
/// `Input` renders its `InputState` as a view, and the toolkit's text element
/// notifies that state from `paint` on every frame. A notify issued while the
/// window draws runs no observer: GPUI parks the entity in the window's dirty
/// set and, at the next draw, marks it and every view above its dispatch node
/// dirty. With the input's node inside the page, that made the page rebuild on
/// every frame, whatever caused the frame. This element, prepainted after the
/// page, registers the input's node here instead, so the next draw marks only
/// the input, the app view and the root. The page still follows the inputs it
/// shows through `SettingsPage`'s observers, which fire for the notifies that
/// change an input: typing, the caret, focus and selection.
///
/// This relies on the pinned GPUI's `DispatchTree::set_view_id`, where the
/// last registration of a view's node wins and `view_path_reversed` is the
/// only reader; GPUI marks `set_view_id` for removal. A GPUI update that
/// changes either must keep
/// `state_from_other_features_builds_the_page_through_the_reconciler` green:
/// its idle notification asserts the page is replayed.
pub struct ViewNodeAnchor {
    view: EntityId,
}

impl ViewNodeAnchor {
    pub fn new(view: EntityId) -> Self {
        Self { view }
    }
}

impl IntoElement for ViewNodeAnchor {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for ViewNodeAnchor {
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
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        window.set_view_id(self.view);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

/// Where the Settings page's last build placed each picker card's body: its
/// retained views, its bounds, and the content mask and text style of its
/// place. The page's render clears the list and each [`CardSlot`] records its
/// slot while the page is prepainted; a frame that replays the page keeps the
/// previous build's slots, which a replayed page still matches.
#[derive(Clone, Default)]
pub struct CardSlots(pub std::rc::Rc<std::cell::RefCell<Vec<CardSlotState>>>);

#[cfg(any(test, feature = "test-support"))]
impl CardSlots {
    /// What [`CardLayer`] painted last for the card that shows `miniature`,
    /// in paint order.
    pub fn painted(&self, miniature: EntityId) -> Vec<CardPart> {
        self.0
            .borrow()
            .iter()
            .find(|slot| slot.miniature.entity_id() == miniature)
            .map(|slot| slot.painted.borrow().clone())
            .unwrap_or_default()
    }

    /// The cards the last page build placed.
    pub fn len(&self) -> usize {
        self.0.borrow().len()
    }

    /// Whether no cards were placed.
    pub fn is_empty(&self) -> bool {
        self.0.borrow().is_empty()
    }
}

/// Test-only: one part `LayerCard` painted. `Fill` names the caption color
/// it chose from the card's own palette.
#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CardPart {
    Fill(u32),
    Body,
    Miniature,
    Ring,
}

/// The picker card group whose hover and press the card body shows.
pub const CARD_GROUP: &str = "settings-theme-choice";

/// The pointer state of a picker card as its last page paint saw it, by the
/// predicates GPUI evaluates for `group_hover` and `group_active`.
#[derive(Clone, Copy, Default, PartialEq)]
struct CardPointer {
    hovered: bool,
    pressed: bool,
}

impl CardPointer {
    /// The state [`CardProbe`]'s box shows in `style`, the text style it
    /// sets for its content.
    fn shown(style: &TextStyle) -> Self {
        Self {
            hovered: style.font_style == FontStyle::Italic,
            pressed: style.font_weight == FontWeight::BLACK,
        }
    }
}

/// What a picker card's page elements leave for `LayerCard`: the pointer
/// state [`CardProbe`] expected at prepaint and read at paint, and the
/// content mask at the card button's content ([`CardProbe`]'s prepaint),
/// under which the preview's hover ring was drawn.
#[derive(Default)]
pub struct CardShared {
    pointer: std::cell::Cell<CardPointer>,
    outer: std::cell::Cell<ContentMask<Pixels>>,
}

pub struct CardSlotState {
    pub body: Entity<ThemeCardBody>,
    pub miniature: Entity<ThemePreviewBody>,
    /// The card's own palette: the caption fill and the miniature's text pin.
    pub palette: appearance::Palette,
    /// The applied accent, which draws the hover ring.
    pub accent: u32,
    pub bounds: Bounds<Pixels>,
    pub mask: ContentMask<Pixels>,
    pub text: TextStyle,
    pub shared: std::rc::Rc<CardShared>,
    #[cfg(any(test, feature = "test-support"))]
    pub painted: std::rc::Rc<std::cell::RefCell<Vec<CardPart>>>,
}

/// What a picker card's body shows, apart from pointer state: the card's
/// theme and whether it is the applied one, and the applied palette's tokens
/// its status marks draw in, only where it draws them. [`ThemeCardBody`] is
/// built again only when this changes, so a live-preview edit replays every
/// card body except the selected card's when it edits the accent, accent
/// foreground or canvas color and the warned cards' when it edits the warning
/// or canvas color. The hover ring, also in the accent, is drawn outside the body.
#[derive(Clone, PartialEq)]
pub struct CardKey {
    pub palette: appearance::Palette,
    pub name: SharedString,
    pub description: SharedString,
    pub warnings: usize,
    pub tag: Option<SharedString>,
    /// The description takes a second line when one cannot hold it, before
    /// it ends in an ellipsis: the Omarchy card's. Every other card keeps
    /// its description to one line.
    pub wrap: bool,
    /// The applied accent, accent foreground and canvas, which draw the
    /// check badge and its ring; absent on a card that is not selected,
    /// which draws no badge.
    pub badge: Option<(u32, u32, u32)>,
    /// The applied warning and canvas colors, which draw the readability
    /// glyph; absent on a card without findings, which draws no glyph.
    pub marks: Option<(u32, u32)>,
}

impl CardKey {
    pub fn new(
        palette: appearance::Palette,
        name: SharedString,
        description: SharedString,
        warnings: usize,
        tag: Option<SharedString>,
        selected: bool,
        active: appearance::Palette,
    ) -> Self {
        Self {
            palette,
            name,
            description,
            warnings,
            tag,
            wrap: false,
            badge: selected.then_some((active.accent, active.accent_foreground, active.canvas)),
            marks: (warnings > 0).then_some((active.warning, active.canvas)),
        }
    }
}

/// A picker card's place on the page: laid out in flow like the cached body
/// it stands for, and recorded in [`CardSlots`] when the page is prepainted,
/// with the text style the body would inherit there. [`CardLayer`] draws the
/// body.
///
/// The page is rebuilt with `Window::refreshing` set on every palette
/// application, which bars reuse for every cached view nested in it, so card
/// bodies inside the page were built again on every live-preview edit. Nor
/// can the page issue the deferred draw itself: a replayed page copies its
/// deferred draws without prepainting them, which leaves each body's cached
/// prepaint range pointing into an older frame.
pub struct CardSlot {
    pub body: Entity<ThemeCardBody>,
    pub miniature: Entity<ThemePreviewBody>,
    pub palette: appearance::Palette,
    pub accent: u32,
    pub shared: std::rc::Rc<CardShared>,
    pub slots: CardSlots,
}

impl Element for CardSlot {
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
        // The layout a cached view requests: its root style alone.
        let mut style = Style::default();
        style.refine(&StyleRefinement::default().size_full());
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        self.slots.0.borrow_mut().push(CardSlotState {
            body: self.body.clone(),
            miniature: self.miniature.clone(),
            palette: self.palette,
            accent: self.accent,
            bounds,
            mask: window.content_mask(),
            text: window.text_style(),
            shared: std::rc::Rc::clone(&self.shared),
            #[cfg(any(test, feature = "test-support"))]
            painted: std::rc::Rc::default(),
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

impl IntoElement for CardSlot {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// Reads a picker card's pointer state while the page paints. GPUI knows
/// which group is hovered only then: it registers group hitboxes during
/// paint, after the frame's hit test. The probe's box turns its text style
/// italic under the card group's hover and black under its press, the same
/// predicates the card's `group_hover` and `group_active` styles used, and
/// the probe stores what it reads for `LayerCard`, which paints later in
/// the same frame. Nothing inside draws text. The box's own listeners notify
/// the page on a hover change and refresh the window on a press, so the
/// state is read again whenever it changes. The probe stands beside the
/// preview in the card button, so its prepaint also records the button's
/// content mask.
///
/// Its prepaint also stores the state the paint is expected to read, which
/// `LayerCard` prepaints the card's content under: before the paint, the
/// box's styles fall back to the hover and press its listeners recorded at
/// the input, and a hover is not shown after keyboard input. So the frame
/// that shows a hover change, a press or a switch prepaints the card under
/// its clip, and no further frame is drawn to correct it.
pub struct CardProbe(pub std::rc::Rc<CardShared>);

impl Element for CardProbe {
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
        let mut style = Style::default();
        style.refine(&StyleRefinement::default().size_full());
        (window.request_layout(style, None, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        self.0.outer.set(window.content_mask());
        let expected = CardPointer::shown(&window.text_style());
        self.0.pointer.set(CardPointer {
            hovered: expected.hovered && !window.last_input_was_keyboard(),
            ..expected
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        window: &mut Window,
        _: &mut App,
    ) {
        self.0.pointer.set(CardPointer::shown(&window.text_style()));
    }
}

impl IntoElement for CardProbe {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// Draws each picker card's body at the slot the page recorded, after the
/// root tree as a deferred draw (`Window::defer_draw`) under the slot's
/// content mask, so the page's scroll viewport still clips it.
///
/// It stands beside the cached page, outside it, so it runs every frame: each
/// card's body and miniature are cached views prepainted with the window's
/// own `refreshing`, reused on a notify-driven frame whether the page around
/// them was built or replayed. At priority 0 the cards paint before dialogs,
/// popups and tooltips, and after every part of the page that is not itself
/// deferred.
pub struct CardLayer {
    pub slots: CardSlots,
}

impl Element for CardLayer {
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
        let style = Style {
            position: Position::Absolute,
            ..Style::default()
        };
        (window.request_layout(style, None, cx), ())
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
        for slot in self.slots.0.borrow().iter() {
            let size = slot.bounds.size;
            let mut card = LayerCard {
                // The text style the body inherits on the page, with its
                // color pinned to the card's own: GPUI's reuse key compares
                // the ambient text style, and the page's follows the active
                // palette. Every text in the body sets its own color.
                text: pinned_text(&slot.text, slot.palette.text),
                body: div()
                    .w(size.width)
                    .h(size.height)
                    .child(
                        slot.body
                            .clone()
                            .cached(StyleRefinement::default().size_full()),
                    )
                    .into_any_element(),
                miniature: None,
                parts: slot.body.read(cx).parts.clone(),
                view: slot.miniature.clone(),
                palette: slot.palette,
                accent: slot.accent,
                bounds: slot.bounds,
                mask: slot.mask,
                hovered: slot.shared.pointer.get().hovered,
                shared: std::rc::Rc::clone(&slot.shared),
                #[cfg(any(test, feature = "test-support"))]
                painted: std::rc::Rc::clone(&slot.painted),
            }
            .into_any_element();
            card.layout_as_root(size.map(AvailableSpace::Definite), window, cx);
            // Under the button's mask, where the ring was drawn; the
            // preview's own content paints under the slot's.
            let outer = slot.shared.outer.get();
            window.defer_draw(card, slot.bounds.origin, 0, Some(outer));
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut (),
        _: &mut (),
        _: &mut Window,
        _: &mut App,
    ) {
    }
}

impl IntoElement for CardLayer {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// `style` as a refinement that sets every field, with `color` in place of
/// its color.
fn pinned_text(style: &TextStyle, color: u32) -> TextStyleRefinement {
    TextStyleRefinement {
        color: Some(rgb(color).into()),
        font_family: Some(style.font_family.clone()),
        font_features: Some(style.font_features.clone()),
        font_fallbacks: style.font_fallbacks.clone(),
        font_size: Some(style.font_size),
        line_height: Some(style.line_height),
        font_weight: Some(style.font_weight),
        font_style: Some(style.font_style),
        background_color: style.background_color,
        underline: style.underline,
        strikethrough: style.strikethrough,
        white_space: Some(style.white_space),
        text_overflow: style.text_overflow.clone(),
        text_align: Some(style.text_align),
        line_clamp: style.line_clamp,
    }
}

/// The miniature box and the caption of a [`ThemeCardBody`], recorded when
/// the body is laid out, and whether the description wrapped onto a second
/// line ([`CardKey`]'s `wrap`), so the caption grew into that box.
#[derive(Clone, Copy, Default)]
struct CardParts {
    place: Bounds<Pixels>,
    caption: Bounds<Pixels>,
    wrapped: bool,
}

/// One card of [`CardLayer`], painted in the order the card's own div tree
/// painted it: the cached miniature, the caption's fill, the cached body (the
/// caption's text, marks, swatches and top border), and last the preview's
/// 1 px hover ring, over the miniature's top corners and anti-aliased edge.
/// The fill and the ring follow the pointer state this frame's page paint
/// read ([`CardProbe`]), so the cached body holds nothing that changes with
/// hover or press and a replayed body is never stale.
///
/// The preview clipped its content to the inside of its border while the
/// border was visible (`Style::overflow_mask`), so a hovered card's content
/// is prepainted and painted under that clip too; the clip is part of GPUI's
/// reuse key, so the body and the miniature are built again under it. The
/// state known at prepaint is the one [`CardProbe`] expected when the page
/// was last prepainted, or the last page paint's on a frame that replays
/// the page. When this frame's paint finds it changed, as a scroll under a
/// resting pointer can, the card asks for one more frame, which prepaints it
/// under the right clip.
struct LayerCard {
    text: TextStyleRefinement,
    body: AnyElement,
    miniature: Option<AnyElement>,
    /// The miniature box and the caption, as the body last laid them out.
    parts: std::rc::Rc<std::cell::Cell<CardParts>>,
    view: Entity<ThemePreviewBody>,
    palette: appearance::Palette,
    accent: u32,
    bounds: Bounds<Pixels>,
    /// The content mask of the card's slot, inside the preview.
    mask: ContentMask<Pixels>,
    /// Whether the card was hovered when this was prepainted.
    hovered: bool,
    shared: std::rc::Rc<CardShared>,
    #[cfg(any(test, feature = "test-support"))]
    painted: std::rc::Rc<std::cell::RefCell<Vec<CardPart>>>,
}

impl LayerCard {
    /// The clip of the preview's content: its slot's, and inside the
    /// preview's border while that border is drawn.
    fn content_mask(&self) -> ContentMask<Pixels> {
        if self.hovered {
            self.mask.intersect(&ContentMask {
                bounds: self.bounds,
            })
        } else {
            self.mask
        }
    }
}

impl Element for LayerCard {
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
        let body = &mut self.body;
        let layout = window.with_text_style(Some(self.text.clone()), |window| {
            body.request_layout(window, cx)
        });
        (layout, ())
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
        let text = self.text.clone();
        let mask = self.content_mask();
        window.with_content_mask(Some(mask), |window| {
            window.with_text_style(Some(text), |window| {
                self.body.prepaint(window, cx);
                // The body has laid its miniature box out by now, this frame or
                // in the frame it replays, which had the same bounds.
                let CardParts { place, wrapped, .. } = self.parts.get();
                let mut miniature = div()
                    .w(place.size.width)
                    .h(place.size.height)
                    // Pinned as in the body: nothing inside draws text.
                    .text_color(rgb(self.palette.text))
                    // Read back by [`whole_rows`].
                    .when(wrapped, |this| this.italic())
                    .child(
                        self.view
                            .clone()
                            .cached(StyleRefinement::default().size_full()),
                    )
                    .into_any_element();
                miniature.layout_as_root(place.size.map(AvailableSpace::Definite), window, cx);
                miniature.prepaint_at(place.origin, window, cx);
                self.miniature = Some(miniature);
            });
        });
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
        let pointer = self.shared.pointer.get();
        if pointer.hovered != self.hovered {
            window.request_animation_frame();
        }
        let p = self.palette;
        #[cfg(any(test, feature = "test-support"))]
        let mut painted = Vec::new();
        // The caption's background: `group_active` over `group_hover` over
        // its own color, as its styles refined.
        let fill = if pointer.pressed {
            p.selected
        } else if pointer.hovered {
            p.hover
        } else {
            p.panel
        };
        let caption = self.parts.get().caption;
        let text = self.text.clone();
        let mask = self.content_mask();
        window.with_content_mask(Some(mask), |window| {
            window.with_text_style(Some(text), |window| {
                if let Some(miniature) = self.miniature.as_mut() {
                    miniature.paint(window, cx);
                    #[cfg(any(test, feature = "test-support"))]
                    painted.push(CardPart::Miniature);
                }
                window.paint_quad(background_quad(caption, Corners::default(), fill));
                #[cfg(any(test, feature = "test-support"))]
                painted.push(CardPart::Fill(fill));
                self.body.paint(window, cx);
                #[cfg(any(test, feature = "test-support"))]
                painted.push(CardPart::Body);
            });
        });
        if pointer.hovered {
            // The preview's `rounded(7.)`, `border_1()` accent border, which
            // wraps the body 1 px outside it, drawn as its style drew it.
            let ring = self.bounds.dilate(px(1.));
            let mut color: Hsla = rgb(self.accent).into();
            let border = color;
            color.a = 0.;
            window.paint_quad(quad(
                ring,
                Corners::all(px(7.)).clamp_radii_for_quad_size(ring.size),
                color,
                Edges::all(px(1.)),
                border,
                BorderStyle::default(),
            ));
            #[cfg(any(test, feature = "test-support"))]
            painted.push(CardPart::Ring);
        }
        #[cfg(any(test, feature = "test-support"))]
        {
            *self.painted.borrow_mut() = painted;
        }
    }
}

impl IntoElement for LayerCard {
    type Element = Self;

    fn into_element(self) -> Self::Element {
        self
    }
}

/// A background quad as `Style::paint` draws a div's `bg`.
fn background_quad(bounds: Bounds<Pixels>, radii: Corners<Pixels>, color: u32) -> PaintQuad {
    let background: Hsla = rgb(color).into();
    let mut border = background;
    border.a = 0.;
    quad(
        bounds,
        radii,
        background,
        Edges::default(),
        border,
        BorderStyle::default(),
    )
}

/// A picker card's body: the preview's miniature box and caption, drawn by
/// [`CardLayer`] outside the cached Settings page.
///
/// The app owns one per built-in and per saved custom theme, beside the
/// card's miniature (`GitTurtle::theme_card_body`), and sets its
/// [`CardKey`] from the app's state (`GitTurtle::sync_theme_cards`): only a
/// change of the key notifies it, so a frame that rebuilds the page for a
/// live-preview edit replays every body whose key the edit left alone. It
/// renders from its own state and reads no other entity. The miniature box
/// is empty: the layer draws the miniature, a separate cached view, at the
/// box's bounds, so a switch that rebuilds the bodies still replays the
/// miniatures. The caption's background and the hover ring follow the
/// pointer and are drawn by the layer, not here.
///
/// The failure mode of a missed key change is a card that keeps its previous
/// caption: the old name, check badge or glyph, or a badge in the previous
/// accent.
pub struct ThemeCardBody {
    pub(crate) key: Option<CardKey>,
    /// The applied palette its status marks draw in; only the tokens in the
    /// key are read.
    active: appearance::Palette,
    /// The card's miniature, which names the body's selectors.
    miniature: EntityId,
    parts: std::rc::Rc<std::cell::Cell<CardParts>>,
    /// Test-only: builds of this body.
    #[cfg(any(test, feature = "test-support"))]
    renders: usize,
    /// Test-only: the description's text as the last build laid it out, so
    /// a test reads the lines it wrapped to and where an ellipsis cut it.
    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
    description: TextLayout,
}

impl ThemeCardBody {
    pub fn new(miniature: EntityId) -> Self {
        Self {
            key: None,
            active: ThemeChoice::default().palette(),
            miniature,
            parts: std::rc::Rc::default(),
            #[cfg(any(test, feature = "test-support"))]
            renders: 0,
            #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
            description: TextLayout::default(),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn renders(&self) -> usize {
        self.renders
    }

    /// Test-only: the description as drawn, one line per wrapped line.
    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
    pub fn drawn_description(&self) -> String {
        self.description.wrapped_text()
    }

    pub fn set_key(&mut self, key: CardKey, active: appearance::Palette, cx: &mut Context<Self>) {
        self.active = active;
        if self.key.as_ref() != Some(&key) {
            self.key = Some(key);
            cx.notify();
        }
    }
}

impl Render for ThemeCardBody {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let Some(key) = self.key.clone() else {
            return div().into_any_element();
        };
        let parts = std::rc::Rc::clone(&self.parts);
        let miniature = self.miniature;
        let description = StyledText::new(key.description);
        let text = description.layout().clone();
        #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
        {
            self.description = text.clone();
        }
        let wrap = key.wrap;
        div()
            .size_full()
            .flex()
            .flex_col()
            .on_children_prepainted(move |bounds, _, _| {
                if let [place, caption] = bounds[..] {
                    // The description was measured when the body was laid
                    // out, before this prepaint.
                    let wrapped = wrap
                        && text
                            .line_layouts()
                            .iter()
                            .map(|line| line.wrap_boundaries().len() + 1)
                            .sum::<usize>()
                            > 1;
                    parts.set(CardParts {
                        place,
                        caption,
                        wrapped,
                    });
                }
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .debug_selector(move || format!("theme-miniature-{miniature}")),
            )
            .child(preview_caption(
                key.palette,
                key.name,
                description,
                key.wrap,
                key.badge.is_some(),
                key.warnings,
                key.tag,
                self.active,
                miniature,
            ))
            .into_any_element()
    }
}

/// The miniature workspace inside a theme preview: everything a preview draws
/// from the previewed palette alone.
///
/// It has its own entity so the picker can embed it with [`Entity::cached`].
/// Applying a palette recolors the window around these miniatures, one per
/// built-in and one per saved custom theme, without altering one of their
/// pixels, and `GitTurtle::apply_appearance` notifies its root instead of
/// refreshing the window, so the frame that shows the new palette reuses their
/// layout and paint instead of building them again. The caption stays outside:
/// it follows the active accent and the card's hover state, which a reused
/// subtree cannot see.
pub struct ThemePreviewBody {
    palette: appearance::Palette,
    /// Test-only: builds of this miniature, so a test can assert that a
    /// palette change reuses it instead of laying it out and painting it
    /// again.
    #[cfg(any(test, feature = "test-support"))]
    renders: usize,
    /// Test-only: real palette changes, so a test can assert which
    /// miniatures a save invalidated.
    #[cfg(any(test, feature = "test-support"))]
    palette_changes: usize,
    /// Test-only: the changed-file rows the last paint drew.
    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
    painted_rows: std::rc::Rc<std::cell::RefCell<Vec<Bounds<Pixels>>>>,
}

impl ThemePreviewBody {
    pub fn new(palette: appearance::Palette) -> Self {
        Self {
            palette,
            #[cfg(any(test, feature = "test-support"))]
            renders: 0,
            #[cfg(any(test, feature = "test-support"))]
            palette_changes: 0,
            #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
            painted_rows: std::rc::Rc::default(),
        }
    }

    /// Test-only: the changed-file rows the last paint drew, top to bottom.
    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
    pub fn painted_rows(&self) -> Vec<Bounds<Pixels>> {
        self.painted_rows.borrow().clone()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn renders(&self) -> usize {
        self.renders
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn palette_changes(&self) -> usize {
        self.palette_changes
    }

    /// Test-only: the palette this miniature draws.
    #[cfg(any(test, feature = "test-support"))]
    pub fn palette(&self) -> appearance::Palette {
        self.palette
    }

    /// Show `palette`. Only a real change notifies, so an editor edit that
    /// leaves the miniature's tokens alone keeps the reused frame.
    pub fn set_palette(&mut self, palette: appearance::Palette, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            #[cfg(any(test, feature = "test-support"))]
            {
                self.palette_changes += 1;
            }
            cx.notify();
        }
    }
}

impl Render for ThemePreviewBody {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.renders += 1;
        }
        let p = self.palette;
        #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
        let painted = std::rc::Rc::clone(&self.painted_rows);
        // One painted element, like `swatch_run`: a frame that rebuilds every
        // card, as a switch's click or a Tab's focus does through
        // `Window::refresh`, lays out one node per miniature, not forty.
        canvas(
            |_, _, _| (),
            move |bounds, _, window, _| {
                let whole = whole_rows(&window.text_style());
                #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
                let mut drawn = Vec::new();
                paint_miniature(bounds, p, whole, window, |_row| {
                    #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
                    drawn.push(_row);
                });
                #[cfg(all(any(test, feature = "test-support"), target_os = "linux"))]
                painted.replace(drawn);
            },
        )
        .size_full()
    }
}

/// Whether a picker card's miniature draws only the rows its box holds whole:
/// once the card's caption has taken a second line ([`CardKey`]'s `wrap`) and
/// grown into the box, a row it has no room for is left out rather than cut
/// short by the caption; with one line the miniature draws as every other
/// card's. `LayerCard` says so through the text style it draws the miniature
/// under, italic, since nothing in the miniature draws text and GPUI's reuse
/// key for the cached miniature compares that style, so a change draws the
/// miniature again.
fn whole_rows(style: &TextStyle) -> bool {
    style.font_style == FontStyle::Italic
}

/// Paint the miniature workspace into `bounds` on palette `p`, as the boxes a
/// div tree of this geometry would paint, through the same `paint_quad`
/// snapping. It is not the base's div tree redrawn: the miniature is
/// re-proportioned for the 132 px card, with a 20 px top bar where the divs
/// had 25 px, a 26 px sidebar where they had 30 px and 10 px rows where they
/// had 14 px (the caption's check badge went from 18 to 16 px with it). A top
/// bar `ui_size(20.)` tall on the panel color over a 1 px border carries three
/// 4 px status dots and two pills; below it a 26 px sidebar on the subtle
/// color, with a 1 px right border and four 3 px stripes inside 5 px of
/// padding, stands beside four 10 px changed-file rows after 5 px, each 8 px
/// in from either edge with a 9 px graph column (a 2 px line under a 5 px
/// node) and a text stripe 6 px on; the second row is selected and its stripe
/// muted.
///
/// With `whole_rows` a row or stripe that would end below the box is left
/// out, so the Omarchy card's two-line caption, which takes about 12 px of
/// its 70 px box, leaves three whole rows rather than a fourth cut short.
/// `on_row` is given each changed-file row it draws.
fn paint_miniature(
    bounds: Bounds<Pixels>,
    p: appearance::Palette,
    whole_rows: bool,
    window: &mut Window,
    mut on_row: impl FnMut(Bounds<Pixels>),
) {
    let mut quad = |x: Pixels, y: Pixels, w: Pixels, h: Pixels, color: u32, radius: Pixels| {
        window.paint_quad(
            gpui_kit::fill(
                Bounds::new(bounds.origin + point(x, y), size(w, h)),
                rgb(color),
            )
            .corner_radii(gpui_kit::Corners::all(radius)),
        );
    };
    let (width, height) = (bounds.size.width, bounds.size.height);
    let one = px(1.);
    let bar = appearance::ui_size(20.);
    quad(px(0.), px(0.), width, bar, p.panel, px(0.));
    quad(px(0.), bar - one, width, one, p.border, px(0.));
    let middle = (bar - one) / 2.;
    for (index, color) in [p.removed, p.modified, p.added].into_iter().enumerate() {
        let x = px(8.) + px(8.) * index as f32;
        quad(x, middle - px(2.), px(4.), px(4.), color, px(2.));
    }
    quad(
        width - px(57.),
        middle - px(3.),
        px(21.),
        px(6.),
        p.hover,
        px(2.),
    );
    quad(
        width - px(32.),
        middle - px(4.),
        px(24.),
        px(8.),
        p.accent,
        px(2.),
    );
    let body = height - bar;
    quad(px(0.), bar, px(26.), body, p.subtle, px(0.));
    quad(px(25.), bar, one, body, p.border, px(0.));
    let fits = |top: Pixels, tall: Pixels| !whole_rows || top + tall <= height;
    for row in 0..4 {
        let color = if row == 1 { p.accent } else { p.border };
        let y = bar + px(5.) + px(8.) * row as f32;
        if fits(y, px(3.)) {
            quad(px(5.), y, px(15.), px(3.), color, px(1.5));
        }
    }
    let stripe_width = width - px(57.);
    for row in 0..4 {
        let top = bar + px(5.) + px(10.) * row as f32;
        if !fits(top, px(10.)) {
            break;
        }
        on_row(Bounds::new(
            bounds.origin + point(px(26.), top),
            size(width - px(26.), px(10.)),
        ));
        let color = [p.added, p.accent, p.renamed, p.modified][row];
        if row == 1 {
            quad(px(26.), top, width - px(26.), px(10.), p.selected, px(0.));
        }
        quad(px(37.5), top, px(2.), px(10.), color, px(0.));
        quad(px(36.), top + px(2.5), px(5.), px(5.), color, px(2.5));
        let share: f32 = [0.68, 0.84, 0.55, 0.74][row];
        let stripe = if row == 1 { p.muted } else { p.border };
        quad(
            px(49.),
            top + px(3.5),
            stripe_width * share,
            px(3.),
            stripe,
            px(1.5),
        );
    }
}

/// The picker card holding keyboard focus, in a box that takes the card's
/// place in its row and adds a 2 px accent ring 1 px outside the card's
/// border, inside the grid's 10 px column and 6 px row gaps. The card's own
/// focus shows only as its border, which the selected card already draws in
/// the accent, and it clips its content, so the ring cannot be its child. Only
/// the focused card pays for the box and the ring.
pub fn focused_theme_card(card: Button, accent: u32) -> AnyElement {
    const OUTSET: f32 = 3.;
    div()
        .flex()
        .flex_1()
        // A card's flex base is its 2 px padding and 1 px border on either
        // side, since its basis is zero; the box starts from the same 6 px,
        // so it takes the width the card beside it takes.
        .flex_basis(px(6.))
        .min_w_0()
        .relative()
        .child(card)
        .child(
            div()
                .debug_selector(|| "theme-card-focus-ring".into())
                .absolute()
                .top(px(-OUTSET))
                .left(px(-OUTSET))
                .right(px(-OUTSET))
                .bottom(px(-OUTSET))
                .border_2()
                .border_color(rgb(accent))
                .rounded(px(10. + OUTSET)),
        )
        .into_any_element()
}

/// How long choosing the Omarchy card waits for its read before the cached
/// palette applies (`GitTurtle::choose_omarchy`).
#[cfg(target_os = "linux")]
pub const OMARCHY_CHOICE_WAIT: std::time::Duration = std::time::Duration::from_millis(100);

/// Linux: the Omarchy card's choices (`GitTurtle::choose_omarchy`).
#[cfg(target_os = "linux")]
#[derive(Default)]
pub struct OmarchyChoice {
    /// Bumped by every choice, so a wait that outlived its choice applies
    /// nothing.
    pub made: u64,
    /// The choice waiting for its read, with when it was made for
    /// `gitturtle.theme_apply_frame_ms`.
    pub waiting: Option<(u64, Option<std::time::Instant>)>,
}

/// What a picker card shows: the theme it selects, the palette its miniature
/// draws, its caption and the count of its readability findings.
pub struct ThemeCard {
    pub selection: ThemeSelection,
    pub palette: appearance::Palette,
    pub name: SharedString,
    pub description: SharedString,
    pub warnings: usize,
    /// The whole state when the caption shortens it (the Omarchy card), for
    /// the tooltip.
    pub detail: Option<SharedString>,
    /// The name for assistive technology when "‹name› theme" is not all it
    /// needs: an unavailable Omarchy card adds its state, as the kit's
    /// button takes a label but no description.
    pub accessible_name: Option<SharedString>,
    /// A muted word beside the name, "Unavailable" on an Omarchy card whose
    /// theme cannot be read; the description then names the palette in use.
    pub tag: Option<SharedString>,
    /// The description takes a second line when one cannot hold it: the
    /// Omarchy card's, which names a desktop theme up to 64 bytes long.
    pub wrap: bool,
}

/// A tiny workspace built from native elements stays crisp at any display scale
/// and previews the same tokens the real controls and diff viewer will use.
/// The theme editor previews its draft with the same miniature.
///
/// `body` supplies [`ThemePreviewBody`]; the caller keeps it and its palette,
/// so a frame that changes neither reuses the miniature. `warnings` is the
/// palette's readability finding count; a non-zero count shows the glyph
/// beside the name. The card is 132 px tall: a 70 px miniature over a 54 px
/// caption inside the button's padding and borders. 54 px is the caption's
/// minimum: at the smallest interface text sizes its fixed padding, gaps,
/// badge and swatches leave the text lines less than their line height, so
/// the caption grows and the miniature gives up the difference.
///
/// `active` is the applied palette. The hover border, the check badge and the
/// warning glyph are status marks, so they are drawn in it rather than in `p`,
/// the palette the card previews and the glyph may flag: a saved theme whose
/// warning color matches its own panel still shows the glyph's shape.
pub fn theme_preview(
    body: &Entity<ThemePreviewBody>,
    p: appearance::Palette,
    label: impl Into<SharedString>,
    description: impl Into<SharedString>,
    selected: bool,
    warnings: usize,
    active: appearance::Palette,
) -> AnyElement {
    // The caption's lines and marks name the embedded body, as the miniature
    // does, so a test can read which card is checked or warned, and the
    // height its text keeps, from the rendered tree.
    let miniature = body.entity_id();
    div()
        .size_full()
        .rounded(px(7.))
        .border_1()
        .border_color(gpui_kit::transparent_black())
        .group_hover(CARD_GROUP, move |style| {
            style.border_color(rgb(active.accent))
        })
        .overflow_hidden()
        .flex()
        .flex_col()
        .bg(rgb(p.canvas))
        .child(
            // The miniature, in the box its strip and rows filled before.
            // Pinning the inherited text color keeps GPUI's reuse key stable:
            // it compares the ambient text style, which the page and the
            // toolkit button both color from the active palette. Nothing
            // inside draws text.
            div()
                .flex_1()
                .min_h_0()
                .text_color(rgb(p.text))
                // Names the embedded body, so a test can find which miniature
                // a card holds in the rendered tree.
                .debug_selector(move || format!("theme-miniature-{miniature}"))
                .child(body.clone().cached(StyleRefinement::default().size_full())),
        )
        .child(
            preview_caption(
                p,
                label.into(),
                StyledText::new(description),
                false,
                selected,
                warnings,
                None,
                active,
                miniature,
            )
            .bg(rgb(p.panel))
            .group_hover(CARD_GROUP, |style| style.bg(rgb(p.hover)))
            .group_active(CARD_GROUP, |style| style.bg(rgb(p.selected))),
        )
        .into_any_element()
}

/// A theme preview's caption, without the background that follows the
/// pointer: [`theme_preview`] styles it, and a picker card's caption is
/// filled by `LayerCard`, outside its cached body. `wrap` lets the
/// description take a second line; otherwise it is one line, cut short with
/// an ellipsis.
#[expect(clippy::too_many_arguments)]
fn preview_caption(
    p: appearance::Palette,
    label: SharedString,
    description: StyledText,
    wrap: bool,
    selected: bool,
    warnings: usize,
    tag: Option<SharedString>,
    active: appearance::Palette,
    miniature: EntityId,
) -> Stateful<Div> {
    div()
        .id("theme-preview-caption")
        .debug_selector(move || format!("theme-caption-{miniature}"))
        .min_h(appearance::ui_size(54.))
        .flex_shrink_0()
        .px_3()
        .py(px(6.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .border_t_1()
        .border_color(rgb(p.border))
        .child({
            let name = div()
                .debug_selector(move || format!("theme-name-{miniature}"))
                .min_w_0()
                .truncate()
                .text_size(appearance::ui_text(12.))
                .line_height(relative(1.3))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(p.text))
                .child(label)
                .children(appearance::text_probe(move || {
                    format!("theme-name-{miniature}")
                }));
            if selected || warnings > 0 || tag.is_some() {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(name.flex_1())
                    .when_some(tag, |row, tag| {
                        // Beside the name, in the warning count's muted
                        // 10 px, so the description keeps its line for the
                        // palette in use.
                        row.child(
                            div()
                                .debug_selector(move || format!("theme-tag-{miniature}"))
                                .flex_shrink_0()
                                .text_size(appearance::ui_text(10.))
                                .line_height(relative(1.3))
                                .text_color(rgb(p.muted))
                                .child(tag),
                        )
                    })
                    .when(warnings > 0, |row| {
                        row.child(
                            div()
                                .debug_selector(move || format!("theme-warning-{miniature}"))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .text_size(appearance::ui_text(10.))
                                .line_height(relative(1.3))
                                .text_color(rgb(p.muted))
                                .child(card_warning_glyph(active, miniature))
                                .child(warnings.to_string()),
                        )
                    })
                    .when(selected, |row| {
                        // The name's line, 15.6 px at the default size: a
                        // taller badge, even `ui_size(16.)` at 11 pt, grows
                        // the selected caption above its neighbours'.
                        // The active canvas rings it, as it
                        // does the glyph, so the mark stays whole on a
                        // caption near the active accent.
                        row.child(
                            div()
                                .debug_selector(move || format!("theme-check-{miniature}"))
                                .size(appearance::ui_text(12.) * 1.3)
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded_full()
                                .border_1()
                                .border_color(rgb(active.canvas))
                                .bg(rgb(active.accent))
                                .child(icon(
                                    "check",
                                    f32::from(appearance::ui_size(11.)),
                                    active.accent_foreground,
                                )),
                        )
                    })
            } else {
                // Without a mark the name is the whole line, at the
                // same place and width: the row that would hold both
                // is not laid out.
                name
            }
        })
        .child({
            let line = div()
                .debug_selector(move || format!("theme-description-{miniature}"))
                .text_size(appearance::ui_text(10.))
                .line_height(relative(1.3))
                .font_weight(FontWeight::NORMAL)
                .text_color(rgb(p.muted));
            if wrap {
                // Wrapped at word boundaries into a second line when one
                // cannot hold it, then ended in an ellipsis. The caption
                // grows by the second line and the miniature above gives it
                // the room ([`whole_rows`]); the card keeps its height. The
                // card's inherited text style does not wrap
                // (the toolkit button's, which `LayerCard` pins), so the
                // line sets its own, and clips to its box as `truncate`
                // does for one line.
                line.overflow_hidden()
                    .whitespace_normal()
                    .line_clamp(2)
                    .text_ellipsis()
            } else {
                line.truncate()
            }
            .child(description)
        })
        .child(swatch_run(
            [p.accent, p.added, p.hunk, p.renamed, p.modified, p.removed],
            px(5.),
            px(5.),
            px(4.),
            px(2.5),
        ))
}

/// A picker card's readability glyph, drawn in `marks` and ringed by 1 px of
/// its canvas inside the glyph's box. The card passes the active palette, as
/// it does for its check badge. The selector names the
/// colors the glyph drew and the card's miniature, so a test reads from the
/// rendered tree which palette the mark on that card used.
fn card_warning_glyph(marks: appearance::Palette, miniature: gpui_kit::EntityId) -> Div {
    crate::theme_editor::warning_glyph(marks)
        .border_1()
        .border_color(rgb(marks.canvas))
        .debug_selector(move || {
            format!(
                "theme-warning-glyph-{miniature}-{:06x}-{:06x}",
                marks.warning, marks.canvas
            )
        })
}

/// `colors` as a run of `width` × `height` boxes `gap` apart with `radius`
/// corners, painted by one element instead of one `div` per color. It paints
/// the quads the divs painted (`paint_quad`, the same bounds and radii from the
/// same origin), so the picker captions and the Your themes swatch strips keep
/// their pixels while a Settings frame lays out one node per strip.
pub fn swatch_run<const N: usize>(
    colors: [u32; N],
    width: Pixels,
    height: Pixels,
    gap: Pixels,
    radius: Pixels,
) -> AnyElement {
    let count = N as f32;
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for (index, color) in colors.into_iter().enumerate() {
                let origin = bounds.origin + point((width + gap) * index as f32, Pixels::ZERO);
                window.paint_quad(
                    gpui_kit::fill(Bounds::new(origin, size(width, height)), rgb(color))
                        .corner_radii(gpui_kit::Corners::all(radius)),
                );
            }
        },
    )
    .w(width * count + gap * (count - 1.))
    .h(height)
    .flex_shrink_0()
    .into_any_element()
}

/// An element's `on_children_prepainted` listener, as
/// `GitTurtle::keep_row_in_view` returns two of.
pub trait Prepainted: Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {}

impl<F: Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static> Prepainted for F {}

/// A setting's title and description, read together.
pub fn setting_description(
    title: &'static str,
    description: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    read_setting_text(title, &description.into(), &[], cx)
}

/// Settings' two display preferences, each a row of three choices
/// (`GitTurtle::render_display_setting`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DisplaySetting {
    ReduceMotion,
    IncreaseContrast,
}

impl DisplaySetting {
    #[cfg(any(test, feature = "test-support"))]
    pub const ALL: [Self; 2] = [Self::ReduceMotion, Self::IncreaseContrast];

    pub fn title(self) -> &'static str {
        match self {
            Self::ReduceMotion => "Reduce motion",
            Self::IncreaseContrast => "Increase contrast",
        }
    }

    /// The ID its segments and their focus handles are built from.
    pub fn key(self) -> &'static str {
        match self {
            Self::ReduceMotion => "settings-reduce-motion",
            Self::IncreaseContrast => "settings-increase-contrast",
        }
    }

    pub fn choice(self, settings: &AppSettings) -> DisplayChoice {
        match self {
            Self::ReduceMotion => settings.reduce_motion,
            Self::IncreaseContrast => settings.increase_contrast,
        }
    }

    /// Whether the desktop's answer asks for this preference; a desktop
    /// that has not answered asks for nothing.
    pub fn asks(self, desktop: Option<native_accessibility::DisplayPreferences>) -> bool {
        desktop.is_some_and(|desktop| match self {
            Self::ReduceMotion => desktop.reduce_motion,
            Self::IncreaseContrast => desktop.increase_contrast,
        })
    }

    /// What `choice` does, following a desktop that `asks` or does not.
    /// macOS is named as the system that asks there.
    pub fn description(self, choice: DisplayChoice, asks: bool) -> &'static str {
        #[cfg(target_os = "macos")]
        let (motion_asks, motion_does_not, contrast_asks, contrast_does_not) = (
            "macOS asks for reduced motion.",
            "macOS does not ask for reduced motion.",
            "macOS asks for more contrast.",
            "macOS does not ask for more contrast.",
        );
        #[cfg(not(target_os = "macos"))]
        let (motion_asks, motion_does_not, contrast_asks, contrast_does_not) = (
            "Your desktop asks for reduced motion.",
            "Your desktop does not ask for reduced motion.",
            "Your desktop asks for more contrast.",
            "Your desktop does not ask for more contrast.",
        );
        match (self, choice) {
            (Self::ReduceMotion, DisplayChoice::Follow) if asks => motion_asks,
            (Self::ReduceMotion, DisplayChoice::Follow) => motion_does_not,
            (Self::ReduceMotion, DisplayChoice::On) => {
                "Transitions finish at once and GIFs and model clips stay paused, whatever the desktop asks."
            }
            (Self::ReduceMotion, DisplayChoice::Off) => {
                "GitTurtle's short transitions play, whatever the desktop asks."
            }
            (Self::IncreaseContrast, DisplayChoice::Follow) if asks => contrast_asks,
            (Self::IncreaseContrast, DisplayChoice::Follow) => contrast_does_not,
            (Self::IncreaseContrast, DisplayChoice::On) => {
                "Secondary text, dividers and control edges are drawn with more contrast, in every theme."
            }
            (Self::IncreaseContrast, DisplayChoice::Off) => {
                "Each theme's own contrast, whatever the desktop asks."
            }
        }
    }

    /// Every description the row can show, which it reserves the height of.
    pub fn descriptions(self) -> [&'static str; 4] {
        [
            self.description(DisplayChoice::Follow, true),
            self.description(DisplayChoice::Follow, false),
            self.description(DisplayChoice::On, false),
            self.description(DisplayChoice::Off, false),
        ]
    }
}

/// A display choice's segment label: the first follows the desktop, which
/// on macOS is the system.
pub fn display_choice_label(choice: DisplayChoice) -> &'static str {
    match choice {
        #[cfg(target_os = "macos")]
        DisplayChoice::Follow => "Follow the system",
        #[cfg(not(target_os = "macos"))]
        DisplayChoice::Follow => "Follow the desktop",
        DisplayChoice::On => "On",
        DisplayChoice::Off => "Off",
    }
}

/// `setting`'s segment `index`, the choice [`DisplayChoice::ALL`] holds
/// there, built as List density's segments: the shared helper's look, its
/// toggled state the selection, tracking `focus`, and named by the setting
/// and the choice ("Reduce motion: Off").
pub fn display_segment(
    setting: DisplaySetting,
    index: usize,
    selected: bool,
    focus: &FocusHandle,
) -> Button {
    let key = setting.key();
    let label = display_choice_label(DisplayChoice::ALL[index]);
    let name = format!("{}: {label}", setting.title());
    #[cfg(any(test, feature = "test-support"))]
    SEGMENTS.with(|segments| {
        segments
            .borrow_mut()
            .insert(format!("{key}-{index}"), (name.clone(), selected))
    });
    Button::new((key, index))
        .track_focus(focus)
        .small()
        .with_variant(appearance::control_button_variant(selected))
        .label(label)
        .accessibility_label(name)
        .selected(selected)
        .toggled(selected)
        .debug_selector(move || format!("{key}-{index}"))
        .when(selected, |button| {
            button.hover(appearance::control_selected_hover)
        })
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The accessible name and toggled state each display segment was last
    /// built with, by its selector: the test platform builds no
    /// accessibility tree.
    static SEGMENTS: std::cell::RefCell<
        std::collections::BTreeMap<String, (String, bool)>,
    > = std::cell::RefCell::default();
}

/// The accessible name and toggled state the display segment `selector`
/// was last built with.
#[cfg(any(test, feature = "test-support"))]
pub fn segment_built(selector: &str) -> Option<(String, bool)> {
    SEGMENTS.with(|segments| segments.borrow().get(selector).cloned())
}

/// A field's title and description, the title the field's name, so the
/// text reads only the description: the Default branch's read "Default
/// branch. Used when creating a new repository." before the field named
/// "Default branch".
pub fn field_description(
    title: &'static str,
    description: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    let description = description.into();
    let label = description.to_string();
    setting_text_read_as(title, &description, label, &[], cx)
}

/// A setting's title and description, read together, the description as
/// tall as the tallest of it and `reserve`.
pub fn read_setting_text(
    title: &'static str,
    description: &SharedString,
    reserve: &[SharedString],
    cx: &App,
) -> AnyElement {
    let label = format!("{title}. {description}");
    setting_text_read_as(title, description, label, reserve, cx)
}

/// A setting's title and description, read as `label`, the description as
/// tall as the tallest of it and `reserve`.
pub fn setting_text_read_as(
    title: &'static str,
    description: &SharedString,
    label: String,
    reserve: &[SharedString],
    cx: &App,
) -> AnyElement {
    let selector = label.clone();
    setting_text(
        native_accessibility::static_text(
            div()
                .id(title)
                // Tests read the accessible name here; other builds skip it.
                .debug_selector(move || format!("setting-description: {selector}")),
            label,
        ),
        title,
        description,
        reserve,
        cx,
    )
    .into_any_element()
}

/// The title of the Follow system appearance switch row.
pub const FOLLOW_SYSTEM: &str = "Follow system appearance";

/// A Settings switch whose row is the control: its `title` and
/// `description` are drawn before its track (the kit's `Switch::leading`),
/// the description as tall as the tallest of it and `reserve`, the other
/// descriptions the row can show, so replacing one with another moves
/// nothing. The switch is named `name`, its title or that title said in
/// full, and described by `description`, so assistive technology reads the
/// row once, with the switch: the row's text read the title before the
/// description, the switch's name again, and the description apart from
/// the switch. A press anywhere on the row toggles the switch, hovering it
/// lifts the track, and the title takes the disabled label's dim with the
/// switch, as Follow system appearance's label did. The track is centred on
/// the title's first line ([`on_title_line`]), its top never above the
/// row's. The switch draws no label of its own: Follow system appearance
/// drew one beside its track as well as its title, which at 18 pt in a
/// 461 px window wrapped to three lines beside it.
pub fn switch_row(
    id: &'static str,
    title: &'static str,
    name: &'static str,
    description: impl Into<SharedString>,
    reserve: &[SharedString],
    cx: &App,
) -> Switch {
    let description = description.into();
    #[cfg(any(test, feature = "test-support"))]
    SWITCHES.with(|switches| {
        switches
            .borrow_mut()
            .insert(id, (name, description.to_string()))
    });
    // The switch fills its row, which the page reveals with a ring's room
    // around it, so the track's ring may take that room above the row and
    // no more: the track never rises above the row's top. At 13 pt the 20 px
    // track, taller than the title's line (19.5 px on a 2x display, 19 px at
    // 1x), rose 0.25 px above it (0.5 px at 1x), and the page's edge cut its
    // ring with the row revealed at the top of the view.
    let ring = appearance::button_ring_room(cx);
    // The kit leaves 8 px before the track; the rows beside keep 12.
    Switch::new(id)
        .w_full()
        .accessibility_label(name)
        .accessibility_description(description.clone())
        .leading(setting_text(div().pr_1(), title, &description, reserve, cx))
        // A ring's room above the title: the track's top stays on the row's.
        .place_track(move |track| TitleLine::new(track, ring, ring).into_any_element())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The name and description each Settings switch was last built with,
    /// by ID: the test platform builds no accessibility tree.
    pub static SWITCHES: std::cell::RefCell<
        std::collections::BTreeMap<&'static str, (&'static str, String)>,
    > = std::cell::RefCell::default();
}

/// What the Settings switch `id` was last built with: its name and its
/// description.
#[cfg(any(test, feature = "test-support"))]
pub fn switch_built(id: &str) -> Option<(&'static str, String)> {
    SWITCHES.with(|switches| switches.borrow().get(id).cloned())
}

/// A setting title's line height, GPUI's default (`phi`, the golden ratio),
/// set on the title so its first line box, which the row's trailing control
/// is centred on, is known while the row is built.
pub const TITLE_LINE_HEIGHT: f32 = std::f32::consts::GOLDEN_RATIO;

/// The height of a setting title's first line box in `window`, as GPUI lays
/// a text line out: the line height snapped to the window's device pixels,
/// 19.5 px at 13 pt and 27 px at 18 pt on a 2x display.
pub fn title_line(window: &Window) -> Pixels {
    window.pixel_snap(appearance::ui_text(12.) * TITLE_LINE_HEIGHT)
}

/// One rem, the rem `appearance::apply_text_sizes` sets: the top padding
/// (`pt_4`) a separated Settings row and the Your themes card keep above
/// their titles, and less than the gap (`gap_5`) between spaced rows.
pub fn rem() -> Pixels {
    appearance::ui_text(13.)
}

/// `control`, a Settings row's trailing control beside its text, centred on
/// the title's first line box: its own text then shares the title's baseline
/// at every size, and it stays put as the description rewraps. With their
/// tops on that line instead, a 36 px segment group sat 4 px below the
/// title's baseline at 18 pt and a switch 3.5 px above its cap centre. A
/// control taller than the line reaches above the title, but never so far
/// that its focus ring would pass `room` above it, into the row above or its
/// separator: such a control is lowered just enough instead. The slot itself
/// is one title line tall, so the row keeps its text's height. A control
/// stacked below its text is placed without it, as is History's Columns
/// panel, where the steppers stand under the panel's paragraph rather than
/// beside a row's title; a row whose control wraps below its text when
/// narrow is a [`wrapping_row`].
pub fn on_title_line(control: impl IntoElement, room: Pixels, cx: &App) -> TitleLine {
    TitleLine::new(
        control.into_any_element(),
        room,
        appearance::button_ring_room(cx),
    )
}

/// [`on_title_line`]'s slot for a control whose focus ring reaches `ring`
/// outside its edge, built as it is drawn, when the window's device pixels,
/// which the title's line is snapped to, are known.
#[derive(IntoElement)]
pub struct TitleLine {
    control: AnyElement,
    room: Pixels,
    ring: Pixels,
}

impl TitleLine {
    pub fn new(control: AnyElement, room: Pixels, ring: Pixels) -> Self {
        Self {
            control,
            room,
            ring,
        }
    }
}

impl RenderOnce for TitleLine {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        title_line_slot(self.control, title_line(window), self.room, self.ring)
    }
}

/// The slot [`TitleLine`] draws for a title line `line` tall.
fn title_line_slot(control: AnyElement, line: Pixels, room: Pixels, ring: Pixels) -> Div {
    // How far above the title's top the control's edge may go.
    let reach = room - ring;
    div().flex_shrink_0().h(line).flex().flex_col().child(
        // From `reach` above the title's line to as far below it, so a
        // control centred in it is centred on the line; one too tall for
        // it makes it taller downwards and starts at its top.
        div()
            .flex_shrink_0()
            .mt(-reach)
            .min_h((line + reach * 2.).max(Pixels::ZERO))
            .flex()
            .items_center()
            .child(control),
    )
}

/// Where a control `height` tall starts beside a title whose first line box
/// is `line` tall, from the title's top: centred on that line, unless that
/// takes its edge more than `reach` above the title, where it starts
/// `reach` above. [`title_line_slot`] places a control there by layout.
pub fn beside_title(line: Pixels, height: Pixels, reach: Pixels) -> Pixels {
    ((line - height) / 2.).max(-reach)
}

/// The least width a [`wrapping_row`]'s text keeps beside its control: 180 px
/// at the default interface size, scaled with it. At 461 px and 18 pt Your
/// themes' header, which never wrapped, left its text 66 px beside its
/// actions, its title on two lines and its description a word a line.
fn wrapping_text_min() -> Pixels {
    appearance::ui_size(180.)
}

/// `row` holding a setting's `text` and its trailing `control`, `height`
/// tall, that wraps: beside the text while the text keeps at least
/// [`wrapping_text_min`], the control is centred on the title's first line
/// as [`on_title_line`] centres one, its focus ring kept within `room` above
/// the title; narrower, it starts a line of its own at the text's left edge,
/// the row's gap (a `gap_3`) below the text, with nothing reserved above it:
/// its frame does, or, for a ghost Button, its content
/// ([`WrappingRow::ghost_lead`]). Only the text sizes' rows and Your themes'
/// header wrap; the others stack below a breakpoint or keep their control
/// beside their text.
pub fn wrapping_row(
    row: Div,
    text: impl IntoElement,
    control: impl IntoElement,
    height: Pixels,
    room: Pixels,
    cx: &App,
) -> WrappingRow {
    WrappingRow {
        row,
        text: text.into_any_element(),
        control: control.into_any_element(),
        height,
        room,
        ring: appearance::button_ring_room(cx),
        lead: Pixels::ZERO,
    }
}

/// [`wrapping_row`]'s row, built as it is drawn, when the window's device
/// pixels, which the title's line is snapped to, are known.
#[derive(IntoElement)]
pub struct WrappingRow {
    row: Div,
    text: AnyElement,
    control: AnyElement,
    height: Pixels,
    room: Pixels,
    ring: Pixels,
    /// How far the control's content starts inside its frame, where that
    /// frame draws nothing at rest ([`Self::ghost_lead`]).
    lead: Pixels,
}

impl WrappingRow {
    /// The row for a control that leads with a ghost Button, transparent at
    /// rest, whose content (its leading icon, else its label) starts `inset`
    /// inside its frame: on a line of its own, the control's frame stands
    /// that far before the text's edge, its hover fill and focus ring
    /// spreading into the padding before it, so what a person sees starts at
    /// the edge (DESIGN.md, "One left edge"). Beside the text it stays where
    /// it was. Standing its frame at the edge, Your themes' New theme…, a
    /// ghost Button, started its "+" icon 10 px past the title at 13 pt and
    /// 14 px at 18 pt on a 2x display, and the cross itself, inset in its
    /// icon, 12.5 and 17 px past it: a third left edge in the card.
    pub fn ghost_lead(mut self, inset: Pixels) -> Self {
        self.lead = inset;
        self
    }
}

impl RenderOnce for WrappingRow {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let top = beside_title(title_line(window), self.height, self.room - self.ring);
        let gap = window.rem_size() * 0.75;
        // On the device pixel the Button's own padding is laid out at, so its
        // content lands on the text's edge rather than a rounding beside it.
        let lead = window.pixel_snap(self.lead);
        self.row
            .flex()
            .flex_wrap()
            .items_start()
            // Beside the text, the control's margin takes back the lead the
            // gap adds, so it stays the gap past the text and the row wraps
            // where it did: the control's outer width and the gap sum to what
            // they were. A line of its own has no gap before the control, so
            // the same margin stands its frame the lead before the text's
            // edge.
            .gap_x(gap + lead)
            // Beside the text, the control's margin places it on the title's
            // line. A line of its own starts `top` short of the gap, so the
            // same margin puts the control's edge the gap below the text:
            // placed in a title line's slot there, as beside the text, a
            // 28 px control started 4.25 px above the gap at 13 pt.
            .gap_y(gap - top)
            // At least its least width beside the control, which wraps
            // first; alone on a narrower row, the row's width.
            .child(
                div()
                    .flex_grow(1.)
                    .flex_shrink(1.)
                    .flex_basis(wrapping_text_min())
                    .min_w_0()
                    .child(self.text),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .h(self.height)
                    .mt(top)
                    .ml(-lead)
                    .flex()
                    .items_center()
                    .child(self.control),
            )
    }
}

/// `element` holding a setting's title and description, the description as
/// tall as the tallest of it and `reserve`.
pub fn setting_text<E: Styled + ParentElement>(
    element: E,
    title: &'static str,
    description: &SharedString,
    reserve: &[SharedString],
    cx: &App,
) -> E {
    let p = palette(cx);
    element
        .flex_1()
        .min_w_0()
        .flex()
        .flex_col()
        .gap_1()
        .child(
            div()
                .debug_selector(move || format!("setting-title: {title}"))
                .text_size(appearance::ui_text(12.))
                .line_height(relative(TITLE_LINE_HEIGHT))
                .font_weight(FontWeight::MEDIUM)
                .child(title)
                .children(appearance::text_probe(move || {
                    format!("setting-title: {title}")
                })),
        )
        .child(
            div()
                .debug_selector(move || format!("setting-detail: {title}"))
                .grid()
                .grid_cols(1)
                .text_size(appearance::ui_text(11.))
                .line_height(relative(1.5))
                .text_color(rgb(p.muted))
                .child(div().row_start(1).col_start(1).child(description.clone()))
                .children(
                    reserve
                        .iter()
                        .filter(|text| *text != description)
                        .map(|text| {
                            div()
                                .row_start(1)
                                .col_start(1)
                                .invisible()
                                .child(text.clone())
                        }),
                ),
        )
}

/// `control`, an action of the Git identity card with element ID `id` and
/// label `label`, refused for `reason`: on a marked tab the mark's, as Fetch
/// is refused there (decided 2026-11-11: an entry is offered only where it
/// can act), and for Save repository identity and Reset edits with no
/// identity loaded the read's, as Fetch gives it (`GitTurtle::identity_wait`;
/// decided 2026-11-15). Its tooltip is what it does, `purpose` or its
/// label, then the reason, and its accessible name its label and the
/// reason, as Fetch's is, since a refused control leaves the Tab order and
/// its tooltip shows only under the pointer. With no reason it keeps
/// `purpose` as its tooltip, where it has one. Formatted only where there
/// is a reason, as the cached page is built again.
pub fn says_why(
    control: Button,
    id: &'static str,
    label: &'static str,
    purpose: Option<&'static str>,
    reason: Option<&'static str>,
) -> Button {
    let Some(reason) = reason else {
        return match purpose {
            Some(purpose) => control.tooltip(purpose),
            None => control,
        };
    };
    let name: SharedString = format!("{label}: {reason}").into();
    let tooltip = format!("{} · {reason}", purpose.unwrap_or(label));
    note_control_tooltip(&id.into(), &tooltip);
    control.tooltip(tooltip).accessibility_label(name)
}

/// A labelled field which a write leaves `(refused, dimmed)`
/// (`refusing_input`), named by its label, the words drawn above
/// it: its placeholder is no name, yet the Git identity's Name and Email
/// fields, named by nothing else, were announced by it ("Your name").
///
/// On a marked tab, `marked` holds the identity line, which the field gives
/// assistive technology as its description, so a screen reader says why on
/// it as the refused buttons' names do, and the field leaves the Tab order,
/// as those dimmed buttons do: a disabled field draws no focus ring, so Tab
/// stopped on Name and Email with nothing drawn to show it (decided
/// 2026-11-14). The tab stop is the focus handle's own, which every copy
/// GPUI tracks reads.
pub fn settings_field(
    label: &'static str,
    input: &Entity<InputState>,
    (refused, dimmed): (bool, bool),
    marked: Option<SharedString>,
    cx: &App,
) -> AnyElement {
    let _ = input.focus_handle(cx).tab_stop(marked.is_none());
    div()
        .flex()
        .flex_col()
        .gap_2()
        .text_size(appearance::ui_text(12.))
        .text_color(rgb(palette(cx).text))
        .child(
            // Medium, as the setting titles beside it are; the field's own
            // text stays regular.
            div()
                .font_weight(FontWeight::MEDIUM)
                .child(label)
                .children(appearance::text_probe(|| {
                    format!("settings-field-label: {label}")
                })),
        )
        .child(refusing_input(
            Input::new(input)
                .aria_label(label)
                .when_some(marked, |input, line| input.aria_description(line)),
            || format!("settings-field-{label}"),
            refused,
            dimmed,
        ))
        .into_any_element()
}

pub fn settings_section(
    title: &'static str,
    symbol: &'static str,
    description: &'static str,
    content: AnyElement,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    div()
        .debug_selector(move || format!("settings-section: {title}"))
        .w_full()
        .min_w_0()
        .p_5()
        .rounded(px(14.))
        .border_1()
        .border_color(rgb(p.border))
        .bg(rgb(p.panel))
        .flex()
        .flex_col()
        .gap_4()
        .child(
            div()
                .flex()
                .items_start()
                .gap_3()
                .child(
                    div()
                        .size(px(32.))
                        .flex_shrink_0()
                        .rounded(px(9.))
                        .bg(rgb(p.selected))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(icon(symbol, 16., p.accent)),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_size(appearance::ui_text(15.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title),
                        )
                        .child(
                            div()
                                .text_size(appearance::ui_text(11.))
                                .line_height(relative(1.5))
                                .text_color(rgb(p.muted))
                                .child(description),
                        ),
                ),
        )
        .child(content)
        .into_any_element()
}

#[cfg(test)]
mod draft_tests {
    use super::DraftState;
    use std::path::Path;

    fn identity(name: &str) -> (String, String) {
        (name.into(), format!("{name}@example.invalid"))
    }

    #[test]
    fn unsaved_default_branch_survives_reentry_and_external_updates_until_saved() {
        let mut state = DraftState::<()>::new("main".into());
        for saved in ["main", "main", "external"] {
            assert_eq!(state.branch_update(saved, "draft-branch"), None);
        }
        assert_eq!(state.branch_update("draft-branch", "draft-branch"), None);
        assert_eq!(
            state.branch_update("new-default", "draft-branch"),
            Some("new-default".into())
        );
    }

    #[test]
    fn identity_edits_retain_scope_and_reset_or_untouched_fields_follow_effective_git() {
        let personal = Path::new("/fixture/personal");
        let work = Path::new("/fixture/work");
        let mut state = DraftState::<()>::new("main".into());
        assert_eq!(
            state.identity_update(personal, &identity("Alice"), &identity("")),
            Some(identity("Alice"))
        );
        for effective in ["Alice", "Alice", "External"] {
            assert_eq!(
                state.identity_update(personal, &identity(effective), &identity("Draft")),
                None
            );
        }
        state.reset_identity(Some(personal), identity("External"));
        assert_eq!(
            state.identity_update(personal, &identity("Updated"), &identity("External")),
            Some(identity("Updated"))
        );
        assert_eq!(
            state.identity_update(work, &identity("Work"), &identity("PersonalDraft")),
            Some(identity("Work"))
        );
        assert_eq!(
            state.identity_update(work, &identity("SavedEdit"), &identity("SavedEdit")),
            None
        );
        assert_eq!(
            state.identity_update(work, &identity("NewEffective"), &identity("SavedEdit")),
            Some(identity("NewEffective"))
        );
    }
}

#[cfg(test)]
mod list_scale_tests {
    use super::*;
    use core::prelude::v1::test;

    struct Probe {
        scroll: UniformListScrollHandle,
        row_height: Pixels,
    }

    impl Render for Probe {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            div().w(px(400.)).h(px(260.)).child(
                uniform_list(
                    "scaled-list",
                    800,
                    cx.processor(|this, range: std::ops::Range<usize>, _, _| {
                        range
                            .map(|_| div().h(this.row_height).w_full().into_any_element())
                            .collect::<Vec<_>>()
                    }),
                )
                .size_full()
                .track_scroll(&self.scroll),
            )
        }
    }

    #[gpui::test]
    fn fractional_list_scaling_preserves_measured_row_and_partial_offset(cx: &mut TestAppContext) {
        let (probe, cx) = cx.add_window_view(|_, _| Probe {
            scroll: UniformListScrollHandle::new(),
            row_height: px(34.),
        });
        cx.update(|window, cx| {
            for (base, metric) in [(34., 0), (44., 1), (30., 2), (68., 3)] {
                probe.update(cx, |probe, cx| {
                    probe.row_height = px(base);
                    probe
                        .scroll
                        .0
                        .borrow()
                        .base_handle
                        .set_offset(point(px(0.), px(0.)));
                    cx.notify();
                });
                window.draw(cx).clear(cx);
                let scroll = probe.read(cx).scroll.clone();
                let initial_height =
                    scroll.0.borrow().last_item_size.unwrap().contents.height / 800.;
                scroll
                    .0
                    .borrow()
                    .base_handle
                    .set_offset(point(px(0.), -initial_height * 500.25));
                window.draw(cx).clear(cx);
                let mut previous = 1.;
                for scale in [1.25, 1.15, 1.] {
                    let scales =
                        ListScales::new(previous, scale, appearance::Density::Comfortable, window)
                            .unwrap();
                    let ratio = [
                        scales.history,
                        scales.files,
                        scales.navigation,
                        scales.lineage,
                    ][metric];
                    probe.update(cx, |probe, cx| {
                        probe.row_height = px(base * scale);
                        rescale_list_scroll(&probe.scroll, ratio);
                        assert!(probe.scroll.0.borrow().last_item_size.is_none());
                        // A quiet snapshot may arrive after invalidation and
                        // before paint. Its snapped fallback must identify the
                        // same anchor rather than using the fractional style.
                        let height = f32::from(window.pixel_snap(probe.row_height));
                        let top =
                            -f32::from(probe.scroll.0.borrow().base_handle.offset().y) / height;
                        assert!((top - 500.25).abs() < 0.001);
                        cx.notify();
                    });
                    window.draw(cx).clear(cx);
                    let state = scroll.0.borrow();
                    let height = state.last_item_size.unwrap().contents.height / 800.;
                    assert_eq!(window.pixel_snap(px(base * scale)), height);
                    let top = -f32::from(state.base_handle.offset().y) / f32::from(height);
                    assert!(
                        (top - 500.25).abs() < 0.001,
                        "base={base} scale={scale} top={top}"
                    );
                    assert_eq!(state.base_handle.offset().x, px(0.));
                    previous = scale;
                }
            }
        });
    }
}
