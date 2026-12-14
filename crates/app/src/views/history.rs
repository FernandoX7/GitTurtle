use super::*;
use crate::native_accessibility::LiveRegion as _;
use columns::ColumnId;
use gpui_kit::base::{Scrollbar, ScrollbarMode};
use gpui_kit::component::menu::{PopupMenu, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use std::cell::RefCell;

impl GitTurtle {
    /// `narrow` marks a History window too narrow for navigation. Its button
    /// then explains that, whatever the saved choice, instead of changing a
    /// choice nothing would show.
    pub(crate) fn render_rail(&self, narrow: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        div()
            .debug_selector(|| "repository-rail".into())
            .w(appearance::ui_size(44.))
            .h_full()
            .flex_shrink_0()
            .flex()
            .flex_col()
            .items_center()
            .py_3()
            .gap_3()
            .bg(rgb(colors.panel))
            .border_r_1()
            .border_color(rgb(colors.border))
            .when(self.mode == WorkspaceMode::History, |rail| {
                // Disabled, it keeps its action name with the reason, as the
                // palette's unavailable commands do.
                let (name, tooltip) = if narrow {
                    (
                        "Show branches and worktrees. Unavailable: widen the window",
                        "Widen the window to show branches and worktrees",
                    )
                } else {
                    ("Show branches and worktrees", "Show branches and worktrees")
                };
                #[cfg(test)]
                self.rail_navigation.set(Some((name, tooltip, narrow)));
                // A refused Toggle Sidebar changes nothing on screen, so it is
                // announced politely. Each refusal gets a fresh node, which
                // screen readers announce when it appears; it is out of flow
                // and draws nothing. AT-SPI announces the node's name and
                // AccessKit's macOS adapter its value, so both carry the text.
                let announcement = (narrow && self.navigation_refusals > 0).then_some((
                    self.navigation_refusals,
                    "Branches and worktrees unavailable: widen the window",
                ));
                #[cfg(test)]
                self.rail_announcement.set(announcement);
                rail.child(
                    button("rail-sidebar", "", "commit", false)
                        .debug_selector(|| "rail-sidebar".into())
                        .accessibility_label(name)
                        .tooltip(tooltip)
                        .disabled(narrow)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sidebar = true;
                            this.history_sidebar = true;
                            cx.notify();
                        })),
                )
                .when_some(announcement, |rail, (refusal, message)| {
                    rail.child(
                        div()
                            .id(("history-navigation-unavailable", refusal))
                            .debug_selector(|| "history-navigation-unavailable".into())
                            .role(Role::Status)
                            .polite()
                            .aria_label(message)
                            .aria_value(message)
                            .absolute()
                            .size(px(1.))
                            .overflow_hidden(),
                    )
                })
            })
            .child(
                button("rail-open", "", "folder", false)
                    .debug_selector(|| "rail-open".into())
                    // A marked tab's way back where the rail stands in the
                    // navigation's place (`close_menus_for_the_mark`), which
                    // takes no press that began elsewhere
                    // (`rail_way_back_key_down`).
                    .track_focus(&self.mark_way_back)
                    .capture_key_down(cx.listener(Self::rail_way_back_key_down))
                    .capture_key_up(cx.listener(Self::way_back_key_up))
                    .accessibility_label("Open repository")
                    .tooltip("Open repository")
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.choose_repository(&OpenRepository, window, cx)
                    })),
            )
            .child(div().flex_1())
            .child(app_icon(f32::from(appearance::ui_size(24.))))
            .into_any_element()
    }

    pub(crate) fn render_sidebar(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let form = self.sidebar_form(window, cx);
        // A marked tab's branches, worktrees and counts are those read
        // before the mark, of a repository the tab can no longer open: the
        // tree lists none and says what the mark says, as the header does
        // (`header_status`), read each frame, as a mark goes on and off
        // without a read. It listed them, "LOCAL BRANCHES 1" over "main",
        // and its keys browsed and acted on them.
        let marked = self.shown_tab_unavailable();
        div()
            .debug_selector(|| "history-sidebar".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(colors.panel))
            .border_r_1()
            .border_color(rgb(colors.border))
            .child(
                // The mode Buttons' frames stand at the pane's edge, where
                // the filter's box, the section labels and the rows' icons
                // do; their labels start a label inset in.
                div()
                    .min_h(crate::appearance::ui_size(40.))
                    .py_1()
                    .flex_shrink_0()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    .px(crate::appearance::ui_size(crate::appearance::PANE_INSET))
                    // Where the three labels do not fit one row, each mode
                    // becomes its glyph, named, before any wraps.
                    .children(NAV_MODES.map(|(mode, name, symbol, selector)| {
                        let selected = self.nav_mode == mode;
                        // Labelled or a glyph, the selected mode keeps its
                        // fill and draws the accent bar under its label or
                        // glyph (`mark_selected_mode`).
                        let control = if form.labelled_modes {
                            mark_selected_mode(
                                button(name, name, "", selected),
                                selected,
                                crate::LABEL_INSET,
                                "nav-mode-selected-bar",
                                colors.accent,
                            )
                        } else {
                            mark_selected_mode(
                                compact_control_name(
                                    button(name, "", symbol, selected),
                                    selector,
                                    name,
                                )
                                .tooltip(name),
                                selected,
                                crate::ICON_INSET,
                                "nav-mode-selected-bar",
                                colors.accent,
                            )
                        };
                        control
                            .debug_selector(move || selector.into())
                            .toggled(selected)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.nav_mode = mode;
                                this.rebuild_navigation(cx);
                                this.nav_scroll.scroll_to_item(0, ScrollStrategy::Top);
                                cx.notify();
                            }))
                    })),
            )
            .child(
                div()
                    .relative()
                    .px(crate::appearance::ui_size(crate::appearance::PANE_INSET))
                    .pb_3()
                    .child(
                        Input::new(&self.nav_search)
                            .aria_label(NAV_FILTER_NAME)
                            .text_size(crate::appearance::ui_text(11.)),
                    )
                    // Painted after the field, it fits its placeholder.
                    .child(crate::workspace::placeholder_fit(
                        self.nav_search.clone(),
                        &NAV_FILTER_FIT,
                        NAV_FILTER_PLACEHOLDERS,
                        11.,
                    )),
            )
            .child(crate::native_accessibility::clips_children(
                div()
                    .id("repository-navigation")
                    .role(Role::Tree)
                    // On a marked tab, the mode's line and its way back, as
                    // focus meets the tree: it was named "Branches and
                    // worktrees unavailable", the line and the way back left
                    // on static text inside a tree with no items.
                    .aria_label(if marked {
                        SharedString::from(nav_unavailable_name(self.nav_mode))
                    } else {
                        SharedString::from(nav_tree_label())
                    })
                    .key_context("GitTurtleNavigation")
                    .tab_stop(true)
                    .track_focus(&self.nav_focus)
                    .flex_1()
                    .min_h_0()
                    .relative()
                    // Its keys browse and act on the rows it lists, none on a
                    // marked tab.
                    .when(!marked, |tree| {
                        tree.on_action(cx.listener(
                            |this, _: &native_accessibility::NextNavigation, window, cx| {
                                this.move_navigation(true, false, window, cx)
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::PreviousNavigation, window, cx| {
                                this.move_navigation(false, false, window, cx)
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::FirstNavigation, window, cx| {
                                this.move_navigation(false, true, window, cx)
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::LastNavigation, window, cx| {
                                this.move_navigation(true, true, window, cx)
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::ExpandNavigation, window, cx| {
                                this.expand_navigation(true, window, cx)
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::CollapseNavigation, window, cx| {
                                this.expand_navigation(false, window, cx)
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::ActivateNavigation, window, cx| {
                                if let Some(index) = this.nav_cursor {
                                    this.activate_navigation(index, window, cx);
                                }
                            },
                        ))
                        .on_action(cx.listener(
                            |this, _: &native_accessibility::ManageNavigation, window, cx| {
                                this.manage_navigation(window, cx)
                            },
                        ))
                    })
                    .map(|tree| {
                        if marked {
                            // Its way back below the line, Refresh, refused at
                            // once while a write runs, and for the whole of a
                            // press that began refused (`way_back_key_down`);
                            // the Refresh shortcut, unlike it, reads the
                            // repository once even then, a passive read found
                            // harmless (FU44-C). It says why as the
                            // other refused controls do, dimmed with the busy
                            // reason in its tooltip once the write looks busy, or
                            // at once as a press is refused. It was drawn
                            // enabled, its tooltip only its name and shortcut,
                            // and a press did nothing. Focus goes there from a
                            // menu the mark closed (`close_menus_for_the_mark`).
                            static SHORTCUT: std::sync::LazyLock<SharedString> =
                                std::sync::LazyLock::new(|| {
                                    shortcuts::label(shortcuts::ShortcutId::Refresh).into()
                                });
                            let refresh = crate::empty_state::action(
                                "navigation-refresh",
                                "Refresh",
                                "refresh",
                            )
                            .track_focus(&self.mark_way_back)
                            .capture_key_down(cx.listener(Self::way_back_key_down))
                            .capture_key_up(cx.listener(Self::way_back_key_up))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.way_back_pointer_down(cx)),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.way_back_pointer_up()),
                            )
                            .on_mouse_up_out(
                                MouseButton::Left,
                                cx.listener(|this, _, _, _| this.way_back_pointer_up()),
                            )
                            .on_click(cx.listener(
                                |this, event, window, cx| this.press_way_back(event, window, cx),
                            ));
                            tree.child(
                                EmptyState::new(
                                    "navigation-unavailable",
                                    nav_unavailable_line(self.nav_mode),
                                )
                                .tooltip(crate::branch_actions::UNAVAILABLE_WAY_BACK)
                                .action(self.refusing_with_reason(
                                    refresh,
                                    "navigation-refresh",
                                    self.operation_busy.is_some(),
                                    |app| crate::workspace::WaitingTooltip {
                                        name: "Refresh".into(),
                                        shortcut: Some(SHORTCUT.clone()),
                                        dimmed: app.operation_shown().is_some(),
                                    },
                                    cx,
                                ))
                                .pane(cx),
                            )
                        } else {
                            tree.child(
                                uniform_list(
                                    "navigation",
                                    self.nav_rows.len(),
                                    cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                                        range
                                            .map(|i| this.render_nav_row(i, cx))
                                            .collect::<Vec<_>>()
                                    }),
                                )
                                .size_full()
                                .track_scroll(&self.nav_scroll),
                            )
                        }
                    })
                    // Its keyboard ring on its own edge, over the rows, so
                    // none of them moves.
                    .children(self.focus_ring.edge(&self.nav_focus, rgb(colors.accent)))
                    // The mark closes it as it lands
                    // (`close_menus_for_the_mark`), and a marked tree opens
                    // none.
                    .children(self.nav_menu.as_ref().map(|menu| {
                        menu.render("navigation-menu-overlay", Self::dismiss_nav_menu, cx)
                    })),
            ))
            // Each of its lines whole, or none of it: the tree's accessible
            // name keeps the keys. A marked tree takes none of them.
            .when(form.hint && !marked, |sidebar| {
                sidebar.child(
                    div()
                        .debug_selector(|| "navigation-hint".into())
                        .p_3()
                        .text_size(crate::appearance::ui_text(10.))
                        .text_color(rgb(colors.muted))
                        .border_t_1()
                        .border_color(rgb(colors.border))
                        .child(nav_hint_lines().join("\n")),
                )
            })
            .into_any_element()
    }

    /// How the navigation lays out at the width it is drawn at
    /// ([`SidebarForm`]), decided before layout from the interface font: the
    /// width its panel group last gave it, or before that its saved width,
    /// within its 1 px right border.
    pub(crate) fn sidebar_form(&self, window: &Window, cx: &App) -> SidebarForm {
        let width = self
            .history_panels
            .read(cx)
            .sizes()
            .first()
            .copied()
            .filter(|size| *size != gpui_kit::base::PANEL_MIN_SIZE)
            .unwrap_or(px(self.settings.navigation_width))
            - px(1.);
        let widths = cached_width(&SIDEBAR_WIDTHS, &LineKey::current(window), || {
            let label = appearance::ui_text(12.);
            SidebarWidths {
                modes: NAV_MODES.map(|(_, name, _, _)| line_widths(&[(name, label)], window)),
                hint: nav_hint_lines()
                    .iter()
                    .map(|line| line_widths(&[(line, appearance::ui_text(10.))], window))
                    .fold(px(0.), Pixels::max),
            }
        });
        let rem = window.rem_size();
        // The toggles `gap_1` apart, inside the row's pane insets.
        let modes = widths
            .modes
            .iter()
            .map(|label| self.labelled_width(*label, false, window))
            .fold(rem * 0.25 * (NAV_MODES.len() - 1) as f32, |sum, toggle| {
                sum + toggle
            });
        let insets = window.pixel_snap(appearance::ui_size(appearance::PANE_INSET)) * 2.;
        SidebarForm {
            labelled_modes: modes <= width - insets,
            // Inside the hint's `p_3` either side.
            hint: widths.hint <= width - rem * 0.75 * 2.,
        }
    }

    /// The navigator's row `index` where it is a folder: a tree item named
    /// for what activating it does, its name and its branches counted with
    /// their noun ([`folder_name`]).
    pub(super) fn render_nav_folder(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let NavRow::Folder {
            label,
            depth,
            count,
            expanded,
            ..
        } = self.nav_rows.get(index)?.clone()
        else {
            return None;
        };
        let colors = palette(cx);
        let label = label.as_str();
        Some(
            div()
                .id(self.nav_row_key(index))
                .role(Role::TreeItem)
                .aria_level(depth + 1)
                .when(self.nav_cursor == Some(index), |row| {
                    row.aria_active_descendant()
                        .border_l_2()
                        .border_color(rgb(colors.accent))
                })
                .aria_expanded(expanded)
                .aria_label(folder_name(expanded, label, count))
                .w_full()
                .h(crate::appearance::ui_size(30.))
                .pl(nav_row_inset(depth, self.nav_cursor == Some(index)))
                .pr_3()
                .flex()
                .items_center()
                .gap_1()
                .text_size(crate::appearance::ui_text(12.))
                .text_color(rgb(colors.muted))
                .cursor_pointer()
                .hover(|s| s.bg(rgb(colors.hover)).text_color(rgb(colors.text)))
                .active(|s| s.bg(rgb(colors.selected)))
                .child(div().w(px(12.)).child(if expanded { "⌄" } else { "›" }))
                .child(icon("folder", 14., colors.muted))
                .child(div().flex_1().truncate().child(label.to_owned()))
                .child(
                    div()
                        .text_size(crate::appearance::ui_text(10.))
                        .child(count.to_string()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.activate_navigation(index, window, cx)
                })),
        )
    }

    pub(crate) fn render_nav_row(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let row = self.nav_rows[index].clone();
        if let NavRow::Section(label, count) = row {
            return div()
                .debug_selector(move || format!("nav-section/{label}/{count}"))
                .w_full()
                .h(crate::appearance::ui_size(30.))
                .px(crate::appearance::ui_size(crate::appearance::PANE_INSET))
                .pt_2()
                .flex()
                .items_center()
                .justify_between()
                .text_size(crate::appearance::ui_text(
                    crate::appearance::SECTION_LABEL_TEXT,
                ))
                .font_weight(FontWeight::MEDIUM)
                .text_color(rgb(colors.muted))
                .child(label)
                .child(count.to_string())
                .into_any_element();
        }
        if let NavRow::SectionToggle {
            key: _,
            label,
            count,
            truncated,
            expanded,
        } = row
        {
            let count_text = if truncated {
                format!("{count}+")
            } else {
                count.to_string()
            };
            let spoken = format!(
                "{} {label} ({count_text})",
                if expanded { "Collapse" } else { "Expand" }
            );
            return native_accessibility::recorded(
                div()
                    .id(self.nav_row_key(index))
                    .debug_selector(move || format!("nav-row-{index}"))
                    .role(Role::TreeItem)
                    .aria_level(1)
                    .when(self.nav_cursor == Some(index), |row| {
                        row.aria_active_descendant()
                            .border_l_2()
                            .border_color(rgb(colors.accent))
                    })
                    .aria_expanded(expanded)
                    .aria_label(spoken)
                    .w_full()
                    .h(crate::appearance::ui_size(30.))
                    .pl(nav_row_inset(0, self.nav_cursor == Some(index)))
                    .pr_3()
                    .pt_1()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .text_size(crate::appearance::ui_text(
                        crate::appearance::SECTION_LABEL_TEXT,
                    ))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(colors.muted))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgb(colors.hover)).text_color(rgb(colors.text)))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(div().w(px(12.)).child(if expanded { "⌄" } else { "›" }))
                            .child(label),
                    )
                    .child(count_text)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.activate_navigation(index, window, cx)
                    })),
            )
            .into_any_element();
        }
        if let Some(folder) = self.render_nav_folder(index, cx) {
            // Its node recorded for tests, which read the name it is drawn
            // with; transparent otherwise.
            return native_accessibility::recorded(folder).into_any_element();
        }
        let (name, symbol, active, depth, tooltip) = match &row {
            NavRow::All => (
                "All history".to_string(),
                "commit",
                self.scope.is_none(),
                0,
                "All history".to_string(),
            ),
            NavRow::Branch(i, depth) => {
                let branch = &self.branches[*i];
                (
                    format!(
                        "{}{}",
                        if branch.current { "• " } else { "" },
                        navigation::branch_label(&branch.name, *depth)
                    ),
                    "branch",
                    self.scope.as_ref().is_some_and(|s| s.0 == branch.name),
                    *depth,
                    format!(
                        "{}{}",
                        branch.name,
                        if branch.current { " · HEAD" } else { "" }
                    ),
                )
            }
            NavRow::Tag(i) => {
                let tag = &self.tags[*i];
                (
                    tag.name.clone(),
                    "tag",
                    false,
                    1,
                    format!("{} · {}", tag.name, short_oid(&tag.target_oid)),
                )
            }
            NavRow::Stash(i) => {
                let stash = &self.stashes[*i];
                (
                    stash.name.clone(),
                    "clock",
                    false,
                    1,
                    format!("{} · {}", stash.selector, stash.name),
                )
            }
            NavRow::Submodule(i) => {
                let sub = &self.submodules[*i];
                let path_str = sub.path.to_string_lossy();
                (
                    format!("{path_str} · {}", sub.state.label()),
                    "folder",
                    false,
                    1,
                    format!(
                        "{} ({}) · {} · {}",
                        sub.name,
                        path_str,
                        sub.state.label(),
                        short_oid(&sub.index_oid)
                    ),
                )
            }
            NavRow::Worktree(i) => {
                let tree = &self.worktrees[*i];
                (
                    self.project_name(&tree.path),
                    "worktree",
                    self.path.as_ref() == Some(&tree.path),
                    0,
                    format!(
                        "{}\n{}\n{}{}{}{}",
                        self.project_name(&tree.path),
                        tree.path.display(),
                        tree.branch.as_deref().unwrap_or("Detached HEAD"),
                        if tree.locked { " · locked" } else { "" },
                        if tree.prunable { " · prunable" } else { "" },
                        if tree.detached { " · detached" } else { "" }
                    ),
                )
            }
            _ => unreachable!("section and folder rows handled above"),
        };
        let detached_head = self
            .work_status
            .as_ref()
            .is_some_and(|status| status.branch.is_none());
        let contextual_branch = match &row {
            NavRow::Branch(index, _) => Some(BranchMenuTarget {
                name: self.branches[*index].name.clone(),
                remote: self.branches[*index].remote,
                current: self.branches[*index].current,
                detached_head,
            }),
            _ => None,
        };
        let contextual_tag = match &row {
            NavRow::Tag(index) => Some(self.tags[*index].clone()),
            _ => None,
        };
        let contextual_stash = match &row {
            NavRow::Stash(index) => Some(self.stashes[*index].clone()),
            _ => None,
        };
        let contextual_submodule = match &row {
            NavRow::Submodule(index) => Some(self.submodules[*index].clone()),
            _ => None,
        };
        let branch_owner = cx.entity().downgrade();
        let branch_repository = self.path.clone();
        let contextual_worktree = match &row {
            NavRow::Worktree(index) => Some(self.worktrees[*index].clone()),
            _ => None,
        };
        let element = div()
            .id(self.nav_row_key(index))
            .debug_selector(move || format!("nav-row-{index}"))
            .role(Role::TreeItem)
            .aria_level(depth + 1)
            .when(self.nav_cursor == Some(index), |row| {
                row.aria_active_descendant()
                    .border_l_2()
                    .border_color(rgb(colors.accent))
            })
            .aria_label(tooltip.clone())
            .aria_selected(active)
            .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
            .w_full()
            .h(crate::appearance::ui_size(30.))
            .pl(nav_row_inset(depth, self.nav_cursor == Some(index)))
            .pr_3()
            .flex()
            .items_center()
            .gap_2()
            .text_size(crate::appearance::ui_text(12.))
            .overflow_hidden()
            .cursor_pointer()
            .bg(rgb(if active {
                colors.selected
            } else {
                colors.panel
            }))
            .hover(|s| s.bg(rgb(colors.row_hover(active))))
            .active(|s| s.bg(rgb(colors.selected)))
            .text_color(rgb(colors.sidebar_row(active).0))
            .when(active, |row| row.font_weight(FontWeight::MEDIUM))
            .child(icon(symbol, 15., colors.sidebar_row(active).1))
            .child(div().flex_1().min_w_0().truncate().child(name))
            .on_click(
                cx.listener(move |this, _, window, cx| this.activate_navigation(index, window, cx)),
            );
        if let Some(target) = contextual_branch {
            let built_key = target.clone();
            element
                .app_context_menu(move |menu, window, cx| {
                    let (gone, wait) = branch_owner
                        .upgrade()
                        .map_or((true, None), |owner| (false, owner.read(cx).menu_wait()));
                    branch_row_menu(
                        menu,
                        branch_owner.clone(),
                        branch_repository.clone(),
                        target.clone(),
                        (gone, wait),
                        window,
                        cx,
                    )
                })
                .built_from(built_key)
                // A write's start or end builds the open menu again.
                .follows_writes(cx.entity().downgrade())
                .into_any_element()
        } else if let Some(tag) = contextual_tag {
            let built_key = (tag.name.clone(), tag.oid.clone(), tag.target_oid.clone());
            element
                .app_context_menu(move |menu, _, cx| {
                    let wait = branch_owner
                        .upgrade()
                        .and_then(|owner| owner.read(cx).menu_wait());
                    tag_row_menu(
                        menu,
                        branch_owner.clone(),
                        branch_repository.clone(),
                        tag.clone(),
                        wait,
                    )
                })
                .built_from(built_key)
                .follows_writes(cx.entity().downgrade())
                .into_any_element()
        } else if let Some(stash) = contextual_stash {
            let built_key = (stash.selector.clone(), stash.oid.clone());
            element
                .app_context_menu(move |menu, _, cx| {
                    let wait = branch_owner
                        .upgrade()
                        .and_then(|owner| owner.read(cx).menu_wait());
                    stash_row_menu(
                        menu,
                        branch_owner.clone(),
                        branch_repository.clone(),
                        stash.clone(),
                        wait,
                    )
                })
                .built_from(built_key)
                .follows_writes(cx.entity().downgrade())
                .into_any_element()
        } else if let Some(submodule) = contextual_submodule {
            let built_key = (
                submodule.path.clone(),
                submodule.index_oid.clone(),
                submodule.state,
            );
            element
                .app_context_menu(move |menu, _, cx| {
                    let wait = branch_owner
                        .upgrade()
                        .and_then(|owner| owner.read(cx).menu_wait());
                    submodule_row_menu(
                        menu,
                        branch_owner.clone(),
                        branch_repository.clone(),
                        submodule.clone(),
                        wait,
                    )
                })
                .built_from(built_key)
                .follows_writes(cx.entity().downgrade())
                .into_any_element()
        } else if let Some(tree) = contextual_worktree {
            element
                .app_context_menu(move |menu, _, cx| {
                    let refusal = branch_owner.upgrade().map_or((true, None), |owner| {
                        let owner = owner.read(cx);
                        (
                            owner.path != branch_repository || owner.page != AppPage::Repository,
                            owner.menu_wait(),
                        )
                    });
                    worktree_row_menu(
                        menu,
                        branch_owner.clone(),
                        branch_repository.clone(),
                        tree.clone(),
                        refusal,
                    )
                })
                // A write's start or end builds the open menu again.
                .follows_writes(cx.entity().downgrade())
                .into_any_element()
        } else {
            element.into_any_element()
        }
    }

    /// Shift-F10, or on Linux the Menu key, in the navigator: opens the
    /// cursor row's menu below it, the one a right-click on a branch or a
    /// worktree opens, its actions unavailable while a write runs and
    /// built again in place as one starts or ends. It stays with its branch
    /// or worktree as rows come or go above it, drawn beside its row where
    /// that row now stands, as the cursor stays on it
    /// (`rebuild_navigation`), and closes once its branch or worktree leaves
    /// the tree, deleted or renamed.
    pub(crate) fn manage_navigation(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.nav_menu.is_some() || window.has_active_dialog(cx) || window.has_active_sheet(cx) {
            return;
        }
        let Some(index) = self.nav_cursor else {
            return;
        };
        let (owner, repository) = (cx.entity().downgrade(), self.path.clone());
        // The cursor row still shows the branch or worktree the menu opened
        // on, wherever rows that came or went above it moved that row.
        let held = self.nav_row_key(index);
        let shown = repository.clone();
        let holds = move |app: &GitTurtle| {
            app.path == shown
                && app.nav_cursor.and_then(|index| app.nav_ids.get(index)) == Some(&held)
        };
        type Build =
            Box<dyn Fn(PopupMenu, &GitTurtle, &mut Window, &mut Context<PopupMenu>) -> PopupMenu>;
        let (depth, build): (usize, Build) = match self.nav_rows.get(index) {
            Some(NavRow::Branch(branch, depth)) => {
                let branch = &self.branches[*branch];
                let (name, remote) = (branch.name.clone(), branch.remote);
                (
                    *depth,
                    Box::new(move |menu, app: &GitTurtle, window, cx| {
                        let current = app
                            .branches
                            .iter()
                            .any(|b| b.remote == remote && b.name == name && b.current);
                        let detached_head = app
                            .work_status
                            .as_ref()
                            .is_some_and(|status| status.branch.is_none());
                        branch_row_menu(
                            menu,
                            owner.clone(),
                            repository.clone(),
                            BranchMenuTarget {
                                name: name.clone(),
                                remote,
                                current,
                                detached_head,
                            },
                            (false, app.menu_wait()),
                            window,
                            cx,
                        )
                    }),
                )
            }
            Some(NavRow::Tag(tag)) => {
                let tag = self.tags[*tag].clone();
                (
                    1,
                    Box::new(move |menu, app: &GitTurtle, _, _| {
                        tag_row_menu(
                            menu,
                            owner.clone(),
                            repository.clone(),
                            tag.clone(),
                            app.menu_wait(),
                        )
                    }),
                )
            }
            Some(NavRow::Stash(stash)) => {
                let stash = self.stashes[*stash].clone();
                (
                    1,
                    Box::new(move |menu, app: &GitTurtle, _, _| {
                        stash_row_menu(
                            menu,
                            owner.clone(),
                            repository.clone(),
                            stash.clone(),
                            app.menu_wait(),
                        )
                    }),
                )
            }
            Some(NavRow::Submodule(submodule)) => {
                let submodule = self.submodules[*submodule].clone();
                (
                    1,
                    Box::new(move |menu, app: &GitTurtle, _, _| {
                        submodule_row_menu(
                            menu,
                            owner.clone(),
                            repository.clone(),
                            submodule.clone(),
                            app.menu_wait(),
                        )
                    }),
                )
            }
            Some(NavRow::Worktree(tree)) => {
                let tree = self.worktrees[*tree].clone();
                (
                    0,
                    Box::new(move |menu, app: &GitTurtle, _, _| {
                        let elsewhere = app.path != repository || app.page != AppPage::Repository;
                        worktree_row_menu(
                            menu,
                            owner.clone(),
                            repository.clone(),
                            tree.clone(),
                            (elsewhere, app.menu_wait()),
                        )
                    }),
                )
            }
            _ => return,
        };
        // Drawn beside the row where the list lays it out, which
        // `rebuild_navigation` moves as rows come or go above it.
        let anchor = native_accessibility::ListRow::new(
            &self.nav_scroll,
            index,
            crate::appearance::ui_size(30.),
            nav_row_inset(depth, true),
        );
        self.nav_menu = Some(native_accessibility::KeyboardMenu::following(
            anchor,
            self.nav_focus.clone(),
            build,
            holds,
            // A branch's or a worktree's items read nothing HEAD changes.
            None,
            Self::dismiss_nav_menu,
            self,
            window,
            cx,
        ));
        cx.notify();
    }

    /// Closes the navigator's keyboard menu. A press outside it leaves focus
    /// in the menu, so focus returns to the tree; an item or Escape has
    /// moved it already, to the tree or to the dialog the item opened.
    pub(super) fn dismiss_nav_menu(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(menu) = self.nav_menu.take() {
            if menu.has_focus(window, cx) || window.focused(cx).is_none() {
                window.focus(&self.nav_focus, cx);
            }
            cx.notify();
        }
    }

    /// What History's scope toolbar counts, as it draws it: the commits a
    /// search found, or the first and last rows of the page shown, formatted
    /// only when they change ([`SCOPE_COUNT_TEXT`]), so a steady render
    /// formats nothing. Every frame formatted it.
    pub(super) fn history_scope_count(&self) -> SharedString {
        let count = if self.history_search_active() {
            ScopeCount::Found(self.visible.len())
        } else {
            ScopeCount::Rows(
                self.history_paging.offset + usize::from(!self.visible.is_empty()),
                self.history_paging.offset + self.visible.len(),
            )
        };
        SCOPE_COUNT_TEXT.with_borrow_mut(|texts| texts.get(count, |&count| count.text()).clone())
    }

    /// The name of the scope History shows, as its toolbar draws it, made
    /// again only when the scope changes ([`SCOPE_NAME_TEXT`]). Every frame
    /// copied it twice.
    pub(super) fn history_scope_name(&self) -> SharedString {
        let name = self.scope.as_ref().map(|(name, _)| name.as_str());
        SCOPE_NAME_TEXT.with_borrow_mut(|texts| {
            texts
                .get_where(
                    |kept| kept.as_deref() == name,
                    || name.map(str::to_owned),
                    |name| scope_name_text(name.as_deref()),
                )
                .clone()
        })
    }

    /// History's scope toolbar. Where the column is narrower than the
    /// labelled row needs, Columns and the paging buttons keep only their
    /// icons, tooltips and accessible names, and the scope name and count
    /// yield first, so paging stays inside the column.
    pub(super) fn render_history_scope_toolbar(
        &self,
        scope: SharedString,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let count = self.history_scope_count();
        // The width `history_width` last recorded, exactly.
        let column = px(self.history_width);
        // New history a quiet read observed: its words where they fit, and
        // Latest, its action, marked.
        let cue = self.history_update_cue();
        let compact = column
            < labelled_scope_toolbar_width(
                &count,
                &scope,
                cue.as_ref().map(|cue| cue.label.as_ref()),
                window,
            );
        // A control's name, what it does, and the tooltip the compact toolbar
        // gives it, which leads with that name: static text, so a render
        // formats none of them.
        macro_rules! named {
            ($name:literal, $description:literal) => {
                ($name, $description, concat!($name, " · ", $description))
            };
        }
        // Compact, each keeps the app's own artwork, turned: `icon` a quarter
        // turn clockwise per 0.25 of `turn`.
        let paging = |id: &'static str,
                      (name, description, tooltip): (&'static str, &'static str, &'static str),
                      labelled: &str,
                      icon: &'static str,
                      turn: f32| {
            if compact {
                compact_control_name(
                    button(id, "", "", false).icon(
                        Icon::default()
                            .path(icon)
                            .size(appearance::ui_size(16.))
                            .rotate(percentage(turn)),
                    ),
                    id,
                    name,
                )
                .tooltip(tooltip)
            } else {
                button(id, name, labelled, false).tooltip(description)
            }
        };
        let columns = if compact {
            compact_control_name(
                button("columns", "", "columns", self.column_menu),
                "columns",
                "Columns",
            )
            .tooltip("Columns · Choose what appears in history")
        } else {
            button("columns", "Columns", "columns", self.column_menu)
        }
        .debug_selector(|| "columns".into())
        .track_focus(&self.columns_focus)
        .on_click(cx.listener(|this, _, window, cx| {
            // A press leaves focus where it is, and closing the panel takes
            // a control inside it away: the button takes focus instead.
            if this.column_menu && this.columns_panel_focus.contains_focused(window, cx) {
                this.columns_focus.focus(window, cx);
            }
            this.column_menu = !this.column_menu;
            cx.notify();
        }));
        // Latest jumps to the top, where the newest rows are; Previous and
        // Older page up and down.
        let latest = paging(
            "history-newest",
            named!(
                "Latest",
                "Read current local history and show its newest rows; keeps the selected inspector"
            ),
            "",
            "icons/arrow-left.svg",
            0.25,
        )
        .debug_selector(|| "history-newest".into())
        // `request_history_discovery` refuses while a write runs; it looks
        // unavailable for that once the write looks busy.
        .map(|latest| {
            let unread = self.repository.is_none() || self.loading.is_some();
            crate::workspace::refusing(
                latest,
                || "history-newest".into(),
                unread || self.operation_busy.is_some(),
                unread || self.operation_shown().is_some(),
            )
        })
        .on_click(cx.listener(|this, _, window, cx| this.show_latest_history(window, cx)));
        // While there is new history, Latest, which shows it and ends the
        // cue, leads its name and tooltip with the cue's words, and an accent
        // dot in its top right corner marks it, so the cue is seen where its
        // words do not fit. The dot is laid over the button from a box of the
        // button's own size, rather than from the content inside the
        // button's padding, where it touched the label and the glyph. It
        // sits 1 px in from the button's edge, 5 px across, so it stands at
        // least 2 px clear of the compact square's up arrow, whose ink ends
        // 8.8 px from the square's right edge at the default size, beside
        // the rows the dot covers; the 6 px dot 2 px in stood 0.8 px from it
        // there and 0.9 px at 18 pt.
        let latest = match &cue {
            Some(cue) => {
                let name = SharedString::from(format!("Latest · {}", cue.label));
                let latest = if compact {
                    compact_control_label(latest, "history-newest", name.clone())
                } else {
                    latest.accessibility_label(name.clone())
                };
                div()
                    .relative()
                    .flex_shrink_0()
                    .child(latest.tooltip(format!(
                        "{name} · Read current local history and show its newest rows; keeps the selected inspector"
                    )))
                    .child(
                        div()
                            .debug_selector(|| "history-newest-dot".into())
                            .absolute()
                            .top(appearance::ui_size(1.))
                            .right(appearance::ui_size(1.))
                            .size(appearance::ui_size(5.))
                            .rounded_full()
                            .bg(rgb(colors.accent)),
                    )
                    .into_any_element()
            }
            None => latest.into_any_element(),
        };
        let previous = paging(
            "history-previous",
            named!(
                "Previous",
                "Read the preceding page; your selected comparison remains available"
            ),
            "",
            "icons/chevron.svg",
            0.75,
        )
        .debug_selector(|| "history-previous".into())
        .disabled(
            self.history_search_active()
                || self.loading.is_some()
                || self.history_paging.offset == 0,
        )
        .on_click(cx.listener(|this, _, window, cx| {
            this.request_history_page(
                this.history_paging
                    .offset
                    .saturating_sub(history_paging::PAGE_SIZE),
                window,
                cx,
            );
        }));
        let older = paging(
            "load-more",
            named!(
                "Older",
                "Continue the captured history; retains up to 5,000 rows in a bounded window"
            ),
            "chevron",
            "icons/chevron.svg",
            0.25,
        )
        .debug_selector(|| "load-more".into())
        .disabled(
            self.repository.is_none()
                || self.history_search_active()
                || self.loading.is_some()
                || self.history_paging.next_offset.is_none(),
        )
        .on_click(cx.listener(|this, _, window, cx| {
            if let Some(offset) = this.history_paging.next_offset {
                this.request_history_page(offset, window, cx);
            }
        }));
        let name = |scope: SharedString| {
            div()
                .max_w(px(190.))
                .truncate()
                .font_weight(FontWeight::MEDIUM)
                .child(scope)
        };
        let count_label = |count: SharedString| {
            div()
                .text_size(crate::appearance::ui_text(10.))
                .text_color(rgb(colors.muted))
                .child(count)
        };
        // The cue's polite status, announced once as it appears: its words,
        // whole, beside the count where `drawn`, and otherwise a node out of
        // flow that draws nothing.
        let notice = |cue: &history_updates::UpdateCue, drawn: bool| {
            let node = div()
                .id("history-update-status")
                .debug_selector(|| "history-update-status".into())
                .role(Role::Status)
                .polite()
                .aria_label(cue.label.clone());
            if drawn {
                node.flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(crate::appearance::ui_text(10.))
                    .text_color(rgb(colors.text))
                    .child(cue.label.clone())
            } else {
                node.absolute().size(px(1.)).overflow_hidden()
            }
        };
        let toolbar = div()
            .debug_selector(|| "history-scope-toolbar".into())
            .relative()
            .h(crate::appearance::ui_size(40.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .px_3()
            .gap_2()
            .border_b_1()
            .border_color(rgb(colors.border));
        if compact {
            // A new-history cue's words first, whole or not at all, since
            // Latest's dot and name carry them too; then the count, drawn
            // whole or not at all, then the name beside it only where at
            // least its first character and ellipsis fit, so the row shows
            // nothing, the count, or both, as it widens, and never a clipped
            // or lone ellipsis.
            let gap = window.rem_size() * 0.5;
            let mut room = compact_scope_room(column, window);
            let shows_notice = cue
                .as_ref()
                .is_some_and(|cue| scope_notice_width(&cue.label, window) <= room);
            if let Some(cue) = cue.as_ref().filter(|_| shows_notice) {
                room -= scope_notice_width(&cue.label, window) + gap;
            }
            let count_width = scope_count_width(&count, window);
            let shows_count = count_width <= room;
            let shows_name =
                shows_count && room - count_width - gap >= scope_name_min_width(&scope, window);
            // The branch icon names what the row may have cut, formatted only
            // when its tooltip is shown.
            let summary = (scope.clone(), count.clone());
            // The paging buttons sit a quarter rem apart, as the comparison
            // path row's icon buttons do; in the narrowest column the name
            // and count yield entirely.
            toolbar
                .child(
                    icon("branch", 15., colors.accent)
                        .id("history-scope-icon")
                        .debug_selector(|| "history-scope-icon".into())
                        .tooltip(move |window, cx| {
                            let (scope, count) = &summary;
                            Tooltip::new(format!("{scope} · {count}")).build(window, cx)
                        }),
                )
                .child(
                    div()
                        .debug_selector(|| "history-scope-label".into())
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap_2()
                        .when(shows_name, |label| {
                            label.child(
                                name(scope)
                                    .debug_selector(|| "history-scope-name".into())
                                    .min_w_0(),
                            )
                        })
                        .when(shows_count, |label| {
                            label.child(
                                count_label(count)
                                    .debug_selector(|| "history-scope-count".into())
                                    .flex_shrink_0(),
                            )
                        })
                        .children(
                            cue.as_ref()
                                .filter(|_| shows_notice)
                                .map(|cue| notice(cue, true)),
                        ),
                )
                .children(
                    cue.as_ref()
                        .filter(|_| !shows_notice)
                        .map(|cue| notice(cue, false)),
                )
                .child(columns)
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(latest)
                        .child(previous)
                        .child(older),
                )
                .into_any_element()
        } else {
            toolbar
                .child(icon("branch", 15., colors.accent))
                .child(name(scope).debug_selector(|| "history-scope-name".into()))
                .child(count_label(count).debug_selector(|| "history-scope-count".into()))
                .children(cue.as_ref().map(|cue| notice(cue, true)))
                .child(div().flex_1())
                .child(columns)
                .child(latest)
                .child(previous)
                .child(older)
                .into_any_element()
        }
    }

    /// History, laid out for the width it has in the frame that draws it
    /// ([`crate::in_frame`]): it takes that width
    /// ([`Self::take_history_width`]) before anything in the frame lays its
    /// columns, toolbar or search controls out. Measured as History was
    /// prepainted, the width came after the columns were built for the one
    /// before, so each width step asked for a second frame that laid them
    /// out for the new one.
    pub(crate) fn render_history(&self, _: &Window, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity().downgrade();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                crate::in_frame::in_frame(move |bounds, window, cx| {
                    owner
                        .update(cx, |this, cx| {
                            // Before anything in this frame lays the columns
                            // out, the lane its new width reveals and the
                            // rows included.
                            let metrics = HistoryMetrics::current(window, this.widest_references());
                            this.history_metrics.set(metrics);
                            this.take_history_width(bounds.size.width);
                            this.render_history_at(window, cx)
                        })
                        .unwrap_or_else(|_| div().into_any_element())
                })
                .named("history"),
            )
            .into_any_element()
    }

    /// Takes the width History is laid out at in this frame. Layout snaps
    /// it to device pixels, so one window width always measures the same.
    /// It is kept exactly: a tolerance would keep a nearby stale width, and
    /// Subject takes the leftover, so the columns would land somewhere else
    /// after navigation is hidden and shown again.
    ///
    /// Where the list was last laid out at another width, it reveals the
    /// selected commit's lane, so a list narrowed to fewer lanes, as narrow
    /// History's one, shows that lane as well as its row, which the list's
    /// viewport probe reveals ([`Self::list_viewport_probe`]); the header's
    /// lane buttons and the rows built in this frame read it. The list's own
    /// record decides, not the window's width: a warm tab brings back the
    /// layout and lanes it was left with, at a width the window may have
    /// taken while another tab showed, and revealed only for a new window
    /// width, a tab left at 1,480 px and shown again in a half tile kept its
    /// selected commit's lane out of its one. It reveals nothing while a cold
    /// tab is restored or before the list was first laid out, which keep a
    /// saved view, as the probe's reveal does not.
    pub(super) fn take_history_width(&mut self, width: Pixels) {
        let taken = f32::from(width);
        if self.history_width != taken {
            #[cfg(test)]
            HISTORY_WIDTHS.with(|count| count.set(count.get() + 1));
            self.history_width = taken;
        }
        if self.repository_tabs.restoring.is_none()
            && self
                .history_list_layout
                .is_some_and(|(list, _)| list.width != width)
            && let Some(index) = self.selected_commit
            && self.visible.contains(&index)
        {
            self.reveal_graph_lane(index);
        }
    }

    /// History as [`Self::render_history`] builds it, for the width it took.
    pub(super) fn render_history_at(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let scope = self.history_scope_name();
        let metrics = self.history_metrics.get();
        let columns = self.history_column_layout();
        #[cfg(test)]
        HISTORY_LANES.with_borrow_mut(|lanes| {
            if let Some(lanes) = lanes {
                let rows = self.history_rows(cx);
                lanes.push((rows.lane_offset, self.layout_lane_capacity(&rows.columns)));
            }
        });
        let table_width = columns.content_width + metrics.insets();
        let history = if self.commits.is_empty() && self.error.is_some() {
            empty(
                "Could not open repository",
                self.error.as_deref().unwrap_or_default(),
            )
        } else if self.visible.is_empty()
            && let Some(line) = self.history_search_no_match()
        {
            self.history_no_match(line, cx)
        } else if self.visible.is_empty()
            && let Some((title, description)) = self.history_search_empty()
        {
            self.history_search_state(title, description, window, cx)
        } else if self.visible.is_empty() && self.loading.is_none() && self.repository.is_some() {
            if self.commits.is_empty() {
                // The composer makes the first commit.
                EmptyState::new(
                    "history-no-commits",
                    "No commits yet · Your first commit starts in Changes",
                )
                .action(
                    empty_state::action("history-open-changes", "Open Changes", "changes")
                        .on_click(cx.listener(|this, _, window, cx| this.show_working(window, cx))),
                )
                .pane(cx)
            } else {
                self.history_no_match("No loaded commits match this search".into(), cx)
            }
        } else if self.visible.is_empty() {
            empty(
                if self.loading.is_some() {
                    "Reading local history…"
                } else {
                    "Your history, at a glance"
                },
                if self.loading.is_some() {
                    "Loading commit history from this repository."
                } else {
                    "Open a Git repository to explore branches, worktrees and changes."
                },
            )
        } else {
            uniform_list(
                "commits",
                self.visible.len(),
                cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let rows = this.history_rows(cx);
                    range
                        .map(|i| this.render_commit_row(i, &rows, cx))
                        .collect::<Vec<_>>()
                }),
            )
            .size_full()
            .track_scroll(&self.history_scroll)
            .into_any_element()
        };
        // A narrow window scrolls the columns sideways; an empty state stays
        // centered in the part of the list that is visible, not in all columns.
        let history = if self.visible.is_empty() {
            let visible = self.history_width.min(table_width) - 2.;
            div()
                .debug_selector(|| "history-empty-state".into())
                .absolute()
                .top_0()
                .bottom_0()
                .map(|state| {
                    if visible > 0. {
                        state
                            .left(-self.history_horizontal.offset().x)
                            .w(px(visible))
                    } else {
                        state.left_0().right_0()
                    }
                })
                .child(history)
                .into_any_element()
        } else {
            history
        };
        let header = div()
            .h(crate::appearance::ui_size(HISTORY_HEADER_HEIGHT))
            .flex_shrink_0()
            .flex()
            .items_center()
            // Its columns start and end where the rows' do, inside the list's
            // 1 px edge (`HistoryMetrics`).
            .pl(px(metrics.leading - 2.))
            .pr(px(metrics.trailing))
            .border_l_2()
            .border_color(rgb(colors.canvas))
            .border_b_1()
            .bg(rgb(colors.panel))
            .text_size(crate::appearance::ui_text(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(rgb(colors.muted))
            .children(columns.columns.iter().map(|column| {
                let id = column.id;
                let width = column.width;
                // Narrow History sets the graph's and the subject's widths
                // itself, so their dividers stay drawn but drag no saved
                // width it would not show. Its compact graph shows its title
                // only where the title fits whole, and has no room for the
                // lane buttons: the selection reveals its lane and the
                // palette's lane commands remain.
                let narrow = columns.narrow;
                let resizable = !(narrow
                    && matches!(id, columns::ColumnId::Graph | columns::ColumnId::Subject));
                let title =
                    !(narrow && id == columns::ColumnId::Graph) || graph_title_fits(width, metrics);
                div()
                    .debug_selector(move || format!("history-column-{}", id as usize))
                    .relative()
                    .w(px(width))
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    // A title's insets, where it has one: narrow History's
                    // untitled compact graph, 20 px wide, has no room for them,
                    // and at 18 pt their 23.5 px widened the header's cell
                    // past the rows', so the subject's title stood 3.5 px
                    // right of its rows.
                    .when(title, |cell| {
                        cell.pl(px(10.))
                            .pr_3()
                            .child(div().truncate().child(id.label()))
                    })
                    .when(id == columns::ColumnId::Graph && !narrow, |cell| {
                        let capacity = self.layout_lane_capacity(&columns);
                        let offset = self.graph_lane_offset();
                        cell.when(self.graph_lanes > capacity, |cell| {
                            cell.child(div().flex_1())
                                .child(
                                    button("earlier-graph-lanes", "‹", "", false)
                                        .accessibility_label("Show earlier graph lanes")
                                        .disabled(offset == 0)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shift_graph_lanes(false);
                                            cx.notify();
                                        })),
                                )
                                .child(
                                    button("later-graph-lanes", "›", "", false)
                                        .accessibility_label(format!(
                                            "Show later graph lanes; viewing {}–{} of {}",
                                            offset + 1,
                                            (offset + capacity).min(self.graph_lanes),
                                            self.graph_lanes
                                        ))
                                        .disabled(offset + capacity >= self.graph_lanes)
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.shift_graph_lanes(true);
                                            cx.notify();
                                        })),
                                )
                        })
                    })
                    .child(
                        div()
                            .id(("column-resize", id as usize))
                            .absolute()
                            .right(px(0.))
                            .top_0()
                            .w(px(7.))
                            .h_full()
                            .border_r_1()
                            .border_color(rgb(colors.border))
                            .when(resizable, |divider| {
                                divider
                                    .cursor_col_resize()
                                    .hover(|style| style.bg(rgb(colors.hover)))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            this.column_drag = Some((id, event.position.x, width));
                                            cx.stop_propagation();
                                            cx.notify();
                                        }),
                                    )
                            }),
                    )
            }));
        div()
            .relative()
            .size_full()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(rgb(colors.canvas))
            .child(self.render_history_scope_toolbar(scope, window, cx))
            .child(
                div()
                    .h(crate::appearance::ui_size(38.))
                    .flex_shrink_0()
                    .px_3()
                    .pb_2()
                    .pt_1()
                    .flex()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w_0()
                            .child(
                                Input::new(&self.search)
                                    .aria_label(SEARCH_NAME)
                                    .text_size(crate::appearance::ui_text(12.)),
                            )
                            // Painted after the field, it fits its placeholder.
                            .child(crate::workspace::placeholder_fit(
                                self.search.clone(),
                                &SEARCH_FIT,
                                SEARCH_PLACEHOLDERS,
                                12.,
                            )),
                    )
                    .child(self.render_history_filter_toggle(cx)),
            )
            .children(self.render_history_filter_bar(cx))
            .child(self.render_history_search_controls(window, cx))
            .children(self.graph_notice.as_ref().map(|notice| {
                div().px_3().py_1().child(
                    native_accessibility::text("history-graph-notice", notice.clone())
                        .text_size(crate::appearance::ui_text(10.))
                        .text_color(rgb(colors.muted)),
                )
            }))
            .when(self.column_menu, |el| {
                el.child(
                    div()
                        .track_focus(&self.columns_panel_focus)
                        .p_3()
                        .border_b_1()
                        .border_color(rgb(colors.border))
                        .child(self.render_columns_controls(false, cx)),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(history_scroll_viewport(
                        &self.history_horizontal,
                        div()
                            .w(px(table_width))
                            .h_full()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .child(header)
                            .child(native_accessibility::clips_children(
                                div()
                                    .id("history-pane")
                                    .debug_selector(|| "history-pane".into())
                                    .role(Role::ListBox)
                                    .aria_label("Commit history")
                                    .aria_size_of_set(self.visible.len())
                                    .tab_stop(true)
                                    .key_context("GitTurtleList")
                                    .track_focus(&self.focus)
                                    .on_action(cx.listener(
                                        |this, _: &gpui_kit::component::input::Copy, window, cx| {
                                            this.copy_list_item(ListCopy::CommitHash, window, cx)
                                        },
                                    ))
                                    .on_action(cx.listener(
                                        |this, _: &native_accessibility::RowActions, window, cx| {
                                            this.open_commit_menu(window, cx)
                                        },
                                    ))
                                    // The list's 1 px edge is `history_list_edge`'s,
                                    // over the part of the table the viewport shows.
                                    .p(px(1.))
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .overflow_hidden()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.pane = Pane::History;
                                            window.focus(&this.focus, cx);
                                        }),
                                    )
                                    // Before the list, which applies its reveal
                                    // in the same frame
                                    // ([`Self::list_viewport_probe`]).
                                    .child(self.list_viewport_probe(true, cx))
                                    .child(history)
                                    .children(self.commit_menu.as_ref().map(|menu| {
                                        menu.render(
                                            "commit-menu-overlay",
                                            Self::dismiss_commit_menu,
                                            cx,
                                        )
                                    })),
                            )),
                    ))
                    .child(self.history_list_edge(colors)),
            )
            .child(Scrollbar::horizontal(&self.history_horizontal).mode(ScrollbarMode::Always))
            .into_any_element()
    }

    /// The commit list's 1 px edge and keyboard ring, drawn over the part of
    /// the list the viewport shows rather than around the whole table: where
    /// the columns run sideways past the viewport, as narrow History's
    /// Author, Date and SHA do under the inspector, the table's own right
    /// edge lay beyond the window, and its left one too once it scrolled.
    /// It starts below the column header, whose height it shares, and ends
    /// above the horizontal scrollbar's reserved track, as the list does;
    /// it has no hitbox, so the pointer reaches the rows beneath it.
    pub(super) fn history_list_edge(&self, colors: appearance::Palette) -> impl IntoElement {
        div()
            .debug_selector(|| "history-list-edge".into())
            .absolute()
            .left_0()
            .right_0()
            .top(crate::appearance::ui_size(HISTORY_HEADER_HEIGHT))
            .bottom(Scrollbar::width())
            .border_1()
            .border_color(rgb(if self.focus_ring.shows(&self.focus) {
                colors.accent
            } else {
                colors.border
            }))
    }

    /// The chosen graph lane spacing at the interface size.
    pub(super) fn lane_spacing(&self) -> f32 {
        f32::from(self.settings.graph_spacing) * appearance::ui_scale()
    }

    /// History's columns for the width it last recorded: the chosen ones,
    /// or narrow History's below the width that leaves the subject its
    /// floor (`ColumnSettings::history_layout`).
    pub(super) fn history_column_layout(&self) -> columns::ColumnLayout {
        let spacing = self.lane_spacing();
        let compact = graph::compact_spacing(spacing);
        let metrics = self.history_metrics.get();
        // The SHA column keeps seven characters whole, whatever width was
        // saved; the saved width itself is untouched.
        let mut chosen = self.settings.columns.clone();
        chosen.sha.width = chosen.sha.width.max(metrics.sha_cell);
        chosen.history_layout(
            self.history_width - metrics.insets(),
            graph::required_width(self.graph_lanes, spacing),
            columns::NarrowHistory {
                subject_floor: metrics.subject_floor,
                lanes: self.graph_lanes,
                pitch: compact,
                pill: metrics.pill_room(),
                trailing_inset: metrics.trailing,
            },
        )
    }

    /// The lane pitch `layout` draws the graph at: narrow History's compact
    /// pitch, or the chosen spacing.
    pub(super) fn layout_lane_spacing(&self, layout: &columns::ColumnLayout) -> f32 {
        if layout.narrow {
            graph::compact_spacing(self.lane_spacing())
        } else {
            self.lane_spacing()
        }
    }

    pub(super) fn graph_lane_capacity(&self) -> usize {
        self.layout_lane_capacity(&self.history_column_layout())
    }

    pub(super) fn layout_lane_capacity(&self, layout: &columns::ColumnLayout) -> usize {
        let width = layout
            .columns
            .iter()
            .find(|column| column.id == columns::ColumnId::Graph)
            .map_or(112., |column| column.width);
        graph::visible_lane_capacity(width, self.layout_lane_spacing(layout))
    }

    /// What every History row of a frame shares, laid out once per frame
    /// rather than once per row.
    pub(super) fn history_rows(&self, cx: &App) -> HistoryRows {
        let columns = self.history_column_layout();
        let filtered = history_paging::graph_is_filtered(
            self.commits.len(),
            self.visible.len(),
            self.automatic.retained_commit,
            self.history_search_active(),
        ) || self.graph_notice.is_some();
        let range_span = self.history_range.as_ref().and_then(|range| {
            let mut anchor_pos = None;
            let mut target_pos = None;
            for (pos, &index) in self.visible.iter().enumerate() {
                if let Some(commit) = self.commits.get(index) {
                    if commit.oid == range.anchor_oid {
                        anchor_pos = Some(pos);
                    }
                    if commit.oid == range.target_oid {
                        target_pos = Some(pos);
                    }
                    if anchor_pos.is_some() && target_pos.is_some() {
                        break;
                    }
                }
            }
            let (a, t) = (anchor_pos?, target_pos?);
            Some((a.min(t), a.max(t)))
        });
        HistoryRows {
            spacing: self.layout_lane_spacing(&columns),
            lane_offset: if filtered {
                0
            } else {
                self.graph_offset.min(
                    self.graph_lanes
                        .saturating_sub(self.layout_lane_capacity(&columns)),
                )
            },
            filtered,
            lane_colors: graph::colors(cx),
            labels: appearance::labels(cx),
            pill: self.history_metrics.get().pill(
                columns
                    .columns
                    .iter()
                    .find(|column| column.id == ColumnId::Subject)
                    .map_or(0., |column| column.width),
            ),
            range_span,
            columns,
        }
    }

    /// The most references any loaded commit has where References show,
    /// which narrow History's compact pill is sized for.
    pub(super) fn widest_references(&self) -> usize {
        if !self.settings.columns.refs.visible {
            return 0;
        }
        self.refs.widest()
    }

    pub(super) fn graph_lane_offset(&self) -> usize {
        self.graph_offset
            .min(self.graph_lanes.saturating_sub(self.graph_lane_capacity()))
    }

    pub(crate) fn shift_graph_lanes(&mut self, later: bool) {
        let capacity = self.graph_lane_capacity();
        let offset = self.graph_lane_offset();
        self.graph_offset = if later {
            offset
                .saturating_add(capacity.saturating_sub(1).max(1))
                .min(self.graph_lanes.saturating_sub(capacity))
        } else {
            offset.saturating_sub(capacity.saturating_sub(1).max(1))
        };
    }

    pub(crate) fn reveal_graph_lane(&mut self, index: usize) {
        let Some(row) = self.graph.get(index) else {
            return;
        };
        let lane = row.lane;
        let capacity = self.graph_lane_capacity();
        let offset = self.graph_lane_offset();
        self.graph_offset = if lane < offset {
            lane
        } else if lane >= offset + capacity {
            lane + 1 - capacity
        } else {
            offset
        };
    }

    pub(crate) fn render_commit_row(
        &self,
        position: usize,
        rows: &HistoryRows,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let index = self.visible[position];
        let commit = &self.commits[index];
        let subject = commit_message::summary(&commit.subject);
        let author = commit_message::summary(&commit.author);
        let active = self.selected_commit == Some(index);
        let columns = &rows.columns;
        let lane = self.graph[index].color % rows.lane_colors.len();
        let color = rows.lane_colors[lane];
        let label = rows.labels.refs[lane];
        let tint = rgba((color << 8) | crate::appearance::REF_TINT_ALPHA);
        // Prepared with the snapshot (`worker::CommitReferences`): the row
        // shares their strings and joins nothing.
        let names = self
            .refs
            .get(&commit.oid)
            .filter(|refs| self.settings.columns.refs.visible && !refs.names.is_empty());
        let mut references = None;
        let mut pill = None;
        #[cfg(test)]
        let pill_tooltip = names.map(|refs| refs.lines.clone());
        if let Some(refs) = names {
            // The chip's own tooltip lists every reference, so reading the
            // subject beside it brings up no tooltip.
            let title = refs.lines.clone();
            // Inside its row's ID, which its commit keys.
            let chip = div()
                .id("refs")
                .debug_selector(move || format!("history-ref-pill-{index}"))
                .tooltip(move |window, cx| Tooltip::new(title.clone()).build(window, cx))
                .min_w_0()
                .flex()
                .items_center()
                .overflow_hidden()
                .px_1()
                .py_0p5()
                .rounded(px(3.))
                .text_size(crate::appearance::ui_text(10.))
                .text_color(rgb(label))
                .bg(tint);
            // A chip led by a tag, a commit's first reference where it has
            // no branch, carries the tag glyph, as a compact pill led by a
            // branch carries the branch glyph; the colours are the badge's.
            let tag = refs.leads_with_tag();
            let glyph = |path: &'static str| {
                svg()
                    .path(SharedString::new_static(path))
                    .size(crate::appearance::ui_size(10.))
                    .flex_shrink_0()
                    .text_color(rgb(label))
                    .when(tag, |glyph| {
                        glyph.debug_selector(move || format!("history-ref-tag-{index}"))
                    })
            };
            let chip = if columns.narrow && rows.pill.compact {
                // The first reference's glyph and how many references there
                // are, tags included; the names are the tooltip's and the
                // row's accessible name's.
                let count = reference_count(refs.names.len());
                #[cfg(test)]
                HISTORY_PILLS.with(|pills| {
                    pills
                        .borrow_mut()
                        .insert(index, (None, Some(count.to_string()), label))
                });
                chip.gap_0p5()
                    .child(glyph(if tag {
                        "icons/tag.svg"
                    } else {
                        "icons/branch.svg"
                    }))
                    .child(div().flex_shrink_0().child(count))
            } else {
                // HEAD's branch comes first (`worker::Snapshot::refs`), then
                // the other branches and the tags, and "+N" counts the others
                // inside the chip, whole while the name truncates.
                let name = refs.names[0].clone();
                let more = refs.more.clone();
                #[cfg(test)]
                HISTORY_PILLS.with(|pills| {
                    pills.borrow_mut().insert(
                        index,
                        (
                            Some(name.to_string()),
                            more.as_ref().map(ToString::to_string),
                            label,
                        ),
                    )
                });
                chip.gap_1()
                    .child(
                        div()
                            .min_w_0()
                            .flex()
                            .items_center()
                            .gap_0p5()
                            .when(tag, |name| name.child(glyph("icons/tag.svg")))
                            .child(div().min_w_0().truncate().child(name)),
                    )
                    .children(more.map(|more| {
                        div()
                            .debug_selector(move || format!("history-ref-more-{index}"))
                            .flex_shrink_0()
                            .child(more)
                    }))
            };
            if columns.narrow {
                pill = Some(chip.flex_shrink_0().max_w(px(rows.pill.max)));
            } else {
                references = Some(
                    div()
                        .w(px(self.settings.columns.refs.width))
                        .flex_shrink_0()
                        .pl(px(10.))
                        .pr_2()
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .child(chip)
                        .into_any_element(),
                );
            }
        }
        // Every row with references names them after its subject, in the
        // References column's badge as in narrow History's pill.
        let (listing, listed) = names.map_or(("", ""), |refs| (" · References: ", &*refs.listed));
        let name = format!(
            "{}{}{} · {} · {} · {}{}",
            subject,
            listing,
            listed,
            author,
            short_oid(&commit.oid),
            crate::counted(commit.parents.len(), "parent", "parents"),
            if commit.parents.len() > 1 {
                " · merge commit"
            } else {
                ""
            }
        );
        let compare_marked = self.selected_compare_commit.as_deref() == Some(commit.oid.as_str());
        let range_role = match self.history_range.as_ref() {
            Some(range) if range.before_oid == commit.oid => HistoryRangeRole::Before,
            Some(range) if range.after_oid == commit.oid => HistoryRangeRole::After,
            Some(_)
                if rows
                    .range_span
                    .is_some_and(|(lo, hi)| position > lo && position < hi) =>
            {
                HistoryRangeRole::Middle
            }
            _ => HistoryRangeRole::None,
        };
        let range_endpoint = matches!(
            range_role,
            HistoryRangeRole::Before | HistoryRangeRole::After
        );
        #[cfg(test)]
        HISTORY_ROW_NAMES.with(|names| {
            names
                .borrow_mut()
                .insert(index, (name.clone(), pill_tooltip))
        });
        let row_label: SharedString = if compare_marked {
            format!("{name} · marked for comparison").into()
        } else {
            match range_role {
                HistoryRangeRole::Before => format!("{name} · range start").into(),
                HistoryRangeRole::After => format!("{name} · range end").into(),
                HistoryRangeRole::Middle => format!("{name} · in comparison range").into(),
                HistoryRangeRole::None => name.into(),
            }
        };
        let row = div()
            .id(commit_row_id(&commit.oid))
            .debug_selector(move || format!("history-row-{index}"))
            .role(Role::ListBoxOption)
            .aria_label(row_label)
            .aria_selected(active || compare_marked || range_role != HistoryRangeRole::None)
            .when(active, |row| row.aria_active_descendant())
            .aria_position_in_set(position)
            .w_full()
            .h(px(self.settings.density.history_row_height()))
            .flex()
            .items_center()
            .px_3()
            .gap_0()
            .bg(rgb(if active || range_endpoint {
                colors.selected
            } else if compare_marked || range_role == HistoryRangeRole::Middle {
                colors.subtle
            } else {
                colors.canvas
            }))
            .border_l_2()
            .border_color(rgb(if active || compare_marked || range_endpoint {
                colors.accent
            } else if range_role == HistoryRangeRole::Middle {
                colors.border
            } else {
                colors.canvas
            }))
            .hover(|s| s.bg(rgb(colors.row_hover(active || range_endpoint))))
            .active(|s| s.bg(rgb(colors.selected)))
            .cursor_pointer()
            .children(columns.columns.iter().map(|column| {
                let id = column.id as usize;
                let cell = div()
                    .debug_selector(move || format!("history-cell-{index}-{id}"))
                    .w(px(column.width))
                    .flex_shrink_0()
                    .min_w_0()
                    .overflow_hidden();
                match column.id {
                    ColumnId::Refs => cell.children(references.take()).into_any_element(),
                    ColumnId::Graph => cell
                        .child(graph::render(
                            self.graph[index].clone(),
                            column.width,
                            rows.lane_offset,
                            rows.spacing,
                            self.settings.density.history_row_height(),
                            graph::RowStyle {
                                active: active || range_endpoint,
                                merge: commit.parents.len() > 1,
                                filtered: rows.filtered,
                            },
                        ))
                        .into_any_element(),
                    ColumnId::Subject => {
                        let cell = cell
                            .debug_selector(move || format!("history-subject-{index}"))
                            .pl(px(10.))
                            .pr_3()
                            .text_size(crate::appearance::ui_text(13.));
                        // Narrow History folds References into the cell's
                        // start, and the subject truncates beside the pill.
                        match pill.take() {
                            Some(pill) => cell.flex().items_center().gap_1().child(pill).child(
                                div()
                                    .debug_selector(move || format!("history-subject-text-{index}"))
                                    .flex_1()
                                    .min_w_0()
                                    .truncate()
                                    .child(subject.clone()),
                            ),
                            None => cell.truncate().child(subject.clone()),
                        }
                        .into_any_element()
                    }
                    ColumnId::Author => cell
                        .pl(px(10.))
                        .pr_3()
                        .truncate()
                        .text_size(crate::appearance::ui_text(11.))
                        .text_color(rgb(colors.muted))
                        .child(author.clone())
                        .into_any_element(),
                    ColumnId::Date => cell
                        .pl(px(10.))
                        .pr_3()
                        .truncate()
                        .text_size(crate::appearance::ui_text(11.))
                        .text_color(rgb(colors.muted))
                        .child(short_date(commit.timestamp))
                        .into_any_element(),
                    // A commit's identifier in the interface font, as every
                    // identifier the app draws (`sha_cell_width`).
                    ColumnId::Sha => cell
                        .pl(px(10.))
                        .pr_3()
                        .truncate()
                        .text_size(crate::appearance::ui_text(11.))
                        .text_color(rgb(colors.muted))
                        .children(font_probe("history-sha"))
                        .child(short_oid(&commit.oid))
                        .into_any_element(),
                }
            }));
        let recovery_owner = cx.entity().downgrade();
        let recovery_repository = self.path.clone();
        let recovery_commit = recovery::commit_target(commit);
        let head_of = recovery_commit.clone();
        // The row is as wide as the table, which runs sideways past the
        // list's viewport, under the inspector and past the window's edge;
        // its node reports the part of it the list draws, as the list's own
        // node does, rather than extents to x 542.5 in a 461 px window.
        let click_oid = commit.oid.clone();
        native_accessibility::clips_children(row.on_click(cx.listener(
            move |this, event: &ClickEvent, window, cx| {
                if event.modifiers().secondary(cx) {
                    if this.history_range.is_some() {
                        this.clear_history_range(window, cx);
                    }
                    if this.selected_compare_commit.as_deref() == Some(click_oid.as_str()) {
                        this.selected_compare_commit = None;
                    } else {
                        this.selected_compare_commit = Some(click_oid.clone());
                    }
                    cx.notify();
                } else if event.modifiers().shift {
                    this.select_history_range(index, window, cx);
                } else {
                    this.selected_compare_commit = None;
                    this.select_commit(index, window, cx);
                }
            },
        )))
        .app_context_menu(move |menu, window, cx| {
            GitTurtle::recovery_context_menu(
                menu,
                &recovery_owner,
                &recovery_repository,
                &recovery_commit,
                window,
                cx,
            )
        })
        // A write's start or end builds the open menu again, as does the
        // commit becoming or no longer being HEAD.
        .follows_writes(cx.entity().downgrade())
        .follows_head_of(head_of)
        .into_any_element()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct BranchMenuTarget {
    name: String,
    remote: bool,
    current: bool,
    detached_head: bool,
}

