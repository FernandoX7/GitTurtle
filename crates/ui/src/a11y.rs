//! Accessibility primitives, live-region wrappers, and OS display-preference
//! state shared across UI crates.

use crate::appearance;
use gitturtle_prefs::{AppSettings, DisplayChoice};
use gpui_kit::*;

/// An element with an ID whose node is a live region: an assistive
/// technology announces what it says when it changes, at once for a failure
/// or a refusal ([`assertive`](LiveRegion::assertive)), after what it is
/// saying for a status ([`polite`](LiveRegion::polite)), and not at all
/// where continuous progress would repeat itself (`Live::Off`). A live
/// region is read as a whole, so a changed word repeats its line rather than
/// the word alone.
///
/// GPUI writes these properties through the node's synthetic children,
/// which it builds only while an assistive technology is active, and never
/// in a test window; tests read what the element asked for from
/// `written::announced` instead, keyed by its element ID as it was built.
pub trait LiveRegion: StatefulInteractiveElement + Element {
    /// Announced at once, interrupting: a failure, a refusal or invalid
    /// input.
    fn assertive(self) -> Self {
        self.live_region(gpui::accesskit::Live::Assertive, false)
    }

    /// An alert that says `text`, announced at once: a failure, a refusal
    /// or invalid input, `text` its name and its value together. AccessKit's
    /// adapters announce a live node as it is added by different
    /// properties, AT-SPI (Orca) its name and macOS its value, so an alert
    /// named alone could go unheard on macOS, as the narrow rail's refusal
    /// and the copy announcement set both for. Every assertive alert is
    /// written through this ([`refusal_line`] among them); tests read its
    /// node through [`recorded`] and [`written::get`].
    fn alert(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.role(Role::Alert)
            .aria_label(text.clone())
            .aria_value(text)
            .assertive()
    }

    /// Announced once the assistive technology has finished what it is
    /// saying: a status, a count or a completion.
    fn polite(self) -> Self {
        self.live_region(gpui::accesskit::Live::Polite, false)
    }

    /// Announced as `live` says, read as a whole unless it is off, and
    /// `busy` while what it reports is still under way.
    fn live_region(self, live: gpui::accesskit::Live, busy: bool) -> Self {
        let atomic = live != gpui::accesskit::Live::Off;
        #[cfg(any(test, feature = "test-support"))]
        written::live(&self, written::Announced { live, atomic, busy });
        self.a11y_synthetic_children(move |builder| {
            let node = builder.parent_node();
            node.set_live(live);
            if atomic {
                node.set_live_atomic();
            }
            if busy {
                node.set_busy();
            }
        })
    }
}

impl<E: StatefulInteractiveElement + Element> LiveRegion for E {}

/// A form's line saying why its last review was refused or could not be
/// prepared, `text`: an alert, announced at once as a whole, whether it
/// appears in the open form or is there as the form opens again. Such a form
/// closes as its review is asked for and opens again with the line, and
/// `opening`, the form's count of its openings, gives the line a fresh node
/// each time: opened again within a frame, as a refusal while an
/// integration is paused opens it, the form kept the line's node, which an
/// assistive technology announces only as it is added or its text changes,
/// so the same reason again went unannounced. The text is the node's name
/// and its value, as the narrow rail's refusal has it: AccessKit's adapters
/// announce a live node as it is added by different properties, AT-SPI
/// (Orca) its name and macOS its value. `style` lays the line out. Tests
/// find the line by its debug selector, `id`, what it asks to announce
/// under `<id>-<opening>` (`written::announced_from`) and its node there
/// (`written::get`).
pub fn refusal_line(
    id: &'static str,
    opening: usize,
    text: impl Into<SharedString>,
    style: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
) -> AnyElement {
    let text = text.into();
    recorded(style(
        div()
            .id((id, opening))
            .debug_selector(move || id.to_owned())
            .alert(text.clone())
            .child(text),
    ))
    .into_any_element()
}

/// `element`, an element that gives itself a role, such as a group or an
/// alert, with the node GPUI writes for it recorded for tests as these
/// wrappers record theirs (`written`), so a test reads which node
/// holds the nodes drawn inside it. GPUI writes a node only for an element
/// with an ID and a role, and makes each node the child of the nearest
/// element around it that writes one: a container that takes its role only
/// in some layouts moves what it holds under another node as the layout
/// changes, which the test window, which never builds a tree, cannot show
/// otherwise. In a frame where the element has no role it records nothing,
/// as GPUI writes nothing. It changes nothing else: it lays out, draws and
/// writes its node as the element does.
pub fn recorded<E: IntoElement>(element: E) -> Recorded<E::Element> {
    Recorded {
        inner: element.into_element(),
    }
}

/// The element [`recorded`] returns.
///
/// Outside tests it costs nothing at run time, so it needs no `cfg(test)`
/// twin: it is its element, transparent, so the same size; it reports the
/// element's ID, so GPUI keeps one ID, one element state and one node for
/// both; it returns the element's own layout node, adding none; it adds no
/// allocation or lookup; and its methods only forward, the recording in
/// `prepaint`, its one addition, being `cfg(any(test, feature = "test-support"))`.
/// A product build compiles one forwarding impl per wrapped type, nothing per frame.
#[repr(transparent)]
pub struct Recorded<E> {
    inner: E,
}

