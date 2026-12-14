//! Nested wheel-chaining scroll containers, dialog footers, and the shared
//! scrolling-list cue (`ScrollCue`).

use crate::{
    a11y::{ClipsChildren, clips_children},
    appearance,
    controls::{LABEL_INSET, button},
    focus_reveal::FocusReveal,
    in_frame::{in_frame, probed},
};
use gpui_kit::{
    component::{
        button::{Button, ButtonVariants},
        dialog::DialogFooter,
        scroll::{Scrollbar, ScrollbarHandle, ScrollbarMode},
    },
    prelude::FluentBuilder,
    *,
};
use std::{cell::Cell, rc::Rc};

/// Reusable wheel-chaining state for a nested vertical scroll container inside
/// an outer scrolling body or dialog.
#[derive(Clone)]
pub struct NestedScroll {
    pub handle: ScrollHandle,
    pub rest: Rc<Cell<Pixels>>,
}

impl Default for NestedScroll {
    fn default() -> Self {
        Self {
            handle: ScrollHandle::new(),
            rest: Rc::default(),
        }
    }
}

impl NestedScroll {
    pub fn wheel(&self) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
        chain_scroll_wheel(self.handle.clone(), self.rest.clone())
    }

    pub fn observe(&self) -> impl Fn(Bounds<Pixels>, &mut Window, &mut App) + 'static {
        let (handle, rest) = (self.handle.clone(), self.rest.clone());
        move |_, _, _| {
            rest.set(handle.offset().y);
        }
    }
}

/// Stops a nested vertical scroller's wheel turn from leaking into an outer
/// scroll container while the inner scroller moved, while still chaining to
/// the outer scroller once the inner scroller rests at its top or bottom.
pub fn chain_scroll_wheel(
    scroll: ScrollHandle,
    rest: Rc<Cell<Pixels>>,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        let reach = scroll.max_offset().y.max(Pixels::ZERO);
        let offset = scroll.offset();
        let turned = offset.y.clamp(-reach, Pixels::ZERO);
        scroll.set_offset(point(offset.x, turned));
        if (rest.replace(turned) - turned).abs() > px(0.01) {
            cx.stop_propagation();
        }
    }
}

/// Stops a nested vertical `uniform_list`'s wheel turn from leaking into an
/// outer scroll container while the list moved, while still chaining to the
/// outer scroller once the list rests at its top or bottom.
pub fn chain_uniform_list_wheel(
    scroll: UniformListScrollHandle,
    rest: Rc<Cell<Pixels>>,
) -> impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static {
    move |_, _, cx| {
        let state = scroll.0.borrow();
        let Some(size) = state.last_item_size else {
            return;
        };
        let reach = (size.contents.height - size.item.height).max(Pixels::ZERO);
        let offset = state.base_handle.offset();
        let turned = offset.y.clamp(-reach, Pixels::ZERO);
        state.base_handle.set_offset(point(offset.x, turned));
        if (rest.replace(turned) - turned).abs() > px(0.01) {
            cx.stop_propagation();
        }
    }
}

/// A dialog's own footer, the kit's OK and optional Cancel built on the app's
/// compact frame (`button_frame`, through `button`).
pub fn dialog_footer(ok: impl Into<SharedString>, cancel: Option<&'static str>) -> DialogFooter {
    use gpui_kit::component::dialog::{Cancel, Confirm};
    let ok: SharedString = ok.into();
    DialogFooter::new()
        .when_some(cancel, |footer, cancel| {
            footer.child(
                dialog_cancel("cancel", cancel)
                    .debug_selector(move || format!("dialog-cancel: {cancel}"))
                    .on_click(|_, window, cx| window.dispatch_action(Box::new(Cancel), cx)),
            )
        })
        .child(
            button("ok", ok.clone(), "", false)
                .primary()
                .debug_selector(move || format!("dialog-ok: {ok}"))
                .on_click(|_, window, cx| {
                    window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
                }),
        )
}

