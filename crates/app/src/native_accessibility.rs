//! Native accessibility semantics, keyboard navigation, and local OS choices.
//! No setting is changed here: macOS display preferences are read on startup
//! and on workspace display-change notifications, Linux ones arrive with the
//! desktop observer's settings-portal snapshots (`desktop_text`), and either is
//! resolved with the person's Reduce motion and Increase contrast choices
//! into the toolkit's motion policy and More contrast. Foreground activation
//! remains a fallback read.
use crate::*;

#[cfg(any(target_os = "macos", test))]
mod display_changes;

pub(super) fn observe_display_preferences(
    window: &Window,
    cx: &mut Context<GitTurtle>,
) -> Option<Task<()>> {
    #[cfg(target_os = "macos")]
    {
        if is_test_scheduler(cx) {
            return None;
        }
        Some(display_changes::subscribe(window, cx))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (window, cx);
        None
    }
}

pub(crate) use gitturtle_ui::menu::*;

impl MenuHost for crate::GitTurtle {
    fn menu_snapshot(&self) -> MenuSnapshot {
        MenuSnapshot {
            running: self.operation_busy.is_some(),
            writing: self.write_unsettled(),
            paused: self.integration_state.is_some(),
            wait: self.menu_wait(),
            head: self
                .work_status
                .as_ref()
                .and_then(|status| status.head.clone()),
        }
    }
}

impl crate::GitTurtle {
    /// Why the items a write refuses wait now ([`MenuWait`]): the running
    /// write's label, or the refresh after it while its reload has yet to
    /// land, for as long as `write_unsettled` refuses them; `None` when
    /// nothing does.
    pub(crate) fn menu_wait(&self) -> Option<MenuWait> {
        self.operation_busy.map(MenuWait).or_else(|| {
            self.write_unsettled()
                .then_some(MenuWait(crate::workspace::REFRESHING_ROWS))
        })
    }

    /// [`Self::menu_wait`] for an item only a running write refuses, as a
    /// project row's Open project, which reads nothing the reload after the
    /// write changes.
    pub(crate) fn running_wait(&self) -> Option<MenuWait> {
        self.operation_busy.map(MenuWait)
    }
}

pub(crate) use gitturtle_ui::a11y::*;

/// The node the [`clips_children`] element with `id` wrote as it last
/// prepainted, with its role, clipping flag and visible bounds.
#[cfg(test)]
pub(crate) fn clipping_node(id: &str) -> Option<gpui::accesskit::Node> {
    written::get(id)
        .map(|written| written.node)
        .filter(|node| node.clips_children())
}

/// Forgets every node [`clipping_node`] would return, so that what a test
/// reads after its next draw comes from that draw.
#[cfg(test)]
pub(crate) fn forget_clipping_nodes() {
    written::forget();
}

/// Whether `bounds` is one pixel `pixel` across beyond a corner of `layout`,
/// outside it along both axes, as a container the window draws none of
/// reports itself ([`clips_children`]).
#[cfg(test)]
pub(crate) fn beyond_a_corner(
    bounds: gpui::accesskit::Rect,
    layout: gpui::accesskit::Rect,
    pixel: f64,
) -> bool {
    let at = |edge: f64, to: f64| (edge - to).abs() < 0.01;
    at(bounds.x1 - bounds.x0, pixel)
        && at(bounds.y1 - bounds.y0, pixel)
        && (at(bounds.x1, layout.x0) || at(bounds.x0, layout.x1))
        && (at(bounds.y1, layout.y0) || at(bounds.y0, layout.y1))
}

/// The rows among `rows`, by debug selector, that the last frame laid out
/// past a side of `list`, a [`clips_children`] container by element ID,
/// without a wrapper of their own, and how many of `rows` it laid out at
/// all. A list the window draws none of reports a pixel beyond a corner,
/// which lies outside each row within the list's width ([`aside`]); one
/// running on past a side, scrolled across the top or bottom, meets the
/// pixel beyond that corner, so AccessKit's filter would keep it and its
/// neighbours, though nothing of them is drawn. A row is wrapped where a
/// clipping wrapper inside `list` was laid out at its bounds.
#[cfg(test)]
pub(crate) fn rows_past_their_list(
    cx: &mut gpui::VisualTestContext,
    list: &str,
    rows: impl IntoIterator<Item = String>,
) -> (usize, Vec<String>) {
    let Some(layout) = written::get(list).and_then(|written| written.layout) else {
        return (0, Vec::new());
    };
    let wrapped: Vec<gpui::accesskit::Rect> = written::inside(list)
        .iter()
        .filter_map(|id| written::get(id))
        .filter(|written| written.node.clips_children())
        .filter_map(|written| written.layout)
        .collect();
    let scale = cx.update(|window, _| window.scale_factor());
    let at = |a: f64, b: f64| (a - b).abs() < 0.01;
    let (mut laid_out, mut past) = (0, Vec::new());
    for selector in rows {
        let Some(bounds) = cx.debug_bounds(selector.clone().leak()) else {
            continue;
        };
        laid_out += 1;
        let row = physical(bounds, scale);
        let within = row.x0 >= layout.x0 - 0.01 && row.x1 <= layout.x1 + 0.01;
        let is_wrapped = wrapped.iter().any(|wrapper| {
            at(wrapper.x0, row.x0)
                && at(wrapper.y0, row.y0)
                && at(wrapper.x1, row.x1)
                && at(wrapper.y1, row.y1)
        });
        if !within && !is_wrapped {
            past.push(format!(
                "{selector} at {row:?} runs past a side of {list} at {layout:?}, unwrapped"
            ));
        }
    }
    (laid_out, past)
}

/// A node an assistive technology reaches, as every AccessKit adapter
/// filters the tree (`accesskit_consumer::common_filter`).
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct Reachable {
    pub role: Role,
    pub label: Option<String>,
    /// The name the adapters announce: a label's value, otherwise its label
    /// (`accesskit_consumer::Node::label_comes_from_value`).
    pub name: Option<String>,
    pub bounds: Option<gpui::accesskit::Rect>,
    /// The bounds of the nearest node around it that clips its children.
    pub clip: Option<gpui::accesskit::Rect>,
    /// How the adapters announce it, its own or the nearest node's around
    /// it that says (`accesskit_consumer::Node::live`).
    pub live: gpui::accesskit::Live,
}

/// Every node an assistive technology reaches walking `update`'s tree from
/// its root through AccessKit's own filter, the one the AT-SPI, macOS and
/// Windows adapters apply, in tree order.
#[cfg(test)]
pub(crate) fn reachable(update: gpui::accesskit::TreeUpdate) -> Vec<Reachable> {
    use accesskit_consumer::{Node, Tree, common_filter};
    fn walk(node: Node<'_>, clip: Option<gpui::accesskit::Rect>, found: &mut Vec<Reachable>) {
        found.push(Reachable {
            role: node.role(),
            label: node.label(),
            name: if node.label_comes_from_value() {
                node.value()
            } else {
                node.label()
            },
            bounds: node.bounding_box(),
            clip,
            live: node.live(),
        });
        let clip = if node.clips_children() {
            node.bounding_box()
        } else {
            clip
        };
        for child in node.filtered_children(common_filter) {
            walk(child, clip, found);
        }
    }
    let tree = Tree::new(update, true);
    let mut found = Vec::new();
    walk(tree.state().root(), None, &mut found);
    found
}