impl<E: Element> IntoElement for Recorded<E> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<E: Element> Element for Recorded<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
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
        // With its layout bounds, as GPUI writes it.
        #[cfg(any(test, feature = "test-support"))]
        let written = written::open(
            self,
            Some(physical(bounds, window.scale_factor())),
            physical(bounds, window.scale_factor()),
        );
        let state = self
            .inner
            .prepaint(id, inspector, bounds, layout, window, cx);
        #[cfg(any(test, feature = "test-support"))]
        written::close(written);
        state
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }

    fn a11y_role(&self) -> Option<Role> {
        self.inner.a11y_role()
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}

/// `bounds` in the physical window pixels of AccessKit's bounds, at `scale`.
pub fn physical(bounds: Bounds<Pixels>, scale: f32) -> gpui::accesskit::Rect {
    let physical = |edge: Pixels| f64::from(f32::from(edge) * scale);
    gpui::accesskit::Rect {
        x0: physical(bounds.left()),
        y0: physical(bounds.top()),
        x1: physical(bounds.right()),
        y1: physical(bounds.bottom()),
    }
}

/// The nodes accessibility wrappers write, read back for tests: the test
/// platform never builds a window's accessibility tree.
#[cfg(any(test, feature = "test-support"))]
pub mod written {
    use super::*;
    use std::{cell::RefCell, collections::HashMap};

    /// A node a wrapper wrote as it last prepainted, and the wrapper nearest
    /// around it, by element ID, if any: GPUI makes a node the child of the
    /// node of the nearest element around it that has one.
    #[derive(Clone, Debug)]
    pub struct Written {
        pub node: gpui::accesskit::Node,
        pub parent: Option<String>,
        /// When it was written, counting every node a wrapper writes:
        /// GPUI writes a frame's nodes in the order the tree holds them.
        pub order: u64,
        /// The element's layout bounds as it prepainted, in the physical
        /// window pixels of AccessKit's bounds, whatever bounds the node
        /// reports; `None` for a node recorded as it is built ([`built`]).
        pub layout: Option<gpui::accesskit::Rect>,
    }