/// A dialog's footer whose one action only dismisses it, `label`, where the
/// dialog's body holds its own filled primary action.
pub fn dialog_dismiss_footer(label: &'static str) -> DialogFooter {
    use gpui_kit::component::dialog::Confirm;
    DialogFooter::new().child(
        bordered_in_place(
            button("ok", label, "", false),
            appearance::ui_size(LABEL_INSET),
        )
        .debug_selector(move || format!("dialog-ok: {label}"))
        .on_click(|_, window, cx| {
            window.dispatch_action(Box::new(Confirm { secondary: false }), cx)
        }),
    )
}

/// `control`, which stood filled, in Cancel's bordered secondary style
/// ([`dialog_cancel`]) where its surface leads to another action.
pub fn bordered_in_place(control: Button, inset: Pixels) -> Button {
    control.secondary().border_1().px(inset - px(1.))
}

/// A dialog's Cancel, `id`, reading `label`, on the compact frame.
pub fn dialog_cancel(id: &'static str, label: &'static str) -> Button {
    button(id, label, "", false).secondary().border_1()
}

/// The dialog's own height around a panel's body in `window`: its 1 px edge
/// above and below, the kit's 16 px padding above the title and below the
/// footer and its 16 px gap above the footer (`gpui_kit::component::dialog`),
/// the title's one line, a rem with a line height of one, and the half rem
/// under it, and the footer's compact Button, 28 px at the default interface
/// size (`crate::controls::button_frame`).
pub fn dialog_chrome(window: &Window) -> Pixels {
    const EDGE: Pixels = px(1.);
    const PADDING: Pixels = px(16.);
    EDGE * 2. + PADDING * 3. + window.rem_size() * 1.5 + appearance::ui_size(28.)
}

/// The cue a scrolling list gives the rows beyond its edge, the same for
/// every list the app cues.
pub struct ScrollCue {
    rows: RowColumn,
    /// Whether this frame keeps the gutter, and whether it draws the
    /// scrollbar in it ([`cues`]).
    cued: (bool, bool),
    /// Whether the list overflows, where its owner decided it before layout
    /// ([`ScrollCue::decided`]).
    decided: Option<bool>,
    /// What scrolls the list's focused control into view, whose ring the
    /// fades stop short of.
    reveal: Option<FocusReveal>,
    /// The track takes no fill and no edge ([`ScrollCue::over_rows`]).
    clear_track: bool,
    /// The surface the list is drawn on, which its fades dissolve into
    /// ([`ScrollCue::on`]).
    surface: Surface,
    /// The scrollbar's id [`ScrollCue::list`] names the cue by, which the
    /// test guard counts its frames under ([`settling`]): set as the list is
    /// built, before the frame prepaints it.
    #[cfg(any(test, feature = "test-support"))]
    key: Rc<Cell<Option<&'static str>>>,
    /// Where the cue was made, which the test guard counts the frames of a
    /// cue drawn without [`ScrollCue::list`] or [`ScrollCue::around`] under.
    #[cfg(any(test, feature = "test-support"))]
    site: &'static std::panic::Location<'static>,
}

/// The shortest track a scrollbar's thumb moves along.
pub const SHORTEST_SCROLL_TRACK: Pixels = px(48. + 4. * 2.);

/// How tall an edge fade is at the default interface size.
pub const EDGE_FADE: f32 = 8.;

/// How near an end a list's scroll may stop and still be at it.
pub const AN_END: Pixels = px(0.5);

impl ScrollCue {
    /// The cue for the list `scroll` tracks, which keeps `room` around its
    /// rows for their rings, for the frame being rendered.
    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn new(scroll: &ScrollHandle, room: Pixels) -> Self {
        let rows = RowColumn {
            scroll: scroll.clone(),
            room,
        };
        Self {
            cued: cues(&rows),
            decided: None,
            rows,
            reveal: None,
            clear_track: false,
            surface: Surface::Canvas,
            #[cfg(any(test, feature = "test-support"))]
            key: Default::default(),
            #[cfg(any(test, feature = "test-support"))]
            site: std::panic::Location::caller(),
        }
    }