impl GitTurtle {
    /// Shows the toolkit's motion policy and More contrast as
    /// [`sync_preferences`] left them: when More contrast differs from what
    /// this window's theme was last applied with, applies the theme again,
    /// once, and traces `gitturtle.contrast_apply_frame_ms` from `started`
    /// to the next frame; while motion is reduced, pauses GIF playback.
    /// Settings, where it shows, draws again, since its Reduce motion and
    /// Increase contrast rows say what the desktop asks.
    pub(super) fn show_display_preferences(
        &mut self,
        started: Option<std::time::Instant>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if appearance::more_contrast(cx) != self.applied_contrast {
            self.apply_appearance(window, cx);
            if let Some(start) = started {
                Self::trace_next_frame("contrast_apply_frame_ms", start, window);
            }
        }
        self.apply_motion_preferences(cx);
        if self.page == AppPage::Settings {
            self.notify_settings_page(cx);
        }
    }
}

pub(super) fn next_cursor(
    rows: &[NavRow],
    cursor: Option<usize>,
    forward: bool,
    boundary: bool,
) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    let navigable = |index: usize| !matches!(rows[index], NavRow::Section(..));
    let current = cursor.filter(|index| *index < rows.len() && navigable(*index));
    if current.is_none() && !boundary {
        return (0..rows.len()).find(|index| navigable(*index));
    }
    if boundary {
        if forward {
            (0..rows.len()).rev().find(|index| navigable(*index))
        } else {
            (0..rows.len()).find(|index| navigable(*index))
        }
    } else {
        let current = current.expect("validated cursor");
        if forward {
            ((current + 1)..rows.len())
                .find(|index| navigable(*index))
                .or(Some(current))
        } else {
            (0..current)
                .rev()
                .find(|index| navigable(*index))
                .or(Some(current))
        }
    }
}
impl GitTurtle {
    pub(super) fn move_navigation(
        &mut self,
        forward: bool,
        boundary: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != AppPage::Repository
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        self.nav_cursor = next_cursor(&self.nav_rows, self.nav_cursor, forward, boundary);
        if let Some(index) = self.nav_cursor {
            self.nav_scroll
                .scroll_to_item(index, ScrollStrategy::Center);
        }
        window.focus(&self.nav_focus, cx);
        cx.notify();
    }
    pub(super) fn expand_navigation(
        &mut self,
        expand: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let Some(index) = self.nav_cursor else {
            return;
        };
        let Some(row) = self.nav_rows.get(index).cloned() else {
            return;
        };
        if let NavRow::Folder { key, expanded, .. } = &row
            && *expanded != expand
        {
            if expand {
                self.expanded_folders.insert(key.clone());
            } else {
                self.expanded_folders.remove(key);
            }
            self.rebuild_navigation(cx);
            cx.notify();
            return;
        }
        if let NavRow::SectionToggle { key, expanded, .. } = &row
            && *expanded != expand
        {
            if expand {
                self.expanded_folders.insert((*key).to_owned());
            } else {
                self.expanded_folders.remove(*key);
            }
            self.rebuild_navigation(cx);
            cx.notify();
            return;
        }
        let (NavRow::Folder { depth, .. } | NavRow::Branch(_, depth)) = row else {
            return;
        };
        if expand {
            if matches!(self.nav_rows.get(index+1),Some(NavRow::Folder {depth:next,..})|Some(NavRow::Branch(_,next)) if *next>depth){self.move_navigation(true,false,window,cx);}
        }else if depth>0 && let Some(parent)=(0..index).rev().find(|index|matches!(self.nav_rows[*index],NavRow::Folder {depth:parent,..} if parent<depth)) {
            self.nav_cursor=Some(parent);self.nav_scroll.scroll_to_item(parent,ScrollStrategy::Center);cx.notify();
        }
    }
    pub(super) fn activate_navigation(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.page != AppPage::Repository
            || window.has_active_dialog(cx)
            || window.has_active_sheet(cx)
        {
            return;
        }
        let Some(row) = self.nav_rows.get(index).cloned() else {
            return;
        };
        self.nav_cursor = Some(index);
        self.limit = 500;
        match row {
            NavRow::Folder { key, .. } => {
                if !self.expanded_folders.remove(&key) {
                    self.expanded_folders.insert(key);
                }
                self.rebuild_navigation(cx);
            }
            NavRow::SectionToggle { key, .. } => {
                if !self.expanded_folders.remove(key) {
                    self.expanded_folders.insert(key.to_owned());
                }
                self.rebuild_navigation(cx);
            }
            NavRow::Tag(index) => {
                if let Some(tag) = self.tags.get(index).cloned() {
                    if tag.target_kind == "commit" {
                        self.jump_to_oid(tag.target_oid, window, cx);
                    } else {
                        self.open_tags(window, cx);
                    }
                    return;
                }
            }
            NavRow::Stash(_) => {
                self.open_stashes(window, cx);
                return;
            }
            NavRow::Submodule(index) => {
                if let (Some(root), Some(submodule)) =
                    (self.path.clone(), self.submodules.get(index).cloned())
                {
                    if submodule.state == gitturtle_core::SubmoduleState::Uninitialized {
                        self.operation_notice = Some(format!(
                            "Submodule {} is not initialized. Open its context menu to initialize or update.",
                            submodule.path.display()
                        ));
                        cx.notify();
                    } else {
                        let sub_path = root.join(&submodule.path);
                        self.open_repository_tab(sub_path, window, cx);
                    }
                    return;
                }
            }
            NavRow::All => {
                if let Some(path) = self.path.clone() {
                    self.open(path, None, window, cx);
                }
            }
            NavRow::Branch(index, _) => {
                if let Some(path) = self.path.clone() {
                    let branch = &self.branches[index];
                    self.open(
                        path,
                        Some((
                            branch.name.clone(),
                            worker::Scope::Branch {
                                name: branch.name.clone(),
                                remote: branch.remote,
                            },
                        )),
                        window,
                        cx,
                    );
                }
            }
            NavRow::Worktree(index) => {
                let tree = &self.worktrees[index];
                let path = tree.path.clone();
                let scope = Some((
                    tree.branch.clone().unwrap_or("Detached worktree".into()),
                    worker::Scope::Worktree { path: path.clone() },
                ));
                self.open(path, scope, window, cx);
            }
            NavRow::Section(..) => return,
        }
        window.focus(&self.nav_focus, cx);
        cx.notify();
    }
}

#[cfg(all(test, target_os = "linux"))]
pub(crate) mod atspi_state_tests;
#[cfg(test)]
mod control_tests;
#[cfg(test)]
mod dialog_tests;
#[cfg(test)]
mod input_tests;
#[cfg(test)]
pub(crate) mod menu_tests;
#[cfg(test)]
mod state_tests;
#[cfg(all(test, target_os = "linux"))]
mod text_runs_bench;

#[cfg(test)]
mod tests {
    use super::*;
    use core::prelude::v1::test;

