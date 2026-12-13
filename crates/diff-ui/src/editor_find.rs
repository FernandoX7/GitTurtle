//! Accessible Find presentation over the editor's public search engine.
//! Search never replaces the source entity or its selection, and owns a separate
//! decoration collection so patch colors survive closing or updating Find.

use gitturtle_ui::appearance::{editor_highlights, palette};
use gpui_kit::{
    AnyElement, App, AppContext, Context, DefiniteLength, Entity, EntityId, FocusHandle, Focusable,
    Global, HighlightStyle, InteractiveElement, IntoElement, ParentElement, Pixels, Render,
    RenderOnce, SharedString, StyleRefinement, Styled, Subscription, UnderlineStyle, WeakEntity,
    Window,
    base::ElementExt,
    component::{
        Disableable, Sizable, Theme,
        checkbox::Checkbox,
        input::{
            Editor as NativeEditor, EditorState, Enter, Escape, Input, InputEvent, InputState,
            OutdentInline, Replace, Search, TextDecoration, TextDecorationCollection,
        },
    },
    div, px, relative, rgb,
};
use std::{
    cell::RefCell,
    mem::size_of,
    ops::Range,
    rc::{Rc, Weak},
};

const RETAINED_PANELS: usize = 64;
pub const MAX_QUERY_BYTES: usize = 4096;
const MAX_HIGHLIGHTS: usize = 4096;

#[derive(Default)]
struct Panels(Vec<Entity<FindBar>>);
impl Global for Panels {}

struct ReservedLayer {
    editor: WeakEntity<EditorState>,
    /// Find's collection, made before any other on the editor so its current match's underline
    /// hides a patch's changed-word rule beneath it; `None` past [`RETAINED_PANELS`] reserved
    /// collections, where Find draws its matches on a collection of its own made after the
    /// patch's, underlined and without a background ([`FindBar::background_available`]).
    decorations: Option<TextDecorationCollection>,
    patch: Option<Weak<RefCell<PatchLayer>>>,
}
#[derive(Default)]
struct ReservedLayers(Vec<ReservedLayer>);
impl Global for ReservedLayers {}

/// Reserve a Find collection without constructing its input or panel. The
/// pinned renderer composes overlapping properties in hash order, so patch
/// backgrounds are explicitly removed underneath Find instead of relying on
/// collection order. Handles retain neither released editors nor patch data.
/// Past [`RETAINED_PANELS`] reserved collections the editor is still listed,
/// without one, so Find can mask its patch layer there too (`PatchLayer::underlined`).
pub fn reserve_highlight_layer(editor: &Entity<EditorState>, cx: &mut App) {
    if cx.try_global::<ReservedLayers>().is_some_and(|layers| {
        layers
            .0
            .iter()
            .any(|layer| layer.editor.entity_id() == editor.entity_id())
    }) {
        return;
    }
    let mut layers = std::mem::take(&mut cx.default_global::<ReservedLayers>().0);
    layers.retain(|layer| layer.editor.upgrade().is_some());
    // The reserved collections stay bounded at `RETAINED_PANELS` if a future
    // caller retains more groups; Find's fallback still has a visible
    // underline without competing backgrounds. The list itself is not bounded
    // there: it holds one entry per live editor that reserved, each of weak
    // handles alone, an editor past the bound listed without a collection so
    // Find can mask its patch layer, and released editors are dropped above.
    let reserved = layers
        .iter()
        .filter(|layer| layer.decorations.is_some())
        .count();
    let decorations = (reserved < RETAINED_PANELS).then(|| {
        editor.update(cx, |source, cx| {
            source.create_decorations_collection(Vec::new(), cx)
        })
    });
    layers.push(ReservedLayer {
        editor: editor.downgrade(),
        decorations,
        patch: None,
    });
    cx.default_global::<ReservedLayers>().0 = layers;
}

struct PatchLayer {
    collection: TextDecorationCollection,
    source: Vec<TextDecoration>,
    matches: Vec<Range<usize>>,
    /// Whether Find underlines every one of `matches` and draws no background under them, as
    /// it does on an editor without a reserved collection: then the patch keeps its
    /// backgrounds and gives up its changed-word rules under the matches, since an underline
    /// on Find's later collection does not hide them and two strokes would run one above the
    /// other under every match (decision, 2026-11-05: the rule gives way under an underline).
    underlined: bool,
}

impl PatchLayer {
    /// The decorations the editor draws for this layer under Find's matches.
    fn visible(&self) -> Vec<TextDecoration> {
        if self.underlined {
            without_match_rules(&self.source, &self.matches)
        } else {
            without_match_backgrounds(&self.source, &self.matches)
        }
    }
}

/// Patch styles owned with their editor view; Find only holds a weak handle.
#[derive(Clone)]
pub struct PatchDecorations(Rc<RefCell<PatchLayer>>);

impl PatchDecorations {
    /// Decorations this layer keeps and the editor's copy of them, which splits a decoration
    /// around each Find match (at most two more per match), plus the match ranges.
    pub fn retained_bytes(&self) -> usize {
        let layer = self.0.borrow();
        (2 * layer.source.len() + 2 * layer.matches.len()) * size_of::<TextDecoration>()
            + layer.matches.len() * size_of::<Range<usize>>()
    }
    pub fn set(&self, decorations: Vec<TextDecoration>, cx: &mut App) {
        let (collection, visible) = {
            let mut layer = self.0.borrow_mut();
            layer.source = decorations;
            (layer.collection.clone(), layer.visible())
        };
        collection.set(visible, cx);
    }
}

pub fn patch_decorations(
    editor: &Entity<EditorState>,
    decorations: Vec<TextDecoration>,
    cx: &mut App,
) -> PatchDecorations {
    reserve_highlight_layer(editor, cx);
    let collection = editor.update(cx, |source, cx| {
        source.create_decorations_collection(Vec::new(), cx)
    });
    let patch = PatchDecorations(Rc::new(RefCell::new(PatchLayer {
        collection,
        source: Vec::new(),
        matches: Vec::new(),
        underlined: false,
    })));
    if let Some(layer) = cx
        .default_global::<ReservedLayers>()
        .0
        .iter_mut()
        .find(|layer| layer.editor.entity_id() == editor.entity_id())
    {
        layer.patch = Some(Rc::downgrade(&patch.0));
    }
    // Find may already paint matches on this editor, as when a patch's decorations arrive
    // after its plain text: hand them to the new layer so no tint stays under them.
    if let Some(bar) = panel(editor, cx) {
        bar.update(cx, |bar, cx| {
            bar.painted = None;
            bar.sync_highlights(cx);
        });
    }
    patch.set(decorations, cx);
    patch
}

/// The patch layer Find masks on this editor, while one is attached and its handle alive.
#[cfg(any(test, feature = "test-support"))]
pub fn patch_layer(editor: &Entity<EditorState>, cx: &App) -> Option<PatchDecorations> {
    cx.try_global::<ReservedLayers>()?
        .0
        .iter()
        .find(|layer| layer.editor.entity_id() == editor.entity_id())?
        .patch
        .as_ref()?
        .upgrade()
        .map(PatchDecorations)
}

#[cfg(any(test, feature = "test-support"))]
impl PatchDecorations {
    /// The decorations this layer has the editor draw, after checking that the editor holds
    /// exactly their ranges in this layer's collection.
    pub fn drawn(&self, cx: &App) -> Vec<TextDecoration> {
        let layer = self.0.borrow();
        let visible = layer.visible();
        assert_eq!(
            layer.collection.get_ranges(cx),
            visible
                .iter()
                .map(|decoration| decoration.range.clone())
                .collect::<Vec<_>>(),
            "the editor holds the ranges its patch layer set"
        );
        visible
    }
}

/// Mask `editor`'s patch layer under Find's match `ranges`, which Find draws `underlined`, each
/// with an underline and no background, where the editor has no reserved collection.
fn set_match_ranges(
    editor: &WeakEntity<EditorState>,
    ranges: Vec<Range<usize>>,
    underlined: bool,
    cx: &mut App,
) {
    let patch = cx
        .try_global::<ReservedLayers>()
        .and_then(|layers| {
            layers
                .0
                .iter()
                .find(|layer| layer.editor.entity_id() == editor.entity_id())
        })
        .and_then(|layer| layer.patch.as_ref())
        .and_then(Weak::upgrade);
    if let Some(patch) = patch {
        let (collection, visible) = {
            let mut layer = patch.borrow_mut();
            if layer.matches == ranges && layer.underlined == underlined {
                return;
            }
            layer.matches = ranges;
            layer.underlined = underlined;
            (layer.collection.clone(), layer.visible())
        };
        collection.set(visible, cx);
    }
}

// Both inputs are ordered, disjoint UTF-8 ranges prepared by the patch worker
// and search engine. Visit the metadata once; never rescan source text. Keep
// foreground/font styles so Find changes neither syntax nor diff text colors.
fn without_match_backgrounds(
    source: &[TextDecoration],
    matches: &[Range<usize>],
) -> Vec<TextDecoration> {
    split_under_matches(
        source,
        matches,
        |decoration| decoration.style.background_color.is_some(),
        |decoration| decoration.style.background_color = None,
    )
}

/// `source` with the bottom rule of each decoration that draws one taken away under `matches`,
/// every other property and decoration kept whole, for Find's underlined matches
/// ([`PatchLayer::underlined`]).
fn without_match_rules(source: &[TextDecoration], matches: &[Range<usize>]) -> Vec<TextDecoration> {
    split_under_matches(
        source,
        matches,
        |decoration| decoration.bottom_rule.is_some(),
        |decoration| decoration.bottom_rule = None,
    )
}