    /// The cue for a list drawn on `surface` rather than the palette's canvas.
    pub fn on(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    /// The cue for a list whose rows, and the edge that draws its focus
    /// ring, run beneath its track.
    pub fn over_rows(mut self) -> Self {
        self.clear_track = true;
        self
    }

    /// [`Self::new`] for a list whose controls `reveal` scrolls into view:
    /// its fades stop short of the focused control's ring.
    #[cfg_attr(any(test, feature = "test-support"), track_caller)]
    pub fn revealing(reveal: &FocusReveal, room: Pixels) -> Self {
        Self {
            reveal: Some(reveal.clone()),
            ..Self::new(reveal.scroll(), room)
        }
    }

    /// The cue for a list whose owner decides before layout whether it
    /// overflows, from the room its rows have without the gutter.
    pub fn decided(mut self, overflows: bool) -> Self {
        self.decided = Some(overflows);
        self.cued = decided_cues(&self.rows, overflows);
        self
    }

    /// Whether this frame keeps the gutter.
    pub fn kept(&self) -> bool {
        self.cued.0
    }

    /// The gutter a list's rows keep while they overflow.
    pub fn gutter() -> Pixels {
        let ring = appearance::BUTTON_FOCUS_RING;
        Scrollbar::width() + ring.gap + ring.width
    }

    /// The divider an owner draws in `color` beside a cued list.
    pub fn divider(color: impl Into<Hsla>) -> Div {
        div().flex_none().border_t_1().border_color(color)
    }

    /// The height [`ScrollCue::divider`] takes in `window`.
    pub fn divider_height(window: &Window) -> Pixels {
        border_on_device_pixel(px(1.), window)
    }

    /// For the list's `on_children_prepainted`: runs `prepainted`, then draws
    /// once more when this frame's layout cues otherwise than the cue
    /// assumed.
    pub fn observe(
        &self,
        prepainted: impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static,
    ) -> impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static {
        let (rows, cued, decided) = (self.rows.clone(), self.cued, self.decided);
        #[cfg(any(test, feature = "test-support"))]
        let (key, site) = (self.key.clone(), self.site);
        move |bounds, window, cx| {
            prepainted(bounds, window, cx);
            let settled = match decided {
                Some(overflows) => decided_cues(&rows, overflows) == cued,
                None => cues(&rows) == cued,
            };
            #[cfg(any(test, feature = "test-support"))]
            settling::observed(key.get(), site, &rows, settled);
            if !settled {
                window.defer(cx, |window, _| window.refresh());
            }
        }
    }

    /// `list`, with the gutter while it overflows, the scrollbar `id` in it
    /// along a track a thumb moves on, and otherwise the fades at the edges
    /// its rows continue past.
    pub fn list(&self, list: Stateful<Div>, id: &'static str) -> CuedList {
        let trailing = self.trailing();
        self.around(
            clips_children(list.when(trailing > Pixels::ZERO, |list| list.pr(trailing))),
            id,
        )
    }

    /// [`ScrollCue::list`] in a column of its own.
    pub fn wrapped(&self, list: Stateful<Div>, id: &'static str) -> Div {
        div().flex().flex_col().child(self.list(list, id))
    }

    /// The inset a list's rows keep at its right in this frame.
    pub fn trailing(&self) -> Pixels {
        if self.cued.0 {
            self.rows.room + Self::gutter()
        } else {
            Pixels::ZERO
        }
    }

    /// [`ScrollCue::list`] for a list that keeps its own gutter.
    pub fn around<E: IntoElement>(&self, list: E, id: &'static str) -> Cued<E::Element> {
        #[cfg(any(test, feature = "test-support"))]
        self.key.set(Some(id));
        Cued {
            list: list.into_element(),
            rows: self.rows.clone(),
            scrollbar: self.cued.1,
            reveal: self.reveal.clone(),
            clear_track: self.clear_track,
            surface: self.surface,
            id,
            over: Vec::new(),
            prepainted: None,
        }
    }
}

/// A list its cue draws over ([`ScrollCue::list`], [`ScrollCue::around`]).
pub struct Cued<E> {
    list: E,
    rows: RowColumn,
    /// Whether this frame draws the scrollbar ([`cues`]).
    scrollbar: bool,
    /// What scrolls the list's focused control into view, whose ring the
    /// fades stop short of.
    reveal: Option<FocusReveal>,
    /// The track takes no fill and no edge ([`ScrollCue::over_rows`]).
    clear_track: bool,
    /// The surface the list is drawn on ([`ScrollCue::on`]).
    surface: Surface,
    /// The scrollbar's id, which tests find it by.
    id: &'static str,
    /// What [`ParentElement`] adds, drawn over the list after its cue.
    over: Vec<AnyElement>,
    /// What runs once the list and its cue have prepainted
    /// ([`Cued::on_children_prepainted`]).
    prepainted: Option<Box<Prepainted>>,
}

/// What runs as a list's children have prepainted, as a `Div` runs it.
type Prepainted = dyn Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App);

