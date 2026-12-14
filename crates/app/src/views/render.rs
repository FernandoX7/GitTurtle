use super::*;
use crate::native_accessibility::LiveRegion as _;
use gpui_kit::prelude::FluentBuilder;

/// The project pane's least and greatest widths, which a drag of its edge
/// keeps it within.
const PROJECT_PANE_MIN: f32 = 180.;
const PROJECT_PANE_MAX: f32 = 360.;
/// The least width the page beside the project pane is laid out at: a
/// window whose body cannot hold it beside the pane's least width holds the
/// pane back ([`GitTurtle::project_pane_drawn`]).
const PROJECT_PAGE_MIN: f32 = 520.;

/// The element ID of the panel group that holds the project pane and the
/// page beside it, and the page's panel's place in that group, which names
/// the panel's element (`("resizable-panel", PAGE_PANEL)`, the kit's).
const WORKSPACE_COLUMNS: &str = "workspace-columns";
const PAGE_PANEL: usize = 1;

/// `page` as the body holds it alone, the project pane held back, closed or
/// not shown: inside elements with the IDs the pane's group gives it beside
/// the pane, so each control of the page keeps one element ID in both
/// forms. GPUI builds a stateless component's subtree under its type's
/// name (`ViewElement`), so the chain is the group's type and its own ID
/// ([`WORKSPACE_COLUMNS`]), then the panel's type and its ID
/// ([`PAGE_PANEL`]); `views::tests::the_page_keeps_focus_as_the_project_pane_comes_and_goes`
/// reads the path in both forms. What GPUI keeps for an element by its ID,
/// a kit Button's focus handle among it, then outlives the pane coming or
/// going: drawn alone, the page's controls took other IDs, so a Button
/// focused at 1,480 px lost its focus as the window narrowed past 700 px,
/// the window moving focus to the page's first stop, and one focused at
/// 461 px lost it as the window widened or the pane was turned on, focus
/// left on a handle no frame drew.
fn page_alone(page: AnyElement) -> AnyElement {
    use gpui_kit::component::resizable::{ResizablePanel, ResizablePanelGroup};
    let panel = record_page_path(
        div()
            .id(("resizable-panel", PAGE_PANEL))
            .size_full()
            .child(page),
    );
    div()
        .id(std::any::type_name::<ResizablePanelGroup>())
        .size_full()
        .child(
            div().id(WORKSPACE_COLUMNS).size_full().child(
                div()
                    .id(std::any::type_name::<ResizablePanel>())
                    .size_full()
                    .child(panel),
            ),
        )
        .into_any_element()
}

#[cfg(test)]
thread_local! {
    /// The element ID path the page was last drawn under
    /// ([`record_page_path`]), for a test.
    pub(super) static PAGE_PATH: std::cell::RefCell<Option<GlobalElementId>> =
        const { std::cell::RefCell::new(None) };
}

/// `element`, the page's parent, recording in tests the element ID path the
/// page is drawn under as it is prepainted ([`PAGE_PATH`]); outside tests,
/// `element` as it is.
fn record_page_path<E: ParentElement>(element: E) -> E {
    #[cfg(test)]
    {
        use gpui_kit::base::ElementExt as _;
        element.on_prepaint(|_, window, _| {
            window.with_global_id(ElementId::from("page"), |path, _| {
                PAGE_PATH.with_borrow_mut(|recorded| *recorded = Some(path.clone()))
            })
        })
    }
    #[cfg(not(test))]
    {
        element
    }
}

/// The widest the project pane is drawn in a body `body` wide: its greatest
/// width, or less where the page beside it needs the room for its floor, on
/// the device pixel at or before that, so the page is never laid out past
/// the body's edge. A pane dragged wide in a wide window and narrowed with
/// it kept its share of the body, 270 px of a 750 px body for one dragged to
/// 360 px of 1,000, and pushed the 520 px page 40 px past the window's edge.
fn project_pane_most(body: Pixels, window: &Window) -> Pixels {
    let scale = window.scale_factor();
    let room = f32::from(body - px(PROJECT_PAGE_MIN)) * scale;
    // The small allowance keeps a whole device pixel that the division
    // leaves a hair under, as 811 at 1.5 from a 1,060.67 px body.
    px(((room + 1e-3).floor() / scale).min(PROJECT_PANE_MAX))
}

impl GitTurtle {
    /// Whether the project pane is drawn in this window: where it is shown,
    /// on Repository and Settings, and where the body holds the pane's least
    /// width beside the page's floor. Below that the pane is held back, its
    /// setting still on, and the page takes the body's whole width, as with
    /// the pane closed; it returns as soon as the window gives both room.
    /// Decided from the window's size before layout, as the page's width is
    /// ([`Self::repository_width`]), so the first frame at a new width lays
    /// out the form it settles in.
    pub(crate) fn project_pane_drawn(&self, window: &Window) -> bool {
        self.settings.project_pane
            && self.page != AppPage::Projects
            && self.project_pane_fits(window)
    }

    /// Whether this window's body holds the project pane's least width
    /// beside the page's floor.
    pub(crate) fn project_pane_fits(&self, window: &Window) -> bool {
        body_width(window.viewport_size().width, window) >= px(PROJECT_PANE_MIN + PROJECT_PAGE_MIN)
    }

    /// A narrow window shrinks the project pane toward its minimum before the
    /// repository's own panes lose room; the saved width is untouched.
    pub(super) fn project_pane_width(&self, window: &Window) -> Pixels {
        px(self.settings.project_pane_width)
            .min((window.viewport_size().width - px(800.)).max(px(180.)))
    }

    /// Whether History has room for its navigation beside the table and the
    /// narrowest inspector.
    pub(crate) fn navigation_fits(&self, window: &Window, cx: &App) -> bool {
        self.repository_width(window, cx) >= appearance::ui_size(SIDEBAR_FIT_WIDTH)
    }