/// A navigator branch's menu, which a right-click on its row and Shift-F10
/// or the Menu key on the cursor row open alike: its name, then Branch
/// actions… and direct everyday branch commands, which act only while the
/// repository the menu was built for is still the one shown.
fn branch_row_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    target: BranchMenuTarget,
    (refused, wait): (bool, Option<native_accessibility::MenuWait>),
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let BranchMenuTarget {
        name,
        remote,
        current,
        detached_head,
    } = target;
    let mut menu = menu.label(name.clone()).item(
        native_accessibility::waiting_item("Branch actions…", refused, wait).on_click({
            let owner = owner.clone();
            let repository = repository.clone();
            let name = name.clone();
            move |_, window, cx| {
                let _ = owner.update(cx, |this, cx| {
                    if this.path == repository && this.page == AppPage::Repository {
                        this.open_contextual_branch(name.clone(), remote, window, cx);
                    }
                });
            }
        }),
    );
    if !remote {
        if !current {
            menu = menu.separator();
            let owner_sw = owner.clone();
            let repo_sw = repository.clone();
            let branch = name.clone();
            menu = menu.item(
                native_accessibility::waiting_item("Switch to branch", refused, wait).on_click(
                    move |_, window, cx| {
                        let _ = owner_sw.update(cx, |this, cx| {
                            if this.path == repo_sw && this.page == AppPage::Repository {
                                this.write(
                                    gitturtle_core::WriteCommand::Checkout {
                                        branch: branch.clone(),
                                    },
                                    "Switching branch…",
                                    window,
                                    cx,
                                );
                            }
                        });
                    },
                ),
            );
            if !detached_head {
                let owner_m = owner.clone();
                let repo_m = repository.clone();
                let branch_m = name.clone();
                menu = menu.item(
                    native_accessibility::waiting_item("Merge into current…", refused, wait)
                        .on_click(move |_, window, cx| {
                            let _ = owner_m.update(cx, |this, cx| {
                                if this.path == repo_m && this.page == AppPage::Repository {
                                    this.prepare_named_integration(
                                        branch_m.clone(),
                                        false,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        }),
                );
                let owner_r = owner.clone();
                let repo_r = repository.clone();
                let branch_r = name.clone();
                menu = menu.item(
                    native_accessibility::waiting_item("Rebase current onto…", refused, wait)
                        .on_click(move |_, window, cx| {
                            let _ = owner_r.update(cx, |this, cx| {
                                if this.path == repo_r && this.page == AppPage::Repository {
                                    this.prepare_named_integration(
                                        branch_r.clone(),
                                        true,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        }),
                );
            }
        }
    } else {
        menu = menu.separator();
        let owner_tr = owner.clone();
        let repo_tr = repository.clone();
        let branch_tr = name.clone();
        menu = menu.item(
            native_accessibility::waiting_item("Create tracking branch…", refused, wait).on_click(
                move |_, window, cx| {
                    let _ = owner_tr.update(cx, |this, cx| {
                        if this.path == repo_tr && this.page == AppPage::Repository {
                            this.open_remote_branch_track_named(branch_tr.clone(), window, cx);
                        }
                    });
                },
            ),
        );
    }
    menu.submenu("More", window, cx, move |mut sub, _, _| {
        if !remote {
            let owner_rn = owner.clone();
            let repo_rn = repository.clone();
            let branch_rn = name.clone();
            sub = sub.item(
                native_accessibility::waiting_item("Rename…", refused, wait).on_click(
                    move |_, window, cx| {
                        let _ = owner_rn.update(cx, |this, cx| {
                            if this.path == repo_rn && this.page == AppPage::Repository {
                                this.open_branch_rename_named(branch_rn.clone(), window, cx);
                            }
                        });
                    },
                ),
            );
            if !current {
                let owner_del = owner.clone();
                let repo_del = repository.clone();
                let branch_del = name.clone();
                sub = sub.item(
                    native_accessibility::waiting_item("Delete…", refused, wait).on_click(
                        move |_, window, cx| {
                            let _ = owner_del.update(cx, |this, cx| {
                                if this.path == repo_del && this.page == AppPage::Repository {
                                    this.open_branch_delete_named(
                                        branch_del.clone(),
                                        false,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        },
                    ),
                );
                let owner_fdel = owner.clone();
                let repo_fdel = repository.clone();
                let branch_fdel = name.clone();
                sub = sub.item(
                    native_accessibility::waiting_item("Force delete…", refused, wait).on_click(
                        move |_, window, cx| {
                            let _ = owner_fdel.update(cx, |this, cx| {
                                if this.path == repo_fdel && this.page == AppPage::Repository {
                                    this.open_branch_delete_named(
                                        branch_fdel.clone(),
                                        true,
                                        window,
                                        cx,
                                    );
                                }
                            });
                        },
                    ),
                );
            }
        } else {
            let owner_dr = owner.clone();
            let repo_dr = repository.clone();
            let branch_dr = name.clone();
            sub = sub.item(
                native_accessibility::waiting_item("Delete remote branch…", refused, wait)
                    .on_click(move |_, window, cx| {
                        let _ = owner_dr.update(cx, |this, cx| {
                            if this.path == repo_dr
                                && this.page == AppPage::Repository
                                && let Some((remote_name, branch_name)) =
                                    this.split_remote_branch_ref(&branch_dr)
                            {
                                this.prepare_remote_branch_delete(
                                    remote_name,
                                    branch_name,
                                    window,
                                    cx,
                                );
                            }
                        });
                    }),
            );
        }
        sub = sub.separator();
        if !current {
            let owner_cmp = owner.clone();
            let repo_cmp = repository.clone();
            let ref_spec = if remote {
                format!("refs/remotes/{name}")
            } else {
                format!("refs/heads/{name}")
            };
            sub = sub.item(
                native_accessibility::waiting_item("Compare with HEAD", refused, wait).on_click(
                    move |_, window, cx| {
                        let _ = owner_cmp.update(cx, |this, cx| {
                            if this.path == repo_cmp && this.page == AppPage::Repository {
                                this.compare_revisions_direct(
                                    ref_spec.clone(),
                                    "HEAD".into(),
                                    gitturtle_core::ComparisonMode::Endpoints,
                                    window,
                                    cx,
                                );
                            }
                        });
                    },
                ),
            );
        }
        if !remote {
            let owner_wt = owner.clone();
            let repo_wt = repository.clone();
            sub = sub.item(
                native_accessibility::waiting_item("Create worktree…", refused, wait).on_click(
                    move |_, window, cx| {
                        let _ = owner_wt.update(cx, |this, cx| {
                            if this.path == repo_wt && this.page == AppPage::Repository {
                                this.open_worktree_manager(window, cx);
                            }
                        });
                    },
                ),
            );
        }
        let copy_name = name.clone();
        sub.item(
            PopupMenuItem::new("Copy branch name").on_click(move |_, window, cx| {
                copy_feedback::copy(window, cx, None, "branch name", copy_name.clone());
            }),
        )
    })
}

fn tag_row_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    tag: gitturtle_core::Tag,
    wait: Option<native_accessibility::MenuWait>,
) -> PopupMenu {
    let mut menu = menu.label(tag.name.clone());
    if tag.target_kind == "commit" {
        let owner_j = owner.clone();
        let repo_j = repository.clone();
        let oid = tag.target_oid.clone();
        menu = menu.item(
            PopupMenuItem::new("Jump to commit").on_click(move |_, window, cx| {
                let _ = owner_j.update(cx, |this, cx| {
                    if this.path == repo_j && this.page == AppPage::Repository {
                        this.jump_to_oid(oid.clone(), window, cx);
                    }
                });
            }),
        );
    }
    let owner_t = owner;
    let repo_t = repository;
    menu = menu.item(
        native_accessibility::waiting_item("Manage tags…", false, wait).on_click(
            move |_, window, cx| {
                let _ = owner_t.update(cx, |this, cx| {
                    if this.path == repo_t && this.page == AppPage::Repository {
                        this.open_tags(window, cx);
                    }
                });
            },
        ),
    );
    let copy_name = tag.name;
    menu.item(
        PopupMenuItem::new("Copy tag name").on_click(move |_, window, cx| {
            copy_feedback::copy(window, cx, None, "tag name", copy_name.clone());
        }),
    )
}

fn stash_row_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    stash: gitturtle_core::StashEntry,
    wait: Option<native_accessibility::MenuWait>,
) -> PopupMenu {
    let owner_s = owner;
    let repo_s = repository;
    let copy_name = stash.name;
    menu.label(stash.selector)
        .item(
            native_accessibility::waiting_item("Browse stashes…", false, wait).on_click(
                move |_, window, cx| {
                    let _ = owner_s.update(cx, |this, cx| {
                        if this.path == repo_s && this.page == AppPage::Repository {
                            this.open_stashes(window, cx);
                        }
                    });
                },
            ),
        )
        .item(
            PopupMenuItem::new("Copy stash name").on_click(move |_, window, cx| {
                copy_feedback::copy(window, cx, None, "stash name", copy_name.clone());
            }),
        )
}

fn submodule_row_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    submodule: gitturtle_core::SubmoduleSummary,
    wait: Option<native_accessibility::MenuWait>,
) -> PopupMenu {
    let label = format!("{} · {}", submodule.path.display(), submodule.state.label());
    let initialized = submodule.state != gitturtle_core::SubmoduleState::Uninitialized;
    let open_owner = owner.clone();
    let open_repo = repository.clone();
    let open_sub_path = submodule.path.clone();
    let init_owner = owner.clone();
    let init_repo = repository.clone();
    let init_sub_path = submodule.path.clone();
    let init_url = submodule.url.clone();
    let update_owner = owner;
    let update_repo = repository;
    let update_sub_path = submodule.path;
    let update_url = submodule.url;
    menu.label(label)
        .item(
            native_accessibility::waiting_item("Open in tab", !initialized, wait).on_click(
                move |_, window, cx| {
                    let _ = open_owner.update(cx, |this, cx| {
                        if this.path == open_repo
                            && let Some(root) = &this.path
                        {
                            let path = root.join(&open_sub_path);
                            this.open_repository_tab(path, window, cx);
                        }
                    });
                },
            ),
        )
        .item(
            native_accessibility::waiting_item("Initialize submodule…", false, wait).on_click(
                move |_, window, cx| {
                    let _ = init_owner.update(cx, |this, cx| {
                        if this.path == init_repo && this.page == AppPage::Repository {
                            let sub_display = init_sub_path.display().to_string();
                            let url_note = init_url
                                .as_deref()
                                .map(|u| {
                                    format!(
                                        "\n\nConfigured .gitmodules URL: {}",
                                        gitturtle_core::strip_bidi_controls(u)
                                    )
                                })
                                .unwrap_or_default();
                            this.confirm_git_write(
                                format!("Initialize submodule {sub_display}"),
                                format!(
                                    "Run `git submodule init -- {sub_display}` to register this submodule URL in local Git configuration.{url_note}"
                                ),
                                "Initialize submodule",
                                gitturtle_core::WriteCommand::Submodule(
                                    gitturtle_core::SubmoduleCommand::Init {
                                        path: Some(init_sub_path.clone()),
                                    }
                                    .into(),
                                ),
                                window,
                                cx,
                            );
                        }
                    });
                },
            ),
        )
        .item(
            native_accessibility::waiting_item("Update submodule…", false, wait).on_click(
                move |_, window, cx| {
                    let _ = update_owner.update(cx, |this, cx| {
                        if this.path == update_repo && this.page == AppPage::Repository {
                            let sub_display = update_sub_path.display().to_string();
                            let url_note = update_url
                                .as_deref()
                                .map(|u| {
                                    format!(
                                        "\n\nConfigured .gitmodules URL: {}",
                                        gitturtle_core::strip_bidi_controls(u)
                                    )
                                })
                                .unwrap_or_default();
                            this.confirm_git_write(
                                format!("Update submodule {sub_display}"),
                                format!(
                                    "Run `git submodule update --init -- {sub_display}` to initialize (if needed), fetch from its configured remote, and check out the recorded submodule revision.{url_note}"
                                ),
                                "Update submodule",
                                gitturtle_core::WriteCommand::Submodule(
                                    gitturtle_core::SubmoduleCommand::Update {
                                        path: Some(update_sub_path.clone()),
                                        init: true,
                                        recursive: false,
                                    }
                                    .into(),
                                ),
                                window,
                                cx,
                            );
                        }
                    });
                },
            ),
        )
}

/// A navigator worktree's menu, which a right-click on its row and
/// Shift-F10 or the Menu key on the cursor row open alike: its path, then
/// its actions and removals, which act only while the repository the menu
/// was built for is still the one shown. `refusal` is as for
/// [`branch_row_menu`].
fn worktree_row_menu(
    menu: PopupMenu,
    owner: WeakEntity<GitTurtle>,
    repository: Option<PathBuf>,
    tree: Worktree,
    (refused, wait): (bool, Option<native_accessibility::MenuWait>),
) -> PopupMenu {
    let mut menu = menu.label(tree.path.display().to_string());
    for (label, removal) in [
        ("Worktree actions…", None),
        ("Remove worktree…", Some(worktrees::RemovalMode::Ordinary)),
        (
            "Force remove worktree…",
            Some(worktrees::RemovalMode::Force),
        ),
    ] {
        let owner = owner.clone();
        let repository = repository.clone();
        let tree = tree.clone();
        menu = menu.item(
            native_accessibility::waiting_item(label, refused, wait).on_click(
                move |_, window, cx| {
                    let _ = owner.update(cx, |this, cx| {
                        if this.path == repository && this.page == AppPage::Repository {
                            this.open_worktree_actions(tree.clone(), removal, window, cx);
                        }
                    });
                },
            ),
        );
    }
    menu
}

impl GitTurtle {
    /// What History needs below the chrome to show three whole rows: its
    /// scope toolbar, search row, the horizontal scrollbar's reserved track,
    /// the column header, the list's edge and three rows.
    pub(crate) fn history_minimum(&self, window: &Window) -> Pixels {
        let scaled = |base: f32| window.pixel_snap(appearance::ui_size(base));
        scaled(40.)
            + scaled(38.)
            + Scrollbar::width()
            + scaled(HISTORY_HEADER_HEIGHT)
            + window.pixel_snap(px(1.)) * 2.
            + window.pixel_snap(px(self.settings.density.history_row_height())) * 3.
    }
}

/// Where a navigation row starts its first glyph: at the pane's edge, where
/// the section labels start, then 12 px further per tree level. The
/// keyboard cursor's 2 px left border takes its width from the inset, so the
/// row's content stays put as the cursor reaches it; it was a fixed 12 px,
/// 2.25 px right of the section labels at 13 pt and 1.5 px left of them at
/// 18 pt, and the cursor's row moved 2 px further right.
fn nav_row_inset(depth: usize, cursor: bool) -> Pixels {
    appearance::ui_size(appearance::PANE_INSET) + px(depth as f32 * 12.)
        - if cursor { px(2.) } else { px(0.) }
}

/// What History's scope toolbar counts (`GitTurtle::history_scope_count`).
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ScopeCount {
    /// The commits a search found.
    Found(usize),
    /// The first and last rows of the page shown, from one.
    Rows(usize, usize),
}

impl ScopeCount {
    /// The count as the toolbar draws it: "12 commits", "1–500".
    pub(super) fn text(self) -> SharedString {
        #[cfg(test)]
        SCOPE_TEXT_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
        match self {
            Self::Found(found) => crate::counted(found, "commit", "commits"),
            Self::Rows(first, last) => format!("{first}–{last}"),
        }
        .into()
    }
}

/// The scope toolbar's name for the scope `name`, or All history's.
fn scope_name_text(name: Option<&str>) -> SharedString {
    #[cfg(test)]
    SCOPE_TEXT_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
    name.map_or("All history".into(), |name| name.to_owned().into())
}

/// The width History's scope toolbar needs to keep its labels: `px_3` on
/// either side, seven `gap_2` gaps, the fixed-size branch icon, the count, the
/// scope name at the narrowest it is drawn in, and the Columns, Latest,
/// Previous and Older buttons, each the shared `button` helper's 10 px of
/// padding on either side of its label, and Columns and Older a 16 px icon
/// 6 px before it; with a new-history cue, its `notice` words whole and one
/// more gap. In a narrower column the toolbar keeps only icons.
fn labelled_scope_toolbar_width(
    count: &str,
    scope: &str,
    notice: Option<&str>,
    window: &Window,
) -> Pixels {
    let key = LineKey::current(window);
    let label = appearance::ui_text(12.);
    let labels = cached_width(&SCOPE_LABELS, &key, || {
        line_widths(
            &[
                ("Columns", label),
                ("Latest", label),
                ("Previous", label),
                ("Older", label),
            ],
            window,
        )
    });
    window.rem_size() * (2. * 0.75 + 7. * 0.5)
        + appearance::ui_size(4. * 20. + 2. * 22.)
        + px(15.)
        + labels
        + scope_count_width(count, window)
        + scope_name_min_width(scope, window)
        + notice.map_or(Pixels::ZERO, |notice| {
            window.rem_size() * 0.5 + scope_notice_width(notice, window)
        })
}

/// The width the scope toolbar's new-history cue takes whole: "1 new
/// commit", "History updated".
fn scope_notice_width(notice: &str, window: &Window) -> Pixels {
    cached_text_width(&SCOPE_NOTICE, notice, window, || {
        line_widths(&[(notice, appearance::ui_text(10.))], window)
    })
}

/// The width the scope toolbar's `count` takes whole. The count changes with
/// the page and search; it is laid out again only then, and the labels only
/// when the font or the sizes change.
fn scope_count_width(count: &str, window: &Window) -> Pixels {
    cached_text_width(&SCOPE_COUNT, count, window, || {
        line_widths(&[(count, appearance::ui_text(10.))], window)
    })
}

/// A navigator folder's accessible name: what activating it does, its
/// name, and its branches counted with their noun ("Expand feature · 1
/// branch", where it read "1 branches").
fn folder_name(expanded: bool, label: &str, count: usize) -> String {
    format!(
        "{} {label} · {}",
        if expanded { "Collapse" } else { "Expand" },
        crate::counted(count, "branch", "branches")
    )
}

/// What the compact scope toolbar leaves its scope name and count in a
/// `column`-wide History: the column less `px_3` on either side, three
/// `gap_2` gaps, the branch icon, and the 28 px Columns and paging buttons,
/// the paging buttons `gap_1` apart, each as layout snaps it to the device's
/// pixels: at 18 pt a button's 38.77 px is drawn 39 px wide, so the four
/// left a search's "0 commits" 74.5 px where 75.4 px were counted, and the
/// count ran half a pixel past the label it was shown in.
fn compact_scope_room(column: Pixels, window: &Window) -> Pixels {
    column
        - window.rem_size() * (2. * 0.75 + 3. * 0.5 + 2. * 0.25)
        - window.pixel_snap(appearance::ui_size(28.)) * 4.
        - px(15.)
}

/// The narrowest the scope name can be drawn in without a lone ellipsis, in
/// the inherited interface font and size at its medium weight: the whole name,
/// or cut to its first character and the ellipsis where that is narrower. A
/// truncated line keeps the characters that fit strictly before its ellipsis
/// and drops trailing whitespace and ASCII punctuation, so the cut runs to the
/// first character it keeps, and takes the next whole pixel past its width.
pub(super) fn scope_name_min_width(scope: &str, window: &Window) -> Pixels {
    cached_text_width(&SCOPE_NAME, scope, window, || {
        let size = window.text_style().font_size.to_pixels(window.rem_size());
        let whole = shaped_width(scope, size, FontWeight::MEDIUM, window).ceil();
        scope
            .char_indices()
            .find(|(_, c)| !(c.is_whitespace() || c.is_ascii_punctuation()))
            .map_or(whole, |(start, c)| {
                let cut = format!("{}…", &scope[..start + c.len_utf8()]);
                (shaped_width(&cut, size, FontWeight::MEDIUM, window).floor() + px(1.)).min(whole)
            })
    })
}

/// History's column header, above the commit list, before scaling.
pub(super) const HISTORY_HEADER_HEIGHT: f32 = 34.;

/// What History's table is laid out with besides its columns, from the
/// window's font and sizes. `render_history` records it before anything in
/// its frame lays the columns out (`GitTurtle::history_metrics`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct HistoryMetrics {
    /// Narrow History's subject floor (`subject_floor`): the subject cell's
    /// insets and the floor of its text.
    pub(super) subject_floor: f32,
    /// The subject cell's 10 px and `px_3` insets.
    pub(super) subject_insets: f32,
    /// The `gap_1` between narrow History's pill and the subject's text.
    pub(super) pill_gap: f32,
    /// Narrow History's compact pill at its widest for the loaded
    /// references (`compact_pill_width`), zero where no row has a pill.
    pub(super) compact_pill: f32,
    /// Where the first column starts in the table: inside the list's 1 px
    /// edge, a row's 2 px selection edge and its `px_3` inset. The header,
    /// above the list, starts its columns there too.
    pub(super) leading: f32,
    /// What the table keeps after its last column: a row's `px_3` inset and
    /// the list's edge.
    pub(super) trailing: f32,
    /// The SHA cell at its narrowest (`sha_cell_width`): Git's default short
    /// form, seven hex characters, whole in the interface font at the
    /// current size, with the cell's insets.
    pub(super) sha_cell: f32,
    /// The header cell narrow History's Graph title needs whole
    /// (`graph_title_fits`).
    pub(super) graph_title: f32,
}

impl HistoryMetrics {
    /// The metrics for `window`'s font and sizes, with `references` the
    /// most any loaded commit shows. The line key is read once for all of
    /// them: History's frame callback runs outside the root render, where
    /// each read builds the window's text style, an allocation, and every
    /// width below is measured again only when that key changes.
    pub(super) fn current(window: &Window, references: usize) -> Self {
        let key = LineKey::current(window);
        let rem = f32::from(window.rem_size());
        let inset = rem * 0.75;
        Self {
            subject_floor: f32::from(subject_floor(&key, window)),
            subject_insets: 10. + inset,
            pill_gap: rem * 0.25,
            compact_pill: compact_pill_width(references, &key, window),
            leading: 3. + inset,
            trailing: inset + 1.,
            sha_cell: f32::from(sha_cell_width(&key, window)),
            graph_title: f32::from(header_cell_width(
                &GRAPH_TITLE,
                ColumnId::Graph.label(),
                &key,
                window,
            )),
        }
    }

    /// The table's width besides its columns.
    pub(super) fn insets(self) -> f32 {
        self.leading + self.trailing
    }

    /// The least of the subject's own text: its header's whole title.
    pub(super) fn text_floor(self) -> f32 {
        self.subject_floor - self.subject_insets
    }

    /// What narrow History keeps at the subject's start for the compact
    /// pill and its gap, beside the text's floor.
    pub(super) fn pill_room(self) -> f32 {
        if self.compact_pill > 0. {
            self.compact_pill + self.pill_gap
        } else {
            0.
        }
    }

    /// Narrow History's pill in a `subject`-wide cell: the whole badge, at
    /// most half the cell's text room, where that half holds the text's
    /// floor, and otherwise the compact pill, so the subject's text keeps
    /// at least its floor beside either.
    pub(super) fn pill(self, subject: f32) -> Pill {
        let half = (subject - self.subject_insets - self.pill_gap) / 2.;
        if half >= self.text_floor() {
            Pill {
                compact: false,
                max: half,
            }
        } else {
            Pill {
                compact: true,
                max: self.compact_pill,
            }
        }
    }
}

/// The form narrow History draws every row's reference pill in for a frame,
/// and its widest.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pill {
    /// A branch glyph and the count, rather than the first name and "+N".
    compact: bool,
    max: f32,
}

/// Narrow History's compact pill at its widest for `references` on one
/// commit: its `px_1` insets, the branch glyph, its `gap_0p5` and the count
/// at the badge's 10 pt, measured as eights, among the widest figures, once
/// per font, size (`key`) and number of digits. Zero without references.
fn compact_pill_width(references: usize, key: &LineKey, window: &Window) -> f32 {
    if references == 0 {
        return 0.;
    }
    let digits = ["8", "88", "888"][(references.ilog10() as usize).min(2)];
    let count = cached_text_width_for(&COMPACT_COUNT, digits, key, || {
        line_widths(&[(digits, appearance::ui_text(10.))], window)
    });
    let rem = f32::from(window.rem_size());
    rem * 0.5 + f32::from(appearance::ui_size(10.)) + rem * 0.125 + f32::from(count)
}

/// A compact pill's count of `references`, without allocating below ten.
fn reference_count(references: usize) -> SharedString {
    const DIGITS: [&str; 10] = ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"];
    DIGITS.get(references).map_or_else(
        || references.to_string().into(),
        |digit| SharedString::new_static(digit),
    )
}

/// Role of a visible History commit row within an active Shift-click/keyboard
/// commit comparison range.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HistoryRangeRole {
    None,
    Before,
    After,
    Middle,
}

/// What every History row of a frame shares (`GitTurtle::history_rows`).
pub(crate) struct HistoryRows {
    pub(super) columns: columns::ColumnLayout,
    /// The lane pitch the graph is drawn at, compact in narrow History.
    pub(super) spacing: f32,
    pub(super) lane_offset: usize,
    pub(super) filtered: bool,
    pub(super) lane_colors: [u32; 6],
    pub(super) labels: appearance::Labels,
    /// Narrow History's reference pill for this frame's subject width.
    pub(super) pill: Pill,
    /// Inclusive visible-row span `(lo, hi)` of the active `history_range`, if
    /// both endpoints are currently visible.
    pub(super) range_span: Option<(usize, usize)>,
}

/// What a History column header cell needs for its whole `title` at the
/// header's 11 pt medium at the interface size: the title and the cell's
/// 10 px and `pr_3` insets. The title is measured from the interface font,
/// and again only when the font or the sizes, `key`, change, so a steady
/// render asks the text system nothing.
fn header_cell_width(
    cache: &'static std::thread::LocalKey<RefCell<Option<(LineKey, Pixels)>>>,
    title: &str,
    key: &LineKey,
    window: &Window,
) -> Pixels {
    let title = cached_width(cache, key, || {
        shaped_width(title, appearance::ui_text(11.), FontWeight::MEDIUM, window).ceil()
    });
    px(10.) + window.rem_size() * 0.75 + title
}

/// Narrow History's subject floor: the cell the subject's column header
/// needs for its whole title, "Commit message", so neither the title nor a
/// row's subject is cut to nothing. It follows the interface font: a row's
/// text keeps the title's own measured width (`HistoryMetrics::text_floor`),
/// about 85.5 px at the default size and 117.5 px at 18 pt in IBM Plex Sans
/// on Linux, and about 93 and 128 px, cells of about 113 and 152 px, in the
/// unit tests' text system.
fn subject_floor(key: &LineKey, window: &Window) -> Pixels {
    header_cell_width(&SUBJECT_TITLE, ColumnId::Subject.label(), key, window)
}

/// History's SHA cell at its narrowest: seven hex characters, Git's
/// default short form, at the cell's 11 pt in the interface font, the face
/// every object identifier takes (the inspector's, Reflog's and Stashes'
/// commit IDs and Compare's blob IDs), and its 10 px and `pr_3` insets. The column is never narrower,
/// at any text size or density, whatever width was saved: at 18 pt the
/// default 84 px cell cut a commit's seven characters to five and an
/// ellipsis. Each character is measured as the widest hex digit, since the
/// interface font is not monospaced, and again only when the font or the
/// sizes, `key`, change.
fn sha_cell_width(key: &LineKey, window: &Window) -> Pixels {
    let digits = cached_width(&SHA_DIGITS, key, || {
        let style = window.text_style();
        let size = appearance::ui_text(11.);
        let widest = (b'0'..=b'9')
            .chain(b'a'..=b'f')
            .map(|digit| {
                let digit = [digit];
                let digit = std::str::from_utf8(&digit).unwrap_or_default();
                window
                    .text_system()
                    .layout_line(digit, size, &[style.to_run(digit.len())], None)
                    .width
            })
            .fold(px(0.), Pixels::max);
        (widest * 7.).ceil()
    });
    px(10.) + window.rem_size() * 0.75 + digits
}

#[cfg(test)]
thread_local! {
    /// Test-only: the font each [`font_probe`] last stood in, by name.
    static PROBED_FONTS: RefCell<Vec<(&'static str, Font)>> = const { RefCell::new(Vec::new()) };
}

/// Test-only: an empty element that records, as it prepaints, the font of
/// the text beside it under `name`, for a test that asks which face a
/// piece of text took ([`probed_font`]); outside tests it is nothing.
#[cfg(test)]
pub(super) fn font_probe(name: &'static str) -> Option<AnyElement> {
    Some(
        canvas(
            move |_, window, _| {
                let font = window.text_style().font();
                PROBED_FONTS.with_borrow_mut(|fonts| {
                    fonts.retain(|(probed, _)| *probed != name);
                    fonts.push((name, font));
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_0()
        .into_any_element(),
    )
}

#[cfg(not(test))]
pub(super) fn font_probe(_: &'static str) -> Option<AnyElement> {
    None
}

/// Test-only: the font the [`font_probe`] named `name` last stood in.
#[cfg(test)]
pub(crate) fn probed_font(name: &str) -> Option<Font> {
    PROBED_FONTS.with_borrow(|fonts| {
        fonts
            .iter()
            .find(|(probed, _)| *probed == name)
            .map(|(_, font)| font.clone())
    })
}

/// Whether narrow History's Graph title fits whole in its `width`-wide
/// header cell, as this frame's `metrics` measured it.
fn graph_title_fits(width: f32, metrics: HistoryMetrics) -> bool {
    width >= metrics.graph_title
}

/// The navigation's mode toggles, in order: each mode, its name, the glyph
/// it shows where the names do not fit one row, and its debug selector.
pub(super) const NAV_MODES: [(NavMode, &str, &str, &str); 3] = [
    (NavMode::Local, "Local", "branch", "nav-mode-local"),
    (NavMode::Remote, "Remote", "remote", "nav-mode-remote"),
    (
        NavMode::Worktrees,
        "Worktrees",
        "worktree",
        "nav-mode-worktrees",
    ),
];

/// The navigation's keyboard hint, line by line.
pub(crate) fn nav_hint_lines() -> [String; 2] {
    let enter = shortcuts::ENTER;
    let menu = shortcuts::key_label("shift-f10");
    [
        format!("Arrows browse · {enter} filters or opens."),
        format!("Left/Right folders · {menu} actions."),
    ]
}

/// The navigation tree's accessible name when the repository is open.
pub(super) fn nav_tree_label() -> String {
    let enter = shortcuts::ENTER;
    format!(
        "Branches and worktrees. Arrow keys browse; Left and Right collapse or expand; {enter} activates; Shift F10 opens branch or worktree actions"
    )
}

/// How the navigation lays out at the width it is drawn at, in the one
/// responsive order (DESIGN.md): its mode toggles keep their labels where
/// all three fit one row, and otherwise become their 28 px glyphs, each
/// named and with its name in its tooltip, before one wraps under the
/// others; its keyboard hint shows where each of its lines fits whole, and
/// otherwise gives way whole rather than wrap inside a phrase, since the
/// tree's accessible name keeps the keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct SidebarForm {
    pub(crate) labelled_modes: bool,
    pub(crate) hint: bool,
}

/// What [`SidebarForm`] measures: each mode's name at 12 pt and the
/// hint's widest line at 10 pt.
#[derive(Clone, Copy)]
struct SidebarWidths {
    modes: [Pixels; 3],
    hint: Pixels,
}

/// The navigation filter's placeholders, each a shorter wording of the one
/// before it in whole words: the first that fits the field shows, so a
/// narrow sidebar or a large interface size reads "Filter branches…" or
/// "Filter" rather than "Filter branches & worktre" cut at the field's edge
/// (`workspace::placeholder_fit`).
pub(crate) const NAV_FILTER_PLACEHOLDERS: &[&str] =
    &["Filter branches & worktrees", "Filter branches…", "Filter"];
/// The navigation filter's accessible name, whole whatever form its
/// placeholder takes.
pub(crate) const NAV_FILTER_NAME: &str = "Filter branches and worktrees";
/// The navigation tree's accessible name on a marked tab in `mode`, which
/// lists nothing read before the mark (`GitTurtle::render_sidebar`): its
/// line ([`nav_unavailable_line`]) and the mark's way back
/// (`branch_actions::UNAVAILABLE_WAY_BACK`).
fn nav_unavailable_name(mode: NavMode) -> &'static str {
    match mode {
        NavMode::Local => {
            "Branches unavailable. Refresh, or choose a repository with Open Repository"
        }
        NavMode::Remote => {
            "Remote branches unavailable. Refresh, or choose a repository with Open Repository"
        }
        NavMode::Worktrees => {
            "Worktrees unavailable. Refresh, or choose a repository with Open Repository"
        }
    }
}

/// What the navigation says on a marked tab in `mode`, as Changes says
/// "Changes unavailable" there, the mark's way back in its tooltip.
fn nav_unavailable_line(mode: NavMode) -> &'static str {
    match mode {
        NavMode::Local => "Branches unavailable",
        NavMode::Remote => "Remote branches unavailable",
        NavMode::Worktrees => "Worktrees unavailable",
    }
}

/// History's search field's placeholders, each a shorter wording of the one
/// before it in whole phrases: the first that fits the field shows, so a
/// narrow field reads "Search history…" rather than "…history, a" cut at its
/// edge or a dangling comma, and only "Search", the last, is ever cut before
/// an ellipsis (`workspace::placeholder_fit`).
pub(crate) const SEARCH_PLACEHOLDERS: &[&str] = &[
    "Search repository history, author, hash…",
    "Search history, author, hash…",
    "Search history…",
    "Search",
];
/// History's search field's accessible name, whole whatever form the
/// placeholder takes: the kit names an unlabelled field after the
/// placeholder it shows.
pub(crate) const SEARCH_NAME: &str = "Search repository history";

/// The width, at the default interface size, of the ring around the compact
/// Changes count, drawn in the fill the count sits on, which cuts the badge
/// out of the glyph it overlaps.
pub(super) const CHANGES_BADGE_RING: f32 = 1.;

/// The group of the compact Changes toggle and its count, whose hover and
/// press the count's ring follows.
pub(super) const CHANGES_TOGGLE: &str = "compact-changes-toggle";

/// The compact Changes toggle's working-file count, a small accent pill on
/// the icon's top-right corner inside the toggle, so the toggle keeps its
/// width and its focus ring. The pill sits in a cut-out a
/// [`CHANGES_BADGE_RING`] wider on every side, filled with the colour
/// beneath it: the toggle group's `subtle` fill, or the toggle's own fill
/// over it while it is `selected`, hovered or pressed
/// ([`appearance::Palette::control_fills`]). So the glyph's strokes stop
/// short of the count rather than run into it, and no halo shows around it.
/// The cut-out is the outermost shape: GPUI paints a bordered quad's fill to
/// its outer edge beneath the border, so a ring drawn as the pill's border
/// let the pill's antialiased edge show past it as a half-pixel fringe of
/// the accent (1.23:1 in Braden, 1.43:1 in Midnight); here the outer edge
/// blends the fill beneath with itself, and the pill's own edge lies inside
/// the cut-out. Above 99 it reads "99+" ([`changes_badge_text`], which the
/// chrome keeps).
pub(super) fn changes_badge(
    count: SharedString,
    selected: bool,
    p: appearance::Palette,
) -> impl IntoElement {
    let ring = appearance::ui_size(CHANGES_BADGE_RING);
    let [rest, hovered, pressed] = p.control_fills(selected, p.subtle);
    div()
        // Named so its `group_active` style has the state to follow a press.
        .id("changes-count-badge")
        .debug_selector(|| "changes-count-badge".into())
        .absolute()
        .top(appearance::ui_size(1.) - ring)
        .right(appearance::ui_size(1.) - ring)
        .p(ring)
        .rounded_full()
        .bg(rgb(rest))
        .group_hover(CHANGES_TOGGLE, move |style| style.bg(rgb(hovered)))
        .group_active(CHANGES_TOGGLE, move |style| style.bg(rgb(pressed)))
        .child(
            div()
                .debug_selector({
                    let count = count.clone();
                    move || format!("changes-count: {count}")
                })
                .min_w(appearance::ui_size(14.))
                .h(appearance::ui_size(14.))
                .px(appearance::ui_size(3.))
                .flex()
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(rgb(p.accent))
                .text_color(rgb(p.accent_foreground))
                .text_size(appearance::ui_text(10.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(count),
        )
}

/// The compact Changes toggle's badge text for `count` working files: the
/// count, or "99+" past 99, and nothing with none. Built with the chrome's
/// text ([`ChromeLabels`]), so a frame at rest draws the kept copy rather
/// than formatting the count again.
pub(super) fn changes_badge_text(count: usize) -> SharedString {
    #[cfg(test)]
    CHROME_LABELS_FORMATTED.with(|formatted| formatted.set(formatted.get() + 1));
    match count {
        0 => SharedString::default(),
        100.. => SharedString::new_static("99+"),
        count => count.to_string().into(),
    }
}

/// A History commit row's element ID: its commit's object ID, its first 160
/// bits as bytes, so a frame formats nothing for it. The state GPUI keeps
/// for the row, its open right-click menu and its references' tooltip among
/// it, stays with that commit as commits arrive above it, as Latest or a
/// commit's reload brings them, and goes with the row when the commit leaves
/// the list. Keyed by the commit's index, a menu open on a commit passed to
/// whichever commit took that index, and acted on it. An ID that is not
/// hexadecimal keeps its text.
pub(crate) fn commit_row_id(oid: &str) -> ElementId {
    fn nibble(digit: u8) -> u8 {
        match digit {
            b'0'..=b'9' => digit - b'0',
            b'a'..=b'f' => digit - b'a' + 10,
            _ => digit - b'A' + 10,
        }
    }
    let hex = oid.as_bytes();
    if hex.len() < 40 || !hex.iter().all(u8::is_ascii_hexdigit) {
        return ElementId::Name(oid.to_owned().into());
    }
    let mut id = [0u8; 20];
    let (pairs, _) = hex.as_chunks::<2>();
    for (byte, [high, low]) in id.iter_mut().zip(pairs) {
        *byte = (nibble(*high) << 4) | nibble(*low);
    }
    ElementId::OpaqueId(id)
}

/// `control`, a mode toggle, marked where `selected` with a 2 px accent bar
/// along its foot, `inset` in from either side, so under its label (the
/// label inset) or its glyph (the icon inset), over the `selected` fill it
/// keeps. That fill alone stood 1.40:1 against the panel in Midnight; the
/// bar stands 3:1 or more against it in every palette, as a row's leading
/// marker marks the selected row. Labelled and as glyphs, the navigator's
/// modes and the header's History and Changes carry the one mark, so a
/// toggle that becomes its glyph as the room narrows keeps the mark it had.
/// Laid out absolutely inside the toggle, the bar moves nothing.
pub(super) fn mark_selected_mode(
    control: Button,
    selected: bool,
    inset: f32,
    selector: &'static str,
    accent: u32,
) -> Button {
    control.when(selected, |control| {
        control.relative().child(
            div()
                .debug_selector(move || selector.into())
                .absolute()
                .left(appearance::ui_size(inset))
                .right(appearance::ui_size(inset))
                .bottom(appearance::ui_size(2.))
                .h(px(2.))
                .rounded(px(1.))
                .bg(rgb(accent)),
        )
    })
}

thread_local! {
    static SCOPE_LABELS: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    /// History's scope toolbar count and scope name as drawn lately, by what
    /// they show (`GitTurtle::history_scope_count`, `history_scope_name`).
    pub(super) static SCOPE_COUNT_TEXT: RefCell<Measured<ScopeCount, SharedString>> =
        const { RefCell::new(Measured::new()) };
    pub(super) static SCOPE_NAME_TEXT: RefCell<Measured<Option<String>, SharedString>> =
        const { RefCell::new(Measured::new()) };
    pub(super) static SCOPE_COUNT: TextWidth = const { RefCell::new(None) };
    static SCOPE_NOTICE: TextWidth = const { RefCell::new(None) };
    pub(super) static SCOPE_NAME: TextWidth = const { RefCell::new(None) };
    static SUBJECT_TITLE: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static GRAPH_TITLE: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static SHA_DIGITS: RefCell<Option<(LineKey, Pixels)>> = const { RefCell::new(None) };
    static COMPACT_COUNT: TextWidth = const { RefCell::new(None) };
    /// History's search placeholder as it fits the width its field last
    /// painted at.
    static SEARCH_FIT: crate::workspace::PlaceholderFit = const { RefCell::new(None) };
    /// The navigation filter's placeholder as it fits the width its field
    /// last painted at.
    static NAV_FILTER_FIT: crate::workspace::PlaceholderFit = const { RefCell::new(None) };
    /// [`SidebarWidths`] for the current font and sizes.
    static SIDEBAR_WIDTHS: RefCell<Option<(LineKey, SidebarWidths)>> = const { RefCell::new(None) };
}

#[cfg(test)]
thread_local! {
    /// Widths History has taken from the bounds it is laid out in
    /// (`GitTurtle::take_history_width`).
    pub(super) static HISTORY_WIDTHS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// While a test records them, the lanes each frame's History rows were
    /// built to show: the first and how many.
    pub(crate) static HISTORY_LANES: RefCell<Option<Vec<(usize, usize)>>> = const { RefCell::new(None) };
    /// Each History row's reference chip as it last drew it, the References
    /// column's badge or narrow History's pill, by commit index.
    pub(super) static HISTORY_PILLS: RefCell<std::collections::BTreeMap<usize, PillProbe>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
    /// Each History row's accessible name and its pill's tooltip as it last
    /// drew them, by commit index.
    pub(super) static HISTORY_ROW_NAMES: RefCell<std::collections::BTreeMap<usize, RowNameProbe>> =
        const { RefCell::new(std::collections::BTreeMap::new()) };
    /// How many times History's scope toolbar count or name was formatted
    /// (`ScopeCount::text`, `scope_name_text`), for a test.
    pub(super) static SCOPE_TEXT_FORMATTED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A drawn reference chip's name, none in the compact pill; its "+N", or the
/// compact pill's count; and its label colour.
#[cfg(test)]
pub(super) type PillProbe = (Option<String>, Option<String>, u32);
/// A drawn History row's accessible name and its pill's tooltip.
#[cfg(test)]
pub(super) type RowNameProbe = (String, Option<SharedString>);