/// `source` with each decoration `masked` selects split around `matches`, `unmask` applied to
/// its pieces under them, and every other decoration kept whole.
fn split_under_matches(
    source: &[TextDecoration],
    matches: &[Range<usize>],
    masked: impl Fn(&TextDecoration) -> bool,
    unmask: impl Fn(&mut TextDecoration),
) -> Vec<TextDecoration> {
    let piece = |decoration: &TextDecoration, range: Range<usize>| TextDecoration {
        range,
        ..decoration.clone()
    };
    let mut output = Vec::with_capacity(source.len().saturating_add(matches.len() * 2));
    let mut first_match = 0;
    for decoration in source {
        if !masked(decoration) {
            output.push(decoration.clone());
            continue;
        }
        while first_match < matches.len() && matches[first_match].end <= decoration.range.start {
            first_match += 1;
        }
        let mut cursor = decoration.range.start;
        for range in &matches[first_match..] {
            if range.start >= decoration.range.end {
                break;
            }
            let start = range.start.max(cursor);
            let end = range.end.min(decoration.range.end);
            if cursor < start {
                output.push(piece(decoration, cursor..start));
            }
            if start < end {
                let mut unmasked = piece(decoration, start..end);
                unmask(&mut unmasked);
                output.push(unmasked);
                cursor = end;
            }
        }
        if cursor < decoration.range.end {
            output.push(piece(decoration, cursor..decoration.range.end));
        }
    }
    output
}

fn reserved_layer(editor: &Entity<EditorState>, cx: &App) -> Option<TextDecorationCollection> {
    cx.try_global::<ReservedLayers>()?
        .0
        .iter()
        .find(|layer| layer.editor.entity_id() == editor.entity_id())
        .and_then(|layer| layer.decorations.clone())
}

pub fn panel(editor: &Entity<EditorState>, cx: &App) -> Option<Entity<FindBar>> {
    cx.try_global::<Panels>()?
        .0
        .iter()
        .find(|panel| panel.read(cx).editor.entity_id() == editor.entity_id())
        .cloned()
}

/// What the field of `editor`'s Find bar holds, if it has a bar, open or
/// not.
#[cfg(any(test, feature = "test-support"))]
pub fn query(editor: &Entity<EditorState>, cx: &App) -> Option<SharedString> {
    panel(editor, cx).map(|bar| bar.read(cx).query.read(cx).value())
}

/// The open find bar's height as it last prepainted, for a view that fits
/// whole lines below it (the GitHub review's source).
pub fn panel_height(editor: &Entity<EditorState>, cx: &App) -> Pixels {
    panel(editor, cx).map_or(px(0.), |panel| {
        let panel = panel.read(cx);
        if panel.open { panel.height } else { px(0.) }
    })
}

/// Whether the open Find bar of `editor` holds the window's focus, on its
/// field or one of its controls. The bar is drawn beside the text it
/// searches, not inside it, so the text's own focus never contains it: a
/// view that counts focus on the text as its own, as Quick source's text
/// pane does as its mode changes, asks this too.
pub fn bar_contains_focused(editor: &Entity<EditorState>, window: &Window, cx: &App) -> bool {
    panel(editor, cx).is_some_and(|bar| {
        let bar = bar.read(cx);
        bar.open && bar.focus.contains_focused(window, cx)
    })
}

/// A source editor retaining the native editor's styling and focus behavior.
#[derive(IntoElement)]
pub struct Editor {
    state: Entity<EditorState>,
    native: NativeEditor,
    height: DefiniteLength,
    label: SharedString,
    /// What stands beside the text under Find's bar, and the room it takes
    /// ([`Self::beside`]).
    beside: Option<(Pixels, Vec<AnyElement>)>,
    /// The editor this one shares one Find bar with, which their owner
    /// draws across both, and the side this one is
    /// ([`Self::sharing_find_with`]).
    partner: Option<(Entity<EditorState>, Side)>,
}

/// Which of two editors that share one Find bar
/// ([`Editor::sharing_find_with`]) an editor is: Split's Before, the left
/// side, or After, the right. The bar's empty field names it, and the bar
/// marks its half.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Before,
    After,
}

thread_local! {
    /// The placeholders the shared bar's field last fitted on each side.
    static BEFORE_FIT: gitturtle_ui::PlaceholderFit = const { RefCell::new(None) };
    static AFTER_FIT: gitturtle_ui::PlaceholderFit = const { RefCell::new(None) };
}

impl Side {
    /// What the bar's empty field says while it searches this side, from
    /// its longest form: the side's name stays whole where "Find in" does
    /// not fit beside it.
    fn placeholders(self) -> &'static [&'static str] {
        match self {
            Self::Before => &["Find in Before", "Before"],
            Self::After => &["Find in After", "After"],
        }
    }

    fn fit(self) -> &'static std::thread::LocalKey<gitturtle_ui::PlaceholderFit> {
        match self {
            Self::Before => &BEFORE_FIT,
            Self::After => &AFTER_FIT,
        }
    }
}