    /// What a [`LiveRegion`] asked its node to announce: how, whether as a
    /// whole, and whether what it reports is still under way.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Announced {
        pub live: gpui::accesskit::Live,
        pub atomic: bool,
        pub busy: bool,
    }

    impl Announced {
        /// A failure's or a refusal's line, announced at once as a whole.
        pub const ASSERTIVE: Self = Self {
            live: gpui::accesskit::Live::Assertive,
            atomic: true,
            busy: false,
        };

        /// Writes these properties on `node`, as GPUI's synthetic children
        /// write them on the element's own.
        fn write(self, node: &mut gpui::accesskit::Node) {
            node.set_live(self.live);
            if self.atomic {
                node.set_live_atomic();
            }
            if self.busy {
                node.set_busy();
            }
        }
    }

    thread_local! {
        static NODES: RefCell<HashMap<String, Written>> = Default::default();
        /// What each live region asked for as it was last built, by
        /// element ID: GPUI writes it only while an assistive technology
        /// is active.
        static LIVE: RefCell<HashMap<String, Announced>> = Default::default();
        /// The wrappers prepainting, innermost last.
        static OPEN: RefCell<Vec<String>> = Default::default();
        /// The next node's [`Written::order`].
        static NEXT: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
        /// The ID path each node-path probe last saw, by key.
        static NODE_PATHS: RefCell<HashMap<String, String>> = Default::default();
    }

    /// Records the node-path `path` observed under `key` by a probe.
    pub fn record_node_path(key: String, path: String) {
        NODE_PATHS.with(|paths| paths.borrow_mut().insert(key, path));
    }

    /// The ID path the element holding the node-path probe under `key` was last
    /// drawn at.
    #[cfg(target_os = "linux")]
    pub fn node_path(key: &str) -> Option<String> {
        NODE_PATHS.with(|paths| paths.borrow().get(key).cloned())
    }

    /// Records the node `element` writes, at `bounds` if given, laid out at
    /// `layout`, as the element starts to prepaint what it holds. GPUI
    /// writes a node only for an element with an ID; so does this.
    pub fn open<E: Element>(
        element: &E,
        bounds: Option<gpui::accesskit::Rect>,
        layout: gpui::accesskit::Rect,
    ) -> Option<String> {
        let id = element.id()?.to_string();
        let role = element.a11y_role()?;
        let mut node = gpui::accesskit::Node::new(role);
        element.write_a11y_info(&mut node);
        if let Some(bounds) = bounds {
            node.set_bounds(bounds);
        }
        if let Some(announced) = announced(&id) {
            announced.write(&mut node);
        }
        let parent = OPEN.with(|open| open.borrow().last().cloned());
        let order = NEXT.with(|next| next.replace(next.get() + 1));
        NODES.with(|nodes| {
            nodes.borrow_mut().insert(
                id.clone(),
                Written {
                    node,
                    parent,
                    order,
                    layout: Some(layout),
                },
            )
        });
        OPEN.with(|open| open.borrow_mut().push(id.clone()));
        Some(id)
    }

    /// Records the node an element GPUI writes itself, such as a dialog's
    /// title or the window's alert, as it is built: without bounds or the
    /// wrapper around it, and live as the element asked to be.
    pub fn built<E: Element>(element: &E) {
        let (Some(id), Some(role)) = (element.id(), element.a11y_role()) else {
            return;
        };
        let mut node = gpui::accesskit::Node::new(role);
        element.write_a11y_info(&mut node);
        if let Some(announced) = announced(&id.to_string()) {
            announced.write(&mut node);
        }
        let order = NEXT.with(|next| next.replace(next.get() + 1));
        NODES.with(|nodes| {
            nodes.borrow_mut().insert(
                id.to_string(),
                Written {
                    node,
                    parent: None,
                    order,
                    layout: None,
                },
            )
        });
    }

    /// Every label recorded since [`forget`], by element ID, with the name
    /// AccessKit's adapters give it: its value.
    pub fn labels() -> Vec<(String, Option<String>)> {
        NODES.with(|nodes| {
            let mut labels: Vec<(u64, String, Option<String>)> = nodes
                .borrow()
                .iter()
                .filter(|(_, written)| written.node.role() == Role::Label)
                .map(|(id, written)| {
                    (
                        written.order,
                        id.clone(),
                        written.node.value().map(str::to_owned),
                    )
                })
                .collect();
            labels.sort();
            labels.into_iter().map(|(_, id, name)| (id, name)).collect()
        })
    }

    /// Ends what [`open`] began, once the element has prepainted.
    pub fn close(opened: Option<String>) {
        if opened.is_some() {
            OPEN.with(|open| open.borrow_mut().pop());
        }
    }

    /// What the wrapper with element ID `id` wrote as it last prepainted.
    pub fn get(id: &str) -> Option<Written> {
        NODES.with(|nodes| nodes.borrow().get(id).cloned())
    }

    /// Whether the wrapper `id` was last drawn inside the wrapper `outer`.
    pub fn lies_in(id: &str, outer: &str) -> bool {
        let mut parent = get(id).and_then(|written| written.parent);
        while let Some(id) = parent {
            if id == outer {
                return true;
            }
            parent = get(&id).and_then(|written| written.parent);
        }
        false
    }

    /// The wrappers the wrapper `id` was last drawn inside, by element ID
    /// with what each wrote, innermost first.
    #[cfg(target_os = "linux")]
    pub fn ancestors(id: &str) -> Vec<(String, Written)> {
        let mut found = Vec::new();
        let mut parent = get(id).and_then(|written| written.parent);
        while let Some(id) = parent {
            let Some(written) = get(&id) else {
                break;
            };
            parent = written.parent.clone();
            found.push((id, written));
        }
        found
    }

    /// The wrappers drawn inside the wrapper `outer` as they last
    /// prepainted, by element ID.
    pub fn inside(outer: &str) -> Vec<String> {
        let ids: Vec<String> = NODES.with(|nodes| nodes.borrow().keys().cloned().collect());
        ids.into_iter().filter(|id| lies_in(id, outer)).collect()
    }

    /// Records what the live region `element` asks its node to announce, as
    /// it is built: GPUI writes it only while an assistive technology is
    /// active.
    pub fn live<E: Element>(element: &E, announced: Announced) {
        if let Some(id) = element.id() {
            LIVE.with(|live| live.borrow_mut().insert(id.to_string(), announced));
        }
    }

    /// What the live region with element ID `id` asked its node to
    /// announce as it was built in the window's latest draw ([`draw_begins`])
    /// or, for an element built outside one, since [`forget`]; `None` for an
    /// element that is not one.
    pub fn announced(id: &str) -> Option<Announced> {
        LIVE.with(|live| live.borrow().get(id).copied())
    }

    /// Every live region [`announced`] would return whose element ID starts
    /// with `prefix`, by element ID in order: a line with a fresh ID for
    /// each opening of its form ([`super::refusal_line`]) is found by its
    /// stem.
    pub fn announced_from(prefix: &str) -> Vec<(String, Announced)> {
        LIVE.with(|live| {
            let mut found: Vec<(String, Announced)> = live
                .borrow()
                .iter()
                .filter(|(id, _)| id.starts_with(prefix))
                .map(|(id, announced)| (id.clone(), *announced))
                .collect();
            found.sort_by(|a, b| a.0.cmp(&b.0));
            found
        })
    }

    /// A window's draw begins: what [`announced`] returns, and what [`open`]
    /// copies onto the nodes it records, comes from this draw's builds from
    /// now on, so an element drawn again without a live region is no longer
    /// one. The app's window calls it as its root view renders, before
    /// anything else in the window is built. Recorded nodes stay until
    /// [`forget`], as a cached view's wrappers are drawn again without
    /// prepainting; a live region in a cached view is therefore not
    /// announced after a draw that did not build it again.
    pub fn draw_begins() {
        LIVE.with(|live| live.borrow_mut().clear());
    }

    /// Forgets every node [`get`] would return and every live region
    /// [`announced`] would, so that what a test reads after its next draw
    /// comes from that draw.
    pub fn forget() {
        NODES.with(|nodes| nodes.borrow_mut().clear());
        LIVE.with(|live| live.borrow_mut().clear());
    }

    /// A window's tree as GPUI builds it, assembled for a test from the
    /// nodes the wrappers wrote, each where it was drawn, and the nodes the
    /// test adds for elements without a wrapper, such as a dialog's own node
    /// or a list's rows, at their rendered bounds.
    #[derive(Default)]
    pub struct Assembly {
        /// Each node by its key, with its parent's key, `None` for the root.
        nodes: Vec<(String, gpui::accesskit::Node, Option<String>)>,
    }

    impl Assembly {
        /// Adds the node the wrapper `id` last wrote, under the wrapper it
        /// was drawn in, which it adds first if it is not yet added, and so
        /// on out; the outermost goes under `outside` (the root if `None`).
        /// A wrapper that was not drawn adds nothing.
        pub fn written(mut self, id: &str, outside: Option<&str>) -> Self {
            let Some(Written { node, parent, .. }) = get(id) else {
                return self;
            };
            if self.has(id) {
                return self;
            }
            let parent = match parent {
                Some(parent) => {
                    self = self.written(&parent, outside);
                    Some(parent)
                }
                None => outside.map(str::to_owned),
            };
            self.nodes.push((id.to_owned(), node, parent));
            self
        }

        /// Every node the wrappers wrote, in the order they wrote them,
        /// each under the wrapper it was drawn in. Those drawn in none are
        /// the page and, while one is open, what the dialog layer drew
        /// beside it: these go under `dialog`, a node the caller adds for
        /// the dialog's own, when given.
        pub fn everything(mut self, dialog: Option<&str>) -> Self {
            let mut written: Vec<(String, Written)> =
                NODES.with(|nodes| nodes.borrow().clone().into_iter().collect());
            written.sort_by_key(|(_, written)| written.order);
            for (id, Written { node, parent, .. }) in written {
                let parent =
                    parent.or_else(|| dialog.filter(|_| id != "gitturtle-page").map(str::to_owned));
                self.nodes.push((id, node, parent));
            }
            self
        }

        /// Whether a node `key` was added.
        pub fn has(&self, key: &str) -> bool {
            self.nodes.iter().any(|(added, ..)| added == key)
        }

        /// Adds `node` under `parent`, the root if `None`, as `key`.
        pub fn node(
            mut self,
            key: &str,
            node: gpui::accesskit::Node,
            parent: Option<&str>,
        ) -> Self {
            self.nodes
                .push((key.to_owned(), node, parent.map(str::to_owned)));
            self
        }

        /// The tree: a window root at `window` holding the nodes, in the
        /// order they were added, with focus on `focus`, the root if `None`.
        /// A node's ID comes from its key, as GPUI's comes from its
        /// element's, so the trees of successive frames update one another.
        pub fn tree(
            self,
            window: gpui::accesskit::Rect,
            focus: Option<&str>,
        ) -> gpui::accesskit::TreeUpdate {
            use gpui::accesskit::{Node, NodeId, Role, Tree, TreeId, TreeUpdate};
            use std::hash::{Hash, Hasher};
            let id = |key: &str| {
                assert!(self.has(key), "no node {key} was added");
                let mut hasher = std::hash::DefaultHasher::new();
                key.hash(&mut hasher);
                // Never the root's 0.
                NodeId((hasher.finish() >> 1) + 1)
            };
            let children = |parent: Option<&str>| {
                self.nodes
                    .iter()
                    .filter(|(_, _, of)| of.as_deref() == parent)
                    .map(|(key, ..)| id(key))
                    .collect::<Vec<_>>()
            };
            let mut nodes: Vec<(NodeId, Node)> = self
                .nodes
                .iter()
                .map(|(key, node, _)| {
                    let mut node = node.clone();
                    node.set_children(children(Some(key)));
                    (id(key), node)
                })
                .collect();
            let mut root = Node::new(Role::Window);
            root.set_bounds(window);
            root.set_children(children(None));
            nodes.push((NodeId(0), root));
            TreeUpdate {
                nodes,
                tree: Some(Tree::new(NodeId(0))),
                tree_id: TreeId::ROOT,
                focus: focus.map_or(NodeId(0), id),
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayPreferences {
    pub reduce_motion: bool,
    pub increase_contrast: bool,
    pub reduce_transparency: bool,
}

/// Linux: the desktop's display preferences from the latest settings-portal
/// snapshot (`desktop_text`), and when that snapshot arrived. Absent until
/// the first snapshot is applied, so until then a window's activation leaves
/// the toolkit's motion policy and More contrast as they are. Each
/// `GitTurtle` window observes it to apply its theme again when More
/// contrast changed and to pause playback, as the macOS display-change
/// notification does.
#[cfg(target_os = "linux")]
pub struct DesktopDisplay(pub DisplayPreferences, pub std::time::Instant);
#[cfg(target_os = "linux")]
impl gpui_kit::Global for DesktopDisplay {}

/// Linux: keeps a snapshot's display preferences and returns whether they
/// changed. An unchanged answer leaves the global untouched, so no window's
/// observer runs for a snapshot that changed only text.
#[cfg(target_os = "linux")]
pub fn store_desktop_preferences(preferences: DisplayPreferences, cx: &mut App) -> bool {
    if cx
        .try_global::<DesktopDisplay>()
        .is_some_and(|desktop| desktop.0 == preferences)
    {
        return false;
    }
    cx.set_global(DesktopDisplay(preferences, std::time::Instant::now()));
    true
}

/// Linux: when the snapshot that changed the desktop's display preferences
/// last arrived, where `gitturtle.contrast_apply_frame_ms` starts for it.
#[cfg(target_os = "linux")]
pub fn desktop_arrived(cx: &App) -> Option<std::time::Instant> {
    cx.try_global::<DesktopDisplay>().map(|desktop| desktop.1)
}

/// Whether the application runs on GPUI's deterministic test scheduler,
/// matching `gpui_base`'s isolation of OS display/locale probes in tests.
pub fn is_test_scheduler(cx: &App) -> bool {
    cx.background_executor()
        .scheduler_executor()
        .scheduler()
        .as_test()
        .is_some()
}

/// The desktop's latest answer, or `None` under GPUI's test scheduler so
/// host macOS Accessibility Display settings never clobber test-set
/// preferences on window activation.
#[cfg(target_os = "macos")]
pub fn display_preferences(cx: &App) -> Option<DisplayPreferences> {
    if is_test_scheduler(cx) {
        return None;
    }
    let workspace = objc2_app_kit::NSWorkspace::sharedWorkspace();
    Some(DisplayPreferences {
        reduce_motion: workspace.accessibilityDisplayShouldReduceMotion(),
        increase_contrast: workspace.accessibilityDisplayShouldIncreaseContrast(),
        reduce_transparency: workspace.accessibilityDisplayShouldReduceTransparency(),
    })
}

/// The desktop's latest answer, or `None` before the first snapshot.
#[cfg(target_os = "linux")]
pub fn display_preferences(cx: &App) -> Option<DisplayPreferences> {
    cx.try_global::<DesktopDisplay>().map(|desktop| desktop.0)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn display_preferences(_cx: &App) -> Option<DisplayPreferences> {
    None
}

/// The person's Reduce motion and Increase contrast from Settings: set at
/// launch from the loaded settings, before the first [`sync_preferences`],
/// and again by each choice in Settings. Absent, both follow the desktop.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DisplayChoices {
    pub reduce_motion: DisplayChoice,
    pub increase_contrast: DisplayChoice,
}
impl gpui_kit::Global for DisplayChoices {}

/// Keeps `settings`' display choices for [`sync_preferences`], which the
/// caller runs next.
pub fn set_display_choices(settings: &AppSettings, cx: &mut App) {
    cx.set_global(DisplayChoices {
        reduce_motion: settings.reduce_motion,
        increase_contrast: settings.increase_contrast,
    });
}

/// Reduced motion and More contrast for `choices` with the desktop's answer,
/// `desktop`: On is on and Off off whatever the desktop asks, and Follow is
/// what the desktop asks. `None` follows a desktop that has not answered,
/// and leaves that preference as it is.
pub fn resolve(
    choices: DisplayChoices,
    desktop: Option<DisplayPreferences>,
) -> (Option<bool>, Option<bool>) {
    (
        choices
            .reduce_motion
            .resolve(desktop.map(|desktop| desktop.reduce_motion)),
        choices
            .increase_contrast
            .resolve(desktop.map(|desktop| desktop.increase_contrast)),
    )
}

/// The one place that sets the toolkit's motion policy and More contrast,
/// on both platforms, from the person's choices ([`DisplayChoices`]) and the
/// desktop's answer ([`display_preferences`]). Returns whether More contrast
/// changed: it applies no palette, so a window then applies its theme again
/// (`GitTurtle::show_display_preferences`).
pub fn sync_preferences(cx: &mut App) -> bool {
    let choices = cx
        .try_global::<DisplayChoices>()
        .copied()
        .unwrap_or_default();
    let (motion, contrast) = resolve(choices, display_preferences(cx));
    if let Some(reduce) = motion {
        gpui_kit::base::set_reduce_motion_preference(
            if reduce {
                gpui_kit::base::ReduceMotionPreference::Reduce
            } else {
                gpui_kit::base::ReduceMotionPreference::Allow
            },
            cx,
        );
    }
    contrast.is_some_and(|on| appearance::set_more_contrast(on, cx))
}

/// The most an accessible name or value carries of a long text, 16 KiB.
pub const ACCESSIBLE_TEXT_BYTES: usize = 16 * 1024;

/// `text` as an accessible name or value carries it: whole up to 16 KiB,
/// otherwise cut between grapheme clusters to end in an ellipsis within
/// that bound. Text it borrows is copied only as far as it keeps it, once, into
/// the shared string itself; made an owned string first, every frame that
/// drew a borrowed status line copied it twice. A failure's report, which
/// Git's output can make megabytes long, or a model's details would
/// otherwise reach assistive technology whole in every frame that draws
/// them.
pub fn bounded_accessible_text<'a>(text: impl Into<std::borrow::Cow<'a, str>>) -> SharedString {
    let text = text.into();
    if text.len() <= ACCESSIBLE_TEXT_BYTES {
        return SharedString::from(text);
    }
    let end =
        gitturtle_theme::text_cut::floor_cluster(&text, ACCESSIBLE_TEXT_BYTES - '…'.len_utf8());
    format!("{}…", &text[..end]).into()
}

/// Whether `bounded` is `text` as [`bounded_accessible_text`] carries it,
/// decided without building it, so a frame that draws a text it drew
/// before keeps what it built then.
pub fn carries_accessible_text(bounded: &str, text: &str) -> bool {
    if text.len() <= ACCESSIBLE_TEXT_BYTES {
        return bounded == text;
    }
    let end =
        gitturtle_theme::text_cut::floor_cluster(text, ACCESSIBLE_TEXT_BYTES - '…'.len_utf8());
    bounded.len() == end + '…'.len_utf8()
        && bounded.starts_with(&text[..end])
        && bounded.ends_with('…')
}

/// `element`, a container that scrolls or clips what it holds, as the
/// accessibility node AccessKit expects of one: it clips its children, and its
/// bounds are the part of it that its ancestors leave visible, or, where they
/// leave none of it, one pixel beyond a corner of it, outside its extent
/// along both axes and outside what they leave, so its children lie outside
/// it too, wherever it scrolls them (`drawn_part`).
pub fn clips_children<E: IntoElement>(element: E) -> ClipsChildren<E::Element> {
    ClipsChildren {
        inner: element.into_element(),
        visible: None,
    }
}

/// The element [`clips_children`] returns.
pub struct ClipsChildren<E> {
    inner: E,
    /// The part of the element that its ancestors leave visible, in the
    /// physical window pixels of AccessKit's bounds, measured as it
    /// prepaints. GPUI writes the node before it prepaints the element, so
    /// the node takes these bounds afterwards (`a11y_synthetic_children`).
    visible: Option<gpui::accesskit::Rect>,
}

impl<E: Element> IntoElement for ClipsChildren<E> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<E: InteractiveElement> InteractiveElement for ClipsChildren<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}

impl<E: StatefulInteractiveElement> StatefulInteractiveElement for ClipsChildren<E> {}

impl<E: ParentElement> ParentElement for ClipsChildren<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(elements);
    }
}