    /// A long accessible text is cut between whole grapheme clusters, at
    /// each byte inside a letter with its combining marks, a ZWJ emoji
    /// sequence or a flag, still within its byte bound with the ellipsis.
    #[test]
    fn a_long_accessible_text_is_cut_between_whole_grapheme_clusters() {
        use crate::text_cut::tests::{CLUSTERS, assert_whole_prefix};
        let bound = super::ACCESSIBLE_TEXT_BYTES - '…'.len_utf8();
        for (case, cluster) in CLUSTERS {
            for inside in 1..cluster.len() {
                let text = format!("{}{cluster}{}", "a".repeat(bound - inside), "z".repeat(64));
                let shown = super::bounded_accessible_text(text.as_str());
                let kept = shown.strip_suffix('…').expect("a cut text");
                assert_whole_prefix(&text, kept, case);
                assert_eq!(kept.len(), bound - inside, "{case}");
            }
        }
        // One cluster past the bound keeps the bound's text, cut between
        // characters, rather than the ellipsis alone.
        let marks = format!("e{}", "\u{301}".repeat(50_000));
        let shown = super::bounded_accessible_text(marks.as_str());
        let kept = shown.strip_suffix('…').expect("a cut text");
        assert_eq!(kept, &marks[..marks.floor_char_boundary(bound)]);
    }
    #[gpui::test]
    fn rendered_buttons_report_disabled_and_tab_selection(cx: &mut TestAppContext) {
        use gpui::Element as _;
        use gpui_kit::base::Button as BaseButton;
        type Nodes = Arc<std::sync::Mutex<Vec<gpui::accesskit::Node>>>;
        struct Probe(Nodes);
        impl Render for Probe {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let nodes = self.0.clone();
                canvas(
                    move |_, window, cx| {
                        let mut capture = |id: &'static str, disabled, role, selected| {
                            let button = BaseButton::new(id)
                                .disabled(disabled)
                                .role(role)
                                .selected(selected)
                                .accessibility_label("Send review")
                                .on_click(|_, _, _| {});
                            let element = RenderOnce::render(button, window, cx).into_element();
                            let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
                            element.write_a11y_info(&mut node);
                            node
                        };
                        *nodes.lock().unwrap() = vec![
                            capture("enabled", false, Role::Button, false),
                            capture("disabled", true, Role::Button, false),
                            capture("selected-tab", false, Role::Tab, true),
                            capture("unselected-tab", false, Role::Tab, false),
                            capture("selected-button", false, Role::Button, true),
                        ];
                    },
                    |_, _, _, _| {},
                )
            }
        }
        let nodes: Nodes = Arc::new(std::sync::Mutex::new(Vec::new()));
        let observed = nodes.clone();
        let (_, cx) = cx.add_window_view(move |_, _| Probe(nodes));
        cx.update(|window, cx| {
            window.draw(cx).clear(cx);
        });
        let nodes = observed.lock().unwrap();
        let [
            enabled,
            disabled,
            selected_tab,
            unselected_tab,
            selected_button,
        ] = nodes.as_slice()
        else {
            panic!("five rendered nodes expected");
        };
        assert_eq!(enabled.role(), Role::Button);
        assert_eq!(disabled.role(), Role::Button);
        assert_eq!(enabled.label(), Some("Send review"));
        assert_eq!(disabled.label(), Some("Send review"));
        assert!(!enabled.is_disabled());
        assert!(disabled.is_disabled());
        assert!(enabled.supports_action(gpui::accesskit::Action::Click));
        assert!(!disabled.supports_action(gpui::accesskit::Action::Click));
        assert_eq!(selected_tab.role(), Role::Tab);
        assert_eq!(unselected_tab.role(), Role::Tab);
        assert_eq!(selected_tab.is_selected(), Some(true));
        assert_eq!(unselected_tab.is_selected(), Some(false));
        assert_eq!(selected_tab.toggled(), None);
        assert_eq!(unselected_tab.toggled(), None);
        assert_eq!(selected_button.is_selected(), None);
        assert_eq!(selected_button.toggled(), None);
    }

    #[gpui::test]
    fn focus_traps_preserve_named_dialog_and_group_semantics(cx: &mut TestAppContext) {
        use gpui::Element as _;
        use gpui_kit::base::FocusTrapElement as _;
        cx.update(|cx| {
            let focus = cx.focus_handle();
            for role in [Role::Dialog, Role::AlertDialog, Role::Group] {
                let element = div()
                    .id("captured-dialog")
                    .role(role)
                    .aria_label("Review captured destination")
                    .aria_description("Only this reviewed repository is affected")
                    .focus_trap("dialog-trap", &focus);
                let mut node = gpui::accesskit::Node::new(element.a11y_role().unwrap());
                element.write_a11y_info(&mut node);
                assert_eq!(node.role(), role);
                assert_eq!(node.label(), Some("Review captured destination"));
                assert_eq!(
                    node.description(),
                    Some("Only this reviewed repository is affected")
                );
                assert_eq!(node.is_modal(), role != Role::Group);
            }
        });
    }

    #[test]
    fn navigator_skips_sections_stops_at_bounds_and_recovers_removed_cursor() {
        let rows = vec![
            NavRow::All,
            NavRow::Section("Branches", 2),
            NavRow::Branch(0, 0),
            NavRow::Branch(1, 0),
        ];
        assert_eq!(next_cursor(&rows, Some(0), true, false), Some(2));
        assert_eq!(next_cursor(&rows, Some(2), false, false), Some(0));
        assert_eq!(next_cursor(&rows, Some(3), true, false), Some(3));
        assert_eq!(next_cursor(&rows, Some(2), false, true), Some(0));
        assert_eq!(next_cursor(&rows, Some(0), true, true), Some(3));
        assert_eq!(next_cursor(&rows, Some(99), false, false), Some(0));
        assert_eq!(next_cursor(&rows, None, true, false), Some(0));
        assert_eq!(next_cursor(&[], None, true, false), None);
    }

    /// A line drawn as an assertive live region and drawn again without
    /// one is no longer one: neither what it asks to announce nor the node
    /// its wrapper records keeps the earlier draw's flags, as each window
    /// draw starts the live regions afresh.
    #[gpui::test]
    fn a_line_drawn_again_without_a_live_region_announces_nothing(cx: &mut TestAppContext) {
        struct Line(std::rc::Rc<std::cell::Cell<bool>>);
        impl Render for Line {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                written::draw_begins();
                let line = text("probe-line", "Could not save").role(Role::Alert);
                if self.0.get() {
                    line.assertive().into_any_element()
                } else {
                    line.into_any_element()
                }
            }
        }
        let live = std::rc::Rc::new(std::cell::Cell::new(true));
        let shown = live.clone();
        let (view, cx) = cx.add_window_view(move |_, _| Line(shown));
        let draw = |cx: &mut VisualTestContext| {
            view.update(cx, |_, cx| cx.notify());
            cx.update(|window, cx| window.draw(cx).clear(cx));
        };
        written::forget();
        draw(cx);
        assert_eq!(
            written::announced("probe-line"),
            Some(written::Announced::ASSERTIVE)
        );
        let node = written::get("probe-line")
            .expect("the line is recorded")
            .node;
        assert_eq!(node.live(), Some(gpui::accesskit::Live::Assertive));

        live.set(false);
        draw(cx);
        assert_eq!(written::announced("probe-line"), None);
        let node = written::get("probe-line")
            .expect("the line is recorded")
            .node;
        assert_eq!(node.live(), None, "no earlier flag reaches the node");
        assert!(!node.is_live_atomic());
    }

    /// A list the body draws none of, ending exactly on the body's top fold
    /// or starting exactly on its bottom one, reports a pixel beyond its top
    /// left corner, outside itself and the body, so AccessKit's filter, which
    /// keeps the list as the child past the fold beside a line the body
    /// draws, reaches none of its rows: not the rows it runs on with past its
    /// foot, nor its wrapped rows, which clip what they hold and report a
    /// pixel of their own, clear of the list's: the first row, whose top left
    /// corner is the list's, beyond its bottom left one.
    /// With no gap at all between the list and the
    /// body, the list's pixel lay against the fold, inside the list: y 99–100
    /// for a list at y 0–100 over a body from 100, at scale 1, so the filter
    /// kept the row ending there and the one before it, reachable and
    /// activatable though nothing of them is drawn; below, the pixel covered
    /// the first row. Against the list's far edge instead, it met the rows
    /// the list runs on with past its foot.
    #[gpui::test]
    fn a_list_on_the_fold_reaches_none_of_its_rows(cx: &mut TestAppContext) {
        const ROWS: usize = 8;
        struct Fold {
            below: bool,
        }
        impl Render for Fold {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                // Eight rows of 30 px in a list 100 px tall, which runs on
                // past its foot, the fourth across it; every other row,
                // from the first, is wrapped, as History's are, and reports
                // what the list draws of it.
                let rows = (0..ROWS).map(|index| {
                    let row = div()
                        .id(ElementId::Name(format!("fold-row-{index}").into()))
                        .debug_selector(move || format!("fold-row-{index}"))
                        .role(Role::Button)
                        .aria_label(format!("Row {index}"))
                        .h(px(30.))
                        .flex_shrink_0();
                    if index % 2 == 0 {
                        clips_children(row).into_any_element()
                    } else {
                        row.into_any_element()
                    }
                });
                // Out of flow, ending on the body's top or starting on its
                // bottom.
                let list = clips_children(
                    div()
                        .id("fold-list")
                        .debug_selector(|| "fold-list".into())
                        .role(Role::ListBox)
                        .aria_label("Rows")
                        .absolute()
                        .left_0()
                        .top(if self.below { px(200.) } else { px(-100.) })
                        .w(px(100.))
                        .h(px(100.))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .children(rows),
                )
                .into_any_element();
                let line = text("fold-line", "Drawn").h(px(20.)).into_any_element();
                // The tree holds the list beside the line, on the side of
                // the fold it lies past.
                let children = if self.below {
                    [line, list]
                } else {
                    [list, line]
                };
                div().size_full().pt(px(100.)).child(clips_children(
                    div()
                        .id("fold-body")
                        .debug_selector(|| "fold-body".into())
                        .aria_label("Body")
                        .relative()
                        .w(px(100.))
                        .h(px(200.))
                        .overflow_hidden()
                        .children(children),
                ))
            }
        }

        for below in [false, true] {
            let (_view, cx) = cx.add_window_view(move |_, _| Fold { below });
            written::forget();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let scale = cx.update(|window, _| f64::from(window.scale_factor()));
            let physical = |bounds: Bounds<Pixels>| super::physical(bounds, scale as f32);
            let at = if below { "below" } else { "above" };
            let body = physical(cx.debug_bounds("fold-body").expect("the body"));
            let layout = physical(cx.debug_bounds("fold-list").expect("the list"));
            assert_eq!(
                if below { layout.y0 } else { layout.y1 },
                if below { body.y1 } else { body.y0 },
                "{at}: the list {layout:?} lies on the body's {body:?} fold"
            );
            let last = physical(cx.debug_bounds("fold-row-7").expect("the last row"));
            assert!(
                last.y0 >= layout.y1,
                "{at}: the list runs on past its foot to {last:?}"
            );
            let reported = clipping_node("fold-list")
                .and_then(|node| node.bounds())
                .expect("the list clips its rows");

            // The body holds the line and the list, in the order it draws
            // them, and the list its rows.
            let line = written::get("fold-line").expect("the line").node;
            let assembly = written::Assembly::default().written("fold-body", None);
            let mut assembly = if below {
                assembly
                    .node("fold-line", line, Some("fold-body"))
                    .written("fold-list", None)
            } else {
                assembly
                    .written("fold-list", None)
                    .node("fold-line", line, Some("fold-body"))
            };
            for index in 0..ROWS {
                let key = format!("fold-row-{index}");
                assembly = if index % 2 == 0 {
                    assembly.written(&key, None)
                } else {
                    let mut row = gpui::accesskit::Node::new(Role::Button);
                    row.set_label(format!("Row {index}"));
                    row.set_bounds(physical(
                        cx.debug_bounds(key.clone().leak()).expect("the row"),
                    ));
                    assembly.node(&key, row, Some("fold-list"))
                };
            }
            let window = cx.update(|window, _| {
                physical(Bounds::new(point(px(0.), px(0.)), window.viewport_size()))
            });
            let found = reachable(assembly.tree(window, None));
            assert!(
                found
                    .iter()
                    .any(|node| node.label.as_deref() == Some("Rows")),
                "{at}: AccessKit's filter keeps the list as the child past the fold: {found:?}"
            );
            let rows: Vec<_> = found
                .iter()
                .filter(|node| node.role == Role::Button)
                .collect();
            assert!(
                rows.is_empty(),
                "{at}: the body draws no row, yet {rows:?} are reached in the list's {reported:?}"
            );
            assert!(
                beyond_a_corner(reported, layout, scale)
                    && (reported.x1 - layout.x0).abs() < 0.01
                    && (reported.y1 - layout.y0).abs() < 0.01
                    && reported.intersect(body).is_empty(),
                "{at}: the list reports {reported:?}, not a pixel beyond the top left corner of \
                 its {layout:?}, outside the body's {body:?}"
            );
            for index in (0..ROWS).step_by(2) {
                let row = clipping_node(&format!("fold-row-{index}"))
                    .and_then(|node| node.bounds())
                    .expect("the wrapped row clips what it holds");
                assert!(
                    row.intersect(reported).is_empty(),
                    "{at}: row {index} reports {row:?}, clear of the list's {reported:?}"
                );
            }
        }
    }

    /// [`drawn_rect`] reports a container the mask shows none of as a pixel
    /// beyond one of its corners, outside its extent along both axes, at
    /// either scale: its top left, or, where that would meet the mask or the
    /// bounds its nearest clipping ancestor reported, the first of its bottom
    /// left, top right and bottom right that meets neither.
    #[test]
    fn an_undrawn_container_reports_a_pixel_beyond_a_corner() {
        use gpui::accesskit::Rect;
        let rect = |x0, y0, x1, y1| Rect { x0, y0, x1, y1 };
        let mask = rect(0., 200., 600., 600.);
        for (pixel, layout, clip, expected) in [
            // On the fold above, at scale 1 and 2, and less than a pixel
            // or more than one above it: beyond its top left corner.
            (
                1.,
                rect(0., 100., 100., 200.),
                None,
                rect(-1., 99., 0., 100.),
            ),
            (2., rect(10., 0., 110., 200.), None, rect(8., -2., 10., 0.)),
            (2., rect(10., 0., 110., 199.), None, rect(8., -2., 10., 0.)),
            (1., rect(0., 0., 100., 190.), None, rect(-1., -1., 0., 0.)),
            // On the fold below, and less than a pixel below it, where the
            // top left would lie in the mask: beyond its bottom left corner.
            // More than a pixel below, or at the mask's left edge: its top
            // left.
            (
                1.,
                rect(10., 600., 110., 700.),
                None,
                rect(9., 700., 10., 701.),
            ),
            (
                2.,
                rect(10., 601., 110., 800.),
                None,
                rect(8., 800., 10., 802.),
            ),
            (
                1.,
                rect(10., 700., 110., 800.),
                None,
                rect(9., 699., 10., 700.),
            ),
            (
                1.,
                rect(0., 600., 100., 700.),
                None,
                rect(-1., 599., 0., 600.),
            ),
            // Past the right side, on its fold, where both left corners lie
            // in the mask: beyond its top right corner. Beyond that fold, or
            // past the left side: its top left.
            (
                1.,
                rect(600., 300., 700., 400.),
                None,
                rect(700., 299., 701., 300.),
            ),
            (
                1.,
                rect(700., 300., 800., 400.),
                None,
                rect(699., 299., 700., 300.),
            ),
            (
                1.,
                rect(-100., 300., 0., 400.),
                None,
                rect(-101., 299., -100., 300.),
            ),
            // Starting at the top left corner of a list on the fold above,
            // whose pixel lies beyond that corner: beyond its bottom left.
            (
                1.,
                rect(0., 100., 100., 130.),
                Some(rect(-1., 99., 0., 100.)),
                rect(-1., 130., 0., 131.),
            ),
            // With its head half a pixel under a drawn list's 1 px bottom
            // border, where the pixel beyond its top left corner would lie in
            // the list's left border, which the list's bounds hold and the
            // mask leaves out: beyond its bottom left, below the list.
            (
                1.,
                rect(0., 600.5, 600., 630.),
                Some(rect(-1., 199., 601., 601.)),
                rect(-1., 630., 0., 631.),
            ),
            // On the right fold, where the top right corner would meet the
            // clip: beyond its bottom right.
            (
                1.,
                rect(600., 300., 700., 400.),
                Some(rect(695., 290., 710., 310.)),
                rect(700., 400., 701., 401.),
            ),
        ] {
            let drawn = drawn_rect(layout, mask, pixel, Undrawn::Edge(clip));
            assert_eq!(
                drawn, expected,
                "{layout:?} in {mask:?} at {pixel} px a pixel, in {clip:?}"
            );
            assert!(
                drawn.intersect(layout).is_empty()
                    && drawn.intersect(mask).is_empty()
                    && clip.is_none_or(|clip| drawn.intersect(clip).is_empty()),
                "{drawn:?} lies outside {layout:?}, {mask:?} and {clip:?}"
            );
        }

        // Collapsed to no height inside the mask, as a `flex_1().min_h_0()`
        // list can be, with every corner's pixel in the mask: beyond its top
        // left corner all the same, outside its extent but inside the mask.
        let collapsed = rect(10., 300., 110., 300.);
        let drawn = drawn_rect(collapsed, mask, 1., Undrawn::Edge(None));
        assert_eq!(
            drawn,
            rect(9., 299., 10., 300.),
            "{collapsed:?} in {mask:?}"
        );
        assert!(
            !drawn.intersect(mask).is_empty(),
            "{drawn:?} lies in {mask:?}"
        );
    }

    /// A wrapped row that a list scrolled down draws none of, with only its
    /// foot under the list's 1 px top border, or only its head under its
    /// bottom border, reports bounds outside the list's, so AccessKit's
    /// filter keeps it only as the neighbour of the nearest row drawn, not
    /// the row past it as its neighbour, and AT-SPI reads it as off screen.
    /// GPUI draws the rows inside the list's bounds less its border, and the
    /// list reports its bounds whole: both strips beside the row lay in the
    /// list's side borders, inside those bounds, so the filter measured the
    /// row inside the list, kept the row past it too, and AT-SPI read the
    /// row as showing. Under the bottom border the pixel beyond the row's
    /// top left corner lies in the left border, inside the list, so the row
    /// takes the one beyond its bottom left, below the list.
    #[gpui::test]
    fn a_row_under_its_lists_border_lies_outside_the_list(cx: &mut TestAppContext) {
        const ROWS: usize = 8;
        struct Bordered {
            scroll: ScrollHandle,
        }
        impl Render for Bordered {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let rows = (0..ROWS).map(|index| {
                    clips_children(
                        div()
                            .id(ElementId::Name(format!("bordered-row-{index}").into()))
                            .debug_selector(move || format!("bordered-row-{index}"))
                            .role(Role::Button)
                            .aria_label(format!("Row {index}"))
                            .h(px(30.))
                            .flex_shrink_0(),
                    )
                });
                div().size_full().p(px(50.)).child(clips_children(
                    div()
                        .id("bordered-list")
                        .debug_selector(|| "bordered-list".into())
                        .role(Role::ListBox)
                        .aria_label("Rows")
                        .w(px(100.))
                        .h(px(100.))
                        .border_1()
                        .border_color(rgb(0x000000))
                        .overflow_scroll()
                        .track_scroll(&self.scroll)
                        .flex()
                        .flex_col()
                        .children(rows),
                ))
            }
        }

        // The rows start under the border; 60.5 px down, the second row
        // ends half a pixel inside it.
        let scroll = ScrollHandle::new();
        scroll.set_offset(point(px(0.), px(-60.5)));
        let (_view, cx) = cx.add_window_view({
            let scroll = scroll.clone();
            move |_, _| Bordered { scroll }
        });
        written::forget();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let scale = cx.update(|window, _| f64::from(window.scale_factor()));
        let physical = |bounds: Bounds<Pixels>| super::physical(bounds, scale as f32);
        let layout = physical(cx.debug_bounds("bordered-list").expect("the list"));
        let row = physical(cx.debug_bounds("bordered-row-1").expect("the second row"));
        assert!(
            row.y1 > layout.y0 && row.y1 < layout.y0 + scale && row.x0 > layout.x0,
            "the second row {row:?} ends inside the list's {layout:?} top border"
        );
        let list = clipping_node("bordered-list")
            .and_then(|node| node.bounds())
            .expect("the list clips its rows");
        assert_eq!(list, layout, "the list is drawn whole");
        let reported = clipping_node("bordered-row-1")
            .and_then(|node| node.bounds())
            .expect("the wrapped row clips what it holds");
        assert!(
            reported.intersect(list).is_empty(),
            "the second row, drawn nowhere, reports {reported:?} inside the list's {list:?}"
        );

        let assembly = || {
            (0..ROWS).fold(written::Assembly::default(), |assembly, index| {
                assembly.written(&format!("bordered-row-{index}"), None)
            })
        };
        let window = cx.update(|window, _| {
            physical(Bounds::new(point(px(0.), px(0.)), window.viewport_size()))
        });
        let found = reachable(assembly().tree(window, None));
        let rows: Vec<_> = found
            .iter()
            .filter(|node| node.role == Role::Button)
            .filter_map(|node| node.label.clone())
            .collect();
        assert!(
            rows.starts_with(&["Row 1".to_string(), "Row 2".to_string()]),
            "AccessKit's filter keeps the second row as the first drawn row's neighbour, and \
             not the first row: {rows:?}"
        );

        #[cfg(target_os = "linux")]
        {
            use accesskit_atspi_common::State;
            let found = atspi_state_tests::reached(assembly().tree(window, None));
            let row = found
                .iter()
                .find(|node| node.name == "Row 1")
                .expect("AT-SPI reaches the second row");
            assert!(
                row.state.contains(State::Visible) && !row.state.contains(State::Showing),
                "the second row is visible but off screen: {row:?}"
            );
        }

        // 21.5 px down, the fifth row starts half a pixel inside the bottom
        // border.
        scroll.set_offset(point(px(0.), px(-21.5)));
        written::forget();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let row = physical(cx.debug_bounds("bordered-row-4").expect("the fifth row"));
        assert!(
            row.y0 < layout.y1 && row.y0 > layout.y1 - scale && row.x0 > layout.x0,
            "the fifth row {row:?} starts inside the list's {layout:?} bottom border"
        );
        let reported = clipping_node("bordered-row-4")
            .and_then(|node| node.bounds())
            .expect("the wrapped row clips what it holds");
        assert!(
            reported.intersect(list).is_empty(),
            "the fifth row, drawn nowhere, reports {reported:?} inside the list's {list:?}"
        );
        let found = reachable(assembly().tree(window, None));
        let rows: Vec<_> = found
            .iter()
            .filter(|node| node.role == Role::Button)
            .filter_map(|node| node.label.clone())
            .collect();
        assert_eq!(
            rows,
            (0..5)
                .map(|index| format!("Row {index}"))
                .collect::<Vec<_>>(),
            "AccessKit's filter keeps the fifth row as the last drawn row's neighbour, and not \
             the sixth"
        );

        #[cfg(target_os = "linux")]
        {
            use accesskit_atspi_common::State;
            let found = atspi_state_tests::reached(assembly().tree(window, None));
            let row = found
                .iter()
                .find(|node| node.name == "Row 4")
                .expect("AT-SPI reaches the fifth row");
            assert!(
                row.state.contains(State::Visible) && !row.state.contains(State::Showing),
                "the fifth row is visible but off screen: {row:?}"
            );
        }
    }

    /// A list scrolled down that lies wholly beside what its body draws, and
    /// a row of items scrolled sideways that lies wholly above or below it,
    /// report a pixel beyond a corner, outside the body, so AccessKit's
    /// filter, which keeps each as the child past the body's fold beside a
    /// line the body draws, reaches none of what they hold, those scrolled
    /// past their leading edge included. A strip along
    /// the container's own extent beside its leading edge across the fold
    /// met them: beside the list's top, the row scrolled to end on that top,
    /// which the filter kept with the rows before and after it; beside the
    /// row's left, the item scrolled to end on that left, with its
    /// neighbours.
    #[gpui::test]
    fn a_scrolled_container_past_a_fold_reaches_none_of_its_children(cx: &mut TestAppContext) {
        const ITEMS: usize = 10;
        #[derive(Clone, Copy, Debug, PartialEq)]
        enum Past {
            Side,
            Above,
            Below,
        }
        struct Folded {
            past: Past,
            scroll: ScrollHandle,
        }
        impl Render for Folded {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                let vertical = self.past == Past::Side;
                // Ten items of 30 px in a container 100 px long, scrolled
                // 150 px along it: the fifth ends on its leading edge.
                let items = (0..ITEMS).map(|index| {
                    let item = div()
                        .id(ElementId::Name(format!("folded-item-{index}").into()))
                        .debug_selector(move || format!("folded-item-{index}"))
                        .role(Role::Button)
                        .aria_label(format!("Item {index}"))
                        .flex_shrink_0();
                    if vertical {
                        item.h(px(30.))
                    } else {
                        item.w(px(30.))
                    }
                });
                let container = div()
                    .id("folded")
                    .debug_selector(|| "folded".into())
                    .role(Role::ListBox)
                    .aria_label("Items")
                    .absolute()
                    .w(px(100.))
                    .h(px(100.))
                    .flex()
                    .track_scroll(&self.scroll)
                    .children(items);
                let container = match self.past {
                    // On the body's right fold, beside it.
                    Past::Side => container
                        .left(px(100.))
                        .top(px(50.))
                        .flex_col()
                        .overflow_y_scroll(),
                    // Ending on the body's top fold, or starting on its
                    // bottom one.
                    Past::Above => container.left_0().top(px(-100.)).overflow_x_scroll(),
                    Past::Below => container.left_0().top(px(200.)).overflow_x_scroll(),
                };
                let container = clips_children(container).into_any_element();
                let line = text("folded-line", "Drawn").h(px(20.)).into_any_element();
                // The tree holds the container beside the line.
                let children = if self.past == Past::Above {
                    [container, line]
                } else {
                    [line, container]
                };
                div().size_full().p(px(100.)).child(clips_children(
                    div()
                        .id("folded-body")
                        .debug_selector(|| "folded-body".into())
                        .aria_label("Body")
                        .relative()
                        .w(px(100.))
                        .h(px(200.))
                        .overflow_hidden()
                        .children(children),
                ))
            }
        }

        for past in [Past::Side, Past::Above, Past::Below] {
            let scroll = ScrollHandle::new();
            scroll.set_offset(if past == Past::Side {
                point(px(0.), px(-150.))
            } else {
                point(px(-150.), px(0.))
            });
            let (_view, cx) = cx.add_window_view(move |_, _| Folded { past, scroll });
            written::forget();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let scale = cx.update(|window, _| f64::from(window.scale_factor()));
            let physical = |bounds: Bounds<Pixels>| super::physical(bounds, scale as f32);
            let at = format!("{past:?}");
            let body = physical(cx.debug_bounds("folded-body").expect("the body"));
            let layout = physical(cx.debug_bounds("folded").expect("the container"));
            let fifth = physical(cx.debug_bounds("folded-item-4").expect("the fifth item"));
            let (on_fold, scrolled) = match past {
                Past::Side => (layout.x0 == body.x1, fifth.y1 == layout.y0),
                Past::Above => (layout.y1 == body.y0, fifth.x1 == layout.x0),
                Past::Below => (layout.y0 == body.y1, fifth.x1 == layout.x0),
            };
            assert!(
                on_fold && scrolled,
                "{at}: the container {layout:?} lies on the body's {body:?} fold, scrolled so \
                 that the fifth item {fifth:?} ends on its leading edge"
            );
            let reported = clipping_node("folded")
                .and_then(|node| node.bounds())
                .expect("the container clips its items");

            // The body holds the line and the container, in the order it
            // draws them, and the container its items.
            let line = written::get("folded-line").expect("the line").node;
            let assembly = written::Assembly::default().written("folded-body", None);
            let mut assembly = if past == Past::Above {
                assembly
                    .written("folded", None)
                    .node("folded-line", line, Some("folded-body"))
            } else {
                assembly
                    .node("folded-line", line, Some("folded-body"))
                    .written("folded", None)
            };
            for index in 0..ITEMS {
                let key = format!("folded-item-{index}");
                let mut item = gpui::accesskit::Node::new(Role::Button);
                item.set_label(format!("Item {index}"));
                item.set_bounds(physical(
                    cx.debug_bounds(key.clone().leak()).expect("the item"),
                ));
                assembly = assembly.node(&key, item, Some("folded"));
            }
            let window = cx.update(|window, _| {
                physical(Bounds::new(point(px(0.), px(0.)), window.viewport_size()))
            });
            let found = reachable(assembly.tree(window, None));
            assert!(
                found
                    .iter()
                    .any(|node| node.label.as_deref() == Some("Items")),
                "{at}: AccessKit's filter keeps the container as the child past the fold: \
                 {found:?}"
            );
            let items: Vec<_> = found
                .iter()
                .filter(|node| node.role == Role::Button)
                .collect();
            assert!(
                items.is_empty(),
                "{at}: the body draws no item, yet {items:?} are reached in the container's \
                 {reported:?}"
            );
            // The top left corner, or, on the body's right fold, where that
            // one would lie in the body, the top right.
            let side = if past == Past::Side {
                (reported.x0 - layout.x1).abs()
            } else {
                (reported.x1 - layout.x0).abs()
            };
            assert!(
                beyond_a_corner(reported, layout, scale)
                    && side < 0.01
                    && (reported.y1 - layout.y0).abs() < 0.01
                    && reported.intersect(body).is_empty(),
                "{at}: the container reports {reported:?}, not a pixel beyond the top corner of \
                 its {layout:?} outside the body's {body:?}"
            );
        }
    }

    /// An alert says its text as both its name and its value, announced at
    /// once: AT-SPI announces a new live node's name and macOS its value,
    /// so an alert named alone, as every one but the forms' refusal lines
    /// and the narrow rail's refusal was, could go unheard on macOS.
    #[gpui::test]
    fn an_alert_is_named_and_valued_by_its_text(cx: &mut TestAppContext) {
        struct Line;
        impl Render for Line {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                written::draw_begins();
                recorded(div().id("probe-alert").alert("Could not save"))
            }
        }
        let (_, cx) = cx.add_window_view(|_, _| Line);
        written::forget();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(
            written::announced("probe-alert"),
            Some(written::Announced::ASSERTIVE)
        );
        let node = written::get("probe-alert")
            .expect("the alert is recorded")
            .node;
        assert_eq!(node.role(), Role::Alert);
        assert_eq!(
            (node.label(), node.value()),
            (Some("Could not save"), Some("Could not save"))
        );
    }
}