impl Editor {
    pub fn new(state: &Entity<EditorState>) -> Self {
        Self {
            state: state.clone(),
            native: NativeEditor::new(state).text_size(gitturtle_ui::appearance::code_text()),
            height: relative(1.),
            label: "File text".into(),
            beside: None,
            partner: None,
        }
    }
    /// Draws `elements` beside the text, `width` across before it, under
    /// Find's bar, which spans them as it spans the text: a patch's line
    /// numbers and partial actions, positioned absolutely in the text's
    /// region, whose top is the bar's foot.
    pub fn beside(mut self, width: Pixels, elements: Vec<AnyElement>) -> Self {
        self.beside = Some((width, elements));
        self
    }
    /// Shares one Find bar with `partner`, as Split's sides do, this editor
    /// being `side`: their owner draws the bar of either across both
    /// ([`shared_bar`]), so this editor draws none above its text. Opening
    /// Find here moves the partner's open bar here, with its query and Match
    /// case, so the two never stack; Escape in either's text closes it. The
    /// bar's empty field names the side it searches, and the bar marks that
    /// side's half of its foot in the accent colour.
    pub fn sharing_find_with(mut self, partner: &Entity<EditorState>, side: Side) -> Self {
        self.partner = Some((partner.clone(), side));
        self
    }
    /// The kit editor this wrapper renders. Code keeps its characters as
    /// typed in every family: unless the caller refined the font features,
    /// the editor gets the code features of the family it draws in, which is
    /// the theme's code family unless the caller refined another.
    fn native(mut self, cx: &App) -> NativeEditor {
        let text = &self.native.style().text;
        if text.font_features.is_some() {
            return self.native;
        }
        let family = text.font_family.clone();
        let family = family.unwrap_or_else(|| Theme::global(cx).mono_font_family.clone());
        self.native
            .font_features(gitturtle_ui::appearance::code_font_features_for(&family))
    }
    pub fn h(mut self, height: impl Into<DefiniteLength>) -> Self {
        self.height = height.into();
        self
    }
    pub fn readonly(mut self, value: bool) -> Self {
        self.native = self.native.readonly(value);
        self
    }
    pub fn bordered(mut self, value: bool) -> Self {
        self.native = self.native.bordered(value);
        self
    }
    pub fn aria_label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = label.into();
        self.native = self.native.aria_label(self.label.clone());
        self
    }
    /// What assistive technology reads after the text's name, role and
    /// value, as the Diff view says what Space and Tab do beside its
    /// per-line controls.
    pub fn aria_description(mut self, description: impl Into<SharedString>) -> Self {
        self.native = self.native.aria_description(description);
        self
    }
}
impl Styled for Editor {
    fn style(&mut self) -> &mut StyleRefinement {
        self.native.style()
    }
}
impl RenderOnce for Editor {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let (source, label, height) = (self.state.clone(), self.label.clone(), self.height);
        let (beside, partner) = (self.beside.take(), self.partner.take());
        let side = partner.as_ref().map(|(_, side)| *side);
        let native = self.native(cx);
        let owner = window.current_view();
        let existing = panel(&source, cx);
        if let Some(panel) = &existing {
            panel.update(cx, |bar, _| {
                bar.owner = owner;
                bar.label = label.clone();
            });
        }
        let state = source.downgrade();
        let replacement = state.clone();
        let replacement_label = label.clone();
        let shared = partner.as_ref().map(|(partner, _)| partner.downgrade());
        let replacement_shared = shared.clone();
        // Escape in the text closes its own bar, or the bar it shares with
        // its partner, which the partner opened.
        let closing = [
            existing.as_ref().map(Entity::downgrade),
            partner
                .as_ref()
                .and_then(|(partner, _)| panel(partner, cx))
                .map(|bar| bar.downgrade()),
        ];
        // Shift+Tab from the text returns to the bar searching it, whose
        // last control comes before the text in Tab order.
        let returning = existing.as_ref().map(Entity::downgrade);
        // A shared bar is drawn by the editors' owner ([`shared_bar`]).
        let own_bar = existing.filter(|bar| partner.is_none() && bar.read(cx).open);
        div()
            .w_full()
            .h(height)
            .min_h_0()
            .flex()
            .flex_col()
            .capture_action(move |_: &Search, window, cx| {
                if let Some(editor) = state.upgrade() {
                    let carried = close_partner(shared.as_ref(), window, cx);
                    show(&editor, owner, (label.clone(), side), carried, window, cx);
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &Replace, window, cx| {
                // These readers are immutable. The inherited Replace shortcut
                // must not open the inaccessible private native overlay either.
                if let Some(editor) = replacement.upgrade() {
                    let carried = close_partner(replacement_shared.as_ref(), window, cx);
                    let opening = (replacement_label.clone(), side);
                    show(&editor, owner, opening, carried, window, cx);
                    cx.stop_propagation();
                }
            })
            .capture_action(move |_: &Escape, window, cx| {
                // Its own bar returns focus to this text, where Escape may
                // have come from the bar; the partner's leaves focus here.
                if let Some((own, bar)) = closing
                    .iter()
                    .enumerate()
                    .filter_map(|(at, bar)| Some((at == 0, bar.as_ref()?.upgrade()?)))
                    .find(|(_, bar)| bar.read(cx).open)
                {
                    bar.update(cx, |bar, cx| bar.hide(own, window, cx));
                    cx.stop_propagation();
                }
            })
            // Shift+Tab, which a read-only text takes for outdenting and
            // does nothing with, returns to the open bar searching it.
            .capture_action(move |_: &OutdentInline, window, cx| {
                if let Some(bar) = returning
                    .as_ref()
                    .and_then(WeakEntity::upgrade)
                    .filter(|bar| bar.read(cx).open)
                {
                    let focus = bar.read(cx).focus.clone();
                    FindBar::focus_last(&focus, window, cx);
                    cx.stop_propagation();
                }
            })
            .children(own_bar)
            .child({
                let code = div()
                    // Code scrolls sideways in here: the width walk
                    // (`width_walk`) checks the chrome around it.
                    .debug_selector(|| "code-editor".into())
                    .size_full()
                    .child(native.h(relative(1.)));
                // Painted after the text, which records its scrolled bounds
                // as it paints, so what stands beside it reads that frame's.
                let (width, elements) = beside.unwrap_or_default();
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .pl(width)
                    .child(code)
                    .children(elements)
            })
    }
}

/// The open Find bar of editors that share one ([`Editor::sharing_find_with`]),
/// for their owner to draw across them all, as Split draws it across both
/// sides in place of their headings. Opening one closes the others, so at
/// most one is open.
pub fn shared_bar(editors: &[Entity<EditorState>], cx: &App) -> Option<AnyElement> {
    editors
        .iter()
        .filter_map(|editor| panel(editor, cx))
        .find(|bar| bar.read(cx).open)
        .map(IntoElement::into_any_element)
}

/// The height the open Find bar of `editors` that share one takes drawn
/// `width` across, as layout lays it out, or `None` where none is open: for
/// their owner to choose what gives way to it in the frame that draws it,
/// as Compare's footer does where it would leave fewer than three rows of
/// Split's text in view.
pub fn shared_bar_height(
    editors: &[Entity<EditorState>],
    width: Pixels,
    window: &Window,
    cx: &App,
) -> Option<Pixels> {
    let bar = editors
        .iter()
        .filter_map(|editor| panel(editor, cx))
        .find(|bar| bar.read(cx).open)?;
    Some(bar.read(cx).height_at(width, window, cx))
}

/// What a shared bar carries as it moves to the other side: its field's
/// value and whether it matches case.
struct Carried {
    value: SharedString,
    sensitive: bool,
}

/// Closes the shared bar of `partner`, if open, as Find opens over the
/// editor it shares one with, and hands back its field's value and Match
/// case, which the bar takes there: it is one bar, so it moves with its
/// query. Focus goes to the editor opening its own.
fn close_partner(
    partner: Option<&WeakEntity<EditorState>>,
    window: &mut Window,
    cx: &mut App,
) -> Option<Carried> {
    let bar = partner
        .and_then(WeakEntity::upgrade)
        .and_then(|partner| panel(&partner, cx))
        .filter(|bar| bar.read(cx).open)?;
    let carried = Carried {
        value: bar.read(cx).query.read(cx).value(),
        sensitive: bar.read(cx).reading(cx).0,
    };
    bar.update(cx, |bar, cx| bar.hide(false, window, cx));
    Some(carried)
}

/// Opens `editor`'s Find bar, made on first use with what its field is
/// named after and the side it searches where it is shared, `(label,
/// side)`, taking a moved bar's query and Match case where `carried`.
fn show(
    editor: &Entity<EditorState>,
    owner: EntityId,
    (label, side): (SharedString, Option<Side>),
    carried: Option<Carried>,
    window: &mut Window,
    cx: &mut App,
) {
    let bar = if let Some(bar) = panel(editor, cx) {
        bar
    } else {
        // Weak source ownership allows released previews to disappear. Eviction
        // clears only our decorations; query/case/match cursor live in EditorState.
        let mut panels = std::mem::take(&mut cx.default_global::<Panels>().0);
        panels.retain(|panel| panel.read(cx).editor.upgrade().is_some());
        if panels.len() >= RETAINED_PANELS {
            let candidate = panels
                .iter()
                .position(|panel| !panel.read(cx).open)
                .or_else(|| {
                    panels.iter().position(|panel| {
                        let bar = panel.read(cx);
                        !bar.focus.contains_focused(window, cx)
                            && !bar
                                .editor
                                .upgrade()
                                .is_some_and(|editor| editor.focus_handle(cx).is_focused(window))
                    })
                });
            if let Some(index) = candidate {
                panels
                    .remove(index)
                    .update(cx, |bar, cx| bar.hide(false, window, cx));
            } else {
                cx.default_global::<Panels>().0 = panels;
                return;
            }
        }
        let bar = cx.new(|cx| FindBar::new(editor, owner, label.clone(), side, window, cx));
        panels.push(bar.clone());
        cx.default_global::<Panels>().0 = panels;
        bar
    };
    bar.update(cx, |bar, cx| {
        bar.open = true;
        bar.owner = owner;
        bar.label = label;
        if let Some(Carried { value, sensitive }) = carried {
            bar.carry(value, sensitive, window, cx);
        }
        bar.sync_highlights(cx);
        // The field selects its whole query, as a macOS find field does when
        // Command-F returns to it, and shows it from its start, where its
        // caret stands: the selection runs back from the query's end. The
        // kit follows a caret into view only where the selection leaves
        // some text out, so a query wider than the field, selected from its
        // start, kept the view it last had, and a field narrower than when
        // it closed, or a query taken from the editor's selection, drew its
        // caret past the field's end.
        bar.query.update(cx, |query, cx| {
            query.focus(window, cx);
            query.set_selected_range_with_direction(0..query.value().len(), true, cx);
            query.set_scroll_offset(gpui_kit::point(px(0.), px(0.)), cx);
        });
        cx.notify();
        App::notify(cx, owner);
    });
}

pub struct FindBar {
    editor: WeakEntity<EditorState>,
    owner: EntityId,
    label: SharedString,
    /// The side it searches, where it is a bar two editors share
    /// ([`Editor::sharing_find_with`]).
    side: Option<Side>,
    pub query: Entity<InputState>,
    pub focus: FocusHandle,
    /// Match case's focus, which its checkbox and its "Aa" toggle share, so
    /// a resize that changes its form keeps focus on it.
    pub case_focus: FocusHandle,
    pub open: bool,
    height: Pixels,
    decorations: TextDecorationCollection,
    background_available: bool,
    pub painted: Option<PaintedMatches>,
    _subscriptions: Vec<Subscription>,
}
pub struct PaintedMatches {
    pub ranges: Rc<Vec<Range<usize>>>,
    current: usize,
    colors: MatchColors,
}
/// Find's match backgrounds, fitted with the palette ([`gitturtle_ui::appearance::EditorHighlights`]),
/// and the current match's underline.
#[derive(Clone, Copy, PartialEq, Eq)]
struct MatchColors {
    other: u32,
    current: u32,
    underline: u32,
}
impl FindBar {
    fn new(
        editor: &Entity<EditorState>,
        owner: EntityId,
        label: SharedString,
        side: Option<Side>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let initial = {
            let source = editor.read(cx);
            let session = source.search_session();
            if session.query.is_empty() {
                let selection = source.selected_text();
                if source.selected_range().len() <= MAX_QUERY_BYTES {
                    selection.to_string()
                } else {
                    String::new()
                }
            } else {
                session.query.clone()
            }
        };
        let reserved = reserved_layer(editor, cx);
        let background_available = reserved.is_some();
        let decorations = editor.update(cx, |source, cx| {
            // The native overlay is private and lacks labels. Keep its engine
            // closed; its query and match navigation remain public and usable.
            source.close_search(cx);
            if source.search_session().query != initial {
                source.set_search_query(
                    initial.clone(),
                    source.search_session().case_insensitive,
                    cx,
                );
            }
            reserved.unwrap_or_else(|| source.create_decorations_collection(Vec::new(), cx))
        });
        // A shared bar fits its placeholder to its field ([`Controls`]).
        let placeholder = side.map_or("Find in file", |side| side.placeholders()[0]);
        let query = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(placeholder)
                .default_value(initial)
        });
        let tabbing = cx.weak_entity();
        let subscriptions = vec![
            cx.subscribe(&query, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.update_query(cx);
                }
            }),
            cx.observe(editor, |this, _, cx| {
                if this.open {
                    this.sync_highlights(cx);
                }
            }),
            // Tab out of the bar goes to the text it searches, After's while
            // it searches After, though Before's text follows the bar in the
            // window's order of controls, the bar standing above both sides.
            // The toolkit's Tab action is private to it, so the key is taken
            // before the window resolves it.
            cx.intercept_keystrokes(move |event, window, cx| {
                let keystroke = &event.keystroke;
                if keystroke.key != "tab" || keystroke.modifiers.modified() {
                    return;
                }
                let Some((focus, editor)) = tabbing.upgrade().and_then(|bar| {
                    let bar = bar.read(cx);
                    bar.open.then(|| (bar.focus.clone(), bar.editor.clone()))
                }) else {
                    return;
                };
                if !focus.contains_focused(window, cx) {
                    return;
                }
                window.focus_next(cx);
                if !focus.contains_focused(window, cx)
                    && let Some(editor) = editor.upgrade()
                {
                    editor.focus_handle(cx).focus(window, cx);
                }
                cx.stop_propagation();
            }),
        ];
        Self {
            editor: editor.downgrade(),
            owner,
            label,
            side,
            query,
            focus: cx.focus_handle(),
            case_focus: cx.focus_handle(),
            open: false,
            height: px(0.),
            decorations,
            background_available,
            painted: None,
            _subscriptions: subscriptions,
        }
    }
    fn update_query(&mut self, cx: &mut Context<Self>) {
        let value = self.query.read(cx).value();
        let query = bounded_query(value.as_str());
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |source, cx| {
                let insensitive = source.search_session().case_insensitive;
                source.set_search_query(query, insensitive, cx);
            });
        }
        self.sync_highlights(cx);
        cx.notify();
    }
    fn navigate(&mut self, previous: bool, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |source, cx| {
                if previous {
                    source.previous_search_match(cx);
                } else {
                    source.next_search_match(cx);
                }
            });
        }
        self.sync_highlights(cx);
        cx.notify();
    }
    /// Matches case, or not, as `sensitive` says.
    pub fn match_case(&mut self, sensitive: bool, cx: &mut Context<Self>) {
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |source, cx| {
                source.set_search_query(source.search_session().query.clone(), !sensitive, cx)
            });
        }
        self.sync_highlights(cx);
        cx.notify();
    }
    /// Takes `value` into the field and the search, matching case where
    /// `sensitive`, as the bar moves here from the other side.
    fn carry(
        &mut self,
        value: SharedString,
        sensitive: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.query.update(cx, |query, cx| {
            if query.value() != value {
                query.set_value(value.clone(), window, cx);
            }
        });
        if let Some(editor) = self.editor.upgrade() {
            editor.update(cx, |source, cx| {
                source.set_search_query(bounded_query(value.as_str()), !sensitive, cx)
            });
        }
    }
    /// Focuses the last control of the bar whose box tracks `bar`, as
    /// Shift+Tab from the text it searches does: the last of its controls in
    /// the window's order, which a wrapped bar draws on its last line.
    fn focus_last(bar: &FocusHandle, window: &mut Window, cx: &mut App) {
        // Its box holds no stop of its own and comes before its controls,
        // which it walks to the last.
        let from = window.focused(cx);
        window.focus(bar, cx);
        let mut last = None;
        for _ in 0..=ONE_LINE.len() {
            window.focus_next(cx);
            if !bar.contains_focused(window, cx) {
                break;
            }
            last = window.focused(cx);
        }
        if let Some(to) = last.or(from) {
            window.focus(&to, cx);
        }
    }
    fn hide(&mut self, focus_source: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.open = false;
        self.height = px(0.);
        self.painted = None;
        self.decorations.clear(cx);
        set_match_ranges(&self.editor, Vec::new(), !self.background_available, cx);
        if focus_source && let Some(editor) = self.editor.upgrade() {
            editor.focus_handle(cx).focus(window, cx);
        }
        App::notify(cx, self.owner);
        cx.notify();
    }
    fn sync_highlights(&mut self, cx: &mut Context<Self>) {
        if !self.open {
            return;
        }
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let session = editor.read(cx).search_session();
        let ranges = session.matcher.matched_ranges();
        let current = session.matcher.current_match_index();
        let highlights = editor_highlights(cx);
        let colors = MatchColors {
            other: highlights.find_match,
            current: highlights.find_current,
            underline: palette(cx).accent,
        };
        if self.painted.as_ref().is_some_and(|painted| {
            Rc::ptr_eq(&painted.ranges, &ranges)
                && painted.current == current
                && painted.colors == colors
        }) {
            return;
        }
        let decorations: Vec<_> = highlight_window(ranges.len(), current)
            .map(|index| {
                let active = index == current;
                TextDecoration::new(
                    ranges[index].clone(),
                    match_style(active, self.background_available, colors),
                )
            })
            .collect();
        set_match_ranges(
            &self.editor,
            decorations
                .iter()
                .map(|decoration| decoration.range.clone())
                .collect(),
            !self.background_available,
            cx,
        );
        self.painted = Some(PaintedMatches {
            ranges,
            current,
            colors,
        });
        self.decorations.set(decorations, cx);
        cx.notify();
    }
}