impl<E: Styled> Styled for ClipsChildren<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

impl<E: Element> Element for ClipsChildren<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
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
        let visible = drawn_part(bounds, window, Undrawn::Edge(Clipping::innermost()));
        self.visible = Some(visible);
        #[cfg(any(test, feature = "test-support"))]
        let written = written::open(self, Some(visible), physical(bounds, window.scale_factor()));
        // GPUI writes a node only for an element with an ID.
        let _clipping = self.inner.id().map(|_| Clipping::open(visible));
        let state = self
            .inner
            .prepaint(id, inspector, bounds, layout, window, cx);
        #[cfg(any(test, feature = "test-support"))]
        written::close(written);
        state
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(self.inner.a11y_role().unwrap_or(Role::ScrollView))
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
        node.set_clips_children();
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        if let Some(visible) = self.visible {
            builder.parent_node().set_bounds(visible);
        }
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}

/// `page`, everything an open modal dialog covers, as a node that leaves the
/// accessibility tree while `covered`.
pub fn beneath_modal<E: IntoElement>(
    page: E,
    covered: bool,
) -> HiddenFromAssistiveTechnology<E::Element> {
    hidden_from_assistive_technology(page, covered)
}

/// `element` as a node that leaves the accessibility tree, with all it
/// holds, while `hidden`: every AccessKit adapter leaves out a hidden node.
pub fn hidden_from_assistive_technology<E: IntoElement>(
    element: E,
    hidden: bool,
) -> HiddenFromAssistiveTechnology<E::Element> {
    HiddenFromAssistiveTechnology {
        inner: element.into_element(),
        hidden,
    }
}

