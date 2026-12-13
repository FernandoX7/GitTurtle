//! Keyboard and pointer menu infrastructure, overlay room bounds, and
//! focus-preserving dismissal shared across UI crates.

use crate::{appearance, controls::dialog_ghost_room, copy_feedback, text_layout};
use gpui_kit::{
    component::{
        WindowExt as _,
        button::Button,
        menu::{CursorRests, PopupMenu, PopupMenuItem},
    },
    *,
};

gpui_kit::actions!(
    gitturtle,
    [
        NextNavigation,
        PreviousNavigation,
        FirstNavigation,
        LastNavigation,
        ExpandNavigation,
        CollapseNavigation,
        ActivateNavigation,
        ManageNavigation,
        RowActions,
        HoldMenuFocus
    ]
);

/// The kit's key context of an open menu, every menu the app opens: a
/// button's ([`AppDropdown`]), a row's ([`PointerMenu`], [`KeyboardMenu`])
/// and a text field's drawn fallback menu.
pub const MENU_CONTEXT: &str = "PopupMenu";

/// Binds keyboard menu focus-hold and navigation/row-menu actions.
pub fn bind_keys(cx: &mut App) {
    cx.on_action(|_: &HoldMenuFocus, _| {});
    cx.bind_keys([
        KeyBinding::new("tab", HoldMenuFocus, Some(MENU_CONTEXT)),
        KeyBinding::new("shift-tab", HoldMenuFocus, Some(MENU_CONTEXT)),
        KeyBinding::new("down", NextNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("up", PreviousNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("home", FirstNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("end", LastNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("right", ExpandNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("left", CollapseNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("enter", ActivateNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("space", ActivateNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("shift-f10", ManageNavigation, Some("GitTurtleNavigation")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("menu", ManageNavigation, Some("GitTurtleNavigation")),
        KeyBinding::new("shift-f10", RowActions, Some("GitTurtleList")),
        #[cfg(not(target_os = "macos"))]
        KeyBinding::new("menu", RowActions, Some("GitTurtleList")),
    ]);
}

/// Snapshot of host state observed by open menus so they rebuild in place when
/// writes, paused integration, wait reasons, or HEAD change.
#[derive(Clone, PartialEq, Eq)]
pub struct MenuSnapshot {
    pub running: bool,
    pub writing: bool,
    pub paused: bool,
    pub wait: Option<MenuWait>,
    pub head: Option<String>,
}

/// Host state provider for write-following and pause-aware menus.
pub trait MenuHost: 'static {
    fn menu_snapshot(&self) -> MenuSnapshot;
}

type SnapshotReader = std::rc::Rc<dyn Fn(&App) -> Option<MenuSnapshot>>;
type MenuChange = Box<dyn FnMut(&mut PopupMenu, &mut Window, &mut Context<PopupMenu>)>;
type MenuObserver =
    std::rc::Rc<dyn Fn(&mut Window, &mut Context<PopupMenu>, MenuChange) -> Option<Subscription>>;

/// Type-erased watcher connecting an open [`AppDropdown`] or [`PointerMenu`] to
/// a host entity implementing [`MenuHost`].
#[derive(Clone)]
pub struct MenuWatcher {
    entity: std::rc::Rc<dyn std::any::Any>,
    snapshot: SnapshotReader,
    observe: MenuObserver,
}

impl MenuWatcher {
    /// Creates a watcher for `host`.
    pub fn for_host<H: MenuHost>(host: WeakEntity<H>) -> Self {
        let snap_host = host.clone();
        let obs_host = host.clone();
        Self {
            entity: std::rc::Rc::new(host),
            snapshot: std::rc::Rc::new(move |cx| {
                let entity = snap_host.upgrade()?;
                Some(entity.read(cx).menu_snapshot())
            }),
            observe: std::rc::Rc::new(move |window, cx, mut on_change| {
                let entity = obs_host.upgrade()?;
                Some(cx.observe_in(&entity, window, move |menu, _, window, cx| {
                    on_change(menu, window, cx);
                }))
            }),
        }
    }
}

impl<H: MenuHost> From<WeakEntity<H>> for MenuWatcher {
    fn from(host: WeakEntity<H>) -> Self {
        Self::for_host(host)
    }
}

/// The row a menu opens beside: a keyboard's cursor row, within the list's
/// visible part ([`KeyboardMenu::cursor_row`]), or the row a pointer pressed
/// ([`RowAnchor::pointer`]).
#[derive(Clone, Copy, Debug)]
pub struct RowAnchor {
    /// Where the menu's leading edge starts.
    pub x: Pixels,
    pub top: Pixels,
    /// Where the menu's top goes when it opens below the row, on the first
    /// device pixel at or after it ([`RowMenu::origin`]).
    pub below: Pixels,
    /// Where the menu was asked to start below the row, before `below`
    /// rounds it to whole pixels.
    pub asked: Pixels,
    /// Where the menu's trailing edge ends, in place of starting at `x`.
    pub trailing: Option<Pixels>,
}

impl RowAnchor {
    fn moved_from(&self, other: Self) -> bool {
        let apart = |a: Pixels, b: Pixels| (a - b).abs() > px(0.5);
        apart(self.x, other.x) || apart(self.top, other.top) || apart(self.asked, other.asked)
    }

    /// The row painted at `row` that a pointer pressed at `pointer`, on a
    /// display of `scale`.
    pub fn pointer(pointer: Point<Pixels>, row: Bounds<Pixels>, scale: f32) -> Self {
        let y = pointer.y.clamp(row.top(), row.bottom());
        let (_, foot) = gpui_kit::base::point_device_row(y, scale);
        Self {
            x: pointer.x,
            top: row.top(),
            below: gpui_kit::base::device_pixel_at_or_after(foot + MENU_EDGE, scale),
            asked: y,
            trailing: None,
        }
    }

    fn cap(&self, room: Bounds<Pixels>) -> Pixels {
        let below = room.bottom() - self.below;
        let above = self.top - menu_offset() - room.top();
        if below >= appearance::ui_size(MENU_FLOOR) {
            below
        } else {
            below.max(above)
        }
        .max(Pixels::ZERO)
    }

    /// The menu ends at `right`, the list's trailing inset, rather than
    /// starting at the row's leading inset.
    pub fn trailing(self, right: Pixels) -> Self {
        Self {
            trailing: Some(right),
            ..self
        }
    }
}

/// Where a row's menu goes ([`RowMenu`]), read as the menu is prepainted,
/// after its row's list or the row itself has been prepainted in that
/// frame.
#[derive(Clone)]
pub enum RowPlace {
    /// Where the row was as the menu opened.
    Opened(RowAnchor),
    /// A right-click's row, which writes where it lies, from its bounds and
    /// the pointer's place in it, as it is prepainted ([`PointerMenu`]).
    Pointer(std::rc::Rc<std::cell::Cell<RowAnchor>>),
    /// A uniform list's row, where the list lays it out ([`ListRow`]).
    Listed(ListRow),
}

impl RowPlace {
    fn anchor(&self) -> RowAnchor {
        match self {
            Self::Opened(row) => *row,
            Self::Pointer(row) => row.get(),
            Self::Listed(row) => row.anchor(),
        }
    }

    fn drawn(&self) -> bool {
        match self {
            Self::Listed(row) => row.drawn(),
            Self::Opened(_) | Self::Pointer(_) => true,
        }
    }
}

impl From<RowAnchor> for RowPlace {
    fn from(row: RowAnchor) -> Self {
        Self::Opened(row)
    }
}

impl From<ListRow> for RowPlace {
    fn from(row: ListRow) -> Self {
        Self::Listed(row)
    }
}

/// The `row`th row of a uniform list of `height` tall rows, its keyboard
/// menu starting `inset` from the list's leading edge, placed as
/// [`KeyboardMenu::cursor_row`] places it from the list's bounds and scroll
/// in the frame being drawn.
#[derive(Clone)]
pub struct ListRow {
    scroll: UniformListScrollHandle,
    row: std::rc::Rc<std::cell::Cell<usize>>,
    height: Pixels,
    inset: Pixels,
    trailing: Option<Pixels>,
    frame: Pixels,
}

impl ListRow {
    pub fn new(
        scroll: &UniformListScrollHandle,
        row: usize,
        height: Pixels,
        inset: Pixels,
    ) -> Self {
        Self {
            scroll: scroll.clone(),
            row: std::rc::Rc::new(std::cell::Cell::new(row)),
            height,
            inset,
            trailing: None,
            frame: Pixels::ZERO,
        }
    }

    /// The list lies inside an edge `edge` wide drawn around it.
    pub fn framed(self, edge: Pixels) -> Self {
        Self {
            frame: edge,
            ..self
        }
    }

    /// The menu ends at `right` ([`RowAnchor::trailing`]).
    pub fn trailing(self, right: Pixels) -> Self {
        Self {
            trailing: Some(right),
            ..self
        }
    }

    /// The row's place in its list, which its owner moves as rows come or go
    /// before it.
    pub fn place(&self) -> std::rc::Rc<std::cell::Cell<usize>> {
        self.row.clone()
    }

    fn anchor(&self) -> RowAnchor {
        let anchor =
            KeyboardMenu::cursor_row(&self.scroll, self.row.get(), self.height, self.inset);
        match self.trailing {
            Some(right) => anchor.trailing(right),
            None => anchor,
        }
    }

    fn drawn(&self) -> bool {
        let state = self.scroll.0.borrow();
        let bounds = state.base_handle.bounds();
        let top = bounds.top() + state.base_handle.offset().y + self.height * self.row.get() as f32;
        top < bounds.bottom() && top + self.height > bounds.top()
    }

    fn reveal(&self) {
        let state = self.scroll.0.borrow();
        let bounds = state.base_handle.bounds();
        let offset = state.base_handle.offset();
        let top = bounds.top() + offset.y + self.height * self.row.get() as f32;
        if top >= bounds.top() - self.frame && top + self.height <= bounds.bottom() + self.frame {
            return;
        }
        let shift = if top < bounds.top() {
            bounds.top() - top
        } else {
            (bounds.bottom() - top - self.height).max(bounds.top() - top)
        };
        state
            .base_handle
            .set_offset(point(offset.x, offset.y + shift));
    }
}

/// A row's menu opened from the keyboard beside the row it acts on, with
/// Shift-F10 or the Menu key.
pub struct KeyboardMenu {
    menu: Entity<PopupMenu>,
    held: WeakFocusHandle,
    row: RowPlace,
    viewport: Size<Pixels>,
    room: Bounds<Pixels>,
    opened: RowAnchor,
    focus: FocusHandle,
    cap: Pixels,
    paused: Option<std::rc::Rc<dyn std::any::Any>>,
    _subscriptions: [Subscription; 2],
    _follows: Option<Subscription>,
}

type BuildFrom<H> = dyn Fn(PopupMenu, &H, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;

impl KeyboardMenu {
    /// Builds the row's menu once with `build`, focuses it, and calls
    /// `dismissed` once it closes.
    pub fn open<H: 'static>(
        row: impl Into<RowPlace>,
        focus: FocusHandle,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
        dismissed: fn(&mut H, &mut Window, &mut Context<H>),
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        Self::built(row.into(), focus, build, dismissed, window, cx)
    }

    /// [`Self::open`] for a menu that closes through `dismissed` as soon as
    /// `holds` finds that no row holds what it acts on.
    pub fn open_while<H: 'static>(
        row: impl Into<RowPlace>,
        focus: FocusHandle,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
        holds: impl Fn(&H) -> bool + 'static,
        dismissed: fn(&mut H, &mut Window, &mut Context<H>),
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        let mut this = Self::built(row.into(), focus, build, dismissed, window, cx);
        let mut gone = false;
        this.watch(window, cx, move |app, menu, _, cx| {
            if !gone && !holds(app) {
                gone = true;
                menu.update(cx, |_, cx| cx.emit(DismissEvent));
            }
        });
        this
    }

    /// [`Self::open`] for a menu whose items read the host's state and rebuild
    /// in place when writes, paused integration, or HEAD change.
    #[expect(clippy::too_many_arguments)]
    pub fn following<H: MenuHost>(
        row: impl Into<RowPlace>,
        focus: FocusHandle,
        build: impl Fn(PopupMenu, &H, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
        holds: impl Fn(&H) -> bool + 'static,
        commit: Option<MenuCommit>,
        dismissed: fn(&mut H, &mut Window, &mut Context<H>),
        app: &H,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        let build: std::rc::Rc<BuildFrom<H>> = std::rc::Rc::new(build);
        let first = build.clone();
        let mut this = Self::built(
            row.into(),
            focus,
            move |menu, window, cx| first(menu, app, window, cx),
            dismissed,
            window,
            cx,
        );
        let mut inputs = MenuInputs::of_snapshot(app.menu_snapshot(), commit.as_ref());
        let mut gone = false;
        let (focus, cap) = (this.focus.clone(), this.cap);
        this.watch(window, cx, move |app, menu, window, cx| {
            if gone {
                return;
            }
            if !holds(app) {
                gone = true;
                menu.update(cx, |_, cx| cx.emit(DismissEvent));
                return;
            }
            let now = MenuInputs::of_snapshot(app.menu_snapshot(), commit.as_ref());
            if now != inputs {
                inputs = now;
                let app = &*app;
                Self::build_again(
                    menu,
                    focus.clone(),
                    cap,
                    |menu, window, cx| build(menu, app, window, cx),
                    window,
                    cx,
                );
            }
        });
        this
    }

    /// Keeps the menu in step with the host's state by calling `follow`
    /// whenever writes/pauses or `wait` changes.
    pub fn followed_by<H: MenuHost>(
        mut self,
        follow: fn(&mut H, &mut Window, &mut Context<H>),
        wait: fn(&H) -> Option<&'static str>,
        app: &H,
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        let mut inputs = (
            MenuInputs::of_snapshot(app.menu_snapshot(), None),
            wait(app),
        );
        self.watch(window, cx, move |app, _, window, cx| {
            let now = (
                MenuInputs::of_snapshot(app.menu_snapshot(), None),
                wait(app),
            );
            if now != inputs {
                inputs = now;
                follow(app, window, cx);
            }
        });
        self
    }

    fn watch<H: 'static>(
        &mut self,
        window: &mut Window,
        cx: &mut Context<H>,
        mut changed: impl FnMut(&mut H, &Entity<PopupMenu>, &mut Window, &mut Context<H>) + 'static,
    ) {
        let (menu, owner) = (self.menu.downgrade(), cx.entity());
        self._follows = Some(cx.observe_in(&owner, window, move |app, _, window, cx| {
            if let Some(menu) = menu.upgrade() {
                changed(app, &menu, window, cx);
            }
        }));
    }

    fn built<H: 'static>(
        row: RowPlace,
        focus: FocusHandle,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
        dismissed: fn(&mut H, &mut Window, &mut Context<H>),
        window: &mut Window,
        cx: &mut Context<H>,
    ) -> Self {
        if let RowPlace::Listed(listed) = &row {
            listed.reveal();
        }
        let room = menu_bounds(window);
        let opened = row.anchor();
        let cap = opened.cap(room);
        let menu = PopupMenu::build(window, cx, |menu, window, cx| {
            closes_as_its_tab_changes(window, cx);
            let menu = build(menu, window, cx);
            Self::finish(menu, focus.clone(), cap, window, cx)
        });
        announces_resting(&menu, window, cx);
        let dismiss = cx.subscribe_in(
            &menu,
            window,
            move |this, _, _: &DismissEvent, window, cx| dismissed(this, window, cx),
        );
        let handle = menu.focus_handle(cx);
        let blur = cx.on_focus_out(&handle, window, move |this, _, window, cx| {
            dismissed(this, window, cx);
        });
        window.focus(&handle, cx);
        Self {
            menu,
            held: handle.downgrade(),
            row,
            viewport: window.viewport_size(),
            room,
            opened,
            focus,
            cap,
            paused: None,
            _subscriptions: [dismiss, blur],
            _follows: None,
        }
    }

    fn finish(
        menu: PopupMenu,
        focus: FocusHandle,
        cap: Pixels,
        window: &mut Window,
        cx: &mut Context<PopupMenu>,
    ) -> PopupMenu {
        open_menu(
            menu.action_context(focus),
            true,
            None,
            Some(cap),
            window,
            cx,
        )
    }

    /// Builds the menu again in place with `build`, preserving its cursor.
    pub fn rebuild(
        &self,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) {
        Self::build_again(&self.menu, self.focus.clone(), self.cap, build, window, cx);
    }

    fn build_again(
        menu: &Entity<PopupMenu>,
        focus: FocusHandle,
        cap: Pixels,
        build: impl FnOnce(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu,
        window: &mut Window,
        cx: &mut App,
    ) {
        let handle = menu.focus_handle(cx);
        if handle.contains_focused(window, cx) && !handle.is_focused(window) {
            window.focus(&handle, cx);
        }
        menu.update(cx, |menu, cx| {
            menu.rebuild(window, cx, move |menu, window, cx| {
                let menu = build(menu, window, cx);
                Self::finish(menu, focus, cap, window, cx)
            })
        });
    }

    /// The list or tree the menu returns focus to as it closes, its action
    /// context, while the menu holds focus.
    pub fn returns_focus_to(&self, window: &Window, cx: &App) -> Option<&FocusHandle> {
        self.held
            .upgrade()
            .is_some_and(|held| held.contains_focused(window, cx))
            .then_some(&self.focus)
    }

    /// The open menu, for tests that watch it built again.
    #[cfg(any(test, feature = "test-support"))]
    pub fn menu(&self) -> &Entity<PopupMenu> {
        &self.menu
    }

    /// Reports refusal through `refuse` when Enter is pressed while a paused
    /// integration blocks every item.
    pub fn refuses_while_paused<H: MenuHost>(
        mut self,
        refuse: fn(&mut H, &mut Window, &mut Context<H>),
    ) -> Self {
        self.paused = Some(std::rc::Rc::new(refuse));
        self
    }

    /// The `row`th row of a uniform list of `height` tall rows, its menu
    /// starting `inset` from the list's leading edge.
    pub fn cursor_row(
        scroll: &UniformListScrollHandle,
        row: usize,
        height: Pixels,
        inset: Pixels,
    ) -> RowAnchor {
        let state = scroll.0.borrow();
        let bounds = state.base_handle.bounds();
        let top = bounds.top() + state.base_handle.offset().y + height * row as f32;
        let visible = |y: Pixels| y.clamp(bounds.top(), bounds.bottom());
        RowAnchor {
            x: bounds.left() + inset,
            top: visible(top),
            below: visible(top + height) + menu_offset(),
            asked: visible(top + height) + menu_offset(),
            trailing: None,
        }
    }

    /// Whether focus is in the menu.
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.menu.focus_handle(cx).contains_focused(window, cx)
    }

    /// Updates which row index this menu acts on.
    pub fn follow_row(&mut self, row: usize) {
        if let RowPlace::Listed(listed) = &self.row {
            listed.row.set(row);
        }
    }

    /// Renders the menu over a window-wide overlay `id` that dismisses on outside
    /// mouse down via `dismiss`.
    pub fn render<H: MenuHost>(
        &self,
        id: &'static str,
        dismiss: fn(&mut H, &mut Window, &mut Context<H>),
        cx: &mut Context<H>,
    ) -> AnyElement {
        let owner = cx.entity().downgrade();
        let close: CloseMenu = std::rc::Rc::new(move |window, cx| {
            let owner = owner.clone();
            window.defer(cx, move |window, cx| {
                let _ = owner.update(cx, |this, cx| dismiss(this, window, cx));
            });
        });
        let mut menu = div().on_any_mouse_down(|_, _, cx| cx.stop_propagation());
        if let Some(refuse) = &self.paused
            && let Some(&refuse) = refuse.downcast_ref::<fn(&mut H, &mut Window, &mut Context<H>)>()
        {
            let menu_handle = self.menu.focus_handle(cx);
            menu = menu.capture_action(cx.listener(
                move |this: &mut H, _: &gpui_kit::component::dialog::Confirm, window, cx| {
                    if this.menu_snapshot().paused && menu_handle.is_focused(window) {
                        cx.stop_propagation();
                        refuse(this, window, cx);
                    }
                },
            ));
        }
        deferred(
            anchored().position(Point::default()).child(
                div()
                    .id(id)
                    .debug_selector(move || id.into())
                    .occlude()
                    .w(self.viewport.width)
                    .h(self.viewport.height)
                    .on_any_mouse_down(cx.listener(move |this, _, window, cx| {
                        dismiss(this, window, cx);
                    }))
                    .child(RowMenu {
                        row: self.row.clone(),
                        opened: self.opened,
                        close,
                        room: self.room,
                        menu: menu.child(self.menu.clone()).into_any_element(),
                    }),
            ),
        )
        .with_priority(gpui_kit::base::POPUP_PRIORITY)
        .into_any_element()
    }
}

struct RowMenu {
    row: RowPlace,
    opened: RowAnchor,
    room: Bounds<Pixels>,
    menu: AnyElement,
    close: CloseMenu,
}

type CloseMenu = std::rc::Rc<dyn Fn(&mut Window, &mut App)>;

/// Whether a row's menu, opened beside its row at `opened`, leaves it now
/// that the row lies at `now`, drawn or not, its fill `size` tall in `room`.
pub fn leaves_its_row(
    opened: RowAnchor,
    (now, drawn): (RowAnchor, bool),
    size: Size<Pixels>,
    room: Bounds<Pixels>,
) -> bool {
    let fits = now.below + size.height <= room.bottom()
        || now.top - menu_offset() - size.height >= room.top();
    !drawn || (now.moved_from(opened) && !fits)
}

impl RowMenu {
    fn origin(&self, row: RowAnchor, size: Size<Pixels>, scale: f32) -> Point<Pixels> {
        use gpui_kit::base::{device_pixel_at_or_after, device_pixel_at_or_before};
        let room = self.room;
        let y = if row.below + size.height <= room.bottom() {
            device_pixel_at_or_after(row.below, scale)
        } else {
            (device_pixel_at_or_before(row.top - menu_offset(), scale) - size.height)
                .max(room.top())
        };
        let x = row.trailing.map_or(row.x, |right| right - size.width);
        let x = x.min(room.right() - size.width).max(room.left());
        point(x, y)
    }
}

impl IntoElement for RowMenu {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for RowMenu {
    type RequestLayoutState = LayoutId;
    type PrepaintState = Option<Option<gpui_kit::ContentMask<Pixels>>>;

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
    ) -> (LayoutId, LayoutId) {
        let menu = self.menu.request_layout(window, cx);
        let style = Style {
            position: Position::Absolute,
            display: Display::Flex,
            ..Style::default()
        };
        (window.request_layout(style, [menu], cx), menu)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        menu: &mut LayoutId,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Option<gpui_kit::ContentMask<Pixels>>> {
        let laid = window.layout_bounds(*menu);
        let row = self.row.anchor();
        if leaves_its_row(self.opened, (row, self.row.drawn()), laid.size, self.room) {
            (self.close)(window, cx);
            return None;
        }
        let origin = self.origin(row, laid.size, window.scale_factor());
        let inherited = window.element_offset();
        let room = self.room;
        let unrounded = |value: Pixels, on_device_pixel: bool| {
            if on_device_pixel {
                value - window.pixel_snap(value)
            } else {
                px(0.)
            }
        };
        let unrounded = point(
            unrounded(
                inherited.x,
                origin.x <= room.left()
                    || origin.x + laid.size.width >= room.right() - SIDE_TOLERANCE,
            ),
            unrounded(inherited.y, true),
        );
        let mask = gpui_kit::component::ClearOfOpener::mask(
            Bounds::new(origin, laid.size),
            gpui_kit::component::Opener::At {
                y: row.top,
                gap: menu_offset(),
            },
            window.viewport_size(),
        );
        window.with_content_mask(mask, |window| {
            window.with_element_offset(origin - laid.origin - unrounded, |window| {
                self.menu.prepaint(window, cx)
            })
        });
        Some(mask)
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut LayoutId,
        shown: &mut Option<Option<gpui_kit::ContentMask<Pixels>>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Some(mask) = shown {
            window.with_content_mask(*mask, |window| self.menu.paint(window, cx));
        }
    }
}

/// How far a menu's drawn edge stays from the window's sides and top and
/// above the status bar's top edge.
pub const MENU_MARGIN: Pixels = gpui_kit::component::POPUP_WINDOW_MARGIN;
/// The band outside a menu's fill where the kit draws its edge.
pub const MENU_EDGE: Pixels = gpui_kit::component::POPOVER_EDGE_WIDTH;
const SIDE_TOLERANCE: Pixels = px(0.01);

/// How far a row's menu's fill stands from the row it lies beside.
pub fn menu_offset() -> Pixels {
    appearance::popup_gap() + MENU_EDGE
}

/// The least height a menu's items take, at the default interface size,
/// where its top lies too near the status bar for more: about four rows.
pub const MENU_FLOOR: f32 = 120.;

/// Where a row's menu's fill may lie in `window`.
pub fn menu_bounds(window: &Window) -> Bounds<Pixels> {
    use gpui_kit::base::{device_pixel_at_or_after, device_pixel_at_or_before};
    let inset = window.client_inset().unwrap_or_default();
    let viewport = window.viewport_size();
    let edge = MENU_MARGIN + MENU_EDGE;
    let scale = window.scale_factor();
    Bounds::from_corners(
        point(
            device_pixel_at_or_after(inset + edge, scale),
            device_pixel_at_or_after(inset + edge, scale),
        ),
        point(
            device_pixel_at_or_before(viewport.width - inset - edge, scale),
            device_pixel_at_or_before(text_layout::status_bar_top(window) - edge, scale),
        ),
    )
}

/// The tallest a menu's items may be when its top edge is at `top`.
pub fn menu_room(top: Pixels, window: &Window) -> Pixels {
    (menu_foot(window) - top).max(appearance::ui_size(MENU_FLOOR))
}

/// Where a Button's dropdown opens and how tall its items may be there, so
/// that it never covers its Button, which a second click must reach.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DropdownRoom {
    pub above: bool,
    pub room: Pixels,
}

impl DropdownRoom {
    pub fn of(trigger: Bounds<Pixels>, window: &Window, cx: &App) -> Self {
        let gap = gpui_kit::component::popup_offset(window, cx);
        let floor = appearance::ui_size(MENU_FLOOR);
        let below = menu_foot(window) - trigger.bottom() - gap;
        let above = trigger.top() - gap - menu_bounds(window).top();
        if below >= floor || below >= above {
            Self {
                above: false,
                room: below.max(px(0.)),
            }
        } else {
            Self {
                above: true,
                room: above,
            }
        }
    }
}

/// The lowest a popup's fill reaches in `window`.
pub fn menu_foot(window: &Window) -> Pixels {
    text_layout::status_bar_top(window) - MENU_MARGIN - gpui_kit::component::POPOVER_EDGE_WIDTH
}

/// Keeps the kit's overlays above [`menu_foot`] and padded by
/// [`dialog_ghost_room`].
pub fn set_overlay_room(cx: &mut App) {
    gpui_kit::base::set_popup_bottom_inset(cx, |window| {
        window.viewport_size().height - menu_foot(window)
    });
    gpui_kit::component::dialog::set_dialog_side_room(cx, dialog_ghost_room);
}

/// `menu` as every menu in the app opens.
pub fn open_menu(
    menu: PopupMenu,
    keyboard: bool,
    top: Option<Pixels>,
    max: Option<Pixels>,
    window: &Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let room = top.map(|top| menu_room(top, window));
    open_menu_in(menu, keyboard, room, max, cx)
}

fn open_menu_in(
    mut menu: PopupMenu,
    keyboard: bool,
    room: Option<Pixels>,
    max: Option<Pixels>,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    if keyboard {
        menu.select_first_item(cx);
    }
    if let Some(cap) = match (room, max) {
        (Some(room), Some(max)) => Some(room.min(max)),
        (room, max) => room.or(max),
    } {
        menu = menu.max_h(cap).scrollable(true);
    }
    menu
}

/// A menu item unavailable for the condition it depends on, `detail`.
pub fn detailed_item(label: impl Into<SharedString>, detail: &'static str) -> PopupMenuItem {
    let label = label.into();
    let name = format!("{label}, {}", detail.to_lowercase()).into();
    detail_row(label, detail.into(), name, Detail::Shown)
}

#[derive(Clone, Copy)]
enum Detail {
    Shown,
    InRoom,
}

/// The least room a row's end gives a waiting item's reason before it is left
/// out.
pub fn wait_floor(reason: &str, window: &Window) -> Pixels {
    let word = reason.split_whitespace().next().unwrap_or(reason);
    let word = word.trim_end_matches('…');
    let size = gpui::rems(0.875).to_pixels(window.rem_size());
    text_layout::line_widths(&[(&format!("{word}…"), size)], window)
}

const WAIT_STRUT: f32 = 10_000.;

fn detail_row(
    label: SharedString,
    detail: SharedString,
    name: SharedString,
    drawn: Detail,
) -> PopupMenuItem {
    let command = label.clone();
    PopupMenuItem::element(move |window, cx| {
        let color = gpui_kit::component::Theme::global(cx).muted_foreground;
        let (command, condition) = (label.clone(), detail.clone());
        let selector = match drawn {
            Detail::Shown => format!("menu-detail: {condition} · {:?}", gpui::Rgba::from(color)),
            Detail::InRoom => format!(
                "menu-reason: {command} · {condition} · {:?}",
                gpui::Rgba::from(color)
            ),
        };
        let floor = matches!(drawn, Detail::InRoom).then(|| wait_floor(&condition, window));
        let text = div()
            .text_color(color)
            .debug_selector(move || selector)
            .child(condition);
        let row = div().flex().flex_1().min_w_0().items_center().child(
            div()
                .min_w_0()
                .truncate()
                .debug_selector({
                    let command = command.clone();
                    move || format!("menu-command: {command}")
                })
                .child(command),
        );
        match drawn {
            Detail::Shown => row.justify_between().gap_3().child(text.flex_shrink_0()),
            Detail::InRoom => row.child(
                div().flex_1().min_w_0().self_stretch().relative().child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left_0()
                        .right_0()
                        .pl_3()
                        .overflow_hidden()
                        .flex()
                        .flex_wrap()
                        .items_start()
                        .justify_end()
                        .child(div().w_0().h(px(WAIT_STRUT)))
                        .child(
                            text.h_full()
                                .flex()
                                .items_center()
                                .min_w(floor.unwrap_or_default())
                                .max_w_full()
                                .truncate(),
                        ),
                ),
            ),
        }
    })
    .named(command)
    .accessibility_label(name)
    .disabled(true)
    .reason_stated(true)
}

/// Says once, politely, why the item the keyboard's cursor was on waits.
pub fn announces_resting(menu: &Entity<PopupMenu>, window: &mut Window, cx: &mut App) {
    window
        .subscribe(menu, cx, |_, rest: &CursorRests, window, cx| {
            if rest.label != rest.name {
                copy_feedback::announce(window, cx, rest.label.clone());
            }
        })
        .detach();
}

/// Why the items a write refuses wait, in every menu that refuses items while
/// a write runs or its reload has yet to land.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuWait(pub &'static str);

impl MenuWait {
    pub fn named(label: &'static str) -> Self {
        Self(label)
    }

    pub fn spoken(self) -> String {
        let label = self.0.trim_end_matches('…').trim_end();
        let label = label.strip_prefix("Finishing ").unwrap_or(label);
        let mut chars = label.chars();
        let cause: String = match (chars.next(), chars.clone().next()) {
            (Some(first), Some(second)) if !second.is_uppercase() => {
                first.to_lowercase().chain(chars).collect()
            }
            _ => label.to_owned(),
        };
        format!("available when {cause} finishes")
    }
}

/// `label`'s menu item, unavailable while `refused` or while `wait` holds a
/// write's reason.
pub fn waiting_item(
    label: impl Into<SharedString>,
    refused: bool,
    wait: Option<MenuWait>,
) -> PopupMenuItem {
    let label = label.into();
    match wait.filter(|_| !refused) {
        Some(wait) => {
            let name: SharedString = format!("{label}, {}", wait.spoken()).into();
            #[cfg(any(test, feature = "test-support"))]
            waiting_names::record(&label, &name);
            detail_row(label, wait.0.into(), name, Detail::InRoom)
        }
        None => PopupMenuItem::new(label).disabled(refused),
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod waiting_names {
    use std::{cell::RefCell, collections::HashMap};

    thread_local! {
        static NAMES: RefCell<HashMap<String, String>> = RefCell::default();
    }

    pub(super) fn record(label: &str, name: &str) {
        NAMES.with(|names| names.borrow_mut().insert(label.to_owned(), name.to_owned()));
    }

    pub fn of(label: &str) -> Option<String> {
        NAMES.with(|names| names.borrow().get(label).cloned())
    }
}

type BuildMenu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;
type OpenChange = dyn Fn(&bool, &mut Window, &mut App);
type RefusalReader = std::rc::Rc<dyn Fn(&MenuWatcher, &App) -> Option<MenuReasons>>;
type WaitReader = std::rc::Rc<dyn Fn(&MenuWatcher, &App) -> Option<&'static str>>;

/// A Button and the menu it opens below or above itself.
#[derive(IntoElement)]
pub struct AppDropdown {
    trigger: Button,
    max: Option<Pixels>,
    build: std::rc::Rc<BuildMenu>,
    on_open_change: Option<std::rc::Rc<OpenChange>>,
    writes: Option<MenuWatcher>,
    commit: Option<MenuCommit>,
    tip: bool,
    refusal: Option<RefusalReader>,
}

/// The reasons a refusal reads, one for each group of the menu's items.
pub type MenuReasons = [Option<&'static str>; 4];

#[derive(Clone, PartialEq, Eq)]
struct MenuInputs {
    running: bool,
    writing: bool,
    paused: bool,
    wait: Option<MenuWait>,
    head: Option<bool>,
    tip: Option<Option<String>>,
    refusal: Option<MenuReasons>,
}

/// The commit a commit's menu acts on, read as its object ID.
pub type MenuCommit = std::sync::Arc<dyn AsRef<str>>;

impl MenuInputs {
    fn of_snapshot(snapshot: MenuSnapshot, commit: Option<&MenuCommit>) -> Self {
        Self {
            running: snapshot.running,
            writing: snapshot.writing,
            paused: snapshot.paused,
            wait: snapshot.wait,
            head: commit.map(|commit| snapshot.head.as_deref() == Some((**commit).as_ref())),
            tip: None,
            refusal: None,
        }
    }

    fn read_from(
        watcher: &MenuWatcher,
        commit: Option<&MenuCommit>,
        tip: bool,
        refusal: Option<&RefusalReader>,
        cx: &App,
    ) -> Option<Self> {
        let snapshot = (watcher.snapshot)(cx)?;
        let tip_head = tip.then(|| snapshot.head.clone());
        let mut inputs = Self::of_snapshot(snapshot, commit);
        inputs.tip = tip_head;
        inputs.refusal = refusal.and_then(|read| read(watcher, cx));
        Some(inputs)
    }

    fn starts_a_write(&self, before: &Self) -> bool {
        (self.running && !before.running) || (self.writing && !before.writing)
    }
}

impl AppDropdown {
    /// Builds the open menu again, in place, when a write or pause changes.
    pub fn follows_writes(mut self, host: impl Into<MenuWatcher>) -> Self {
        self.writes = Some(host.into());
        self
    }

    /// The menu is `commit`'s, which adds Amend and Undo while the commit is
    /// HEAD.
    pub fn follows_head_of(mut self, commit: MenuCommit) -> Self {
        self.commit = Some(commit);
        self
    }

    /// The menu acts on HEAD itself.
    pub fn follows_head(mut self) -> Self {
        self.tip = true;
        self
    }

    /// The menu's builder also refuses items for a state of the host's own.
    pub fn follows_refusal<H: 'static>(mut self, refusal: fn(&H) -> MenuReasons) -> Self {
        self.refusal = Some(std::rc::Rc::new(move |watcher, cx| {
            let weak = watcher.entity.downcast_ref::<WeakEntity<H>>()?;
            let entity = weak.upgrade()?;
            Some(refusal(entity.read(cx)))
        }));
        self
    }

    /// Calls `callback` with the menu's new open state when it opens or closes.
    pub fn on_open_change(
        mut self,
        callback: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_open_change = Some(std::rc::Rc::new(callback));
        self
    }
}

/// A Button's dropdown menu as the app's menus open ([`open_menu`]).
pub trait AppMenu {
    fn app_menu(
        self,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AppDropdown;

    fn app_menu_within(
        self,
        max: Pixels,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AppDropdown;
}

impl AppMenu for Button {
    fn app_menu(
        self,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AppDropdown {
        AppDropdown {
            trigger: self,
            max: None,
            build: std::rc::Rc::new(build),
            on_open_change: None,
            writes: None,
            commit: None,
            tip: false,
            refusal: None,
        }
    }

    fn app_menu_within(
        self,
        max: Pixels,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> AppDropdown {
        AppDropdown {
            max: Some(max),
            ..self.app_menu(build)
        }
    }
}

impl RenderOnce for AppDropdown {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        use gpui_kit::{base::ElementExt as _, component::menu::DropdownMenu as _};
        let key = format!(
            "app-menu-anchor:{:?}",
            self.trigger.interactivity().element_id
        );
        let anchor = window
            .use_keyed_state(SharedString::from(key), cx, |_, _| {
                std::rc::Rc::new(std::cell::Cell::new(None::<Bounds<Pixels>>))
            })
            .read(cx)
            .clone();
        let painted = anchor.clone();
        let (build, max, on_open_change) = (self.build, self.max, self.on_open_change);
        let (writes, commit, tip, refusal) = (self.writes, self.commit, self.tip, self.refusal);
        let corner = match anchor
            .get()
            .map(|trigger| DropdownRoom::of(trigger, window, cx))
        {
            Some(DropdownRoom { above: true, .. }) => gpui::Anchor::BottomLeft,
            _ => gpui::Anchor::TopLeft,
        };
        let bounds = anchor;
        let open = std::rc::Rc::new(
            move |menu: PopupMenu,
                  keyboard: bool,
                  window: &mut Window,
                  cx: &mut Context<PopupMenu>| {
                let menu = build(menu, window, cx);
                let room = bounds
                    .get()
                    .map(|trigger| DropdownRoom::of(trigger, window, cx).room);
                open_menu_in(menu, keyboard, room, max, cx)
            },
        );
        let dropdown = self
            .trigger
            .on_prepaint(move |bounds, _, _| painted.set(Some(bounds)))
            .dropdown_menu_with_anchor(corner, move |menu, window, cx| {
                closes_as_its_window_changes(window, cx);
                let keyboard = window.last_input_was_keyboard();
                let menu = open(menu, keyboard, window, cx);
                announces_resting(&cx.entity(), window, cx);
                if let Some(watcher) = writes.as_ref()
                    && let Some(mut inputs) =
                        MenuInputs::read_from(watcher, commit.as_ref(), tip, refusal.as_ref(), cx)
                {
                    let watcher_read = watcher.clone();
                    let commit = commit.clone();
                    let refusal = refusal.clone();
                    let open = open.clone();
                    if let Some(subscription) = (watcher.observe)(
                        window,
                        cx,
                        Box::new(move |menu, window, cx| {
                            if let Some(now) = MenuInputs::read_from(
                                &watcher_read,
                                commit.as_ref(),
                                tip,
                                refusal.as_ref(),
                                cx,
                            ) && now != inputs
                            {
                                inputs = now;
                                menu.rebuild(window, cx, |menu, window, cx| {
                                    open(menu, keyboard, window, cx)
                                });
                            }
                        }),
                    ) {
                        subscription.detach();
                    }
                }
                menu
            });
        match on_open_change {
            Some(callback) => dropdown
                .on_open_change(move |open, window, cx| callback(open, window, cx))
                .into_any_element(),
            None => dropdown.into_any_element(),
        }
    }
}

fn closes_as_its_window_changes(window: &mut Window, cx: &mut Context<PopupMenu>) {
    let viewport = window.viewport_size();
    cx.observe_window_bounds(window, move |_, window, cx| {
        if window.viewport_size() != viewport {
            cx.emit(gpui::DismissEvent);
        }
    })
    .detach();
    closes_as_its_tab_changes(window, cx);
}

/// Closes the menu `cx` builds as the repository tab its window shows changes
/// or closes.
pub fn closes_as_its_tab_changes(window: &mut Window, cx: &mut Context<PopupMenu>) {
    let shown = ShownTabs::of(window, cx);
    cx.observe_global_in::<ShownTabs>(window, move |_, window, cx| {
        if ShownTabs::of(window, cx) != shown {
            #[cfg(any(test, feature = "test-support"))]
            TAB_DISMISSALS.with(|closed| closed.set(closed.get() + 1));
            cx.emit(gpui::DismissEvent);
        }
    })
    .detach();
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static TAB_DISMISSALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "test-support"))]
pub fn tab_dismissals() -> usize {
    TAB_DISMISSALS.with(std::cell::Cell::get)
}

#[derive(Default)]
struct ShownTabs(std::collections::HashMap<gpui::WindowId, u64>);

impl gpui::Global for ShownTabs {}

impl ShownTabs {
    fn of(window: &Window, cx: &App) -> u64 {
        cx.try_global::<Self>()
            .and_then(|shown| shown.0.get(&window.window_handle().window_id()))
            .copied()
            .unwrap_or_default()
    }
}

/// Closes every menu open in `window` when the shown tab changes.
pub fn close_tab_menus(window: &Window, cx: &mut App) {
    let id = window.window_handle().window_id();
    *cx.default_global::<ShownTabs>().0.entry(id).or_default() += 1;
}

/// Dismisses open tab-scoped menus and restores focus behind any open
/// right-click menu.
pub fn dismiss_menus_for_overlay(window: &mut Window, cx: &mut App) {
    if let Some(Some(previous)) = pointer_menu_return(window, cx) {
        window.focus(&previous, cx);
    }
    close_tab_menus(window, cx);
}

/// Whether keyboard focus is in an open menu.
pub fn focus_in_menu(window: &Window) -> bool {
    window
        .context_stack()
        .iter()
        .any(|context| context.contains(MENU_CONTEXT))
}

/// An element's right-click menu as the app's menus open ([`open_menu`]).
pub trait AppContextMenu:
    InteractiveElement + ParentElement + IntoElement + Sized + 'static
{
    #[track_caller]
    fn app_context_menu(
        mut self,
        build: impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + 'static,
    ) -> PointerMenu<Self> {
        let caller = std::panic::Location::caller();
        let id = self
            .interactivity()
            .element_id
            .clone()
            .unwrap_or(ElementId::CodeLocation(*caller));
        PointerMenu {
            id,
            element: Some(self),
            build: std::rc::Rc::new(build),
            writes: None,
            commit: None,
            inputs: None,
            wait: None,
        }
    }
}

impl<E: InteractiveElement + ParentElement + IntoElement + 'static> AppContextMenu for E {}

/// A row and the menu a right-click on it opens at the pointer.
pub struct PointerMenu<E> {
    id: ElementId,
    element: Option<E>,
    build: std::rc::Rc<BuildMenu>,
    writes: Option<MenuWatcher>,
    commit: Option<MenuCommit>,
    inputs: Option<BuiltFrom>,
    wait: Option<WaitReader>,
}

#[derive(Clone)]
struct BuiltFrom {
    value: std::rc::Rc<dyn std::any::Any>,
    same: fn(&dyn std::any::Any, &dyn std::any::Any) -> bool,
}

impl BuiltFrom {
    fn same_as(&self, other: &Self) -> bool {
        (self.same)(&*self.value, &*other.value)
    }
}

fn same_value<T: PartialEq + 'static>(a: &dyn std::any::Any, b: &dyn std::any::Any) -> bool {
    a.downcast_ref::<T>() == b.downcast_ref::<T>()
}

impl<E> PointerMenu<E> {
    /// Rebuilds the open menu in place when `inputs` change.
    pub fn built_from<T: PartialEq + 'static>(mut self, inputs: T) -> Self {
        self.inputs = Some(BuiltFrom {
            value: std::rc::Rc::new(inputs),
            same: same_value::<T>,
        });
        self
    }

    /// Builds the open menu again, in place, when writes or pauses change.
    pub fn follows_writes(mut self, host: impl Into<MenuWatcher>) -> Self {
        self.writes = Some(host.into());
        self
    }

    /// The menu is `commit`'s, adding Amend and Undo while the commit is HEAD.
    pub fn follows_head_of(mut self, commit: MenuCommit) -> Self {
        self.commit = Some(commit);
        self
    }

    /// Defers row rebuilds while `wait` reports rows are being prepared.
    pub fn waits_while<H: 'static>(mut self, wait: fn(&H) -> Option<&'static str>) -> Self {
        self.wait = Some(std::rc::Rc::new(move |watcher, cx| {
            let weak = watcher.entity.downcast_ref::<WeakEntity<H>>()?;
            let entity = weak.upgrade()?;
            wait(entity.read(cx))
        }));
        self
    }

    fn wait(
        wait: Option<&WaitReader>,
        writes: Option<&MenuWatcher>,
        cx: &App,
    ) -> Option<&'static str> {
        let watcher = writes?;
        wait.and_then(|read| read(watcher, cx))
    }

    fn shared(id: &GlobalElementId, window: &mut Window) -> SharedPointerMenu {
        window.with_optional_element_state::<SharedPointerMenu, _>(Some(id), |state, _| {
            let state = state.flatten().unwrap_or_default();
            (state.clone(), Some(state))
        })
    }
}

#[derive(Default)]
struct PointerMenuState {
    menu: Option<Entity<PopupMenu>>,
    open: bool,
    pressed: Option<Pressed>,
    built: Option<(LatestBuild, Option<BuiltFrom>)>,
    open_with: Option<std::rc::Rc<OpenMenu>>,
    waited: bool,
    _dismiss: Option<Subscription>,
}

type OpenMenu = dyn Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu;
type LatestBuild = std::rc::Rc<std::cell::RefCell<std::rc::Rc<BuildMenu>>>;
type SharedPointerMenu = std::rc::Rc<std::cell::RefCell<PointerMenuState>>;

#[derive(Clone)]
pub struct Pressed {
    pointer: Point<Pixels>,
    place: std::rc::Rc<std::cell::Cell<RowAnchor>>,
    opened: RowAnchor,
}

impl Pressed {
    fn at(pointer: Point<Pixels>, row: Bounds<Pixels>, scale: f32) -> Self {
        let opened = RowAnchor::pointer(pointer, row, scale);
        Self {
            pointer: pointer - row.origin,
            place: std::rc::Rc::new(std::cell::Cell::new(opened)),
            opened,
        }
    }

    fn place(&self, row: Bounds<Pixels>, scale: f32) {
        self.place
            .set(RowAnchor::pointer(row.origin + self.pointer, row, scale));
    }
}

#[derive(Default)]
struct OpenPointerMenus(Vec<OpenPointerMenu>);

struct OpenPointerMenu {
    menu: WeakEntity<PopupMenu>,
    held: WeakFocusHandle,
    previous: Option<FocusHandle>,
}

impl Global for OpenPointerMenus {}

impl OpenPointerMenus {
    fn restore_target(window: &Window, cx: &App) -> Option<FocusHandle> {
        pointer_menu_return(window, cx).unwrap_or_else(|| window.focused(cx))
    }

    fn open(menu: &Entity<PopupMenu>, previous: Option<FocusHandle>, cx: &mut App) {
        let held = menu.focus_handle(cx).downgrade();
        let open = &mut cx.default_global::<Self>().0;
        open.retain(|open| open.menu.upgrade().is_some());
        open.push(OpenPointerMenu {
            menu: menu.downgrade(),
            held,
            previous,
        });
    }

    fn close(menu: EntityId, cx: &mut App) {
        cx.default_global::<Self>()
            .0
            .retain(|open| open.menu.entity_id() != menu);
    }
}

/// Where the open right-click menu that holds focus returns it as it closes.
pub fn pointer_menu_return(window: &Window, cx: &App) -> Option<Option<FocusHandle>> {
    cx.try_global::<OpenPointerMenus>()?
        .0
        .iter()
        .find(|open| {
            open.held
                .upgrade()
                .is_some_and(|held| held.contains_focused(window, cx))
        })
        .map(|open| open.previous.clone())
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {
    static POINTER_MENU_BUILDS: std::cell::RefCell<std::collections::HashMap<EntityId, usize>> =
        Default::default();
}

#[cfg(any(test, feature = "test-support"))]
pub fn pointer_menu_builds(menu: EntityId) -> usize {
    POINTER_MENU_BUILDS.with(|builds| builds.borrow().get(&menu).copied().unwrap_or_default())
}

#[cfg(any(test, feature = "test-support"))]
pub fn open_pointer_menus(cx: &App) -> Vec<WeakEntity<PopupMenu>> {
    cx.try_global::<OpenPointerMenus>()
        .map(|open| open.0.iter().map(|open| open.menu.clone()).collect())
        .unwrap_or_default()
}

/// Which of `items` currently carries the menu's keyboard cursor fill (`list_active`).
#[cfg(any(test, feature = "test-support"))]
pub fn cursor_among<'a>(cx: &mut VisualTestContext, items: &[&'a str]) -> Vec<&'a str> {
    let fill =
        cx.update(|_, cx| Background::from(gpui_kit::component::Theme::global(cx).list_active));
    items
        .iter()
        .copied()
        .filter(|item| {
            ["MenuItem", "MenuItem disabled"].iter().any(|role| {
                cx.debug_bounds(format!("menu-item: {item} · {role}").leak())
                    .is_some_and(|bounds| appearance::painted_row(cx, bounds).0.contains(&fill))
            })
        })
        .collect()
}

/// The style a menu label draws in, which the kit names for its row:
/// `menu-label-style: <label> · <size> px · weight <weight>`.
#[cfg(any(test, feature = "test-support"))]
pub fn menu_label_style(label: &str, size: Pixels, weight: FontWeight) -> String {
    format!(
        "menu-label-style: {label} · {:.2} px · weight {}",
        f32::from(size),
        weight.0
    )
}

impl<E: ParentElement + IntoElement + 'static> IntoElement for PointerMenu<E> {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl<E: ParentElement + IntoElement + 'static> Element for PointerMenu<E> {
    type RequestLayoutState = (AnyElement, Option<Pressed>);
    type PrepaintState = Hitbox;

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, (AnyElement, Option<Pressed>)) {
        let shared = Self::shared(id.expect("the menu's id"), window);
        let shown = {
            let state = shared.borrow();
            state
                .menu
                .clone()
                .zip(state.pressed.clone())
                .filter(|(menu, _)| state.open && !menu.read(cx).is_empty())
        };
        let pressed = shown.as_ref().map(|(_, pressed)| pressed.clone());
        let overlay = shown.and_then(|(menu, pressed)| {
            if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
                let menu = menu.downgrade();
                window.defer(cx, move |_, cx| {
                    let _ = menu.update(cx, |_, cx| cx.emit(gpui::DismissEvent));
                });
                return None;
            }
            let preparing = Self::wait(self.wait.as_ref(), self.writes.as_ref(), cx).is_some();
            let rebuild = {
                let mut state = shared.borrow_mut();
                let state = &mut *state;
                match (&mut state.built, &state.open_with) {
                    (Some((build, then)), Some(open_with)) if !preparing => {
                        let changed = self.inputs.as_ref().is_some_and(|now| {
                            !then.as_ref().is_some_and(|then| then.same_as(now))
                        });
                        if changed || state.waited {
                            *build.borrow_mut() = self.build.clone();
                            if let Some(now) = &self.inputs {
                                *then = Some(now.clone());
                            }
                            state.waited = false;
                            Some(open_with.clone())
                        } else {
                            None
                        }
                    }
                    _ => None,
                }
            };
            if let Some(open_with) = rebuild {
                menu.update(cx, |menu, cx| {
                    menu.rebuild(window, cx, |menu, window, cx| open_with(menu, window, cx))
                });
            }
            if !menu.focus_handle(cx).contains_focused(window, cx) {
                menu.focus_handle(cx).focus(window, cx);
            }
            let close: CloseMenu = {
                let menu = menu.downgrade();
                std::rc::Rc::new(move |window, cx| {
                    let menu = menu.clone();
                    window.defer(cx, move |_, cx| {
                        let _ = menu.update(cx, |_, cx| cx.emit(gpui::DismissEvent));
                    });
                })
            };
            let viewport = window.viewport_size();
            Some(
                deferred(
                    anchored().position(Point::default()).child(
                        div()
                            .w(viewport.width)
                            .h(viewport.height)
                            .on_scroll(|_, _, cx| cx.stop_propagation())
                            .on_action(|_: &RowActions, _, _| {})
                            .on_action(|_: &ManageNavigation, _, _| {})
                            .child(RowMenu {
                                row: RowPlace::Pointer(pressed.place),
                                opened: pressed.opened,
                                room: menu_bounds(window),
                                menu: menu.into_any_element(),
                                close,
                            }),
                    ),
                )
                .with_priority(gpui_kit::base::POPUP_PRIORITY)
                .into_any_element(),
            )
        });
        let mut element = self
            .element
            .take()
            .expect("the row")
            .children(overlay)
            .into_any_element();
        (element.request_layout(window, cx), (element, pressed))
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (element, pressed): &mut (AnyElement, Option<Pressed>),
        window: &mut Window,
        cx: &mut App,
    ) -> Hitbox {
        if let Some(pressed) = pressed {
            pressed.place(bounds, window.scale_factor());
        }
        element.prepaint(window, cx);
        window.insert_hitbox(bounds, HitboxBehavior::Normal)
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        (element, _): &mut (AnyElement, Option<Pressed>),
        hitbox: &mut Hitbox,
        window: &mut Window,
        cx: &mut App,
    ) {
        element.paint(window, cx);
        let shared = Self::shared(id.expect("the menu's id"), window);
        let (build, writes, hitbox) = (self.build.clone(), self.writes.clone(), hitbox.clone());
        let (inputs, wait, commit) = (self.inputs.clone(), self.wait.clone(), self.commit.clone());
        window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
            if !phase.bubble() || event.button != MouseButton::Right || !hitbox.is_hovered(window) {
                return;
            }
            let previous = OpenPointerMenus::restore_target(window, cx);
            let row = RowAnchor::pointer(event.position, hitbox.bounds, window.scale_factor());
            {
                let mut state = shared.borrow_mut();
                if let Some(menu) = state.menu.take() {
                    OpenPointerMenus::close(menu.entity_id(), cx);
                }
                state._dismiss = None;
                state.open = true;
                state.pressed = Some(Pressed::at(
                    event.position,
                    hitbox.bounds,
                    window.scale_factor(),
                ));
            }
            let build = std::rc::Rc::new(std::cell::RefCell::new(build.clone()));
            let (shared, writes, inputs) = (shared.clone(), writes.clone(), inputs.clone());
            let (wait, commit) = (wait.clone(), commit.clone());
            window.defer(cx, move |window, cx| {
                let cap = row.cap(menu_bounds(window));
                let latest = build.clone();
                let stated = std::rc::Rc::new(std::cell::Cell::new(None));
                let open: std::rc::Rc<OpenMenu> = std::rc::Rc::new({
                    let (stated, writes, wait) = (stated.clone(), writes.clone(), wait.clone());
                    move |menu: PopupMenu, window: &mut Window, cx: &mut Context<PopupMenu>| {
                        #[cfg(any(test, feature = "test-support"))]
                        POINTER_MENU_BUILDS.with(|builds| {
                            *builds.borrow_mut().entry(cx.entity_id()).or_default() += 1;
                        });
                        stated.set(Self::wait(wait.as_ref(), writes.as_ref(), cx));
                        let build = latest.borrow().clone();
                        let menu = build(menu, window, cx);
                        open_menu_in(menu, false, Some(cap), None, cx)
                    }
                });
                let open_with = open.clone();
                let waited = Self::wait(wait.as_ref(), writes.as_ref(), cx).is_some();
                let waiting = std::rc::Rc::downgrade(&shared);
                let menu = PopupMenu::build(window, cx, move |menu, window, cx| {
                    announces_resting(&cx.entity(), window, cx);
                    closes_as_its_window_changes(window, cx);
                    if let Some(watcher) = writes.as_ref()
                        && let Some(mut inputs) =
                            MenuInputs::read_from(watcher, commit.as_ref(), false, None, cx)
                    {
                        let watcher_read = watcher.clone();
                        let commit = commit.clone();
                        let wait = wait.clone();
                        let open = open.clone();
                        if let Some(subscription) = (watcher.observe)(
                            window,
                            cx,
                            Box::new(move |menu, window, cx| {
                                let Some(now) = MenuInputs::read_from(
                                    &watcher_read,
                                    commit.as_ref(),
                                    false,
                                    None,
                                    cx,
                                ) else {
                                    return;
                                };
                                let reason = Self::wait(wait.as_ref(), Some(&watcher_read), cx);
                                let reworded = reason.is_some()
                                    && stated.get().is_some_and(|stated| Some(stated) != reason);
                                if now == inputs && !reworded {
                                    return;
                                }
                                let restated = reworded
                                    || now.starts_a_write(&inputs)
                                    || (inputs.running && !now.running);
                                inputs = now;
                                if reason.is_some() {
                                    if let Some(state) = waiting.upgrade() {
                                        state.borrow_mut().waited = true;
                                    }
                                    if !restated {
                                        return;
                                    }
                                }
                                menu.rebuild(window, cx, |menu, window, cx| open(menu, window, cx));
                            }),
                        ) {
                            subscription.detach();
                        }
                    }
                    open(menu, window, cx)
                });
                OpenPointerMenus::open(&menu, previous.clone(), cx);
                menu.update(cx, |menu, _| {
                    menu.set_dialog_return_focus(previous.clone());
                });
                window
                    .observe_release(&menu, cx, {
                        let (previous, released) = (previous.clone(), menu.entity_id());
                        move |menu, window, cx| {
                            OpenPointerMenus::close(released, cx);
                            if let Some(previous) = &previous
                                && !window.has_active_dialog(cx)
                                && !window.has_active_sheet(cx)
                                && (menu.focus_handle(cx).contains_focused(window, cx)
                                    || window.focused(cx).is_none())
                            {
                                window.focus(previous, cx);
                            }
                        }
                    })
                    .detach();
                let dismiss = window.subscribe(&menu, cx, {
                    let shared = std::rc::Rc::downgrade(&shared);
                    move |menu, _: &gpui::DismissEvent, window, cx| {
                        let handle = menu.focus_handle(cx);
                        let closed = menu.entity_id();
                        OpenPointerMenus::close(closed, cx);
                        if let Some(previous) = &previous
                            && !window.has_active_dialog(cx)
                            && !window.has_active_sheet(cx)
                            && (handle.contains_focused(window, cx)
                                || window
                                    .focused(cx)
                                    .is_some_and(|focused| focused.contains(previous, window)))
                        {
                            window.focus(previous, cx);
                        }
                        if let Some(shared) = shared.upgrade() {
                            shared.borrow_mut().open = false;
                        }
                        let shared = shared.clone();
                        window.defer(cx, move |_, _| {
                            let Some(shared) = shared.upgrade() else {
                                return;
                            };
                            let mut state = shared.borrow_mut();
                            if state
                                .menu
                                .as_ref()
                                .is_some_and(|menu| menu.entity_id() == closed)
                            {
                                state.menu = None;
                                state._dismiss = None;
                                state.built = None;
                                state.open_with = None;
                            }
                        });
                        window.refresh();
                    }
                });
                let mut state = shared.borrow_mut();
                state.menu = Some(menu);
                state._dismiss = Some(dismiss);
                state.built = Some((build, inputs));
                state.open_with = Some(open_with);
                state.waited = waited;
                window.refresh();
            });
        });
    }
}