impl FindBar {
    /// Whether Find matches case, the count it reads ("3/10") and whether
    /// it found nothing.
    pub fn reading(&self, cx: &App) -> (bool, SharedString, bool) {
        self.editor
            .upgrade()
            .map(|editor| {
                let session = editor.read(cx).search_session();
                (
                    !session.case_insensitive,
                    session.matcher.label().into(),
                    session.matcher.is_empty(),
                )
            })
            .unwrap_or((false, "0/0".into(), true))
    }

    /// Whether the query is past Find's limit, which the bar states below
    /// its controls.
    fn too_long(&self, cx: &App) -> bool {
        self.query.read(cx).value().len() > MAX_QUERY_BYTES
    }

    /// The bar's box. Spanning the line numbers, it stands its controls at
    /// a pane's content edge (`appearance::PANE_INSET`), where Split's side
    /// headings start their text.
    fn frame() -> gpui_kit::Div {
        div()
            .w_full()
            .flex_none()
            .flex()
            .flex_col()
            .gap_1()
            .px(gitturtle_ui::appearance::ui_size(
                gitturtle_ui::appearance::PANE_INSET,
            ))
            .py_1()
            .border_b_1()
            .text_size(gitturtle_ui::appearance::ui_text(11.))
    }

    /// The measure of the bar's controls reading `count`: the gap between
    /// them, and the compact control's 28 px line they take whatever their
    /// forms, so a form never moves the code.
    ///
    /// The gap and the line are each on their whole device pixel, halves
    /// toward zero, as layout draws each gap and each line
    /// (`Window::pixel_snap`), so the plan's lines sum the gaps drawn
    /// between their parts and the lines drawn: summed from the raw
    /// 3.25 px at 13 pt, the plan's five gaps on one line were 0.42 px
    /// short of the 4 device pixels layout draws each at scale 1.2 and
    /// 0.25 px over them at 1.25, so the line a form was chosen by was not
    /// the line drawn; and the raw line, 38.77 px at 18 pt, drawn on 48
    /// device pixels at 1.25, made the bar's box 49 ([`Plan::height`]).
    fn fit(count: SharedString, window: &Window) -> Fit {
        Fit {
            count,
            gap: window.pixel_snap(window.rem_size() * 0.25),
            row: window.pixel_snap(gitturtle_ui::appearance::ui_size(28.)),
        }
    }

    /// The limit's notice below the controls.
    fn limit_notice() -> gpui_kit::Div {
        div().child(LIMIT_NOTICE)
    }

    /// The height the bar takes `width` across, as layout draws it on this
    /// display's device pixels ([`Self::frame`], [`Fitted`]): its controls'
    /// lines inside its pane insets ([`Plan::height`]), rounded up to a
    /// device pixel as layout sizes a measured element; its padding, and
    /// the gap before the limit's notice where it states it, each a quarter
    /// rem on its whole device pixel, halves toward zero; its 1 px rule on
    /// at least one device pixel; and the notice as layout lays a text out
    /// ([`Self::notice_height`]), rounded up to a device pixel. Summed from
    /// the raw quarter rem and 1 px, the bar reckoned at 66.75 px for two
    /// lines at 13 pt was drawn 67.5 px at scale 1.2 and 66.5 at scale 2;
    /// and the notice, reckoned as one line of a whole pixel rounded up to a
    /// device pixel, was a device pixel over the line drawn at 13 pt at 1.2
    /// and 1.25, and two lines short in a 461 px window at 13 pt, where it
    /// wraps on three.
    fn height_at(&self, width: Pixels, window: &Window, cx: &App) -> Pixels {
        let fit = Self::fit(self.reading(cx).1, window);
        let widths = Widths::measure(&fit.count, fit.gap, window);
        let scale = window.scale_factor();
        // GPUI's `ceil_to_device_pixel`, as it sizes a measured element.
        let measured = |length: Pixels| px((f32::from(length) * scale).ceil() / scale);
        let inset = window.pixel_snap(gitturtle_ui::appearance::ui_size(
            gitturtle_ui::appearance::PANE_INSET,
        ));
        let room = (width - inset * 2.).max(px(0.));
        let controls = planned_width(room, scale);
        // `py_1` above and below, and `gap_1` before the notice.
        let padding = window.pixel_snap(window.rem_size() * 0.25);
        let rule = window.pixel_snap(px(1.)).max(px(1. / scale));
        let lines = measured(widths.plan(controls).height(fit.row, fit.gap, window));
        let notice = if self.too_long(cx) {
            padding + measured(Self::notice_height(room, window))
        } else {
            px(0.)
        };
        lines + padding * 2. + rule + notice
    }

    /// The height the limit's notice takes `room` wide, as GPUI lays a text
    /// out (`TextLayout::layout`): its lines wrapped at that width, each
    /// line on its whole device pixel, halves toward zero, before layout
    /// rounds the text's height up to a device pixel.
    fn notice_height(room: Pixels, window: &Window) -> Pixels {
        // The style where `views::split_room`'s frame runs, outside the bar,
        // which holds inside it: the bar sets only the text's size (and colour).
        let mut style = window.text_style();
        style.font_size = gitturtle_ui::appearance::ui_text(11.).into();
        let rem = window.rem_size();
        let size = style.font_size.to_pixels(rem);
        let line = window.pixel_snap(style.line_height.to_pixels(size.into(), rem));
        let text = SharedString::new_static(LIMIT_NOTICE);
        let run = style.to_run(text.len());
        match window
            .text_system()
            .shape_text(text, size, &[run], Some(room), None)
        {
            Ok(lines) => lines
                .iter()
                .fold(px(0.), |height, wrapped| height + wrapped.size(line).height),
            Err(_) => line,
        }
    }
}