/// The element [`hidden_from_assistive_technology`] returns.
pub struct HiddenFromAssistiveTechnology<E> {
    inner: E,
    /// Whether the node leaves the accessibility tree.
    hidden: bool,
}

impl<E: Element> IntoElement for HiddenFromAssistiveTechnology<E> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<E: Element> Element for HiddenFromAssistiveTechnology<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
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
        #[cfg(any(test, feature = "test-support"))]
        let written = written::open(self, None, physical(bounds, window.scale_factor()));
        let state = self
            .inner
            .prepaint(id, inspector, bounds, layout, window, cx);
        #[cfg(any(test, feature = "test-support"))]
        written::close(written);
        state
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }

    fn a11y_role(&self) -> Option<Role> {
        Some(self.inner.a11y_role().unwrap_or(Role::GenericContainer))
    }

    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
        if self.hidden {
            node.set_hidden();
        }
    }

    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}

/// A kit Button whose node, as the window draws it, is recorded for tests
/// as [`recorded`] records an element's ([`written`]).
pub trait DrawnButton: Sized {
    /// The Button, recorded in tests as it is drawn.
    #[cfg(any(test, feature = "test-support"))]
    fn node_recorded(self) -> RecordedButton;
    /// The Button as it is.
    #[cfg(not(any(test, feature = "test-support")))]
    fn node_recorded(self) -> Self;
}