/// The list [`ScrollCue::list`] cues: a `div` that clips its rows.
pub type CuedList = Cued<ClipsChildren<Stateful<Div>>>;

impl<E> Cued<E> {
    /// Runs `listener` with the list's bounds once the list and its cue have
    /// prepainted.
    pub fn on_children_prepainted(
        mut self,
        listener: impl Fn(Vec<Bounds<Pixels>>, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.prepainted = Some(Box::new(listener));
        self
    }

    fn scrollbar(&self) -> impl IntoElement + use<E> {
        let (rows, id) = (self.rows.clone(), self.id);
        let (clear_track, surface) = (self.clear_track, self.surface);
        in_frame(move |_, _, cx| {
            if rows.viewport_bounds().size.height < SHORTEST_SCROLL_TRACK {
                return div().into_any_element();
            }
            probed(
                div().debug_selector(move || id.into()).size_full().child({
                    let bar = Scrollbar::vertical(&rows)
                        .id(id)
                        .mode(ScrollbarMode::Always);
                    if clear_track {
                        let clear = gpui_kit::transparent_black();
                        let thumb = rgb(appearance::labels(cx).over_rows_thumb);
                        let hovered = rgb(appearance::palette(cx).muted);
                        bar.styles(|styles| {
                            styles
                                .track(|track| track.bg(clear).border_color(clear))
                                .thumb(|style| style.bg(thumb))
                                .thumb_hover(|style| style.bg(hovered))
                                .thumb_active(|style| style.bg(hovered))
                        })
                    } else if surface == Surface::Removed {
                        let palette = appearance::palette(cx);
                        let track: Hsla = rgb(surface.color(&palette)).into();
                        let thumb = rgb(appearance::labels(cx).removed_thumb);
                        let hovered = rgb(palette.muted);
                        bar.styles(|styles| {
                            styles
                                .track(|style| style.bg(track))
                                .thumb(|style| style.bg(thumb))
                                .thumb_hover(|style| style.bg(hovered))
                                .thumb_active(|style| style.bg(hovered))
                        })
                    } else {
                        bar
                    }
                }),
                "scrollbar",
            )
            .into_any_element()
        })
        .named(id)
    }
}

impl<E: Styled> Styled for Cued<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.list.style()
    }
}

impl<E: InteractiveElement> InteractiveElement for Cued<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.list.interactivity()
    }
}

impl<E> ParentElement for Cued<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        for mut element in elements {
            debug_assert!(
                absolutely_positioned(&mut element) != Some(false),
                "what a cued list holds besides its rows is drawn over it, absolutely \
                 positioned (`scroll_cue::Cued`)"
            );
            self.over.push(element);
        }
    }
}

fn absolutely_positioned(element: &mut AnyElement) -> Option<bool> {
    if let Some(inner) = element.downcast_mut::<AnyElement>() {
        return absolutely_positioned(inner);
    }
    let style = if let Some(div) = element.downcast_mut::<Div>() {
        div.style()
    } else if let Some(div) = element.downcast_mut::<Stateful<Div>>() {
        div.style()
    } else {
        element.downcast_mut::<gpui::Canvas<()>>()?.style()
    };
    Some(style.position == Some(gpui::Position::Absolute))
}

impl<E: Element + Styled> IntoElement for Cued<E> {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl<E: Element + Styled> Element for Cued<E> {
    type RequestLayoutState = E::RequestLayoutState;
    /// The list's own, what is drawn over it, and the bounds inside its
    /// border that the cue is drawn within.
    type PrepaintState = (E::PrepaintState, Option<AnyElement>, Bounds<Pixels>);