impl Render for FindBar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_highlights(cx);
        let (case_sensitive, count, empty) = self.reading(cx);
        let colors = palette(cx);
        let panel = cx.weak_entity();
        let enter = cx.weak_entity();
        let escape = cx.weak_entity();
        let dismiss = cx.weak_entity();
        let again = cx.weak_entity();
        let bar = Self::frame()
            .id("accessible-editor-find")
            .debug_selector(|| "file-find-bar".into())
            .track_focus(&self.focus)
            .bg(rgb(colors.panel))
            .border_color(rgb(colors.border))
            .text_color(rgb(colors.text))
            .capture_action(move |action: &Enter, _, cx| {
                if action.secondary {
                    return;
                }
                let _ = enter.update(cx, |bar, cx| bar.navigate(action.shift, cx));
                cx.stop_propagation();
            })
            .capture_action(move |_: &Escape, window, cx| {
                let _ = escape.update(cx, |bar, cx| bar.hide(true, window, cx));
                cx.stop_propagation();
            })
            // Escape on any of the bar's controls closes Find as Escape in
            // its field does, focus returning to the text it searches. Only
            // the field binds the key to the kit's Escape; off it the key is
            // the app's Escape (`ClearSearch`), Back from Compare, so Escape
            // on Next left Compare for History.
            .on_action(move |_: &gitturtle_ui::ClearSearch, window, cx| {
                let _ = dismiss.update(cx, |bar, cx| bar.hide(true, window, cx));
                cx.stop_propagation();
            })
            // Primary+F in the bar returns to its field, selecting its query,
            // as it does from the text; a bar its editors' owner draws across
            // them (`shared_bar`) stands outside the text's element, which
            // catches it there.
            .capture_action(move |_: &Search, window, cx| {
                let reopening = again.upgrade().and_then(|bar| {
                    let bar = bar.read(cx);
                    Some((
                        bar.editor.upgrade()?,
                        bar.owner,
                        (bar.label.clone(), bar.side),
                    ))
                });
                if let Some((editor, owner, opening)) = reopening {
                    show(&editor, owner, opening, None, window, cx);
                    cx.stop_propagation();
                }
            })
            // The controls take their forms from the bar's width in the frame
            // it is drawn ([`Controls`]).
            .child(Fitted {
                fit: Self::fit(count.clone(), window),
                controls: Controls {
                    bar: cx.weak_entity(),
                    query: self.query.clone(),
                    label: self.label.clone(),
                    side: self.side,
                    case_focus: self.case_focus.clone(),
                    case_sensitive,
                    count,
                    empty,
                    muted: colors.muted,
                },
            })
            .children(
                self.too_long(cx)
                    .then(|| Self::limit_notice().text_color(rgb(colors.warning))),
            )
            .on_prepaint(move |bounds, _, cx| {
                let _ = panel.update(cx, |bar, cx| {
                    if bar.open && bar.height != bounds.size.height {
                        bar.height = bounds.size.height;
                        App::notify(cx, bar.owner);
                    }
                });
            });
        // A shared bar marks the side it searches: that side's half of its
        // 1 px rule in the accent colour, which says which side it searches
        // whatever its field holds. A box paints its border after its
        // children, so the mark stands after the bar, over the bar's box,
        // and is drawn as the rule is, a bottom border of that box, on the
        // same device pixel rows at every scale: a child of the bar, it was
        // painted under the bar's own rule and never showed.
        div()
            .w_full()
            .flex_none()
            .relative()
            .flex()
            .flex_col()
            .child(bar)
            .children(self.side.map(|side| {
                div()
                    .debug_selector(|| "file-find-side".into())
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .w(relative(0.5))
                    .left(relative(if side == Side::Before { 0. } else { 0.5 }))
                    .border_b_1()
                    .border_color(rgb(colors.accent))
            }))
    }
}

/// What the bar states below its controls while its query is past Find's
/// limit ([`MAX_QUERY_BYTES`]).
const LIMIT_NOTICE: &str = "Find is limited to 4 KiB; shorten this query.";

/// The text whose width is the Find field's floor: eight digits, about eight
/// characters of a query at the field's text size.
pub const FIELD_FLOOR: &str = "00000000";

/// The size the field draws its text at, at the default interface size: the
/// kit's small field's 0.875 rem.
const FIELD_TEXT: f32 = 13. * 0.875;

/// The count's least reserved width, so the forms do not change as a query
/// typed into the field finds its first hundred matches.
const COUNT_ROOM: &str = "000/000";

/// The find bar's controls, laid out for the bar's width in the frame it is
/// drawn ([`gitturtle_ui::in_frame`]): Close, Previous and Next each draw their
/// label, or their icon in the compact frame's 28 px square, scaled, with the
/// same accessible name and their label as their tooltip
/// ([`gitturtle_ui::controls::HeaderControl`]), and Match case its checkbox
/// or an "Aa" toggle named Match case, by [`Widths::forms`]. Each keeps its
/// focus through a change of form.
struct Controls {
    bar: WeakEntity<FindBar>,
    query: Entity<InputState>,
    label: SharedString,
    /// The side a shared bar searches, which its empty field names.
    side: Option<Side>,
    case_focus: FocusHandle,
    case_sensitive: bool,
    count: SharedString,
    empty: bool,
    muted: u32,
}

/// What the bar's controls are measured by: the count they read, the gap
/// between them and the height of their lines.
#[derive(Clone)]
struct Fit {
    count: SharedString,
    gap: Pixels,
    row: Pixels,
}

/// What the find bar's parts take on a row, as layout draws them on this
/// display's device pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Widths {
    /// The field's floor: [`FIELD_FLOOR`] at its text size, inside its
    /// padding and border.
    pub floor: Pixels,
    pub close: Pixels,
    pub previous: Pixels,
    pub next: Pixels,
    /// Match case's checkbox: its box, the gap after it and its label.
    pub case: Pixels,
    /// Its "Aa" toggle.
    pub toggle: Pixels,
    /// The count, at least [`COUNT_ROOM`].
    pub count: Pixels,
    /// An icon form's square.
    pub icon: Pixels,
    pub gap: Pixels,
}

/// Which of the find bar's controls draw their labels: Close; Previous and
/// Next, which take one form together; and Match case, its checkbox, or
/// else its "Aa" toggle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Forms {
    pub close: bool,
    pub pair: bool,
    pub case: bool,
}

/// The find bar's texts at the sizes it lays them out at, in whole pixels
/// ([`gitturtle_ui::line_widths`]), which [`Widths::measure`] places on the
/// display's device pixels on every frame: kept by the font and sizes they
/// were laid out at, which do not change with the display's scale.
#[derive(Clone, Copy)]
struct Labels {
    /// [`FIELD_FLOOR`] at the field's 0.875 rem.
    floor: Pixels,
    /// Close, Previous, Next and the "Aa" toggle's labels at a compact
    /// Button's 12 pt ([`gitturtle_ui::widest_label_now`]).
    close: Pixels,
    previous: Pixels,
    next: Pixels,
    toggle: Pixels,
    /// "Match case" at its checkbox's 1 rem.
    case: Pixels,
    /// [`COUNT_ROOM`] at the count's 11 pt.
    count: Pixels,
}