/// The person's display choices resolved with the desktop's answer
/// ([`sync_preferences`]) and shown by a window
/// ([`GitTurtle::show_display_preferences`]).
#[cfg(test)]
mod display_choice_tests {
    use super::*;
    use crate::preferences::DisplayChoice::{self, Follow, Off, On};
    use core::prelude::v1::test;

    /// Each choice with each desktop answer (asks, does not ask, has not
    /// answered) and what it resolves to; `None` leaves the preference as
    /// it is.
    const TABLE: [(DisplayChoice, Option<bool>, Option<bool>); 9] = [
        (Follow, Some(true), Some(true)),
        (Follow, Some(false), Some(false)),
        (Follow, None, None),
        (On, Some(true), Some(true)),
        (On, Some(false), Some(true)),
        (On, None, Some(true)),
        (Off, Some(true), Some(false)),
        (Off, Some(false), Some(false)),
        (Off, None, Some(false)),
    ];

    /// The desktop's answer: reduced motion as `motion` asks and more
    /// contrast as `contrast` asks, or no answer when both are `None`.
    fn desktop(motion: Option<bool>, contrast: Option<bool>) -> Option<DisplayPreferences> {
        motion
            .zip(contrast)
            .map(|(motion, contrast)| DisplayPreferences {
                reduce_motion: motion,
                increase_contrast: contrast,
                reduce_transparency: motion,
            })
    }