    /// The shortcut, the menu bar and the command palette share this. Outside
    /// History it returns there. In History too narrow for navigation it keeps
    /// the saved choice, since flipping it would show nothing until the window
    /// widens, and the rail announces why; the rail button and the palette
    /// entry are disabled there.
    pub(crate) fn toggle_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != WorkspaceMode::History {
            self.back_to_history(window, cx);
        } else if self.navigation_fits(window, cx) {
            self.sidebar = !self.sidebar;
            self.history_sidebar = self.sidebar;
            cx.notify();
        } else {
            self.navigation_refusals = self.navigation_refusals.wrapping_add(1);
            cx.notify();
        }
    }

    /// The inspector panel's widths in a repository page `width` wide: from
    /// its minimum to 480 px, never past what the content column's minimum
    /// leaves it, so the page holds it whole, and exactly its minimum where
    /// the window pins it. A scaled minimum can pass the 480 px maximum, as
    /// at 18 pt with a desktop text scale of 1.25.
    pub(super) fn inspector_range(
        width: Pixels,
        columns: &ColumnMinimums,
    ) -> std::ops::Range<Pixels> {
        let end = if columns.pinned {
            columns.inspector
        } else {
            px(480.)
                .max(columns.inspector)
                .min(width - columns.content)
                .max(columns.inspector)
        };
        columns.inspector..end
    }

    /// The inspector's width in a repository page `width` wide from its
    /// saved width alone, before the panel group lays it out: a choice the
    /// window's size makes before layout, as the chrome's form is
    /// (`compare_minimum`), takes this, so it never changes in the frame
    /// after a resize.
    pub(super) fn expected_inspector_width(
        &self,
        width: Pixels,
        columns: &ColumnMinimums,
    ) -> Pixels {
        let range = Self::inspector_range(width, columns);
        px(self.settings.inspector_width)
            .min(range.end)
            .max(range.start)
    }

    /// The width the inspector is drawn at in a repository page `width`
    /// wide, which its contents are laid out for. The panel group lays the
    /// inspector out at its panel's size within `inspector_range`: the saved
    /// width until the group first measures it, then the size the group
    /// keeps, which it rescales with the window, fitted before the frame that
    /// draws it (`render_repository`), and which a drag sets. That size can
    /// differ from the saved width, which only a drag changes: where
    /// a tiling window manager narrows the window after it opens, the group
    /// draws the inspector narrower than it was saved.
    pub(super) fn drawn_inspector_width(
        &self,
        width: Pixels,
        columns: &ColumnMinimums,
        cx: &App,
    ) -> Pixels {
        let range = Self::inspector_range(width, columns);
        // The group's placeholder before it measures the panel, as its own
        // first layout tells them apart.
        let size = self
            .content_panels
            .read(cx)
            .sizes()
            .get(1)
            .copied()
            .filter(|size| *size != gpui_kit::base::PANEL_MIN_SIZE)
            .unwrap_or(px(self.settings.inspector_width));
        size.min(range.end).max(range.start)
    }

    /// The width the repository page is drawn at: the body's width as the
    /// layout draws it ([`body_width`]), less, where the project pane is
    /// drawn beside it ([`Self::project_pane_drawn`]), the pane as its group
    /// draws it there ([`Self::drawn_project_pane_width`]), which leaves the
    /// page at least its 520 px floor. Every choice the page's width
    /// makes reads this one width: the narrow rail, Toggle Sidebar and the
    /// palette's entry, the chrome's action bar and Compare's minimum, the
    /// columns' minimums and the inspector's range, and the width a drag of
    /// the inspector saves. Where the window holds the pane back, the page
    /// is the body: in a 461 px half tile the page was laid out at its floor
    /// beside the pane, 520 px from the pane's 180 px edge, and a paused
    /// merge's banner drew its actions at 559–690 px, past the window.
    pub(super) fn repository_width(&self, window: &Window, cx: &App) -> Pixels {
        let viewport = window.viewport_size().width;
        let body = body_width(viewport, window);
        if self.project_pane_drawn(window) {
            // The page is laid out between the pane's edge and the body's,
            // both on device pixels: at scale factor 1.5, 840 px between a
            // 220.67 px pane and a 1,060.67 px body. The snap only drops the
            // rounding of the two divided lengths.
            let pane = self.drawn_project_pane_width(viewport, window, cx);
            // The floor is the drawn width: the group lays the page out at its 520 px minimum.
            window.pixel_snap(body - pane).max(px(PROJECT_PAGE_MIN))
        } else {
            body
        }
    }

    /// The project pane's width as its group draws it in a window `viewport`
    /// wide: the group's size for it, rescaled to the body's width
    /// ([`body_width`]) as the group is fitted to it before layout
    /// (`ResizableState::fit_container`), within the pane's 180–360 px range,
    /// no wider than the page's floor leaves it ([`project_pane_most`]),
    /// and at the device pixel its edge is laid out on; before the group
    /// first measures the pane, the width it starts at
    /// ([`Self::project_pane_width`]).
    pub(super) fn drawn_project_pane_width(
        &self,
        viewport: Pixels,
        window: &Window,
        cx: &App,
    ) -> Pixels {
        let panels = self.project_panels.read(cx);
        let sizes = panels.sizes();
        // The group is fitted to the body's width as the layout draws it,
        // whole device pixels, which is not the window's content: at scale
        // factor 1.5, 1,060.67 px in a 1,061 px window.
        let body = body_width(viewport, window);
        let size = match sizes
            .first()
            .filter(|pane| **pane != gpui_kit::base::PANEL_MIN_SIZE)
        {
            None => self.project_pane_width(window),
            Some(&pane) => {
                // It rescales its panels for any other width, as exactly as
                // `fit_container` compares it: at scale factor 1.25 a group
                // fitted to a 1,002 px window's body (1,001.6 px) rescales
                // for a 1,001 px window's (1,000.8 px), though within a
                // device pixel of the window's 1,001 px content.
                let fitted = panels.container_size() == body;
                // As the group rescales it, the same arithmetic in the same
                // order.
                let total = px(sizes.iter().map(|size| f32::from(*size)).sum::<f32>());
                if fitted || total <= px(0.) {
                    pane
                } else {
                    body * (pane / total)
                }
            }
        };
        // The panel's basis, held to its range, is laid out at a device
        // pixel: a pane fitted to 212.2 px is drawn 212 px wide.
        window.pixel_snap(
            size.min(project_pane_most(body, window))
                .max(px(PROJECT_PANE_MIN)),
        )
    }

    /// `width` within the bounds a drag gives the inspector in this window
    /// at the interface size (`inspector_range`), for the repository page:
    /// the width a drag's end writes. Restores and narrower windows draw a
    /// saved width within the range without writing it.
    pub(crate) fn bounded_inspector_width(&self, width: f32, window: &Window, cx: &App) -> f32 {
        let page = self.repository_width(window, cx);
        let narrow = page < appearance::ui_size(SIDEBAR_FIT_WIDTH);
        let columns = ColumnMinimums::new(page, appearance::ui_size(44.), narrow);
        let range = Self::inspector_range(page, &columns);
        f32::from(px(width).min(range.end).max(range.start))
    }

    /// The content column, History or the comparison beside the rail, and
    /// the inspector, in their panel group, as the frame that draws them
    /// builds them once the group fits their width
    /// ([`Self::render_repository`]).
    /// `working_layout` is the Working inspector's layout state, kept where
    /// the window renders ([`Self::working_inspector_layout`]). `height` is
    /// the group's, which the inspector takes whole.
    pub(super) fn render_content_columns(
        &self,
        working_layout: Option<Entity<crate::workspace::WorkingInspectorLayout>>,
        height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // Tiling window managers ignore the window's minimum size. Below the
        // width that fits navigation, the history table and the narrowest
        // inspector, History shows the rail and the content column accepts
        // less, so the inspector stays whole; saved widths and the user's
        // navigation choice are untouched. The page's one width decides it,
        // as it decides Toggle Sidebar and the palette's entry.
        let width = self.repository_width(window, cx);
        let narrow = width < appearance::ui_size(SIDEBAR_FIT_WIDTH);
        let rail = appearance::ui_size(44.);
        let columns = ColumnMinimums::new(width, rail, narrow);
        let content_min = columns.content;
        // The inspector's message toolbar fits the commit's Actions beside
        // its copy controls at the width the inspector is drawn at, which can
        // be narrower than its saved width, and where the inspector is pinned
        // it reserves the rows they take there.
        let inspector_width = self.drawn_inspector_width(width, &columns, cx);
        // File History's panel lays them out in the room its overflow cue's
        // gutter leaves while it scrolls, and as icons where their labels'
        // rows alone would make it scroll (`GitTurtle::message_toolbar`).
        self.inspector_message
            .lay_out_toolbar(Some(self.message_toolbar(
                inspector_width,
                height,
                columns.pinned,
                window,
            )));
        // Where it is pinned its "Changed files" header keeps its count whole.
        let files_header = if columns.pinned && self.mode != WorkspaceMode::Working {
            FilesHeader::within(columns.inspector, &self.files.len().to_string(), window)
        } else {
            FilesHeader::WHOLE
        };
        let left = if self.mode != WorkspaceMode::History {
            div()
                .size_full()
                .flex()
                .min_w_0()
                .child(self.render_rail(narrow, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.render_preview(content_min - rail, cx)),
                )
                .into_any_element()
        } else if self.sidebar && !narrow {
            // Navigation and History are laid out for the width the content
            // column has in this frame, their group fitted to it first, as
            // the content columns' is (`render_repository`).
            let owner = cx.entity().downgrade();
            let panels = self.history_panels.clone();
            crate::in_frame::in_frame(move |bounds, window, cx| {
                panels.update(cx, |panels, _| panels.fit_container(bounds.size.width));
                owner
                    .update(cx, |this, cx| this.render_history_columns(window, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            })
            .named("history-columns")
            .into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .min_w_0()
                .child(self.render_rail(narrow, cx))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .child(self.render_history(window, cx)),
                )
                .into_any_element()
        };
        // The app retains both panel states while Repository is not rendered.
        // Element-local state alone is dropped across Settings/Projects and
        // would restore the initial widths, including after a manual drag.
        let workspace = h_resizable("content-columns")
            .with_state(&self.content_panels)
            .on_resize({
                let owner = cx.entity().downgrade();
                move |panels, window, cx| {
                    if let Some(width) = panels.read(cx).sizes().get(1).copied() {
                        let _ = owner.update(cx, |this, cx| {
                            // Only a drag writes the width, within the
                            // bounds it has at this moment.
                            this.settings.inspector_width =
                                this.bounded_inspector_width(f32::from(width), window, cx);
                            this.save_preferences(window, cx);
                        });
                    }
                }
            })
            .child(
                resizable_panel()
                    .size_range(content_min..px(10000.))
                    .child(left),
            )
            .child(
                resizable_panel()
                    .size(px(self.settings.inspector_width))
                    .size_range(Self::inspector_range(width, &columns))
                    .flex_none()
                    .child(match working_layout {
                        Some(layout) if self.mode == WorkspaceMode::Working => self
                            .render_working_inspector(
                                layout,
                                inspector_width,
                                columns.pinned,
                                window,
                                cx,
                            ),
                        _ => self.render_inspector(files_header, window, cx),
                    }),
            );
        workspace.into_any_element()
    }

    /// History's navigation and its table in their panel group, as the frame
    /// that draws them builds them once the group fits their width
    /// ([`Self::render_content_columns`]).
    pub(super) fn render_history_columns(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        h_resizable("history-columns")
            .with_state(&self.history_panels)
            // The kit paints its divider over History's first pixel,
            // where the commit list draws its left edge and focus ring;
            // the sidebar's own right border is the divider.
            .with_handle_appearance(divider_on_own_border())
            .on_resize({
                let owner = cx.entity().downgrade();
                move |panels, window, cx| {
                    if let Some(width) = panels.read(cx).sizes().first().copied() {
                        let _ = owner.update(cx, |this, cx| {
                            this.settings.navigation_width = f32::from(width);
                            this.save_preferences(window, cx);
                        });
                    }
                }
            })
            .child(crate::in_frame::probed(
                resizable_panel()
                    .size(px(self.settings.navigation_width))
                    .size_range(px(180.)..px(360.))
                    .flex_none()
                    .child(self.render_sidebar(window, cx)),
                "history-navigation",
            ))
            .child(
                resizable_panel()
                    .size_range(px(320.)..px(10000.))
                    .child(self.render_history(window, cx)),
            )
            .into_any_element()
    }

    pub(super) fn render_repository(
        &self,
        chrome: Chrome,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        // The content column and the inspector are laid out for the width
        // the page gives them in the frame they are drawn
        // ([`crate::in_frame`]). Their panel group rescales its panels for a
        // new width only once it has been laid out at it, so the first frame
        // at a new width drew the inspector, and the column beside it, at
        // their widths for the old one, until the next input; fitted to the
        // width first, that frame lays them out where they settle.
        // The Working inspector's layout is taken here, as the window renders,
        // from the tab that keeps it, so the frame's build, which the project
        // pane changes, cannot start it again. Until the inspector is laid
        // out it expects the width the window's width gives it.
        let working_layout = (self.mode == WorkspaceMode::Working).then(|| {
            let page = self.repository_width(window, cx);
            let narrow = page < appearance::ui_size(SIDEBAR_FIT_WIDTH);
            let columns = ColumnMinimums::new(page, appearance::ui_size(44.), narrow);
            let expected = self.drawn_inspector_width(page, &columns, cx);
            self.working_inspector_layout(expected, window, cx)
        });
        let owner = cx.entity().downgrade();
        let panels = self.content_panels.clone();
        let columns = crate::in_frame::in_frame(move |bounds, window, cx| {
            panels.update(cx, |panels, _| panels.fit_container(bounds.size.width));
            owner
                .update(cx, |this, cx| {
                    this.render_content_columns(working_layout, bounds.size.height, window, cx)
                })
                .unwrap_or_else(|_| div().into_any_element())
        })
        .named("repository-columns");
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_git_actions(
                chrome.is_compact(),
                self.edge_form(chrome.is_compact(), window, cx),
                self.sync_fit(chrome.is_compact(), window, cx),
                cx,
            ))
            .child(self.render_operation_state(self.repository_width(window, cx), window, cx))
            .child(columns)
            .into_any_element()
    }
}