thread_local! {
    /// [`Labels`], by the font and sizes they were laid out at.
    static LABELS: RefCell<Option<(gitturtle_ui::LineKey, Labels)>> = const { RefCell::new(None) };
    /// The count's text in whole pixels, by the same.
    static COUNT: gitturtle_ui::TextWidth = const { RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    /// The forms, the field's least width and the lines the find bar was
    /// last drawn with, for a test.
    pub static DRAWN_FORMS: RefCell<Option<(Forms, Pixels, usize)>> = const { RefCell::new(None) };
    /// The widths the find bar's plan was last drawn from, for a test.
    pub static DRAWN_WIDTHS: RefCell<Option<Widths>> = const { RefCell::new(None) };
}

impl Widths {
    /// The parts' widths in the font the bar lays them out in, with `count`
    /// as the count and `gap` between parts, as layout places them on this
    /// display's device pixels. Their texts are laid out once for each font
    /// and size ([`Labels`]) and placed here on every frame, by arithmetic,
    /// so a window moved to a display of another scale takes that scale's
    /// widths; the font and sizes are read once
    /// ([`gitturtle_ui::LineKey::current`]): each read builds GPUI's
    /// default font features, and the bar is measured every frame.
    ///
    /// Close, Previous and Next take the width layout places their labels
    /// at (`gitturtle_ui::placed_button_width`), which a labelled one is drawn at
    /// ([`gitturtle_ui::controls::HeaderControl::button`]), and the bar's
    /// forms and lines are chosen from those widths. Sized as the unrounded
    /// sum of their insets and labels rounded up to a device pixel, each was
    /// drawn a device pixel narrower than that at some size from 11 to
    /// 18 pt at scales 1.1, 1.2, 1.25, 1.5 and 1.75 (Close 78.33 px where
    /// layout places its label at 79.17, at 1.2 and 18 pt), and the widths
    /// kept were the last display's, the key holding no display scale.
    pub fn measure(count: &str, gap: Pixels, window: &Window) -> Self {
        let small = gitturtle_ui::appearance::ui_text(11.);
        let key = gitturtle_ui::LineKey::current(window);
        let count = COUNT.with_borrow_mut(|cached| match cached {
            Some((laid_out, text, width)) if *laid_out == key && text == count => *width,
            _ => {
                let width = gitturtle_ui::line_widths(&[(count, small)], window);
                *cached = Some((key.clone(), count.to_owned(), width));
                width
            }
        });
        let labels = gitturtle_ui::cached_width(&LABELS, &key, || {
            let rem = window.rem_size();
            let button = |label: &str| gitturtle_ui::widest_label_now(&[label], window);
            Labels {
                floor: gitturtle_ui::line_widths(&[(FIELD_FLOOR, rem * 0.875)], window),
                close: button("Close"),
                previous: button("Previous"),
                next: button("Next"),
                toggle: button("Aa"),
                case: gitturtle_ui::line_widths(&[("Match case", rem * 0.875)], window),
                count: gitturtle_ui::line_widths(&[(COUNT_ROOM, small)], window),
            }
        });
        let scale = window.scale_factor();
        let device = |width: Pixels| px((f32::from(width) * scale).ceil() / scale);
        let text = |width: Pixels| gitturtle_ui::laid_out_text_width(width, window);
        let button = |label: Pixels| gitturtle_ui::placed_button_width(label, false, window);
        let rem = window.rem_size();
        Self {
            // The kit's small field: 8 px of padding and a 1 px border
            // either side of its text, at 0.875 rem.
            floor: device(text(labels.floor) + px(18.)),
            close: button(labels.close),
            previous: button(labels.previous),
            next: button(labels.next),
            // The kit's checkbox: a 1 rem box and 0.5 rem before its label
            // at 0.875 rem (`input_text_size(Size::Medium)`), the box and the
            // gap each on its whole device pixel as layout draws them; rounded
            // up together, they were a device pixel wider than drawn at scale
            // 1.25 (25 for 24 at 13 pt).
            case: window.pixel_snap(rem) + window.pixel_snap(rem * 0.5) + text(labels.case),
            toggle: button(labels.toggle),
            count: text(labels.count.max(count)),
            // The icon form's 28 px square, on its device pixel as GPUI
            // rounds a length before layout.
            icon: gitturtle_ui::on_device_pixel(
                window.pixel_snap(gitturtle_ui::appearance::ui_size(28.)),
                window,
            ),
            gap,
        }
    }

    /// What `part` takes across in `forms`, in a bar whose controls have
    /// `room`: the field its floor, or the whole room where that is less.
    fn width(&self, part: Part, forms: Forms, room: Pixels) -> Pixels {
        match part {
            Part::Field => self.floor.min(room),
            Part::Close if forms.close => self.close,
            Part::Case if forms.case => self.case,
            Part::Case => self.toggle,
            Part::Count => self.count,
            Part::Previous if forms.pair => self.previous,
            Part::Next if forms.pair => self.next,
            Part::Close | Part::Previous | Part::Next => self.icon,
        }
    }

    /// What the parts take on one line in `forms`: the field's floor, every
    /// control and the gaps between them.
    pub fn line(&self, forms: Forms) -> Pixels {
        ONE_LINE
            .iter()
            .map(|part| self.width(*part, forms, Pixels::MAX))
            .fold(self.gap * (ONE_LINE.len() - 1) as f32, |sum, width| {
                sum + width
            })
    }

    /// The forms a bar whose controls have `room` across takes, and whether
    /// they lie on one line, in the one responsive order: the bar keeps one
    /// line, which moves no code, while the field's floor and every control
    /// fit it, its controls giving up their labels for it, Previous and Next
    /// together first, then Match case its checkbox for its "Aa" toggle,
    /// then Close; past that, every control keeps its icon form and the bar
    /// wraps them whole. The field keeps its floor.
    fn forms(&self, room: Pixels) -> (Forms, bool) {
        let icons = |pair, case, close| Forms { close, pair, case };
        [
            icons(true, true, true),
            icons(false, true, true),
            icons(false, false, true),
            icons(false, false, false),
        ]
        .into_iter()
        .find(|forms| self.line(*forms) <= room + FIT_SLACK)
        .map_or((icons(false, false, false), false), |forms| (forms, true))
    }

    /// Where each part lies in a bar whose controls have `room` across: on
    /// one line, in [`ONE_LINE`]'s order, where they fit it ([`Self::forms`]);
    /// otherwise the field on the first line, with Close where it fits
    /// beside the field's floor, Match case starting the line after the
    /// field's, and every part after it, in its order, on the line it fits
    /// whole on, Previous and Next always together, so a line that cannot
    /// hold the next part wraps it below. A bar narrower than the field's
    /// floor gives the field the line's whole room, the most it has.
    pub fn plan(&self, room: Pixels) -> Plan {
        let (forms, one_line) = self.forms(room);
        let width = |part: Part| self.width(part, forms, room);
        let lines = if one_line {
            vec![ONE_LINE.to_vec()]
        } else {
            let mut lines = vec![vec![Part::Field]];
            let mut used = width(Part::Field);
            for unit in [
                &[Part::Close][..],
                &[Part::Case],
                &[Part::Count],
                &[Part::Previous, Part::Next],
            ] {
                let across = unit
                    .iter()
                    .map(|part| width(*part))
                    .fold(self.gap * (unit.len() - 1) as f32, |sum, width| sum + width);
                let beside_field = lines.len() == 1;
                if (unit[0] == Part::Case && beside_field)
                    || used + self.gap + across > room + FIT_SLACK
                {
                    lines.push(unit.to_vec());
                    used = across;
                } else {
                    lines.last_mut().expect("a line").extend_from_slice(unit);
                    used += self.gap + across;
                }
            }
            lines
        };
        Plan {
            forms,
            lines,
            field: width(Part::Field),
        }
    }
}

/// How far the parts' summed widths may run past the room they are
/// compared with and still fit it: the float error of a sum of lengths
/// placed on device pixels, far under one. Compared without it, Match
/// case's checkbox line at 13 pt and scale 1.25 summed 345.60004 px, over
/// the 345.59998 px of the 432 device pixels it fills, and the bar gave the
/// checkbox up a device pixel early.
const FIT_SLACK: Pixels = px(1e-3);

/// The debug selectors of the bar's lines, in their order, which a test
/// reads each line's bounds by: a bar takes at most one line a part.
pub const LINE_SELECTORS: [&str; 5] = [
    "file-find-line-1",
    "file-find-line-2",
    "file-find-line-3",
    "file-find-line-4",
    "file-find-line-5",
];

/// The parts in their order on a bar of one line: the field, then Match
/// case, the count with Previous and Next, and Close at the line's end, as
/// it stands at the first line's end on a wrapped bar.
const ONE_LINE: [Part; 6] = [
    Part::Field,
    Part::Case,
    Part::Count,
    Part::Previous,
    Part::Next,
    Part::Close,
];

/// A part of the find bar, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Field,
    Close,
    Case,
    Count,
    Previous,
    Next,
}

/// The find bar's forms and lines for one width ([`Widths::plan`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    pub forms: Forms,
    pub lines: Vec<Vec<Part>>,
    /// The field's least width.
    pub field: Pixels,
}

impl Plan {
    /// The height its lines take, `row` each, `gap` apart, each on whole
    /// device pixels as layout draws them ([`FindBar::fit`]), as the size of
    /// a measured element that layout lays out on those device pixels: it
    /// rounds a measured size up to a device pixel (GPUI's
    /// `ceil_to_device_pixel`), and whole device pixels divided by the scale
    /// can multiply back a float's error over them, which it would round up
    /// to one more (99 device pixels at 1.2, two lines at 18 pt, came back
    /// 99.00001). Summed from the raw 28 px row, the bar's box was a device
    /// pixel taller than the lines drawn in it, below the last, at 18 pt at
    /// scales 1.25 and 1.5.
    fn height(&self, row: Pixels, gap: Pixels, window: &Window) -> Pixels {
        let lines = self.lines.len() as f32;
        let height = gitturtle_ui::on_device_pixel(row * lines + gap * (lines - 1.), window);
        let scale = window.scale_factor();
        let device = (f32::from(height) * scale).round();
        let mut measured = f32::from(height);
        while measured * scale > device {
            measured = measured.next_down();
        }
        px(measured)
    }
}

/// The find bar's controls as an element: as tall as the lines they take at
/// the width layout gives them ([`Widths::plan`]), and built for that width
/// as they are prepainted, so a resize lays the bar out in the frame it is
/// drawn. Built a frame later, from the width the frame before measured, a
/// narrowing window would first draw the wider frame's forms cut.
///
/// Its height and its lines come from one width ([`Planned`]): the width
/// layout measured it at, on the whole device pixel at or below it. Layout
/// measures it at its unrounded width and then draws it on device pixels,
/// rounding each edge, so its drawn width lies up to a device pixel either
/// side of the measured one; planned from the drawn width, the lines missed
/// the height. On Split's first side at 13 pt in a 572.5 × 490 window at
/// scale 2 the measure planned three lines from 104.25 px and the controls
/// took four from the 104 px drawn, their last line below the bar, over the
/// code. The drawn width is never less than the planned one, so the planned
/// lines fit it.
///
/// It is no [`gitturtle_ui::in_frame::InFrame`], which builds what it holds in the
/// frame it is drawn too: an `InFrame` takes no height of its own, and the
/// bar takes the height of its lines.
struct Fitted {
    fit: Fit,
    controls: Controls,
}

/// The width a [`Fitted`]'s measure planned its lines from, which its
/// prepaint plans them from too.
type Planned = Rc<std::cell::Cell<Option<Pixels>>>;

/// The width a find bar's lines are planned from where layout measures it
/// `width` wide on a display of `scale`: the whole device pixel at or below
/// it, which the width drawn holds whichever device pixel each of its edges
/// rounds to.
pub fn planned_width(width: Pixels, scale: f32) -> Pixels {
    px((f32::from(width) * scale + 1e-3).floor() / scale)
}

impl IntoElement for Fitted {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl gpui_kit::Element for Fitted {
    type RequestLayoutState = Option<(Widths, Planned)>;
    type PrepaintState = Option<AnyElement>;