    /// Every row of the table for each preference, beside every row for the
    /// other one, so each reads only its own choice and its own answer.
    #[test]
    fn each_choice_resolves_with_each_desktop_answer() {
        for (motion, motion_desktop, motion_resolved) in TABLE {
            for (contrast, contrast_desktop, contrast_resolved) in TABLE {
                if motion_desktop.is_some() != contrast_desktop.is_some() {
                    continue;
                }
                let choices = DisplayChoices {
                    reduce_motion: motion,
                    increase_contrast: contrast,
                };
                assert_eq!(
                    resolve(choices, desktop(motion_desktop, contrast_desktop)),
                    (motion_resolved, contrast_resolved),
                    "{motion:?} motion with {motion_desktop:?}, {contrast:?} contrast with \
                     {contrast_desktop:?}"
                );
            }
        }
    }

    /// Linux: the same table through `sync_preferences`, with the desktop's
    /// answer from a snapshot or none yet, from reduced motion and More
    /// contrast both off and both on: the toolkit's motion policy and More
    /// contrast take the resolved values, a desktop without an answer leaves
    /// a followed preference as it was (a test's reduced motion set by hand
    /// stays), and it reports a change of More contrast exactly when there
    /// was one.
    #[cfg(target_os = "linux")]
    #[gpui::test]
    fn sync_applies_each_choice_with_each_desktop_answer(cx: &mut TestAppContext) {
        for (motion, motion_desktop, motion_resolved) in TABLE {
            for (contrast, contrast_desktop, contrast_resolved) in TABLE {
                if motion_desktop.is_some() != contrast_desktop.is_some() {
                    continue;
                }
                for before in [false, true] {
                    let at = format!(
                        "{motion:?} motion with {motion_desktop:?}, {contrast:?} contrast with \
                         {contrast_desktop:?}, from {before}"
                    );
                    cx.update(|cx| {
                        match desktop(motion_desktop, contrast_desktop) {
                            Some(answer) => {
                                store_desktop_preferences(answer, cx);
                            }
                            None if cx.has_global::<DesktopDisplay>() => {
                                cx.remove_global::<DesktopDisplay>();
                            }
                            None => {}
                        }
                        cx.set_reduce_motion(before);
                        appearance::set_more_contrast(before, cx);
                        cx.set_global(DisplayChoices {
                            reduce_motion: motion,
                            increase_contrast: contrast,
                        });
                        let changed = sync_preferences(cx);
                        assert_eq!(
                            cx.reduce_motion(),
                            motion_resolved.unwrap_or(before),
                            "{at}: reduced motion"
                        );
                        let more = contrast_resolved.unwrap_or(before);
                        assert_eq!(appearance::more_contrast(cx), more, "{at}: More contrast");
                        assert_eq!(changed, more != before, "{at}: the reported change");
                    });
                }
            }
        }
    }