/// A panel group's divider drawn on the leading panel's own right border,
/// in the border's colour at rest and the ring's while dragged, where the
/// kit paints it over the next panel's first pixel, which holds that
/// panel's left edge and focus ring; the hit area and drag stay the kit's.
fn divider_on_own_border() -> gpui_kit::base::ResizeHandleRenderer {
    std::rc::Rc::new(|handle: &gpui_kit::base::ResizeHandleContext, _, cx| {
        let line = if handle.is_active() {
            gpui_kit::component::Theme::global(cx).colors.ring
        } else {
            rgb(palette(cx).border).into()
        };
        Some(
            div()
                .flex_none()
                .h_full()
                .w(px(1.))
                .ml(px(-1.))
                .bg(line)
                .into_any_element(),
        )
    })
}

impl Render for GitTurtle {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        self.draws.push(appearance::palette(cx));
        // Everything the window holds, its dialogs included, is built below.
        #[cfg(test)]
        native_accessibility::written::draw_begins();
        // One read of the window's line key for everything measured below.
        let _line = LineKey::frame(window);
        static TRACE_LAYOUT: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        if *TRACE_LAYOUT.get_or_init(|| std::env::var_os("GITTURTLE_TRACE").is_some()) {
            let layout = (
                window.viewport_size(),
                self.settings.theme,
                self.settings.density,
                self.settings.interface_text_size,
                self.settings.code_text_size,
                self.git_actions_open,
            );
            if self.layout_trace != Some(layout) {
                self.layout_trace = Some(layout);
                // Built-ins keep the recorded `configured_theme=Daylight` form.
                let configured_theme = match layout.1 {
                    appearance::custom::ThemeSelection::BuiltIn(choice) => format!("{choice:?}"),
                    appearance::custom::ThemeSelection::Custom(id) => format!("custom:{id}"),
                    appearance::custom::ThemeSelection::Omarchy => "omarchy".into(),
                };
                eprintln!(
                    "gitturtle.layout viewport={:.0}x{:.0} configured_theme={} density={:?} interface={} code={} targets={}",
                    f32::from(layout.0.width),
                    f32::from(layout.0.height),
                    configured_theme,
                    layout.2,
                    layout.3,
                    layout.4,
                    layout.5
                );
            }
        }
        image_lifetime::after_draw(window, cx);
        // Before anything reads it: whether a busy spell looks busy yet,
        // and whether a working status not read looks it.
        self.track_busy_look(cx);
        self.track_unread_look(cx);
        // A refused Toggle Sidebar is announced only from the narrow History
        // rail. Forget it once that is not drawn, so the node cannot reappear,
        // and be announced again, when the window narrows or History returns.
        if self.navigation_refusals > 0
            && (self.page != AppPage::Repository
                || self.mode != WorkspaceMode::History
                || self.navigation_fits(window, cx))
        {
            self.navigation_refusals = 0;
        }
        if self.dialog_layer_subscription.is_none()
            && let Some(Some(root)) = window.root::<Root>()
        {
            // Root owns WindowState's dialog and sheet layers as a sibling
            // plugin. Observe it so GitTurtle updates modal focus repair and
            // status hints when a modal opens or closes without calling
            // `window.refresh()` on every plugin animation frame (which would
            // invalidate cached subtrees like Settings theme cards).
            self.dialog_layer_subscription =
                Some(cx.observe_in(&root, window, |this, _, window, cx| {
                    let modal_open = window.has_active_dialog(cx) || window.has_active_sheet(cx);
                    if modal_open {
                        this.modal_focus_generation = this.modal_focus_generation.wrapping_add(1);
                    }
                    if this.modal_was_open != modal_open {
                        cx.notify();
                    }
                }));
        }
        self.update_modal_focus(window, cx);
        self.return_focus_after_delete(window, cx);
        self.return_tab_focus(window, cx);
        self.return_refusal_focus(window, cx);
        // After the focus repairs above, before any list is built.
        self.focus_ring.begin_frame(window, cx);
        let colors = palette(cx);
        self.update_native_menus(window, cx);
        self.sync_window_chrome_metadata(window);
        let chrome = self.chrome(window, cx);
        self.hide_tooltip_on_page_change(window, cx);
        let page = match self.page {
            AppPage::Repository => self.render_repository(chrome, window, cx),
            AppPage::Projects => self.hub.clone().into_any_element(),
            AppPage::Settings => self.settings_page_element(window, cx),
        };
        // The pane spans the whole body so a project stays one click away on
        // Repository and Settings. The hub already lists projects full width.
        // A window that cannot hold the pane beside the page's floor holds
        // it back, decided from its size before layout, as the page's width
        // is, so the first frame at a new width lays out the form it settles
        // in; focus in the pane as it goes moves to the page. The page keeps
        // its controls' element IDs in both forms (`page_alone`).
        let pane_drawn = self.project_pane_drawn(window);
        let page_start = self.follow_project_pane(pane_drawn, window, cx);
        let body = if pane_drawn {
            let pane_width = self.project_pane_width(window);
            let pane = self.render_project_pane(cx).into_any_element();
            let owner = cx.entity().downgrade();
            let panels = self.project_panels.clone();
            // The group rescales the pane and the page for a new width only
            // once it has been laid out at it, so the first frame at a new
            // width drew them at their old widths, until the next input.
            // Laid out for the body's width in the frame it is drawn, the
            // group fitted to it first, as the content columns' is
            // (`render_repository`), that frame lays them out where they
            // settle; what was chosen from the page's width before layout
            // read the pane's width as this fit leaves it
            // (`drawn_project_pane_width`).
            let frame = div().size_full().flex().flex_col();
            #[cfg(test)]
            let frame = frame.pl(px(BODY_INSET.with(std::cell::Cell::get)));
            frame
                .child(
                    crate::in_frame::in_frame(move |bounds, window, cx| {
                        panels.update(cx, |panels, _| panels.fit_container(bounds.size.width));
                        // No wider than the page's floor leaves it, as
                        // `drawn_project_pane_width` reads it.
                        let most =
                            project_pane_most(bounds.size.width, window).max(px(PROJECT_PANE_MIN));
                        // The page's panel comes second, at `PAGE_PANEL`,
                        // the place `page_alone` names it by.
                        h_resizable(WORKSPACE_COLUMNS)
                            .with_state(&panels)
                            // The kit paints its divider over the page's
                            // first pixel, where the navigator draws its left
                            // edge and focus ring, beside the pane's own right
                            // border, which so read doubled.
                            .with_handle_appearance(divider_on_own_border())
                            .on_resize(move |panels, window, cx| {
                                if let Some(width) = panels.read(cx).sizes().first().copied() {
                                    let _ = owner.update(cx, |this, cx| {
                                        this.settings.project_pane_width = f32::from(width);
                                        this.save_preferences(window, cx);
                                    });
                                }
                            })
                            .child(crate::in_frame::probed(
                                resizable_panel()
                                    .size(pane_width)
                                    .size_range(px(PROJECT_PANE_MIN)..most)
                                    .flex_none()
                                    .child(pane),
                                "project-pane-panel",
                            ))
                            .child(record_page_path(crate::in_frame::probed(
                                resizable_panel()
                                    .size_range(px(PROJECT_PAGE_MIN)..px(10000.))
                                    .child(page),
                                "page-panel",
                            )))
                            .into_any_element()
                    })
                    .named(WORKSPACE_COLUMNS),
                )
                .into_any_element()
        } else {
            page_alone(page)
        };
        let watch_warning =
            self.page == AppPage::Repository && self.automatic.watch_warning().is_some();
        // The header's arrangement, worked out once for the frame: the
        // header, the status bar's room and a running write's status read it.
        let plan = (self.page == AppPage::Repository).then(|| self.header_plan(chrome, window));
        let status = self.fit_status_bar(plan, window, cx);
        // A running write's status, where the header's rows have no room for
        // it ([`OperationPlace::StatusBar`]).
        let bar_operation = self.bar_operation(plan);
        // Everything an open dialog covers. The dialogs and the copy
        // announcement are drawn beside it, inside the element whose actions
        // they dispatch through.
        let page_frame = div()
            .id("gitturtle-page")
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(self.render_repository_tabs(window, cx))
            .when(self.page != AppPage::Projects, |root| {
                root.child(self.render_header(chrome, plan, window, cx))
            })
            // The busy look, which waits for the write to run a moment
            // (`workspace::BusyLook`), as the header's progress label does.
            .when(
                self.page == AppPage::Projects && self.operation_shown().is_some(),
                |root| {
                    root.child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .p_3()
                            .bg(rgb(colors.panel))
                            .child(
                                self.operation_progress()
                                    .unwrap_or_else(|| "Working…".into()),
                            )
                            .child(self.render_operation_cancel(false, window, cx)),
                    )
                },
            )
            .when(self.page == AppPage::Repository, |el| {
                el.children(self.operation_error.as_ref().map(|error| {
                    // Unbounded, as the notice's row is: the line bounds
                    // itself. Clipped at 100 pixels, the row hid the top and
                    // bottom of a refusal's wrapped line, and the lines its
                    // scroll reaches with them.
                    div()
                        .debug_selector(|| "operation-error-row".into())
                        .px_4()
                        .py_2()
                        .flex()
                        .items_center()
                        .gap_3()
                        .bg(rgb(palette(cx).removed_background))
                        .text_color(rgb(palette(cx).removed))
                        .child(self.operation_error_line(error, window, cx))
                        // Whole beside the line, which gives way to them.
                        .child(
                            button("operation-error-details", "Details…", "", false)
                                .debug_selector(|| "operation-error-details".into())
                                .flex_shrink_0()
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.show_operation_error(window, cx)
                                })),
                        )
                        .child(
                            button("dismiss-operation-error", "Dismiss", "", false)
                                .debug_selector(|| "dismiss-operation-error".into())
                                .flex_shrink_0()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.operation_error = None;
                                    cx.notify();
                                })),
                        )
                }))
            })
            .when(
                self.page == AppPage::Repository && self.operation_error.is_none(),
                |el| {
                    el.children(self.operation_notice.as_ref().map(|notice| {
                        let notice: SharedString = gitturtle_core::strip_bidi_controls(notice)
                            .into_owned()
                            .into();
                        div()
                            .px_4()
                            .py_2()
                            .flex()
                            .items_center()
                            .gap_3()
                            .bg(rgb(colors.selected))
                            .text_color(rgb(colors.accent))
                            // The notice wraps to as many lines as it needs, so
                            // a long explanation (a vanished scope's branch or
                            // worktree path) is read whole at every text size
                            // beside a reachable Dismiss; an unusually long one
                            // scrolls inside a bounded height rather than
                            // pushing the page away.
                            .child(native_accessibility::recorded(
                                div()
                                    .id("operation-notice-summary")
                                    .debug_selector(|| "operation-notice-summary".into())
                                    .role(Role::Status)
                                    .polite()
                                    .aria_label(notice.clone())
                                    .flex_1()
                                    .min_w_0()
                                    .max_h(crate::appearance::ui_size(100.))
                                    .overflow_y_scroll()
                                    .text_size(crate::appearance::ui_text(11.))
                                    .child(
                                        div()
                                            .debug_selector(|| "operation-notice-text".into())
                                            .child(
                                                // Test-only: the selector names the
                                                // text the banner draws, so a test
                                                // reads what it shows rather than
                                                // the notice it is built from.
                                                div()
                                                    .debug_selector({
                                                        let drawn = notice.clone();
                                                        move || {
                                                            format!("operation-notice-drawn: {drawn}")
                                                        }
                                                    })
                                                    .child(notice.clone()),
                                            ),
                                    ),
                            ))
                            .when(self.history_updates.committed.as_ref().is_some_and(|oid| notice.starts_with(&format!("Committed {}", short_oid(oid)))), |row| row.child(
                                button("view-created-commit", "View commit", "", false)
                                    .flex_shrink_0()
                                    // `request_history_discovery` refuses while
                                    // a write runs.
                                    .map(|view| crate::workspace::refusing(
                                        view,
                                        || "view-created-commit".into(),
                                        self.loading.is_some() || self.operation_busy.is_some(),
                                        self.loading.is_some() || self.operation_shown().is_some(),
                                    ))
                                    .tooltip("Inspect the commit you created; the next commit draft stays saved")
                                    .on_click(cx.listener(|this, _, window, cx| this.view_created_commit(window, cx)))
                            ))
                            .child(
                                button("dismiss-operation-notice", "Dismiss", "", false)
                                    .debug_selector(|| "dismiss-operation-notice".into())
                                    .flex_shrink_0()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.operation_notice = None;
                                        cx.notify();
                                    })),
                            )
                    }))
                },
            )
            .children(self.render_updater_banner(window, cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    // Where the page begins in the Tab order, in the frame
                    // that gives it focus left in the pane
                    // (`follow_project_pane`): out of flow, it draws nothing.
                    .children(page_start.map(|start| div().absolute().size_0().track_focus(&start)))
                    .child(body),
            )
            .child(
                div()
                    .debug_selector(|| "status-bar".into())
                    .h(crate::appearance::ui_size(26.))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px_3()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(colors.border))
                    .bg(rgb(colors.panel))
                    .text_size(crate::appearance::ui_text(10.))
                    .text_color(rgb(colors.muted))
                    .child(div().size(px(5.)).rounded_full().bg(rgb(
                        if self.page == AppPage::Repository && self.error.is_some() {
                            colors.removed
                        } else {
                            colors.accent
                        },
                    )))
                    // The status line keeps the whole parts that fit the room
                    // the warning and the hints leave it, its first ending in
                    // an ellipsis where even it does not; those two stay whole. A
                    // running write's status the header has no room for takes
                    // its place, Cancel in the room the bar keeps beside it.
                    .child({
                        let line = div().debug_selector(|| "status-line".into()).flex_1().min_w_0();
                        match bar_operation {
                            Some(label) => line
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(self.render_operation_progress(label, true, true, cx))
                                .children(self.operation_cancel(true, cx).map(|cancel| {
                                    let side = crate::appearance::ui_size(WATCH_CONTROL);
                                    cancel
                                        .flex_shrink_0()
                                        .w(side)
                                        .min_w(side)
                                        .px(crate::appearance::ui_size(2.))
                                        .h(watch_control_height(cx))
                                }))
                                .into_any_element(),
                            None => self.render_status_line(line, &status, window, cx).into_any_element(),
                        }
                    })
                    // The held-back note changes nothing else on screen, so
                    // it is announced politely, a fresh node for each note,
                    // as the narrow rail's refusal is, and also where a
                    // read's error, a write's fresh outcome or a running
                    // write's status holds the line: it answers the person's
                    // own action (`project_pane_note`).
                    .children(self.project_pane_note().map(|(turn, note)| {
                        native_accessibility::recorded(
                            div()
                                .id(("project-pane-held-back", turn))
                                .debug_selector(|| "project-pane-held-back".into())
                                .role(Role::Status)
                                .polite()
                                .aria_label(note)
                                .aria_value(note)
                                .absolute()
                                .size(px(1.))
                                .overflow_hidden(),
                        )
                    }))
                    .children(self.github_refusal_announcement())
                    .when(watch_warning, |footer| {
                        footer.child(div().flex().flex_shrink_0().items_center().gap_2()
                            .debug_selector(|| "local-refresh-warning".into())
                            .child(div().id("local-refresh-status").role(Role::Status)
                                .whitespace_nowrap()
                                .aria_label("Some local changes need Refresh")
                                .child(WATCH_WARNING))
                            .child(crate::workspace::refusing(button("retry-local-refresh", WATCH_REFRESH, "", false).h(watch_control_height(cx)).text_size(crate::appearance::ui_text(10.)), || "retry-local-refresh".into(), self.operation_busy.is_some(), self.operation_shown().is_some())
                                .debug_selector(|| "retry-local-refresh".into())
                                // Refused at once while a write runs, before
                                // it looks so (`workspace::BusyLook`).
                                .on_click(cx.listener(|this, _, window, cx| if this.operation_busy.is_none() { this.retry_automatic_refresh(window, cx) })))
                            .child(if status.details_icon {
                                // Its whole label names it and is its tooltip.
                                let side = crate::appearance::ui_size(WATCH_CONTROL);
                                compact_control_name(button("local-refresh-details", "", "more", false), "local-refresh-details", WATCH_DETAILS)
                                    .tooltip(WATCH_DETAILS)
                                    .w(side).min_w(side).px(crate::appearance::ui_size(2.))
                            } else {
                                button("local-refresh-details", WATCH_DETAILS, "", false)
                            }
                                .h(watch_control_height(cx)).text_size(crate::appearance::ui_text(10.))
                                .debug_selector(|| "local-refresh-details".into())
                                .on_click(cx.listener(|this, _, window, cx| this.show_automatic_refresh_details(window, cx)))))
                    })
                    .children(status.hints.map(|hints| {
                        div()
                            .debug_selector(|| "status-hints".into())
                            .flex_shrink_0()
                            .whitespace_nowrap()
                            .child(hints)
                    })),
            );
        div()
            .id("gitturtle")
            .relative()
            .track_focus(&self.app_focus)
            // Return's and Space's presses, noted for the mark's way back,
            // which takes none that began elsewhere (`way_back_key_down`).
            .capture_key_down(cx.listener(Self::note_key_press_down))
            .capture_key_up(cx.listener(Self::note_key_press_up))
            // Compare names itself, so the Find shortcut finds in the
            // comparison from anywhere in the window (`shortcuts::COMPARE`).
            .key_context(if self.comparing() {
                "GitTurtle GitTurtleCompare"
            } else if self.page == AppPage::Repository && self.mode == WorkspaceMode::Working {
                crate::workspace::WORKING_ROOT
            } else {
                "GitTurtle"
            })
            .on_action(
                cx.listener(|this, _: &crate::workspace::NextWorkingStop, window, cx| {
                    this.tab_working_row_stops(true, window, cx)
                }),
            )
            .on_action(cx.listener(
                |this, _: &crate::workspace::PreviousWorkingStop, window, cx| {
                    this.tab_working_row_stops(false, window, cx)
                },
            ))
            .child(self.focus_ring.pointer_listener())
            .on_action(cx.listener(|this, _: &theme_editor::PageUpAction, _, cx| {
                this.scroll_settings_page(settings::PageStep::Up, cx)
            }))
            .on_action(
                cx.listener(|this, _: &theme_editor::PageDownAction, _, cx| {
                    this.scroll_settings_page(settings::PageStep::Down, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &theme_editor::PageTopAction, _, cx| {
                this.scroll_settings_page(settings::PageStep::Top, cx)
            }))
            .on_action(
                cx.listener(|this, _: &theme_editor::PageBottomAction, _, cx| {
                    this.scroll_settings_page(settings::PageStep::Bottom, cx)
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors.canvas))
            .text_color(rgb(colors.text))
            .text_size(crate::appearance::ui_text(13.))
            // Keep an active image drag continuous across the toolbar, inspector,
            // and either image viewport until the mouse is released.
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.move_image_drag(event, cx);
                if let Some((id, start, width)) = this.column_drag {
                    if event.pressed_button == Some(MouseButton::Left) {
                        this.settings
                            .columns
                            .set_width(id, width + f32::from(event.position.x - start));
                        cx.notify();
                    }
                    return;
                }
                let Some((start, offset)) = this.image_drag else {
                    return;
                };
                if event.pressed_button != Some(MouseButton::Left) {
                    this.end_image_drag();
                    if this.image_drag.take().is_some() {
                        cx.notify();
                    }
                    return;
                }
                let requested = offset + event.position - start;
                let maximum = this.image_scroll.max_offset();
                this.image_scroll.set_offset(point(
                    requested.x.clamp(-maximum.x, px(0.)),
                    requested.y.clamp(-maximum.y, px(0.)),
                ));
                cx.notify();
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.column_drag.take().is_some() {
                        this.save_preferences(window, cx);
                    }
                    this.end_image_drag();
                    if this.image_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.column_drag.take().is_some() {
                        this.save_preferences(window, cx);
                    }
                    this.end_image_drag();
                    if this.image_drag.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &ExtendNextWorking, window, cx| {
                if this.mode == WorkspaceMode::Working {
                    this.extend_working_selection(true, window, cx);
                } else if this.can_extend_history_range(window, cx) {
                    this.extend_history_range(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ExtendPreviousWorking, window, cx| {
                if this.mode == WorkspaceMode::Working {
                    this.extend_working_selection(false, window, cx);
                } else if this.can_extend_history_range(window, cx) {
                    this.extend_history_range(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAllWorking, _, cx| this.select_all_working(cx)))
            // Selected commit-message text copies byte for byte wherever
            // focus is; otherwise the toolkit root copies other selected text.
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::input::Copy, _, cx| {
                    if !this.inspector_message.copy_selection(cx) {
                        cx.propagate();
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &ShowActivity, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_activity(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &QuickOpenFile, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    this.open_quick_file(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &MainMenu, window, cx| {
                #[cfg(target_os = "linux")]
                {
                    let menu = this.primary_menu.clone();
                    window.defer(cx, move |window, cx| {
                        menu.update(cx, |menu, cx| menu.toggle(window, cx))
                    });
                }
                #[cfg(not(target_os = "linux"))]
                let _ = (this, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowCommandPalette, window, cx| {
                this.open_command_palette(window, cx)
            }))
            .on_action(cx.listener(|this, _: &CompareRevisions, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    this.open_revision_comparison(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &JumpToHead, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.jump_to_head(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &JumpToRevision, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_jump_to_revision(window, cx);
                }
            }))
            // The menu bar's View ▸ Browse Stashes…, checked again as it
            // arrives, as the Linux Main Menu's row is: GPUI validates a
            // macOS menu item by whether the window handles its action
            // (`App::is_action_available`), which can offer an item built
            // refused.
            .on_action(cx.listener(|this, _: &BrowseStashes, window, cx| {
                native_accessibility::dismiss_menus_for_overlay(window, cx);
                let path = this.path.clone();
                this.run_menu_command(command_palette::CommandId::Stashes, &path, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ShowHistory, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.show_history(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &RevealRepository, _, cx| {
                if let Some(repo) = &this.repository {
                    cx.reveal_path(repo.path());
                }
            }))
            .on_action(
                cx.listener(|this, _: &OpenEditor, window, cx| {
                    this.open_external_editor(window, cx)
                }),
            )
            .on_action(
                cx.listener(|this, _: &OpenTerminal, window, cx| this.open_terminal(window, cx)),
            )
            .on_action(cx.listener(|this, _: &ShortcutHelp, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.shortcut_help(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NextRepositoryTab, window, cx| {
                this.cycle_repository_tab(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousRepositoryTab, window, cx| {
                this.cycle_repository_tab(-1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &CloseRepositoryTab, window, cx| {
                if let Some(index) = this.repository_tabs.active {
                    this.close_repository_tab(index, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab1, window, cx| {
                this.switch_repository_tab(0, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab2, window, cx| {
                this.switch_repository_tab(1, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab3, window, cx| {
                this.switch_repository_tab(2, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab4, window, cx| {
                this.switch_repository_tab(3, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab5, window, cx| {
                this.switch_repository_tab(4, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab6, window, cx| {
                this.switch_repository_tab(5, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab7, window, cx| {
                this.switch_repository_tab(6, window, cx)
            }))
            .on_action(cx.listener(|this, _: &SelectRepositoryTab8, window, cx| {
                this.switch_repository_tab(7, window, cx)
            }))
            .on_action(cx.listener(|_, _: &MinimizeWindow, window, _| window.minimize_window()))
            .on_action(cx.listener(|_, _: &ToggleFullScreen, window, _| window.toggle_fullscreen()))
            .on_action(cx.listener(|this, _: &CloseWindow, window, _| {
                if this.operation_busy.is_none() {
                    window.remove_window();
                }
            }))
            .on_action(cx.listener(|_, _: &ZoomWindow, window, _| window.zoom_window()))
            .on_action(cx.listener(|this, _: &OpenRecentRepository0, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(0, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository1, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(1, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository2, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(2, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository3, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(3, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository4, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(4, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository5, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(5, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository6, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(6, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository7, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(7, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository8, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(8, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenRecentRepository9, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.open_recent_repository_index(9, window, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &ClearRecentRepositories, window, cx| {
                    if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                        this.clear_recent_repositories(window, cx);
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, window, cx| {
                    if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                        this.navigate_back(window, cx);
                    }
                }),
            )
            .drag_over::<ExternalPaths>(|style, _, _, _| style)
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    this.open_external_paths(paths.paths(), window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowProjects, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.show_projects(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowAbout, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.about(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CheckForUpdates, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.check_for_updates(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowSettings, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.show_settings(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ShowChanges, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.show_working(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CommitStaged, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    this.commit_staged_shortcut(window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &OpenRepository, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.choose_repository(action, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                if !window.has_active_dialog(cx) && !window.has_active_sheet(cx) {
                    native_accessibility::dismiss_menus_for_overlay(window, cx);
                    this.choose_repository(&OpenRepository, window, cx);
                }
            }))
            .on_action(cx.listener(|this, action: &Refresh, window, cx| {
                if this.refresh_open_stashes(window, cx) {
                    return;
                }
                if !window.has_active_dialog(cx)
                    && !window.has_active_sheet(cx)
                    && this.page == AppPage::Repository
                {
                    this.refresh(action, window, cx);
                }
            }))
            .on_action(cx.listener(Self::search))
            .on_action(cx.listener(Self::find_in_comparison))
            .on_action(cx.listener(Self::clear_search))
            // Editor Escape is a distinct action from the list binding. Find
            // and native editor popovers consume it first; otherwise it is Back.
            .on_action(
                cx.listener(|this, _: &gpui_kit::component::input::Escape, window, cx| {
                    this.clear_search(&ClearSearch, window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &BackHistory, window, cx| this.navigate_back(window, cx)),
            )
            .on_action(cx.listener(|this, _: &NextTextChange, window, cx| {
                this.navigate_text_change(true, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousTextChange, window, cx| {
                this.navigate_text_change(false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &NextRow, window, cx| {
                this.move_selection(1, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &PreviousRow, window, cx| {
                this.move_selection(-1, false, window, cx)
            }))
            .on_action(cx.listener(|this, _: &FirstRow, window, cx| {
                this.move_selection(-1, true, window, cx)
            }))
            .on_action(
                cx.listener(|this, _: &LastRow, window, cx| {
                    this.move_selection(1, true, window, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &NextPane, window, cx| {
                if this.page != AppPage::Repository
                    || window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                {
                    return;
                }
                if this.blame.owns_focus(window) {
                    this.open_blame_commit(window, cx);
                    return;
                }
                if this.mode == WorkspaceMode::Working {
                    // A control inside Working Changes' list takes Enter
                    // itself, as the key goes on to it.
                    if this.working_control_focused(window, cx) {
                        cx.propagate();
                    }
                    return;
                }
                if let Some(index) = this.selected_file {
                    this.select_file(index, window, cx);
                } else {
                    this.pane = Pane::Files;
                    window.focus(&this.file_focus, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, window, cx| {
                if this.page != AppPage::Repository
                    || window.has_active_dialog(cx)
                    || window.has_active_sheet(cx)
                {
                    return;
                }
                this.toggle_sidebar(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleProjectPane, window, cx| {
                this.toggle_project_pane(window, cx)
            }))
            .child(native_accessibility::beneath_modal(
                page_frame,
                window.has_active_dialog(cx),
            ))
            // Copies from any page or dialog are announced from here, and
            // what a scrolling body cannot announce from where it lies.
            .children(copy_feedback::announcement(window, cx))
            .children(copy_feedback::visual_toast(window, cx))
            .children(copy_feedback::alert_announcement(window, cx))
            // Deferred above the dialog layer: the last paint of the frame
            // that shows an edited draft ends `gitturtle.theme_edit_frame_ms`.
            .children(
                self.theme_editor
                    .take_edit_trace()
                    .map(|started| self.edit_trace_probe(started, cx)),
            )
    }
}

#[cfg(test)]
thread_local! {
    /// Room taken off the left of the body beside the project pane, in
    /// pixels, so the body is narrower than the window's content, as no test
    /// window draws it otherwise
    /// (`the_project_pane_is_fitted_to_the_body_it_is_drawn_in`).
    pub(super) static BODY_INSET: std::cell::Cell<f32> = const { std::cell::Cell::new(0.) };
}