    fn id(&self) -> Option<gpui_kit::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (gpui_kit::LayoutId, Option<(Widths, Planned)>) {
        // Measured here, in the text style the bar gives its controls; the
        // layout's own measure runs outside it.
        let widths = Widths::measure(&self.fit.count, self.fit.gap, window);
        let (row, scale) = (self.fit.row, window.scale_factor());
        let planned = Planned::default();
        let style = gpui_kit::Style {
            size: gpui_kit::Size {
                width: relative(1.).into(),
                height: gpui_kit::Length::Auto,
            },
            ..Default::default()
        };
        let measured = planned.clone();
        let id = window.request_measured_layout(style, move |known, available, window, _| {
            let width = known.width.unwrap_or(match available.width {
                gpui_kit::AvailableSpace::Definite(width) => width,
                _ => px(0.),
            });
            let lines = planned_width(width, scale);
            // The width layout settles on is a known one; the others ask
            // what the bar would take at widths it is not given.
            if known.width.is_some() {
                measured.set(Some(lines));
            }
            gpui_kit::size(width, widths.plan(lines).height(row, widths.gap, window))
        });
        (id, Some((widths, planned)))
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        bounds: gpui_kit::Bounds<Pixels>,
        measured: &mut Option<(Widths, Planned)>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<AnyElement> {
        let (widths, planned) = measured.as_ref()?;
        // The width the measure planned from, which the drawn width holds,
        // exceeding it by less than a device pixel and a float's error; a
        // layout that measured no width it was given plans from the drawn.
        let drawn = bounds.size.width;
        let scale = window.scale_factor();
        let slack = FIT_SLACK;
        let width = planned
            .get()
            .filter(|planned| {
                *planned <= drawn + slack && drawn - *planned < px(1. / scale) + slack
            })
            .unwrap_or_else(|| planned_width(drawn, scale));
        let mut element = self.controls.rows(widths.plan(width), *widths, &self.fit);
        element.layout_as_root(
            gpui_kit::size(
                gpui_kit::AvailableSpace::Definite(bounds.size.width),
                gpui_kit::AvailableSpace::Definite(bounds.size.height),
            ),
            window,
            cx,
        );
        element.prepaint_at(bounds.origin, window, cx);
        Some(element)
    }

    fn paint(
        &mut self,
        _: Option<&gpui_kit::GlobalElementId>,
        _: Option<&gpui_kit::InspectorElementId>,
        _: gpui_kit::Bounds<Pixels>,
        _: &mut Option<(Widths, Planned)>,
        element: &mut Option<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(element) = element {
            element.paint(window, cx);
        }
    }
}

impl Controls {
    /// The bar's lines as `plan` places its parts, `widths` wide.
    fn rows(&self, plan: Plan, widths: Widths, fit: &Fit) -> AnyElement {
        use gitturtle_ui::controls::HeaderControl;
        let forms = plan.forms;
        #[cfg(any(test, feature = "test-support"))]
        {
            DRAWN_FORMS
                .with_borrow_mut(|drawn| *drawn = Some((forms, plan.field, plan.lines.len())));
            DRAWN_WIDTHS.with_borrow_mut(|drawn| *drawn = Some(widths));
        }
        // Each control is handed the room that gives it the form chosen
        // for it ([`HeaderControl::button`] labels a control where its
        // labelled form fits the room).
        let room = |labelled: bool, widest: Pixels| if labelled { widest } else { px(0.) };
        let (on_close, on_previous, on_next) =
            (self.bar.clone(), self.bar.clone(), self.bar.clone());
        let close = HeaderControl::new(
            "close-file-find",
            "close-file-find".into(),
            "Close",
            "Close Find and return to file text",
            "close",
            widths.close,
        )
        .button(room(forms.close, widths.close))
        .flex_shrink_0()
        .on_click(move |_, window, cx| {
            let _ = on_close.update(cx, |bar, cx| bar.hide(true, window, cx));
        });
        let previous = HeaderControl::new(
            "previous-file-match",
            "previous-file-match".into(),
            "Previous",
            format!(
                "Previous Find match, {}",
                gitturtle_ui::shortcuts::shifted(gitturtle_ui::shortcuts::ENTER)
            ),
            "chevron",
            widths.previous,
        )
        .button(room(forms.pair, widths.previous));
        // The chevron turned to point back, as Next's points on.
        let previous = if forms.pair {
            previous
        } else {
            previous.icon(
                gpui_kit::component::Icon::default()
                    .path("icons/chevron.svg")
                    .size(gitturtle_ui::appearance::ui_size(16.))
                    .rotate(gpui_kit::percentage(0.5)),
            )
        }
        .flex_shrink_0()
        .disabled(self.empty)
        .on_click(move |_, _, cx| {
            let _ = on_previous.update(cx, |bar, cx| bar.navigate(true, cx));
        });
        let next = HeaderControl::new(
            "next-file-match",
            "next-file-match".into(),
            "Next",
            format!("Next Find match, {}", gitturtle_ui::shortcuts::ENTER),
            "chevron",
            widths.next,
        )
        .button(room(forms.pair, widths.next))
        .flex_shrink_0()
        .disabled(self.empty)
        .on_click(move |_, _, cx| {
            let _ = on_next.update(cx, |bar, cx| bar.navigate(false, cx));
        });
        let (bar, sensitive) = (self.bar.clone(), self.case_sensitive);
        let toggle = move |cx: &mut App| {
            let _ = bar.update(cx, |bar, cx| bar.match_case(!sensitive, cx));
        };
        let case = if forms.case {
            match_case_box(&self.case_focus, sensitive)
                .on_click(move |_: &bool, _, cx| toggle(cx))
                .into_any_element()
        } else {
            match_case_toggle(&self.case_focus, sensitive)
                .on_click(move |_, _, cx| toggle(cx))
                .into_any_element()
        };
        // A shared bar's empty field names the side it searches, its name
        // alone where "Find in" does not fit beside it, as at the field's
        // floor (`workspace::placeholder_fit`).
        let field = div()
            .debug_selector(|| "file-find-field".into())
            .relative()
            .flex_1()
            .min_w(plan.field)
            .child(
                Input::new(&self.query)
                    .small()
                    .aria_label(format!("Find in {}", self.label)),
            )
            .children(self.side.map(|side| {
                gitturtle_ui::placeholder_fit(
                    self.query.clone(),
                    side.fit(),
                    side.placeholders(),
                    FIELD_TEXT,
                )
            }));
        let count = div()
            .debug_selector(|| "file-find-count".into())
            .flex_shrink_0()
            .text_color(rgb(self.muted))
            .child(self.count.clone());
        let mut parts = [
            Some(field.into_any_element()),
            Some(close.into_any_element()),
            Some(case),
            Some(count.into_any_element()),
            Some(previous.into_any_element()),
            Some(next.into_any_element()),
        ];
        let (row, gap) = (fit.row, fit.gap);
        let line = || div().h(row).flex().items_center().gap(gap);
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap(gap)
            .children(plan.lines.iter().enumerate().map(|(index, parts_of_line)| {
                // What follows Match case on a wrapped line stands at the
                // line's end, after the line's one gap: a spacer between
                // them took a gap either side of it, one more than the plan
                // counts. On one line the field takes the free room.
                let after_case = parts_of_line
                    .iter()
                    .position(|part| *part == Part::Case)
                    .filter(|_| parts_of_line[0] != Part::Field)
                    .map_or(parts_of_line.len(), |at| at + 1);
                let (leading, trailing) = parts_of_line.split_at(after_case);
                let mut take = |parts_here: &[Part]| -> Vec<AnyElement> {
                    parts_here
                        .iter()
                        .filter_map(|part| parts[*part as usize].take())
                        .collect()
                };
                let leading = take(leading);
                let trailing = take(trailing);
                let drawn = line()
                    .debug_selector(move || LINE_SELECTORS.get(index).copied().unwrap_or("").into())
                    .children(leading);
                if trailing.is_empty() {
                    drawn
                } else {
                    drawn.child(line().ml_auto().children(trailing))
                }
            }))
            .into_any_element()
    }
}

/// Match case's checkbox form, labelled, on `focus`.
pub fn match_case_box(focus: &FocusHandle, sensitive: bool) -> Checkbox {
    Checkbox::new("file-find-match-case")
        .track_focus(focus)
        .debug_selector(|| "file-find-match-case".into())
        .label("Match case")
        .checked(sensitive)
        .flex_shrink_0()
}

/// Match case's "Aa" form, on the checkbox's `focus`: a check box to
/// assistive technology, named Match case and checked as the checkbox is,
/// so a resize that changes its form changes neither its role nor its
/// state (as a toggle button it was reported pressed where the checkbox was
/// checked).
pub fn match_case_toggle(
    focus: &FocusHandle,
    sensitive: bool,
) -> gpui_kit::component::button::Button {
    gitturtle_ui::button("file-find-match-case", "Aa", "", sensitive)
        .track_focus(focus)
        .debug_selector(|| "file-find-match-case".into())
        .role(gpui_kit::accesskit::Role::CheckBox)
        .toggled(sensitive)
        .tooltip("Match case")
        .accessibility_label("Match case")
        .flex_shrink_0()
}

fn match_style(active: bool, background_available: bool, colors: MatchColors) -> HighlightStyle {
    let background = if active { colors.current } else { colors.other };
    HighlightStyle {
        background_color: background_available.then(|| rgb(background).into()),
        // Syntax styles supply foreground/font properties only. Avoid competing
        // with them in the pinned renderer's unordered property compositor.
        underline: (active || !background_available).then(|| UnderlineStyle {
            color: Some(rgb(colors.underline).into()),
            thickness: px(1.),
            wavy: false,
        }),
        ..Default::default()
    }
}

// Reject an oversized query rather than silently searching a different prefix.
fn bounded_query(value: &str) -> &str {
    if value.len() <= MAX_QUERY_BYTES {
        value
    } else {
        ""
    }
}
// Highlight a bounded consecutive window around the active match. Navigation
// still visits every native match and updates this window without source scans.
fn highlight_window(count: usize, current: usize) -> Range<usize> {
    let start = current
        .saturating_sub(MAX_HIGHLIGHTS / 2)
        .min(count.saturating_sub(MAX_HIGHLIGHTS));
    start..count.min(start + MAX_HIGHLIGHTS)
}

#[cfg(test)]
mod tests {
    use super::{MAX_HIGHLIGHTS, MAX_QUERY_BYTES, bounded_query, highlight_window};
    #[test]
    fn find_highlights_follow_navigation_through_large_match_sets() {
        let count = 100_000;
        for cursor in [0, 1, MAX_HIGHLIGHTS - 1, 50_000, count - 1] {
            let window = highlight_window(count, cursor);
            assert!(window.contains(&cursor));
            assert_eq!(window.len(), MAX_HIGHLIGHTS);
            assert!(window.end <= count);
        }
        assert_eq!(highlight_window(0, 0), 0..0);
        assert_eq!(highlight_window(3, 2), 0..3);
    }
    #[test]
    fn closed_find_engine_keeps_unicode_ranges_case_and_navigation() {
        use gpui_kit::base::input::SearchSession;
        let mut session = SearchSession::default();
        let source = "λ file\r\nFILE λ\nfile".into();
        session.matcher.update(&source);
        session.matcher.update_query("file", true);
        assert!(!session.open);
        assert_eq!(&*session.matcher.matched_ranges(), &[3..7, 9..13, 17..21]);
        assert_eq!(session.matcher.next_back(), Some(17..21));
        // Theme changes and unchanged quiet refreshes do not reset the cursor.
        session.matcher.update(&source);
        assert_eq!(session.matcher.current_match_index(), 2);
        assert_eq!(session.matcher.next(), Some(3..7));
        session.matcher.update_query("file", false);
        assert_eq!(&*session.matcher.matched_ranges(), &[3..7, 17..21]);
    }
    #[test]
    fn find_background_and_active_underline_survive_real_viewport_style_composition() {
        use gitturtle_ui::appearance::ThemeChoice;
        use gpui_kit::{HighlightStyle, combine_highlights, component::input::TextDecoration, rgb};
        for (theme, active) in ThemeChoice::ALL
            .into_iter()
            .flat_map(|theme| [(theme, true), (theme, false)])
        {
            let palette = theme.palette();
            let highlights = palette.editor_highlights();
            let colors = super::MatchColors {
                other: highlights.find_match,
                current: highlights.find_current,
                underline: palette.accent,
            };
            let find = super::match_style(active, true, colors);
            // The current match and the others draw on their own fitted backgrounds.
            assert_eq!(
                find.background_color,
                Some(
                    rgb(if active {
                        highlights.find_current
                    } else {
                        highlights.find_match
                    })
                    .into()
                )
            );
            for unified in [false, true] {
                for (foreground, background) in [
                    (palette.added, palette.added_background),
                    (palette.removed, palette.removed_background),
                ] {
                    let patch = HighlightStyle {
                        background_color: Some(rgb(background).into()),
                        color: unified.then(|| rgb(foreground).into()),
                        ..Default::default()
                    };
                    // Match in the middle of changing visible syntax runs. A
                    // two-style test with the match in the first run missed
                    // GPUI's unordered active-style fold and passed falsely.
                    for visible_runs in 1..64 {
                        let start = (visible_runs / 2) * 10 + 3;
                        let range = start..start + 4;
                        let source = [TextDecoration::new(0..visible_runs * 10, patch)];
                        let masked =
                            super::without_match_backgrounds(&source, std::slice::from_ref(&range));
                        let syntax = (0..visible_runs).map(|index| {
                            (
                                index * 10..index * 10 + 10,
                                HighlightStyle {
                                    color: Some(rgb(palette.text).into()),
                                    ..Default::default()
                                },
                            )
                        });
                        let base = combine_highlights(
                            syntax,
                            masked.into_iter().map(|d| (d.range, d.style)),
                        )
                        .collect::<Vec<_>>();
                        // Check either collection order through the actual
                        // renderer compositor, including its hash-set fold.
                        for styles in [
                            combine_highlights(base.clone(), [(range.clone(), find)])
                                .collect::<Vec<_>>(),
                            combine_highlights([(range, find)], base).collect::<Vec<_>>(),
                        ] {
                            let drawn = styles.iter().find(|(r, _)| r.contains(&start)).unwrap().1;
                            assert_eq!(
                                drawn.background_color, find.background_color,
                                "{theme:?}, {active}, {visible_runs}"
                            );
                            assert_eq!(
                                drawn.underline, find.underline,
                                "{theme:?}, {active}, {visible_runs}"
                            );
                            assert!(
                                drawn.color == Some(rgb(palette.text).into())
                                    || drawn.color == patch.color
                            );
                        }
                        assert_eq!(super::without_match_backgrounds(&source, &[]), source);
                    }
                }
            }
        }
    }