    fn id(&self) -> Option<ElementId> {
        self.list.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.list.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.list.request_layout(id, inspector, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        let list = self
            .list
            .prepaint(id, inspector, bounds, layout, window, cx);
        let rem = window.rem_size();
        let borders = &self.list.style().border_widths;
        let edge = |width: Option<AbsoluteLength>| {
            width.map_or(Pixels::ZERO, |w| {
                border_on_device_pixel(w.to_pixels(rem), window)
            })
        };
        let inside = Bounds::from_corners(
            point(
                bounds.left() + edge(borders.left),
                bounds.top() + edge(borders.top),
            ),
            point(
                bounds.right() - edge(borders.right),
                bounds.bottom() - edge(borders.bottom),
            ),
        );
        let scrollbar = self.scrollbar.then(|| self.scrollbar());
        let mut over = (scrollbar.is_some() || !self.over.is_empty()).then(|| {
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(scrollbar)
                .children(self.over.drain(..))
                .into_any_element()
        });
        if let Some(over) = over.as_mut() {
            window.with_content_mask(Some(ContentMask { bounds: inside }), |window| {
                over.layout_as_root(inside.size.map(AvailableSpace::Definite), window, cx);
                over.prepaint_at(inside.origin, window, cx);
            });
        }
        if let Some(prepainted) = &self.prepainted {
            prepainted(vec![bounds], window, cx);
        }
        (list, over, inside)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        (list, over, inside): &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.list
            .paint(id, inspector, bounds, layout, list, window, cx);
        window.with_content_mask(Some(ContentMask { bounds: *inside }), |window| {
            paint_edge_fades(&self.rows, self.reveal.as_ref(), self.surface, window, cx);
            if let Some(over) = over {
                over.paint(window, cx);
            }
        });
    }

    fn a11y_role(&self) -> Option<Role> {
        self.list.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.list.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        (list, _, _): &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.list.a11y_synthetic_children(list, builder);
    }
}

fn edge_fade(rows: &RowColumn) -> Pixels {
    if rows.viewport_bounds().size.height >= SHORTEST_SCROLL_TRACK {
        return Pixels::ZERO;
    }
    appearance::ui_size(EDGE_FADE).min(rows.scroll.bounds().size.height / 4.)
}

fn paint_edge_fades(
    rows: &RowColumn,
    reveal: Option<&FocusReveal>,
    surface: Surface,
    window: &mut Window,
    cx: &mut App,
) {
    let scroll = &rows.scroll;
    let list = scroll.bounds();
    let fade = edge_fade(rows);
    if fade <= Pixels::ZERO {
        return;
    }
    let ring = reveal
        .and_then(|reveal| reveal.focused_bounds(window, cx))
        .map(|control| control.dilate(appearance::button_ring_room(cx)));
    let (top_fade, bottom_fade) = fade_reach(list, fade, ring);
    let slack = AN_END;
    let scrolled = -scroll.offset().y;
    let palette = appearance::palette(cx);
    let surface: Hsla = rgb(surface.color(&palette)).into();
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
    if scrolled < scroll.max_offset().y - slack && bottom_fade > Pixels::ZERO {
        let bottom = Bounds::new(
            point(list.left(), list.bottom() - bottom_fade),
            size(list.size.width, bottom_fade),
        );
        window.paint_quad(fill(bottom, band(180.)));
    }
}

/// How far the fades `fade` tall reach in from the top and the bottom edge
/// of the list at `list`.
pub fn fade_reach(
    list: Bounds<Pixels>,
    fade: Pixels,
    ring: Option<Bounds<Pixels>>,
) -> (Pixels, Pixels) {
    let Some(ring) = ring else {
        return (fade, fade);
    };
    let top = if ring.bottom() > list.top() && ring.top() < list.top() + fade {
        (ring.top() - list.top()).max(Pixels::ZERO)
    } else {
        fade
    };
    let bottom = if ring.top() < list.bottom() && ring.bottom() > list.bottom() - fade {
        (list.bottom() - ring.bottom()).max(Pixels::ZERO)
    } else {
        fade
    };
    (top, bottom)
}

fn border_on_device_pixel(width: Pixels, window: &Window) -> Pixels {
    if width <= Pixels::ZERO {
        return Pixels::ZERO;
    }
    window.pixel_snap(width).max(px(1. / window.scale_factor()))
}

#[derive(Clone)]
struct RowColumn {
    scroll: ScrollHandle,
    room: Pixels,
}

impl ScrollbarHandle for RowColumn {
    fn viewport_bounds(&self) -> Bounds<Pixels> {
        self.scroll.bounds().dilate(-self.room)
    }