    /// The person's choice applied as Settings applies it: kept for
    /// `sync_preferences`, resolved, and shown in the window.
    fn choose(
        app: &Entity<GitTurtle>,
        motion: DisplayChoice,
        contrast: DisplayChoice,
        cx: &mut VisualTestContext,
    ) {
        cx.update(|window, cx| {
            app.update(cx, |app, cx| {
                app.settings.reduce_motion = motion;
                app.settings.increase_contrast = contrast;
                set_display_choices(&app.settings, cx);
                sync_preferences(cx);
                app.show_display_preferences(None, window, cx);
                cx.notify();
            })
        });
    }

    /// Linux: a desktop snapshot's display preferences, applied as the
    /// desktop observer applies them (`desktop_text::apply`).
    #[cfg(target_os = "linux")]
    fn snapshot(answer: DisplayPreferences, cx: &mut VisualTestContext) {
        cx.update(|_, cx| {
            if store_desktop_preferences(answer, cx) {
                sync_preferences(cx);
            }
        });
    }

    fn reactivate(cx: &mut VisualTestContext) {
        cx.deactivate_window();
        cx.update(|window, _| window.activate_window());
        cx.run_until_parked();
    }

    /// A change of More contrast applies the window's theme again exactly
    /// once from each path that can make it (a choice, as Settings makes
    /// one; a window's activation; on Linux, a desktop snapshot), and the
    /// applied palette is then the adjusted one, or the theme's own once it
    /// is off; a resolution that changes nothing applies nothing. The macOS
    /// display-change notification runs the activation's resolution.
    #[gpui::test]
    async fn a_contrast_change_from_each_path_applies_the_theme_once(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        // On macOS, following takes the Mac's own settings: Off there keeps
        // the test independent of them. Linux has no answer until a snapshot.
        let motion = if cfg!(target_os = "macos") {
            Off
        } else {
            Follow
        };
        #[cfg(target_os = "macos")]
        cx.update(|_, cx| {
            cx.set_global(DisplayChoices {
                reduce_motion: Off,
                increase_contrast: Off,
            })
        });
        cx.update(|window, cx| {
            window.activate_window();
            app.update(cx, |app, cx| app.apply_appearance(window, cx));
        });
        cx.run_until_parked();
        let own = cx.read(|cx| app.read(cx).effective_theme(cx).palette);
        let adjusted = own.with_more_contrast();
        assert_ne!(own, adjusted, "the theme has something to adjust");
        let mut applied = platform_polish::appearance_applications();
        let mut expect = |cx: &mut VisualTestContext, applications: usize, more: bool, at: &str| {
            let now = platform_polish::appearance_applications();
            assert_eq!(now - applied, applications, "{at}: theme applications");
            applied = now;
            assert_eq!(
                cx.read(appearance::more_contrast),
                more,
                "{at}: More contrast"
            );
            assert_eq!(
                cx.read(palette),
                if more { adjusted } else { own },
                "{at}: the applied palette"
            );
        };

        choose(&app, motion, On, cx);
        expect(cx, 1, true, "choosing On");
        choose(&app, motion, On, cx);
        expect(cx, 0, true, "choosing On again");
        choose(&app, motion, Off, cx);
        expect(cx, 1, false, "choosing Off");

        // A choice kept while nothing resolved it yet, as a missed
        // notification leaves the desktop's answer, applies on activation.
        cx.update(|_, cx| {
            cx.set_global(DisplayChoices {
                reduce_motion: motion,
                increase_contrast: On,
            })
        });
        expect(cx, 0, false, "a choice not yet resolved");
        reactivate(cx);
        expect(cx, 1, true, "activation");
        reactivate(cx);
        expect(cx, 0, true, "activation again");

        #[cfg(target_os = "linux")]
        {
            let asks = |contrast: bool| DisplayPreferences {
                increase_contrast: contrast,
                ..DisplayPreferences::default()
            };
            // Following a desktop that has not answered keeps it as it is.
            choose(&app, Follow, Follow, cx);
            expect(cx, 0, true, "following before the desktop answered");
            snapshot(asks(false), cx);
            expect(cx, 1, false, "a snapshot that does not ask");
            snapshot(asks(true), cx);
            expect(cx, 1, true, "a snapshot that asks");
            snapshot(
                DisplayPreferences {
                    reduce_motion: true,
                    ..asks(true)
                },
                cx,
            );
            expect(cx, 0, true, "a snapshot that changes only motion");
            choose(&app, Follow, Off, cx);
            expect(cx, 1, false, "Off whatever the desktop asks");
            reactivate(cx);
            expect(cx, 0, false, "Off stays through activation");
        }
    }