impl DrawnButton for gpui_kit::component::button::Button {
    #[cfg(any(test, feature = "test-support"))]
    fn node_recorded(self) -> RecordedButton {
        RecordedButton(self)
    }

    #[cfg(not(any(test, feature = "test-support")))]
    fn node_recorded(self) -> Self {
        self
    }
}

/// Test-only: a Button drawn as its base Button's element, recorded
/// ([`DrawnButton::node_recorded`]).
#[cfg(any(test, feature = "test-support"))]
#[derive(IntoElement)]
pub struct RecordedButton(gpui_kit::component::button::Button);

#[cfg(any(test, feature = "test-support"))]
impl RenderOnce for RecordedButton {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        recorded(RenderOnce::render(self.0.base(window, cx), window, cx))
    }
}

/// `element`, which draws text or stands for it, as static text that an
/// assistive technology reads as `text`: a label whose text is its value, or,
/// where the caller gives it a role of its own (a heading, a status, an
/// alert), that node named by `text` as its label property.
pub fn static_text<E: IntoElement>(
    element: E,
    text: impl Into<SharedString>,
) -> StaticText<E::Element> {
    StaticText {
        inner: element.into_element(),
        text: text.into(),
        visible: None,
    }
}

/// The element [`static_text`] returns.
pub struct StaticText<E> {
    inner: E,
    text: SharedString,
    /// The part of the text its ancestors leave visible, in the physical
    /// window pixels of AccessKit's bounds, measured as it prepaints, as
    /// [`ClipsChildren`] measures it.
    visible: Option<gpui::accesskit::Rect>,
}

impl<E: Element> IntoElement for StaticText<E> {
    type Element = Self;
    fn into_element(self) -> Self {
        self
    }
}