    fn offset(&self) -> Point<Pixels> {
        self.scroll.offset()
    }

    fn set_offset(&self, offset: Point<Pixels>) {
        self.scroll.set_offset(offset);
    }

    fn content_size(&self) -> Size<Pixels> {
        let viewport = self.viewport_bounds().size;
        let reach = self.scroll.max_offset();
        size(viewport.width + reach.x, viewport.height + reach.y)
    }
}

/// Test-only: detects scroll-cue layout oscillation across frames.
#[cfg(any(test, feature = "test-support"))]
pub mod settling {
    use super::RowColumn;
    use std::{cell::RefCell, collections::HashMap, panic::Location};

    /// The frames running a cue may find its layout cued otherwise.
    const FRAMES: usize = 16;

    #[derive(Clone, Copy, PartialEq, Eq, Hash)]
    enum Key {
        Named(&'static str),
        Made(&'static Location<'static>),
    }

    impl std::fmt::Display for Key {
        fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            match self {
                Self::Named(id) => f.write_str(id),
                Self::Made(site) => write!(f, "made at {site}"),
            }
        }
    }

    thread_local! {
        static RUNS: RefCell<HashMap<Key, usize>> = RefCell::default();
    }

    /// Forgets every cue's run, as a test's draw begins.
    pub fn reset() {
        RUNS.with(|runs| runs.borrow_mut().clear());
    }

    pub(super) fn observed(
        key: Option<&'static str>,
        site: &'static Location<'static>,
        rows: &RowColumn,
        settled: bool,
    ) {
        let key = key.map_or(Key::Made(site), Key::Named);
        RUNS.with(|runs| {
            let mut runs = runs.borrow_mut();
            if settled {
                runs.remove(&key);
                return;
            }
            let run = runs.entry(key).or_default();
            *run += 1;
            assert!(
                *run < FRAMES,
                "the scroll cue {key}, its list at {:?}, cued otherwise than its frame \
                 assumed {run} frames running: what overflows follows its gutter",
                rows.scroll.bounds()
            );
        });
    }

    #[test]
    #[should_panic(expected = "frames running: what overflows follows its gutter")]
    fn a_settled_cue_leaves_another_cues_run() {
        use super::{ScrollCue, ScrollHandle, px};
        reset();
        let looping = ScrollCue::new(&ScrollHandle::new(), px(0.));
        let settled = ScrollCue::new(&ScrollHandle::new(), px(0.));
        for _ in 0..FRAMES {
            observed(looping.key.get(), looping.site, &looping.rows, false);
            observed(settled.key.get(), settled.site, &settled.rows, true);
        }
    }
}

fn overflows(scroll: &ScrollHandle) -> bool {
    scroll.max_offset().y > Pixels::ZERO
}

fn cues(rows: &RowColumn) -> (bool, bool) {
    decided_cues(rows, overflows(&rows.scroll))
}

fn decided_cues(rows: &RowColumn, decided: bool) -> (bool, bool) {
    (
        decided,
        decided
            && overflows(&rows.scroll)
            && rows.viewport_bounds().size.height >= SHORTEST_SCROLL_TRACK,
    )
}

/// The surface a cued list is drawn on, which its fades dissolve into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Surface {
    Canvas,
    Panel,
    Removed,
}

impl Surface {
    fn color(self, palette: &appearance::Palette) -> u32 {
        match self {
            Self::Canvas => palette.canvas,
            Self::Panel => palette.panel,
            Self::Removed => palette.removed_background,
        }
    }
}