    /// A fast-import stream of one commit adding `animation.gif`: two
    /// 4 × 4 frames of 10 s each.
    #[cfg(target_os = "linux")]
    fn gif_commit() -> Vec<u8> {
        use image::{Delay, Frame, Rgba, RgbaImage, codecs::gif::GifEncoder};
        let mut gif = Vec::new();
        {
            let mut encoder = GifEncoder::new(&mut gif);
            for color in [[255, 0, 0, 255], [0, 0, 255, 255]] {
                encoder
                    .encode_frame(Frame::from_parts(
                        RgbaImage::from_pixel(4, 4, Rgba(color)),
                        0,
                        0,
                        Delay::from_numer_denom_ms(10_000, 1),
                    ))
                    .unwrap();
            }
        }
        let mut input = format!(
            "commit refs/heads/main\ncommitter Fixture <fixture@example.invalid> 1700000000 +0000\ndata 9\nanimation\nM 100644 inline animation.gif\ndata {}\n",
            gif.len()
        )
        .into_bytes();
        input.extend_from_slice(&gif);
        input.extend_from_slice(b"\ndone\n");
        input
    }

    /// Linux: with the desktop asking for reduced motion, Play GIF does
    /// nothing; once the person chooses Off, motion is not reduced, a later
    /// snapshot still asking and the window's activation keep it so, and
    /// Play GIF plays. Whether the GIF plays is read from the fill painted
    /// under Play GIF, as `desktop_text`'s reduced-motion test reads it.
    #[cfg(target_os = "linux")]
    #[gpui::test]
    async fn off_lets_a_gif_play_whatever_the_desktop_asks(cx: &mut TestAppContext) {
        use crate::views::tests::{draw, history_window_from, settle};
        let (_fixture, app, cx) = history_window_from(cx, gif_commit()).await;
        cx.update(|window, cx| {
            window.activate_window();
            appearance::ThemeChoice::Midnight.apply(None, cx);
        });
        cx.update(|window, cx| app.update(cx, |app, cx| app.select_file(0, window, cx)));
        settle(&app, cx).await;
        // Play GIF's middle: 14 px into its 28 px row, which ends 4 px above
        // the note, and 6 px in from the left edge they share.
        let note = cx
            .debug_bounds("gif-playback-note")
            .expect("the GIF's controls");
        let toggle = point(note.left() + px(6.), note.top() - px(18.));
        let filled = |cx: &mut VisualTestContext| {
            cx.update(|window, _| {
                let scale = window.scale_factor();
                let (x, y) = (toggle.x.as_f32() * scale, toggle.y.as_f32() * scale);
                window.painted_quads().into_iter().any(|quad| {
                    let bounds = quad.bounds;
                    !quad.background.is_transparent()
                        && bounds.size.height.as_f32() < 40. * scale
                        && (bounds.left().as_f32()..=bounds.right().as_f32()).contains(&x)
                        && (bounds.top().as_f32()..=bounds.bottom().as_f32()).contains(&y)
                })
            })
        };
        // The pointer rests on the image, so the toggle draws its state's
        // fill rather than its hover's.
        let rest = |cx: &mut VisualTestContext| {
            let image = cx.debug_bounds("image-canvas-area").expect("the image");
            cx.simulate_mouse_move(image.center(), None, Modifiers::default());
            draw(cx);
        };
        let press = |cx: &mut VisualTestContext| {
            cx.simulate_click(toggle, Modifiers::default());
            rest(cx);
        };
        let reducing = DisplayPreferences {
            reduce_motion: true,
            ..DisplayPreferences::default()
        };

        snapshot(reducing, cx);
        rest(cx);
        assert!(cx.read(|cx| cx.reduce_motion()), "the desktop asks");
        press(cx);
        assert!(!filled(cx), "Play GIF does nothing while motion is reduced");

        choose(&app, Off, Follow, cx);
        rest(cx);
        assert!(
            !cx.read(|cx| cx.reduce_motion()),
            "Off wins over the desktop"
        );
        snapshot(
            DisplayPreferences {
                increase_contrast: true,
                ..reducing
            },
            cx,
        );
        reactivate(cx);
        assert!(
            !cx.read(|cx| cx.reduce_motion()),
            "a later snapshot and activation keep Off"
        );
        rest(cx);
        assert!(!filled(cx), "the GIF waits for Play");
        press(cx);
        assert!(filled(cx), "Play GIF plays");
    }