impl<E: Element> Element for StaticText<E> {
    type RequestLayoutState = E::RequestLayoutState;
    type PrepaintState = E::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        self.inner.id()
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        self.inner.source_location()
    }

    fn request_layout(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        self.inner.request_layout(id, inspector, window, cx)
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
        let visible = drawn_part(bounds, window, Undrawn::Layout);
        self.visible = Some(visible);
        #[cfg(any(test, feature = "test-support"))]
        let written = written::open(self, Some(visible), physical(bounds, window.scale_factor()));
        let state = self
            .inner
            .prepaint(id, inspector, bounds, layout, window, cx);
        #[cfg(any(test, feature = "test-support"))]
        written::close(written);
        state
    }

    fn paint(
        &mut self,
        id: Option<&GlobalElementId>,
        inspector: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.inner
            .paint(id, inspector, bounds, layout, prepaint, window, cx);
    }

    /// A label, unless the caller gave the text a role of its own, as a
    /// heading, a status or an alert takes.
    fn a11y_role(&self) -> Option<Role> {
        Some(self.inner.a11y_role().unwrap_or(Role::Label))
    }

    /// The text as a label's value, or as the name of the role the caller
    /// gave it, which adapters read from the label property.
    fn write_a11y_info(&self, node: &mut gpui::accesskit::Node) {
        self.inner.write_a11y_info(node);
        if node.role() == Role::Label {
            node.set_value(self.text.to_string());
        } else if node.label().is_none() {
            node.set_label(self.text.to_string());
        }
    }

    /// The node takes the drawn part of the text as its bounds here: GPUI
    /// writes it before it prepaints the element.
    fn a11y_synthetic_children(
        &mut self,
        prepaint: &mut Self::PrepaintState,
        builder: &mut A11ySubtreeBuilder,
    ) {
        if let Some(visible) = self.visible {
            builder.parent_node().set_bounds(visible);
        }
        self.inner.a11y_synthetic_children(prepaint, builder);
    }
}

impl<E: Styled> Styled for StaticText<E> {
    fn style(&mut self) -> &mut StyleRefinement {
        self.inner.style()
    }
}

impl<E: ParentElement> ParentElement for StaticText<E> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.inner.extend(elements);
    }
}

impl<E: InteractiveElement> InteractiveElement for StaticText<E> {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.inner.interactivity()
    }
}

impl<E: StatefulInteractiveElement> StatefulInteractiveElement for StaticText<E> {}

/// `text` drawn in a `div` with ID `id`, which is also its debug selector,
/// as static text read by `text`.
pub fn text(id: impl Into<ElementId>, text: impl Into<SharedString>) -> StaticText<Stateful<Div>> {
    let (id, raw) = (id.into(), text.into());
    let text: SharedString = match gitturtle_core::strip_bidi_controls(&raw) {
        std::borrow::Cow::Borrowed(_) => raw,
        std::borrow::Cow::Owned(cleaned) => cleaned.into(),
    };
    let selector = id.clone();
    static_text(
        div()
            .id(id)
            .debug_selector(move || selector.to_string())
            .child(text.clone()),
        text,
    )
}

/// A dialog's styled title drawing `text`: a label read by its value, as
/// static text is, from which the toolkit's dialog also takes its name.
pub fn dialog_title(id: impl Into<ElementId>, text: impl Into<SharedString>) -> Stateful<Div> {
    let (id, raw) = (id.into(), text.into());
    let text: SharedString = match gitturtle_core::strip_bidi_controls(&raw) {
        std::borrow::Cow::Borrowed(_) => raw,
        std::borrow::Cow::Owned(cleaned) => cleaned.into(),
    };
    let selector = id.clone();
    let title = div()
        .id(id)
        .debug_selector(move || selector.to_string())
        .role(Role::Label)
        .aria_value(text.clone())
        .child(text);
    #[cfg(any(test, feature = "test-support"))]
    written::built(&title);
    title
}

/// What [`drawn_part`] reports for an element its ancestors leave none of
/// visible.
#[derive(Clone, Copy)]
pub enum Undrawn {
    /// Text: its whole layout, where it lies.
    Layout,
    /// A clipping container: a pixel beyond one of its corners, outside its
    /// layout along both axes and outside what is drawn, which leaves its
    /// children outside it ([`aside`]), and, wherever a corner allows,
    /// outside the bounds its nearest clipping ancestor reported, if any.
    Edge(Option<gpui::accesskit::Rect>),
}

thread_local! {
    /// The bounds each [`ClipsChildren`] that writes a node reported as it
    /// prepaints what it holds, innermost last.
    static CLIPS: std::cell::RefCell<Vec<gpui::accesskit::Rect>> =
        const { std::cell::RefCell::new(Vec::new()) };
}

/// A [`ClipsChildren`]'s entry on [`CLIPS`], removed when it has prepainted
/// what it holds.
struct Clipping;

impl Clipping {
    fn open(bounds: gpui::accesskit::Rect) -> Self {
        CLIPS.with(|clips| clips.borrow_mut().push(bounds));
        Self
    }

    /// The bounds the innermost open [`ClipsChildren`] reported.
    fn innermost() -> Option<gpui::accesskit::Rect> {
        CLIPS.with(|clips| clips.borrow().last().copied())
    }
}

impl Drop for Clipping {
    fn drop(&mut self) {
        CLIPS.with(|clips| clips.borrow_mut().pop());
    }
}

/// The part of `bounds`, an element's layout as it prepaints, that its
/// ancestors leave visible, in the physical window pixels of AccessKit's
/// bounds.
fn drawn_part(bounds: Bounds<Pixels>, window: &Window, undrawn: Undrawn) -> gpui::accesskit::Rect {
    let scale = window.scale_factor();
    drawn_rect(
        physical(bounds, scale),
        physical(window.content_mask().bounds, scale),
        f64::from(scale),
        undrawn,
    )
}