    #[test]
    fn match_mask_preserves_styles_across_gaps_boundaries_and_theme_refresh() {
        use gpui_kit::{FontWeight, HighlightStyle, component::input::TextDecoration, rgb};
        let patch = HighlightStyle {
            color: Some(rgb(0xabcdef).into()),
            background_color: Some(rgb(0x123456).into()),
            font_weight: Some(FontWeight::MEDIUM),
            ..Default::default()
        };
        let source = [
            TextDecoration::new(0..12, patch),
            TextDecoration::new(16..26, patch),
        ];
        let matches = [2..4, 6..9, 11..18, 22..26];
        let visible = super::without_match_backgrounds(&source, &matches);
        for offset in 0..26 {
            let original = source.iter().find(|d| d.range.contains(&offset));
            let actual = visible.iter().find(|d| d.range.contains(&offset));
            assert_eq!(original.is_some(), actual.is_some());
            if let (Some(original), Some(actual)) = (original, actual) {
                assert_eq!(actual.style.color, original.style.color);
                assert_eq!(actual.style.font_weight, original.style.font_weight);
                assert_eq!(
                    actual.style.background_color.is_none(),
                    matches.iter().any(|r| r.contains(&offset))
                );
            }
        }
        let changed = [TextDecoration::new(
            0..26,
            HighlightStyle {
                background_color: Some(rgb(0x654321).into()),
                ..patch
            },
        )];
        let themed = super::without_match_backgrounds(&changed, &matches);
        assert_eq!(
            themed[0].style.background_color,
            changed[0].style.background_color
        );
        assert_eq!(super::without_match_backgrounds(&changed, &[]), changed);
        let fallback = super::match_style(
            true,
            false,
            super::MatchColors {
                other: 0,
                current: 0,
                underline: 0xabcdef,
            },
        );
        assert!(fallback.background_color.is_none());
        assert!(fallback.color.is_none());
        assert!(fallback.underline.is_some());
    }

    /// Patch decorations that attach while Find paints matches, as the pull request Source
    /// patch's do when its file's preparation finishes after Find opened, leave no background
    /// under those matches and keep their tint elsewhere.
    #[gpui_kit::test]
    fn decorations_attached_under_open_find_take_no_background_under_its_matches(
        cx: &mut gpui_kit::TestAppContext,
    ) {
        use gpui_kit::{
            AppContext as _, HighlightStyle, component::input::EditorState,
            component::input::TextDecoration, rgb,
        };

        cx.update(gpui_kit::init);
        let cx = cx.add_empty_window();
        let text = "keep\nneedle added\nkeep\n";
        let editor = cx.update(|window, cx| {
            let editor = cx.new(|cx| EditorState::new(window, cx).default_value(text));
            super::reserve_highlight_layer(&editor, cx);
            editor.update(cx, |source, cx| {
                source.set_search_query("needle", false, cx)
            });
            let opening = ("File text".into(), None);
            super::show(&editor, editor.entity_id(), opening, None, window, cx);
            editor
        });
        let tint = HighlightStyle {
            color: Some(rgb(0xabcdef).into()),
            background_color: Some(rgb(0x123456).into()),
            ..Default::default()
        };
        let drawn = cx.update(|_, cx| {
            super::patch_decorations(&editor, vec![TextDecoration::new(5..18, tint)], cx).drawn(cx)
        });
        let unmasked = HighlightStyle {
            background_color: None,
            ..tint
        };
        assert_eq!(
            drawn,
            [
                TextDecoration::new(5..11, unmasked),
                TextDecoration::new(11..18, tint)
            ]
        );
    }

    #[test]
    fn find_query_limit_does_not_silently_change_unicode_search() {
        let accepted = "é".repeat(MAX_QUERY_BYTES / 2);
        assert_eq!(bounded_query(&accepted), accepted);
        assert_eq!(bounded_query(&format!("{accepted}x")), "");
        assert_eq!(bounded_query("\r\nλ filename\t"), "\r\nλ filename\t");
    }

    /// Every app editor (patches, files, conflicts and review text) draws code
    /// as typed: the kit editor the wrapper renders gets the code features of
    /// the family it draws in, whichever the desktop supplies, and the bundled
    /// family, which has no ligatures, none. Features a caller chose win.
    #[gpui_kit::test]
    fn editors_draw_code_without_ligatures(cx: &mut gpui_kit::TestAppContext) {
        use gpui_kit::{AppContext as _, Styled as _, component::input::EditorState};

        cx.update(gpui_kit::init);
        let cx = cx.add_empty_window();
        let state = cx.update(|window, cx| cx.new(|cx| EditorState::new(window, cx)));
        let code_family = |family: &'static str, cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|_, cx| super::Theme::global_mut(cx).mono_font_family = family.into())
        };
        // The features on the style of the kit editor that the wrapper renders.
        let rendered = |editor: super::Editor, cx: &mut gpui_kit::VisualTestContext| {
            cx.update(|_, cx| editor.native(cx).style().text.font_features.clone())
        };

        code_family("Desktop Mono", cx);
        let desktop = rendered(super::Editor::new(&state), cx).expect("code features");
        assert_eq!(desktop.is_calt_enabled(), Some(false));
        assert!(desktop.tag_value_list().contains(&("liga".into(), 0)));

        code_family(gitturtle_ui::desktop_text::BUNDLED_CODE_FAMILY, cx);
        let bundled = rendered(super::Editor::new(&state), cx).expect("code features");
        assert!(bundled.tag_value_list().is_empty(), "{bundled:?}");

        // A family the caller refined on the editor is the one it draws in.
        let refined = rendered(super::Editor::new(&state).font_family("Desktop Mono"), cx);
        assert_eq!(
            refined.expect("code features").is_calt_enabled(),
            Some(false)
        );

        let chosen = gpui_kit::FontFeatures(std::sync::Arc::new(vec![("zero".into(), 1)]));
        let kept = rendered(super::Editor::new(&state).font_features(chosen.clone()), cx);
        assert_eq!(kept, Some(chosen));
    }
}