    /// Window activation runs `observe_window_activation` -> `sync_preferences`
    /// -> `show_display_preferences`. Under GPUI's test scheduler, host macOS
    /// `NSWorkspace` Accessibility Display settings must never clobber a test's
    /// explicit `reduce_motion` or `more_contrast` (whether set to `true` or
    /// `false`), and no real AppKit notification observer task is spawned.
    #[gpui::test]
    async fn window_activation_preserves_test_reduce_motion_and_contrast(cx: &mut TestAppContext) {
        let (_fixture, app, cx) = crate::views::tests::history_window(cx).await;
        assert!(
            app.read_with(cx, |app, _| app._display_preferences_task.is_none()),
            "test scheduler does not register live NSWorkspace observers"
        );
        for before in [true, false] {
            cx.update(|_, cx| {
                cx.set_global(DisplayChoices {
                    reduce_motion: Follow,
                    increase_contrast: Follow,
                });
                cx.set_reduce_motion(before);
                appearance::set_more_contrast(before, cx);
            });
            reactivate(cx);
            assert_eq!(
                cx.read(|cx| cx.reduce_motion()),
                before,
                "window activation must preserve test-set reduce_motion={before}"
            );
            assert_eq!(
                cx.read(appearance::more_contrast),
                before,
                "window activation must preserve test-set more_contrast={before}"
            );
        }
    }
}