/// [`drawn_part`] of `laid_out` in `mask`, in physical pixels `pixel` wide.
pub fn drawn_rect(
    laid_out: gpui::accesskit::Rect,
    mask: gpui::accesskit::Rect,
    pixel: f64,
    undrawn: Undrawn,
) -> gpui::accesskit::Rect {
    let x = drawn_span(laid_out.x0, laid_out.x1, mask.x0, mask.x1, pixel);
    let y = drawn_span(laid_out.y0, laid_out.y1, mask.y0, mask.y1, pixel);
    match (x, y, undrawn) {
        (Some((x0, x1)), Some((y0, y1)), _) => gpui::accesskit::Rect { x0, y0, x1, y1 },
        (_, _, Undrawn::Layout) => laid_out,
        (_, _, Undrawn::Edge(clip)) => aside(laid_out, mask, pixel, clip),
    }
}

/// The part of `start..end` that `from..to` shows along one axis.
fn drawn_span(start: f64, end: f64, from: f64, to: f64, pixel: f64) -> Option<(f64, f64)> {
    let (low, high) = (start.max(from), end.min(to));
    if high <= low {
        None
    } else if high - low >= pixel {
        Some((low, high))
    } else if end > to {
        Some((to - pixel, to))
    } else if start < from {
        Some((from, from + pixel))
    } else {
        Some((low, high))
    }
}

/// Where a clipping container the mask shows none of reports itself, in
/// physical pixels `pixel` wide.
fn aside(
    laid_out: gpui::accesskit::Rect,
    mask: gpui::accesskit::Rect,
    pixel: f64,
    clip: Option<gpui::accesskit::Rect>,
) -> gpui::accesskit::Rect {
    use gpui::accesskit::Rect;
    let (left, right) = (
        (laid_out.x0 - pixel, laid_out.x0),
        (laid_out.x1, laid_out.x1 + pixel),
    );
    let (top, bottom) = (
        (laid_out.y0 - pixel, laid_out.y0),
        (laid_out.y1, laid_out.y1 + pixel),
    );
    let corners = [(left, top), (left, bottom), (right, top), (right, bottom)];
    let corner = |((x0, x1), (y0, y1)): ((f64, f64), (f64, f64))| Rect { x0, y0, x1, y1 };
    let clear = |beyond: &Rect| {
        beyond.intersect(mask).is_empty()
            && clip.is_none_or(|clip| beyond.intersect(clip).is_empty())
    };
    corners
        .into_iter()
        .map(corner)
        .find(clear)
        .unwrap_or_else(|| corner(corners[0]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// Under GPUI's test scheduler, `display_preferences` returns `None` rather
    /// than querying host macOS `NSWorkspace` settings, so `sync_preferences`
    /// with default `DisplayChoice::Follow` leaves test-set `reduce_motion` and
    /// `more_contrast` intact for both `true` and `false`, while explicit
    /// `On`/`Off` choices and `resolve()` against desktop values stay intact.
    #[gpui::test]
    fn test_scheduler_sync_preserves_test_reduce_motion_and_contrast(cx: &mut TestAppContext) {
        cx.update(|cx| {
            assert!(is_test_scheduler(cx));
            assert_eq!(display_preferences(cx), None);

            for before in [true, false] {
                cx.set_reduce_motion(before);
                appearance::set_more_contrast(before, cx);
                cx.set_global(DisplayChoices {
                    reduce_motion: DisplayChoice::Follow,
                    increase_contrast: DisplayChoice::Follow,
                });
                let changed = sync_preferences(cx);
                assert!(!changed, "Follow with no desktop answer reports no change");
                assert_eq!(
                    cx.reduce_motion(),
                    before,
                    "Follow must preserve test-set reduce_motion={before}"
                );
                assert_eq!(
                    appearance::more_contrast(cx),
                    before,
                    "Follow must preserve test-set more_contrast={before}"
                );
            }

            // Explicit On / Off choices still apply even without a desktop answer.
            cx.set_reduce_motion(false);
            appearance::set_more_contrast(false, cx);
            cx.set_global(DisplayChoices {
                reduce_motion: DisplayChoice::On,
                increase_contrast: DisplayChoice::On,
            });
            assert!(sync_preferences(cx));
            assert!(cx.reduce_motion());
            assert!(appearance::more_contrast(cx));

            cx.set_global(DisplayChoices {
                reduce_motion: DisplayChoice::Off,
                increase_contrast: DisplayChoice::Off,
            });
            assert!(sync_preferences(cx));
            assert!(!cx.reduce_motion());
            assert!(!appearance::more_contrast(cx));

            // Production resolution against live desktop answers is unchanged.
            let follow = DisplayChoices {
                reduce_motion: DisplayChoice::Follow,
                increase_contrast: DisplayChoice::Follow,
            };
            assert_eq!(
                resolve(
                    follow,
                    Some(DisplayPreferences {
                        reduce_motion: true,
                        increase_contrast: false,
                        reduce_transparency: true,
                    }),
                ),
                (Some(true), Some(false))
            );
            assert_eq!(
                resolve(
                    follow,
                    Some(DisplayPreferences {
                        reduce_motion: false,
                        increase_contrast: true,
                        reduce_transparency: false,
                    }),
                ),
                (Some(false), Some(true))
            );
        });
    }
}
